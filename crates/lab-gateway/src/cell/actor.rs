//! The device actor: the one task that owns a device's driver and its connection.
//!
//! It carries out the requests of the device's handles one at a time, in order; reads the device's state once a second
//! and publishes it; keeps its comms watchdog armed; and reconnects when the device stops answering.
//! Every timer runs on the clock it is given.
//!
//! A device that stops answering is [recovering](Link::Recovering) for [`RECOVERY_WINDOW`]: requests wait for it, so a
//! short fault reaches no caller but the one whose command it interrupted.
//! After that it is [unavailable](Link::Unavailable) and requests fail at once, so a command never lands long after it
//! was asked for; the actor keeps reconnecting for as long as it takes.

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use lab_capabilities::CapabilityError;
use lab_clock::{Clock, ClockTime};
use tokio::sync::{Mutex, mpsc, watch};
use tokio::task::JoinSet;

use super::request::{Handled, Request};
use super::{Capability, CapabilityState, DeviceHandle, DeviceId, DeviceState, Link};

/// Time between two readings of the device's state; with the watchdog, it also keeps a serial device server from
/// closing the connection as idle.
pub const POLL_PERIOD: Duration = Duration::from_secs(1);

/// How long the device may hear nothing before it goes to its own safe state: short, since it bounds how long a device
/// runs unattended after the gateway dies.
pub const WATCHDOG_TIMEOUT: Duration = Duration::from_secs(30);

/// Time between two armings of the watchdog.
/// Short enough for the device to ride out a 10 s outage: at worst the last arming was 5 s before it and the next
/// attempt to connect comes 5 s after it, which is 20 s of silence.
pub const WATCHDOG_REFRESH: Duration = Duration::from_secs(5);

/// How long requests wait for a lost device to come back, from when the actor found it lost; the longest a command can
/// be held before it is refused.
pub const RECOVERY_WINDOW: Duration = Duration::from_secs(5);

/// Polls in a row that may fail on replies that make no sense before the connection is given up.
const BAD_POLLS: u32 = 3;

/// Requests waiting for the actor; a caller waits to add one more.
const MAILBOX: usize = 8;

/// A driver as the actor runs it: how to connect to its device, and which of its capabilities each request goes to.
///
/// Every method must end by itself when the device does not answer, with
/// [`Unavailable`](CapabilityError::Unavailable): the actor never cancels one, since a command cut off halfway would
/// leave its reply to be read as the next command's.
/// After `Unavailable` the actor drops the driver and connects a new one.
pub trait Driver: Sized + Send + 'static {
    /// What it takes to reach the device, from the cell's configuration.
    type Config: Clone + Send + Sync + 'static;

    /// The kind of device, as the cell's configuration spells it.
    const KIND: &'static str;

    /// What the device can do, known without a connection.
    fn capabilities() -> Vec<Capability>;

    /// Connects, and sends the setup the device needs on every connection.
    fn connect(
        config: &Self::Config,
        clock: Clock,
    ) -> impl Future<Output = Result<Self, CapabilityError>> + Send;

    /// Arms the device's comms watchdog; does nothing for a device without one.
    fn arm_watchdog(
        &mut self,
        timeout: Duration,
    ) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// Reads the state of each capability the device has.
    fn read(
        &mut self,
    ) -> impl Future<Output = Result<Vec<CapabilityState>, CapabilityError>> + Send;

    /// Carries out one request and answers it; one for a capability the device lacks is refused.
    fn handle(&mut self, request: Request) -> impl Future<Output = Handled> + Send;
}

/// A running device actor; dropping it stops the actor, and leaves the device to its watchdog.
#[derive(Debug)]
pub struct DeviceTask(#[expect(dead_code, reason = "held to stop the actor on drop")] JoinSet<()>);

/// Starts the actor of the device `id`, and returns the handle to it.
/// The device starts [unavailable](Link::Unavailable), and the actor connects at once.
pub fn spawn<D: Driver>(
    id: DeviceId,
    config: D::Config,
    clock: Clock,
) -> (DeviceHandle, DeviceTask) {
    let (state, states) = watch::channel(unavailable_state(clock));
    let (sender, requests) = mpsc::channel(MAILBOX);
    let handle =
        DeviceHandle::new(id.clone(), D::KIND, D::capabilities(), states).with_requests(sender);
    let mut task = JoinSet::new();
    task.spawn(supervise::<D>(id, config, clock, state, requests));
    (handle, DeviceTask(task))
}

/// Runs the actor, and starts it again if it panics; the handles stay valid, since the mailbox outlives it.
// Implements: device_actor.panic
async fn supervise<D: Driver>(
    id: DeviceId,
    config: D::Config,
    clock: Clock,
    state: watch::Sender<DeviceState>,
    requests: mpsc::Receiver<Request>,
) {
    // Unlike the standard library's, tokio's mutex does not stay poisoned by the actor that panicked holding it.
    let requests = Arc::new(Mutex::new(requests));
    let mut attempt = 0;
    loop {
        let (device, config) = (id.clone(), config.clone());
        let (actor_state, requests) = (state.clone(), Arc::clone(&requests));
        // A set of one, so that stopping the supervisor stops the actor too.
        let mut actor = JoinSet::new();
        actor.spawn(async move {
            let mut requests = requests.lock().await;
            let actor = DeviceActor::<D> {
                id: device,
                config,
                clock,
                state: actor_state,
                requests: &mut requests,
                attempt,
            };
            actor.run().await;
        });
        // The actor runs for ever, so it ended in a panic, which the panic hook has reported.
        actor.join_next().await;
        eprintln!("lab-gateway: the actor of device {id} panicked; restarting it");
        state.send_replace(unavailable_state(clock));
        // Not at once, so an actor that panics every time does not spin.
        attempt = 1;
    }
}

/// The wait before the `attempt`th attempt to connect since the device last worked: none at startup (0), then growing.
/// Never zero after a failure: a serial device server frees its port only once it sees the old connection closed.
// Implements: device_actor.reconnect
fn backoff(attempt: u32) -> Duration {
    match attempt {
        0 => Duration::ZERO,
        1 => Duration::from_millis(500),
        2 => Duration::from_secs(1),
        3 => Duration::from_secs(2),
        4 => Duration::from_secs(4),
        _ => Duration::from_secs(5),
    }
}

/// The state of a device that is not there: no readings.
fn unavailable_state(clock: Clock) -> DeviceState {
    DeviceState {
        at: clock.timestamp(),
        link: Link::Unavailable,
        states: Vec::new(),
    }
}

/// What the actor does next while connected.
enum Event {
    RefreshWatchdog,
    Poll,
    Request(Request),
}

struct DeviceActor<'a, D: Driver> {
    id: DeviceId,
    config: D::Config,
    clock: Clock,
    state: watch::Sender<DeviceState>,
    requests: &'a mut mpsc::Receiver<Request>,
    /// Which attempt to connect comes next, for its [`backoff`].
    attempt: u32,
}

impl<D: Driver> DeviceActor<'_, D> {
    async fn run(mut self) {
        // Until when requests wait for the device; `None` while it is unavailable.
        let mut recover_until = None;
        // The read the device was lost on, to ask again.
        let mut unanswered = None;
        loop {
            let driver = self.reconnect(recover_until, &mut unanswered).await;
            unanswered = self.serve(driver, unanswered).await;
            recover_until = Some(self.clock.now() + RECOVERY_WINDOW);
            // The last readings stay, with their time.
            self.state
                .send_modify(|state| state.link = Link::Recovering);
        }
    }

    /// Connects, however many attempts it takes, and publishes the first readings.
    /// Meanwhile requests wait until `recover_until`, and are refused from then on.
    // Implements: device_actor.reconnect, device_actor.refusal, device_actor.state
    async fn reconnect(
        &mut self,
        mut recover_until: Option<ClockTime>,
        unanswered: &mut Option<Request>,
    ) -> D {
        // Why the last attempt failed, so an outage prints each reason once rather than every few seconds.
        let mut reported = String::new();
        loop {
            let (clock, config) = (self.clock, self.config.clone());
            let wait = backoff(self.attempt);
            self.attempt = self.attempt.saturating_add(1);
            let mut connecting = pin!(async move {
                clock.sleep(wait).await;
                connect::<D>(&config, clock).await
            });
            // The attempt goes on when the window ends during it.
            let connected = loop {
                tokio::select! {
                    biased;
                    () = sleep_until(clock, recover_until) => {
                        recover_until = None;
                        self.state.send_replace(unavailable_state(clock));
                        if let Some(request) = unanswered.take() {
                            request.refuse();
                        }
                    }
                    connected = &mut connecting => break connected,
                    Some(request) = self.requests.recv(), if recover_until.is_none() => request.refuse(),
                }
            };
            match connected {
                Ok((driver, readings)) => {
                    self.publish(readings);
                    return driver;
                }
                Err(error) => {
                    let why = error.to_string();
                    if why != reported {
                        eprintln!("lab-gateway: cannot connect to device {}: {why}", self.id);
                        reported = why;
                    }
                    // Published again at each attempt, so whoever follows the state sees time pass during an outage.
                    if recover_until.is_none() {
                        self.state.send_replace(unavailable_state(clock));
                    }
                }
            }
        }
    }

    /// Serves requests, polls and keeps the watchdog armed until the device is lost; returns the read it was lost on.
    // Implements: device_actor.whole_requests, device_actor.withdrawn_request, device_actor.watchdog, device_actor.garbled_replies, device_actor.short_fault
    async fn serve(&mut self, mut driver: D, unanswered: Option<Request>) -> Option<Request> {
        if let Some(request) = unanswered
            && let Handled::Lost(request) = driver.handle(request).await
        {
            // Asked again once only, so a read that always loses the device cannot hold it in a loop.
            if let Some(request) = request {
                request.refuse();
            }
            return None;
        }
        let mut refresh_at = self.clock.now() + WATCHDOG_REFRESH;
        let mut poll_at = self.clock.now() + POLL_PERIOD;
        let mut bad_polls = 0;
        loop {
            // Only waiting happens in the `select!`: the work below runs to its end, since a driver must not be cut off.
            // The watchdog and the poll come first, so no number of requests can hold them up.
            let event = tokio::select! {
                biased;
                () = self.clock.sleep_until(refresh_at) => Event::RefreshWatchdog,
                () = self.clock.sleep_until(poll_at) => Event::Poll,
                Some(request) = self.requests.recv() => Event::Request(request),
            };
            match event {
                Event::RefreshWatchdog => {
                    let armed = driver.arm_watchdog(WATCHDOG_TIMEOUT).await;
                    if is_lost(&armed) {
                        return None;
                    }
                    // After a reply that made no sense, try again soon: the device may not have taken it.
                    let next = if armed.is_ok() {
                        WATCHDOG_REFRESH
                    } else {
                        POLL_PERIOD
                    };
                    refresh_at = self.clock.now() + next;
                }
                Event::Poll => {
                    let readings = driver.read().await;
                    if is_lost(&readings) {
                        return None;
                    }
                    if let Ok(readings) = readings {
                        self.publish(readings);
                        bad_polls = 0;
                        // The connection works, so the next fault starts its backoff afresh.
                        self.attempt = 1;
                    } else {
                        bad_polls += 1;
                        if bad_polls == BAD_POLLS {
                            return None;
                        }
                    }
                    poll_at = self.clock.now() + POLL_PERIOD;
                }
                // Withdrawn by its caller, which may already have done something else about it.
                Event::Request(request) if request.is_abandoned() => {}
                Event::Request(request) => {
                    if let Handled::Lost(request) = driver.handle(request).await {
                        return request;
                    }
                }
            }
        }
    }

    fn publish(&self, states: Vec<CapabilityState>) {
        self.state.send_replace(DeviceState {
            at: self.clock.timestamp(),
            link: Link::Connected,
            states,
        });
    }
}

/// Connects and sets the device up, arms its watchdog and reads its state back: an open connection alone does not show
/// that the device answers, and it may have been switched off, or gone to its safe state, since it was last read.
// Implements: device_actor.connect
async fn connect<D: Driver>(
    config: &D::Config,
    clock: Clock,
) -> Result<(D, Vec<CapabilityState>), CapabilityError> {
    let mut driver = D::connect(config, clock).await?;
    driver.arm_watchdog(WATCHDOG_TIMEOUT).await?;
    let readings = driver.read().await?;
    Ok((driver, readings))
}

/// Waits until `deadline`, or for ever without one.
async fn sleep_until(clock: Clock, deadline: Option<ClockTime>) {
    match deadline {
        Some(deadline) => clock.sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// Whether the device stopped answering, so its connection is of no more use.
fn is_lost<T>(result: &Result<T, CapabilityError>) -> bool {
    matches!(result, Err(CapabilityError::Unavailable(_)))
}
