//! The running simulator: its device ports, and the state they share with the control port ([`crate::control`]).
//!
//! A device port reads requests and writes replies through the device's own codec ([`SimDevice::Codec`]): a line device
//! uses `lab_transport::line::LineCodec` with its `LineFormat`, the same framing its driver uses, so a line longer than the
//! format's `max_len`, or not ASCII, is discarded up to its line end, unhandled and unlogged, as a device ignores input it
//! cannot parse.
//! Like a serial device server in raw mode, a device port serves one client at a time; a second connection is closed at once.

use std::any::Any;
use std::collections::HashMap;
use std::fmt::Display;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::BytesMut;
use lab_clock::{Clock, ClockTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio::task::{JoinError, JoinSet};
use tokio_util::codec::{Decoder, Encoder};

use crate::control;
use crate::fault::{Fault, FaultKind, FaultSlot};
use crate::lock;

/// A simulated device: its protocol, as a codec with its request and reply types, and its model.
pub trait SimDevice: Send + 'static {
    /// One request, as the codec decodes it; the action log records it through `Display`.
    type Request: Display + Send;
    /// One reply, as the codec encodes it.
    type Reply: Send;
    /// Frames requests and replies on the wire; a line device uses `lab_transport::line::LineCodec::device`.
    type Codec: Decoder<Item = Self::Request> + Encoder<Self::Reply> + Send;

    /// A codec for a new client connection.
    fn codec(&self) -> Self::Codec;

    /// Advances the model to `now` on the run's clock; called before every command.
    fn step(&mut self, now: ClockTime);

    /// Handles one request and returns the reply, if the device sends one.
    fn handle(&mut self, request: Self::Request) -> Option<Self::Reply>;

    /// What the device shows now, as name and value pairs, for the control port's `state` command: what a test needs to
    /// see that the device's protocol may not report, as whether a watchdog tripped.
    /// Read after [`step`](Self::step) to the current time; a device with nothing to show keeps the default.
    fn state(&self) -> Vec<(&'static str, String)> {
        Vec::new()
    }
}

/// A device to host: its id, its device port and its model.
pub struct Device {
    /// Name the control port and the action log use for this device, such as `rct-1`.
    id: String,
    /// TCP port of the device port on localhost; 0 picks a free one, see [`Simulator::device_addr`].
    port: u16,
    /// Serves the device port, with the model's type known.
    run: Box<dyn FnOnce(String, TcpListener, Arc<DeviceState>, Clock) -> PortTask + Send>,
    /// Steps the model to a time and reads its state, for the control port.
    state: StateFn,
}

/// Steps a device's model to a time and reads its [`SimDevice::state`], with the model's type known.
type StateFn = Box<dyn Fn(ClockTime) -> Vec<(&'static str, String)> + Send + Sync>;

/// A running device port, as [`Device`]'s `run` returns it.
type PortTask = Pin<Box<dyn Future<Output = ()> + Send>>;

impl Device {
    /// A device named `id` (such as `rct-1`, the name the control port and the action log use) on TCP port `port` of
    /// localhost, where 0 picks a free one (see [`Simulator::device_addr`]).
    pub fn new<D: SimDevice>(id: impl Into<String>, port: u16, model: D) -> Self {
        // Shared by the device port, which handles commands, and the control port, which reads the state.
        let model = Arc::new(Mutex::new(model));
        let read = Arc::clone(&model);
        Self {
            id: id.into(),
            port,
            run: Box::new(move |id, listener, state, clock| {
                Box::pin(run_device(id, listener, state, clock, model))
            }),
            state: Box::new(move |now| {
                let mut model = lock(&read);
                model.step(now);
                model.state()
            }),
        }
    }
}

/// Pause after a failed `accept` before the next one.
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

/// Pause before binding a device port again after it failed to reopen.
const REOPEN_RETRY: Duration = Duration::from_secs(1);

/// Junk sent instead of a reply under a `garbage` fault: non-ASCII bytes, then a line end so the client reads a bad line.
pub const GARBAGE: &[u8] = b"\xfe\x13?\xff~\x00 \r\n";

/// A running simulator; dropping it stops it.
/// A device that panics (a bug in its model) is reported on stderr and its port stays closed; dropping the simulator
/// then re-raises the panic, so a Rust test that runs the simulator in-process fails on it.
pub struct Simulator {
    /// The in-process control, sharing its state with the control port.
    control: SimControl,
    /// Where the control port listens.
    control_addr: SocketAddr,
    /// Every device port task and the control port task; dropping the set aborts them, which stops the simulator.
    _tasks: JoinSet<()>,
}

/// Controls a running simulator: what the control port does, for Rust tests that run the simulator in-process.
#[derive(Clone)]
pub struct SimControl {
    /// The run's clock, which times faults.
    pub(crate) clock: Clock,
    /// Every device's shared state, by device id.
    devices: Arc<HashMap<String, Arc<DeviceState>>>,
}

/// Everything one device shares between its device port task and the control port; the model stays with the device port.
struct DeviceState {
    /// Where the device port listens, kept to bind it again after an `offline` fault.
    addr: SocketAddr,
    /// The action log: every command the device port received, in order.
    actions: Mutex<Vec<String>>,
    /// The fault the device has right now, if any.
    fault: Mutex<FaultSlot>,
    /// Woken when a fault is injected, so the device port can go offline.
    fault_changed: Notify,
    /// A panic that closed the device port for good, re-raised when the [`Simulator`] is dropped.
    panic: Mutex<Option<Box<dyn Any + Send>>>,
    /// Steps the model to a time and reads its state.
    state: StateFn,
}

impl Simulator {
    /// Binds the control port and every device port on localhost, then serves them in the background, with device
    /// models, fault durations and delays on `clock`: the run's one clock, shared with the drivers under test.
    pub async fn start(control_port: u16, clock: Clock, devices: Vec<Device>) -> io::Result<Self> {
        let mut tasks = JoinSet::new();
        let mut states = HashMap::new();
        for device in devices {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, device.port)).await?;
            let state = Arc::new(DeviceState {
                addr: listener.local_addr()?,
                actions: Mutex::default(),
                fault: Mutex::default(),
                fault_changed: Notify::new(),
                panic: Mutex::default(),
                state: device.state,
            });
            if states.insert(device.id.clone(), state.clone()).is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("duplicate device id {}", device.id),
                ));
            }
            tasks.spawn((device.run)(device.id, listener, state, clock));
        }
        let control = SimControl {
            clock,
            devices: Arc::new(states),
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, control_port)).await?;
        let control_addr = listener.local_addr()?;
        tasks.spawn(control::serve(listener, control_addr, control.clone()));
        Ok(Self {
            control,
            control_addr,
            _tasks: tasks,
        })
    }

    /// The in-process control: what the control port does, for Rust tests.
    pub fn control(&self) -> &SimControl {
        &self.control
    }

    /// Where the control port listens.
    pub fn control_addr(&self) -> SocketAddr {
        self.control_addr
    }

    /// Where a device's port listens, or `None` for an unknown device id.
    pub fn device_addr(&self, device: &str) -> Option<SocketAddr> {
        self.control.devices.get(device).map(|d| d.addr)
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        // Already unwinding: a second panic would abort the test binary instead of failing the test.
        if std::thread::panicking() {
            return;
        }
        for device in self.control.devices.values() {
            let panic = lock(&device.panic).take();
            if let Some(payload) = panic {
                std::panic::resume_unwind(payload);
            }
        }
    }
}

impl SimControl {
    /// Injects a fault into a device, replacing any fault it has; fails on an unknown device or an `offline` fault without a duration.
    pub fn inject_fault(&self, device: &str, fault: Fault) -> Result<(), String> {
        let device = self.device(device)?;
        lock(&device.fault).set(fault, self.clock.now())?;
        device.fault_changed.notify_one();
        Ok(())
    }

    /// Every command the device received, in order, including those a fault kept from the device.
    pub fn actions(&self, device: &str) -> Result<Vec<String>, String> {
        Ok(lock(&self.device(device)?.actions).clone())
    }

    /// What the device shows now ([`SimDevice::state`]), after stepping its model to the current time, so a watchdog
    /// that ran out since the last command shows as tripped; fails on an unknown device or one whose model panicked.
    /// Stepping here changes nothing a command would not: the model is pure and the clock never goes back.
    pub fn state(&self, device: &str) -> Result<Vec<(&'static str, String)>, String> {
        let state = self.device(device)?;
        if lock(&state.panic).is_some() {
            return Err(format!("device {device} panicked, a bug in its model"));
        }
        Ok((state.state)(self.clock.now()))
    }

    /// The time now on the run's clock.
    pub fn now(&self) -> ClockTime {
        self.clock.now()
    }

    fn device(&self, id: &str) -> Result<&DeviceState, String> {
        self.devices
            .get(id)
            .map(|d| &**d)
            .ok_or_else(|| format!("unknown device {id}"))
    }
}

/// Serves one device port: one client at a time, closed while the device is offline, and closed for good once
/// serving a client panics.
async fn run_device<D: SimDevice>(
    id: String,
    listener: TcpListener,
    device: Arc<DeviceState>,
    clock: Clock,
    model: Arc<Mutex<D>>,
) {
    let mut listener = Some(listener);
    // At most one task: the client being served, on its own task so that a panic in the model ends only that task.
    let mut serving = JoinSet::new();
    loop {
        let offline_until = lock(&device.fault).offline_until(clock.now());
        if let Some(until) = offline_until {
            // Closing the listener makes new connects fail with "connection refused".
            listener = None;
            serving.abort_all();
            while let Some(finished) = serving.join_next().await {
                if panicked(&id, &device, finished) {
                    return;
                }
            }
            tokio::select! {
                _ = clock.sleep_until(until) => {}
                _ = device.fault_changed.notified() => {}
            }
            continue;
        }
        let Some(open) = &listener else {
            match TcpListener::bind(device.addr).await {
                Ok(l) => listener = Some(l),
                Err(e) => {
                    eprintln!("labsim: cannot reopen {}: {e}; retrying", device.addr);
                    clock.sleep(REOPEN_RETRY).await;
                }
            }
            continue;
        };
        tokio::select! {
            accepted = open.accept() => match accepted {
                // A second client is dropped at once, as a serial device server in raw mode does.
                Ok((stream, _)) => if serving.is_empty() {
                    serving.spawn(serve(stream, device.clone(), model.clone(), clock));
                },
                Err(e) => accept_failed(device.addr, e, clock).await,
            },
            Some(finished) = serving.join_next(), if !serving.is_empty() => if panicked(&id, &device, finished) {
                return;
            },
            _ = device.fault_changed.notified() => {}
        }
    }
}

/// Serves one client connection: reads requests, logs each one, applies the device's fault, steps the model to the
/// current time and writes its reply.
async fn serve<D: SimDevice>(
    mut stream: TcpStream,
    device: Arc<DeviceState>,
    model: Arc<Mutex<D>>,
    clock: Clock,
) {
    let mut codec = lock(&model).codec();
    let mut buf = BytesMut::new();
    while let Some(request) = read_item(&mut stream, &mut codec, &mut buf).await {
        lock(&device.actions).push(request.to_string());
        let fault = lock(&device.fault).on_command(clock.now());
        let reply = match fault {
            Some(FaultKind::Drop | FaultKind::Offline) => return,
            Some(FaultKind::NoReply) => continue,
            _ => {
                let mut model = lock(&model);
                model.step(clock.now());
                model.handle(request)
            }
        };
        let bytes = match (fault, reply) {
            // Raw bytes, under the codec: what line noise does to a reply.
            (Some(FaultKind::Garbage), _) => BytesMut::from(GARBAGE),
            (_, Some(reply)) => {
                let mut bytes = BytesMut::new();
                if codec.encode(reply, &mut bytes).is_err() {
                    return;
                }
                bytes
            }
            (_, None) => continue,
        };
        if let Some(FaultKind::Slow(delay)) = fault {
            clock.sleep(delay).await;
        }
        if stream.write_all(&bytes).await.is_err() {
            return;
        }
    }
}

/// The next item `codec` decodes from `stream`, or `None` once the stream ends, breaks or cannot be decoded.
pub(crate) async fn read_item<C: Decoder>(
    stream: &mut TcpStream,
    codec: &mut C,
    buf: &mut BytesMut,
) -> Option<C::Item> {
    loop {
        match codec.decode(buf) {
            Ok(Some(item)) => return Some(item),
            Ok(None) => {}
            Err(_) => return None,
        }
        match stream.read_buf(buf).await {
            Ok(0) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

/// Whether a finished client task panicked, which is a bug in the device's model.
/// If it did, this says so on stderr and keeps the panic for [`Simulator`]'s drop; the caller then closes the port.
fn panicked(id: &str, device: &DeviceState, finished: Result<(), JoinError>) -> bool {
    let Err(error) = finished else {
        return false;
    };
    // A task cancelled by an offline fault did not panic.
    let Ok(payload) = error.try_into_panic() else {
        return false;
    };
    eprintln!("labsim: device {id} panicked, a bug in its model; its port stays closed");
    *lock(&device.panic) = Some(payload);
    true
}

/// Logs a failed `accept` and pauses, so a persistent error (such as running out of file descriptors) does not spin.
pub(crate) async fn accept_failed(addr: SocketAddr, error: io::Error, clock: Clock) {
    eprintln!("labsim: accept on {addr} failed: {error}; retrying");
    clock.sleep(ACCEPT_RETRY).await;
}
