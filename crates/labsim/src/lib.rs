//! A lab simulator: hosts simulated devices, each on its own TCP device port speaking the device's real protocol,
//! plus one control port for the test harness (see [`control`]).
//!
//! Shared machinery for every device: virtual time with a speed factor ([`Clock`]), an action log of every command received,
//! and fault injection ([`Fault`]).
//!
//! Device ports use line-based ASCII as the NAMUR devices do: a command is one line ended by LF, surrounding whitespace
//! (CR, spaces) is trimmed, and replies are sent as `<reply> \r\n`.
//! Like a serial device server in raw mode, a device port serves one client at a time; a second connection is closed at once.
//! A line longer than [`MAX_LINE`] bytes is discarded up to its line end, unhandled and unlogged.
//!
//! To try it, start the sample configuration and drive it from Python (standard library only):
//!
//! ```text
//! cargo run -p labsim -- --config crates/labsim/examples/labsim.toml
//! python3 crates/labsim/examples/try.py
//! ```

#![warn(missing_docs)]

pub mod clock;
pub mod config;
pub mod control;
pub mod fault;

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio::task::JoinSet;
use tokio::time::Instant;

pub use clock::Clock;
pub use fault::{Fault, FaultKind, Span};

use fault::FaultSlot;

/// A simulated device: its model and its protocol.
pub trait SimDevice: Send + 'static {
    /// Advances the model to virtual time `now`; called before every command.
    fn step(&mut self, now: Duration);

    /// Handles one command (terminator and surrounding whitespace removed) and returns the reply line, if the device sends one.
    fn handle(&mut self, command: &str) -> Option<String>;
}

/// A device to host: its id, its device port (0 picks a free one) and its model.
pub struct Device {
    /// Name the control port and the action log use for this device, such as `rct-1`.
    pub id: String,
    /// TCP port of the device port on localhost; 0 picks a free one, see [`Simulator::device_addr`].
    pub port: u16,
    /// The simulated device itself.
    pub model: Box<dyn SimDevice>,
}

/// Longest command line a device port accepts, terminator included.
/// The RCT digital manual allows 80 characters; this leaves room for other devices.
pub const MAX_LINE: usize = 200;

/// Pause after a failed `accept` before the next one.
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

/// Junk sent instead of a reply under a `garbage` fault: non-ASCII bytes, then a line end so the client reads a bad line.
pub const GARBAGE: &[u8] = b"\xfe\x13?\xff~\x00 \r\n";

/// Locks `mutex` even if a thread panicked while holding it, rather than panicking in turn.
/// The clock, the action logs and the fault slots change in a single assignment or push, so a panic cannot leave them
/// half-written; a device model that panics takes its device port down with it, so nothing reads that model again.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A running simulator; dropping it stops it.
pub struct Simulator {
    control: SimControl,
    control_addr: SocketAddr,
    _tasks: JoinSet<()>,
}

/// Controls a running simulator: what the control port does, for Rust tests that run the simulator in-process.
#[derive(Clone)]
pub struct SimControl {
    clock: Arc<Clock>,
    devices: Arc<HashMap<String, Arc<DeviceState>>>,
}

struct DeviceState {
    addr: SocketAddr,
    model: Mutex<Box<dyn SimDevice>>,
    actions: Mutex<Vec<String>>,
    fault: Mutex<FaultSlot>,
    /// Woken when a fault is injected, so the device port can go offline.
    fault_changed: Notify,
}

impl Simulator {
    /// Binds the control port and every device port on localhost, then serves them in the background.
    pub async fn start(control_port: u16, speed: f64, devices: Vec<Device>) -> io::Result<Self> {
        let invalid = |e| io::Error::new(io::ErrorKind::InvalidInput, e);
        let clock = Arc::new(Clock::new(speed).map_err(invalid)?);
        let mut tasks = JoinSet::new();
        let mut states = HashMap::new();
        for device in devices {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, device.port)).await?;
            let state = Arc::new(DeviceState {
                addr: listener.local_addr()?,
                model: Mutex::new(device.model),
                actions: Mutex::default(),
                fault: Mutex::default(),
                fault_changed: Notify::new(),
            });
            if states.insert(device.id.clone(), state.clone()).is_some() {
                return Err(invalid(format!("duplicate device id {}", device.id)));
            }
            tasks.spawn(run_device(listener, state, clock.clone()));
        }
        let control = SimControl {
            clock,
            devices: Arc::new(states),
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, control_port)).await?;
        let control_addr = listener.local_addr()?;
        tasks.spawn(run_control(listener, control_addr, control.clone()));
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

impl SimControl {
    /// Injects a fault into a device, replacing any fault it has; fails on an unknown device or an `offline` fault without a duration.
    pub fn inject_fault(&self, device: &str, fault: Fault) -> Result<(), String> {
        let device = self.device(device)?;
        lock(&device.fault).set(fault, Instant::now())?;
        device.fault_changed.notify_one();
        Ok(())
    }

    /// Every command the device received, in order, including those a fault kept from the device.
    pub fn actions(&self, device: &str) -> Result<Vec<String>, String> {
        Ok(lock(&self.device(device)?.actions).clone())
    }

    /// Changes the speed factor from now on, keeping virtual time already passed; fails unless above 0 and at most [`clock::MAX_SPEED`].
    pub fn set_speed(&self, speed: f64) -> Result<(), String> {
        self.clock.set_speed(speed)
    }

    /// Virtual time since the simulator started.
    pub fn now(&self) -> Duration {
        self.clock.now()
    }

    fn device(&self, id: &str) -> Result<&DeviceState, String> {
        self.devices
            .get(id)
            .map(|d| &**d)
            .ok_or_else(|| format!("unknown device {id}"))
    }
}

/// Serves one device port: one client at a time, closed while the device is offline.
async fn run_device(listener: TcpListener, device: Arc<DeviceState>, clock: Arc<Clock>) {
    let mut listener = Some(listener);
    let mut client = None;
    loop {
        let offline_until = lock(&device.fault).offline_until(Instant::now());
        if let Some(until) = offline_until {
            // Closing the listener makes new connects fail with "connection refused".
            listener = None;
            client = None;
            tokio::select! {
                _ = tokio::time::sleep_until(until) => {}
                _ = device.fault_changed.notified() => {}
            }
            continue;
        }
        let Some(open) = &listener else {
            match TcpListener::bind(device.addr).await {
                Ok(l) => listener = Some(l),
                Err(e) => {
                    eprintln!("labsim: cannot reopen {}: {e}; retrying", device.addr);
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
            continue;
        };
        tokio::select! {
            accepted = open.accept() => match accepted {
                // A second client is dropped at once, as a serial device server in raw mode does.
                Ok((stream, _)) => if client.is_none() {
                    client = Some(Box::pin(serve(stream, device.clone(), clock.clone())));
                },
                Err(e) => accept_failed(device.addr, e).await,
            },
            _ = async { if let Some(serving) = &mut client { serving.await } }, if client.is_some() => client = None,
            _ = device.fault_changed.notified() => {}
        }
    }
}

async fn serve(mut stream: TcpStream, device: Arc<DeviceState>, clock: Arc<Clock>) {
    let (read, mut write) = stream.split();
    let mut read = BufReader::new(read);
    let mut line = Vec::new();
    loop {
        line.clear();
        match (&mut read)
            .take(MAX_LINE as u64)
            .read_until(b'\n', &mut line)
            .await
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.len() == MAX_LINE && line.last() != Some(&b'\n') {
            if skip_line(&mut read).await.is_err() {
                return;
            }
            continue;
        }
        let command = String::from_utf8_lossy(&line).trim().to_owned();
        if command.is_empty() {
            continue;
        }
        lock(&device.actions).push(command.clone());
        let fault = lock(&device.fault).on_command(Instant::now());
        let reply = match fault {
            Some(FaultKind::Drop | FaultKind::Offline) => return,
            Some(FaultKind::NoReply) => continue,
            _ => {
                let mut model = lock(&device.model);
                model.step(clock.now());
                model.handle(&command)
            }
        };
        let bytes = match (fault, reply) {
            (Some(FaultKind::Garbage), _) => GARBAGE.to_vec(),
            (_, Some(reply)) => format!("{reply} \r\n").into_bytes(),
            (_, None) => continue,
        };
        if let Some(FaultKind::Slow(delay)) = fault {
            tokio::time::sleep(delay).await;
        }
        if write.write_all(&bytes).await.is_err() {
            return;
        }
    }
}

/// Logs a failed `accept` and pauses, so a persistent error (such as running out of file descriptors) does not spin.
async fn accept_failed(addr: SocketAddr, error: io::Error) {
    eprintln!("labsim: accept on {addr} failed: {error}; retrying");
    tokio::time::sleep(ACCEPT_RETRY).await;
}

/// Discards input up to and including the next LF; fails on EOF.
async fn skip_line(read: &mut (impl AsyncBufRead + Unpin)) -> io::Result<()> {
    loop {
        let buf = read.fill_buf().await?;
        if buf.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        match buf.iter().position(|&b| b == b'\n') {
            Some(i) => {
                read.consume(i + 1);
                return Ok(());
            }
            None => {
                let n = buf.len();
                read.consume(n);
            }
        }
    }
}

async fn run_control(listener: TcpListener, addr: SocketAddr, sim: SimControl) {
    let mut clients = JoinSet::new();
    loop {
        while clients.try_join_next().is_some() {}
        match listener.accept().await {
            Ok((stream, _)) => {
                clients.spawn(serve_control(stream, sim.clone()));
            }
            Err(e) => accept_failed(addr, e).await,
        }
    }
}

async fn serve_control(mut stream: TcpStream, sim: SimControl) {
    let (read, mut write) = stream.split();
    let mut lines = BufReader::new(read).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let reply = control::execute(&sim, &line) + "\n";
        if write.write_all(reply.as_bytes()).await.is_err() {
            return;
        }
    }
}
