//! The device actor: the one task that owns a device's driver and its connection.
//!
//! It carries out the requests of the device's handles one at a time, in order; reads the device's state at the period
//! its [`StateSettings`] give and publishes it; keeps its comms watchdog armed, as its [`WatchdogSettings`] say; and reconnects when the device stops answering.
//! Every timer runs on the clock it is given.
//!
//! A device that stops answering is [recovering](Availability::Recovering) for its [`StateSettings`]' recovery window: requests wait for it, so a
//! short fault reaches no caller but the one whose command it interrupted.
//! After that it is [unavailable](Availability::Unavailable) and requests fail at once, so a command never lands long after it
//! was asked for; the actor keeps reconnecting for as long as it takes.

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use lab_capabilities::{
    Capability, CapabilityError, CapabilityState, CommsWatchdog, WatchdogSettings,
};
use lab_clock::{Clock, ClockTime};
use tokio::sync::{Mutex, mpsc, watch};
use tokio::task::JoinSet;

use super::request::{Handled, Request};
use super::{Availability, DeviceHandle, DeviceId, DeviceState};

/// How the actor keeps the published state current, and how long it waits for a lost device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StateSettings {
    poll: Duration,
    recovery: Duration,
}

impl StateSettings {
    /// Settings that read the device's state every `poll`, and let requests wait `recovery` for a lost device to come
    /// back; `None` for a zero poll period, which would never wait.
    /// With the watchdog, the polls also keep a serial device server from closing the connection as idle.
    pub fn new(poll: Duration, recovery: Duration) -> Option<Self> {
        (!poll.is_zero()).then_some(Self { poll, recovery })
    }

    /// The time between two readings of the device's state.
    pub fn poll(&self) -> Duration {
        self.poll
    }

    /// How long requests wait for a lost device to come back, from when the actor found it lost: the longest a command
    /// can be held before it is refused.
    pub fn recovery(&self) -> Duration {
        self.recovery
    }
}

/// Polls in a row that may fail on replies that make no sense before the connection is given up.
const BAD_POLLS: u32 = 3;

/// Requests waiting for the actor; a caller waits to add one more.
const MAILBOX: usize = 8;

/// A driver as the actor runs it: how to connect to its device, and which of its capabilities each request goes to.
/// The actor keeps the device's watchdog armed through [`CommsWatchdog`], which every driver it runs implements.
///
/// Every method, and [`CommsWatchdog::arm`], must end by itself when the device does not answer, with
/// [`Unavailable`](CapabilityError::Unavailable), within a bound the driver's requirements state, such as its
/// transport's timeout for each request it sends: the actor never cancels one, since a command cut off halfway would
/// leave its reply to be read as the next command's, so this bound is what bounds every delay the actor promises.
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

    /// Reads the state of each capability the device has.
    fn read(
        &mut self,
    ) -> impl Future<Output = Result<Vec<CapabilityState>, CapabilityError>> + Send;

    /// Carries out one request and answers it; one for a capability the device lacks is refused.
    fn handle(&mut self, request: Request) -> impl Future<Output = Handled> + Send;
}

// Implements: device_actor.stopped
/// A running device actor; dropping it stops the actor, publishes the device as unavailable, and leaves the device to
/// its watchdog.
#[derive(Debug)]
pub struct DeviceTask(#[expect(dead_code, reason = "held to stop the actor on drop")] JoinSet<()>);

/// Starts the actor of the device `id`, and returns the handle to it.
/// `watchdog` must be made from the driver's [`CommsWatchdogLimits`](lab_capabilities::CommsWatchdogLimits).
/// The device starts [unavailable](Availability::Unavailable), and the actor connects at once.
pub fn spawn<D: Driver + CommsWatchdog>(
    id: DeviceId,
    config: D::Config,
    watchdog: WatchdogSettings,
    settings: StateSettings,
    clock: Clock,
) -> (DeviceHandle, DeviceTask) {
    let (publisher, states) = StatePublisher::new(clock);
    let (sender, requests) = mpsc::channel(MAILBOX);
    let handle =
        DeviceHandle::new(id.clone(), D::KIND, D::capabilities(), states).with_requests(sender);
    let mut task = JoinSet::new();
    task.spawn(supervise::<D>(
        id, config, watchdog, settings, clock, publisher, requests,
    ));
    (handle, DeviceTask(task))
}

/// Runs the actor, and starts it again if it panics; the handles stay valid, since the mailbox outlives it.
// Implements: device_actor.panic
async fn supervise<D: Driver + CommsWatchdog>(
    id: DeviceId,
    config: D::Config,
    watchdog: WatchdogSettings,
    settings: StateSettings,
    clock: Clock,
    publisher: StatePublisher,
    requests: mpsc::Receiver<Request>,
) {
    // Unlike the standard library's, tokio's mutex does not stay poisoned by the actor that panicked holding it.
    let requests = Arc::new(Mutex::new(requests));
    let mut attempt = 0;
    loop {
        let (device, config) = (id.clone(), config.clone());
        let (actor_publisher, requests) = (publisher.clone(), Arc::clone(&requests));
        // A set of one, so that stopping the supervisor stops the actor too.
        let mut actor = JoinSet::new();
        actor.spawn(async move {
            let mut requests = requests.lock().await;
            let actor = DeviceActor::<D> {
                id: device,
                config,
                watchdog,
                settings,
                clock,
                publisher: actor_publisher,
                requests: &mut requests,
                attempt,
            };
            actor.run().await;
        });
        // The actor runs for ever, so it ended in a panic, which the panic hook has reported; dropping its publisher
        // published the device as unavailable.
        actor.join_next().await;
        eprintln!("lab-gateway: the actor of device {id} panicked; restarting it");
        // Not at once, so an actor that panics every time does not spin.
        attempt = 1;
    }
}

/// The wait before the `attempt`th attempt to connect since the device last worked: none at startup (0), then growing.
/// Never zero after a failure: a serial device server frees its port only once it sees the old connection closed.
// Implements: device_actor.backoff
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

/// The actor's end of the state channel: one method per availability the device is published with, each stamped with the time.
/// The supervisor and each actor it starts publish through clones of it.
///
/// Dropping a clone publishes the device as unavailable, so whichever goes last, whether the actor stopped or panicked,
/// leaves no handle reading a device that nothing runs as available.
#[derive(Clone)]
struct StatePublisher {
    sender: watch::Sender<DeviceState>,
    clock: Clock,
}

impl StatePublisher {
    /// A channel whose device starts unavailable, and the receiver its handles read.
    fn new(clock: Clock) -> (Self, watch::Receiver<DeviceState>) {
        let (sender, receiver) = watch::channel(Self::unavailable_state(clock));
        (Self { sender, clock }, receiver)
    }

    /// The device answered, with these readings.
    // Implements: device_actor.state
    fn available(&self, states: Vec<CapabilityState>) {
        self.sender.send_replace(DeviceState {
            at: self.clock.timestamp(),
            availability: Availability::Available,
            states,
        });
    }

    /// The device stopped answering a moment ago: the last readings stay, with their time.
    // Implements: device_actor.state
    fn recovering(&self) {
        self.sender
            .send_modify(|state| state.availability = Availability::Recovering);
    }

    /// The device is not there: no readings.
    // Implements: device_actor.state
    fn unavailable(&self) {
        self.sender
            .send_replace(Self::unavailable_state(self.clock));
    }

    fn unavailable_state(clock: Clock) -> DeviceState {
        DeviceState {
            at: clock.timestamp(),
            availability: Availability::Unavailable,
            states: Vec::new(),
        }
    }
}

impl Drop for StatePublisher {
    // Implements: device_actor.stopped_unavailable, device_actor.panic
    fn drop(&mut self) {
        self.unavailable();
    }
}

/// What the actor does next while the device is available.
enum Event {
    RefreshWatchdog,
    Poll,
    Request(Request),
}

struct DeviceActor<'a, D: Driver> {
    id: DeviceId,
    config: D::Config,
    watchdog: WatchdogSettings,
    settings: StateSettings,
    clock: Clock,
    publisher: StatePublisher,
    requests: &'a mut mpsc::Receiver<Request>,
    /// Which attempt to connect comes next, for its [`backoff`].
    attempt: u32,
}

impl<D: Driver + CommsWatchdog> DeviceActor<'_, D> {
    async fn run(mut self) {
        // Until when requests wait for the device; `None` while it is unavailable.
        let mut recover_until = None;
        // The read the device was lost on, to ask again.
        let mut unanswered = None;
        loop {
            let driver = self.reconnect(recover_until, &mut unanswered).await;
            unanswered = self.serve(driver, unanswered).await;
            recover_until = Some(self.clock.now() + self.settings.recovery());
            self.publisher.recovering();
        }
    }

    /// Connects, however many attempts it takes, and publishes the first readings.
    /// Meanwhile requests wait until `recover_until`, and are refused from then on.
    // Implements: device_actor.reconnect, device_actor.backoff, device_actor.recovering, device_actor.refusal, device_actor.refused
    async fn reconnect(
        &mut self,
        mut recover_until: Option<ClockTime>,
        unanswered: &mut Option<Request>,
    ) -> D {
        // Why the last attempt failed, so an outage prints each reason once rather than every few seconds.
        let mut reported = String::new();
        loop {
            let (clock, config, watchdog) = (self.clock, self.config.clone(), self.watchdog);
            let wait = backoff(self.attempt);
            self.attempt = self.attempt.saturating_add(1);
            let mut connecting = pin!(async move {
                clock.sleep(wait).await;
                connect::<D>(&config, watchdog, clock).await
            });
            // The attempt goes on when the window ends during it.
            let connected = loop {
                tokio::select! {
                    biased;
                    () = sleep_until(clock, recover_until) => {
                        recover_until = None;
                        self.publisher.unavailable();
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
                    self.publisher.available(readings);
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
                        self.publisher.unavailable();
                    }
                }
            }
        }
    }

    /// Serves requests, polls and keeps the watchdog armed until the device is lost; returns the read it was lost on.
    // Implements: device_actor.served, device_actor.lost, device_actor.whole_requests, device_actor.withdrawn_request, device_actor.watchdog, device_actor.poll, device_actor.garbled_replies, device_actor.garbled_echo, device_actor.read_retried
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
        let mut refresh_at = self.clock.now() + self.watchdog.refresh();
        let mut poll_at = self.clock.now() + self.settings.poll();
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
                    let armed = driver.arm(self.watchdog.timeout()).await;
                    if is_lost(&armed) {
                        return None;
                    }
                    // After a reply that made no sense, try again soon: the device may not have taken it.
                    let next = if armed.is_ok() {
                        self.watchdog.refresh()
                    } else {
                        self.settings.poll()
                    };
                    refresh_at = self.clock.now() + next;
                }
                Event::Poll => {
                    let readings = driver.read().await;
                    if is_lost(&readings) {
                        return None;
                    }
                    if let Ok(readings) = readings {
                        self.publisher.available(readings);
                        bad_polls = 0;
                        // The connection works, so the next fault starts its backoff afresh.
                        self.attempt = 1;
                    } else {
                        bad_polls += 1;
                        if bad_polls == BAD_POLLS {
                            return None;
                        }
                    }
                    poll_at = self.clock.now() + self.settings.poll();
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
}

/// Connects and sets the device up, arms its watchdog and reads its state back: an open connection alone does not show
/// that the device answers, and it may have been switched off, or gone to its safe state, since it was last read.
// Implements: device_actor.connect, device_actor.connect_fails
async fn connect<D: Driver + CommsWatchdog>(
    config: &D::Config,
    watchdog: WatchdogSettings,
    clock: Clock,
) -> Result<(D, Vec<CapabilityState>), CapabilityError> {
    let mut driver = D::connect(config, clock).await?;
    driver.arm(watchdog.timeout()).await?;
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
