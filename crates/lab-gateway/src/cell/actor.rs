//! The device actor: the one task that owns a device's driver and its connection.
//!
//! It carries out the requests of the device's handles one at a time, in order; reads the device's state at the period
//! its [`StateSettings`] give and publishes it; keeps its comms watchdog armed, as its [`WatchdogSettings`] say; and reconnects when the device stops answering.
//! Every timer runs on the clock it is given.
//!
//! A device whose driver fails is [unavailable](Link::Unavailable), with no readings, until the actor connects to it
//! again, and requests fail at once meanwhile, so a command never lands long after it was asked for; the actor keeps
//! reconnecting for as long as it takes.

use std::pin::pin;
use std::time::Duration;

use lab_capabilities::{
    Capability, CapabilityError, CapabilityState, CommsWatchdog, WatchdogSettings,
};
use lab_clock::Clock;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

use super::request::{Handled, Request};
use super::{DeviceHandle, DeviceId, DeviceState, Link};

/// How the actor keeps the published state current.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StateSettings {
    poll: Duration,
}

impl StateSettings {
    /// Settings that read the device's state every `poll`; `None` for a zero period, which would never wait.
    /// With the watchdog, the polls also keep a serial device server from closing the connection as idle.
    pub fn new(poll: Duration) -> Option<Self> {
        (!poll.is_zero()).then_some(Self { poll })
    }

    /// The time between two readings of the device's state.
    pub fn poll(&self) -> Duration {
        self.poll
    }
}

/// Requests waiting for the actor; a caller waits to add one more.
const MAILBOX: usize = 8;

/// A driver as the actor runs it: how to connect to its device, and which of its capabilities each request goes to.
/// The actor keeps the device's watchdog armed through [`CommsWatchdog`], which every driver it runs implements.
///
/// Every method, and [`CommsWatchdog::arm`], must end by itself when the device does not answer, with
/// [`Unavailable`](CapabilityError::Unavailable), within a bound the driver's requirements state, such as its
/// transport's timeout for each request it sends: the actor never cancels one, since a command cut off halfway would
/// leave its reply to be read as the next command's, so this bound is what bounds every delay the actor promises.
/// After an error the actor drops the driver and connects a new one.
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

/// A running device actor; dropping it stops the actor, and leaves the device to its watchdog.
#[derive(Debug)]
pub struct DeviceTask(#[expect(dead_code, reason = "held to stop the actor on drop")] JoinSet<()>);

/// Starts the actor of the device `id`, and returns the handle to it.
/// `watchdog` must be made from the driver's [`CommsWatchdogLimits`](lab_capabilities::CommsWatchdogLimits).
/// The device starts [unavailable](Link::Unavailable), and the actor connects at once.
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
    let actor = DeviceActor::<D> {
        id,
        config,
        watchdog,
        settings,
        clock,
        publisher,
        requests,
        attempt: 0,
    };
    let mut task = JoinSet::new();
    task.spawn(actor.run());
    (handle, DeviceTask(task))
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

/// The actor's end of the state channel: one method per link the device is published with, each stamped with the time.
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
    fn connected(&self, states: Vec<CapabilityState>) {
        self.sender.send_replace(DeviceState {
            at: self.clock.timestamp(),
            link: Link::Connected,
            states,
        });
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
            link: Link::Unavailable,
            states: Vec::new(),
        }
    }
}

/// What the actor does next while connected.
enum Event {
    RefreshWatchdog,
    Poll,
    Request(Request),
}

struct DeviceActor<D: Driver> {
    id: DeviceId,
    config: D::Config,
    watchdog: WatchdogSettings,
    settings: StateSettings,
    clock: Clock,
    publisher: StatePublisher,
    requests: mpsc::Receiver<Request>,
    /// Which attempt to connect comes next, for its [`backoff`].
    attempt: u32,
}

impl<D: Driver + CommsWatchdog> DeviceActor<D> {
    async fn run(mut self) {
        loop {
            let driver = self.reconnect().await;
            self.serve(driver).await;
            self.publisher.unavailable();
        }
    }

    /// Connects, however many attempts it takes, and publishes the first readings; meanwhile requests are refused.
    // Implements: device_actor.reconnect, device_actor.backoff, device_actor.refusal
    async fn reconnect(&mut self) -> D {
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
            let connected = loop {
                tokio::select! {
                    biased;
                    connected = &mut connecting => break connected,
                    Some(request) = self.requests.recv() => request.refuse(),
                }
            };
            match connected {
                Ok((driver, readings)) => {
                    self.publisher.connected(readings);
                    return driver;
                }
                Err(error) => {
                    let why = error.to_string();
                    if why != reported {
                        eprintln!("lab-gateway: cannot connect to device {}: {why}", self.id);
                        reported = why;
                    }
                    // Published again at each attempt, so whoever follows the state sees time pass during an outage.
                    self.publisher.unavailable();
                }
            }
        }
    }

    /// Serves requests, polls and keeps the watchdog armed until a call to the driver fails.
    // Implements: device_actor.whole_requests, device_actor.withdrawn_request, device_actor.watchdog, device_actor.poll
    async fn serve(&mut self, mut driver: D) {
        let mut refresh_at = self.clock.now() + self.watchdog.refresh();
        let mut poll_at = self.clock.now() + self.settings.poll();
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
                    if driver.arm(self.watchdog.timeout()).await.is_err() {
                        return;
                    }
                    refresh_at = self.clock.now() + self.watchdog.refresh();
                }
                Event::Poll => {
                    let Ok(readings) = driver.read().await else {
                        return;
                    };
                    self.publisher.connected(readings);
                    // The connection works, so the next fault starts its backoff afresh.
                    self.attempt = 1;
                    poll_at = self.clock.now() + self.settings.poll();
                }
                // Withdrawn by its caller, which may already have done something else about it.
                Event::Request(request) if request.is_abandoned() => {}
                Event::Request(request) => {
                    if let Handled::Lost(request) = driver.handle(request).await {
                        // A read the device was lost on fails as well: there is no device to ask it again.
                        if let Some(request) = request {
                            request.refuse();
                        }
                        return;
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
