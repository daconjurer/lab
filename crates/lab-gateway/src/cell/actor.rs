//! The device actor: the one task that owns a device's driver and its connection.
//!
//! It reads the device's state once a second and publishes it; keeps its comms watchdog armed; and reconnects when the
//! device stops answering.
//! Every timer runs on the clock it is given.
//!
//! A device whose driver fails is [unavailable](Link::Unavailable), with no readings, until the actor connects to it
//! again; the actor keeps reconnecting for as long as it takes.

use std::time::Duration;

use lab_capabilities::{Capability, CapabilityError, CapabilityState};
use lab_clock::Clock;
use tokio::sync::watch;
use tokio::task::JoinSet;

use super::{DeviceHandle, DeviceId, DeviceState, Link};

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

/// A driver as the actor runs it: how to connect to its device, read its state and keep its watchdog armed.
///
/// Every method must end by itself when the device does not answer, with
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

    /// Arms the device's comms watchdog; does nothing for a device without one.
    fn arm_watchdog(
        &mut self,
        timeout: Duration,
    ) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// Reads the state of each capability the device has.
    fn read(
        &mut self,
    ) -> impl Future<Output = Result<Vec<CapabilityState>, CapabilityError>> + Send;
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
    let handle = DeviceHandle::new(id.clone(), D::KIND, D::capabilities(), states);
    let actor = DeviceActor::<D> {
        id,
        config,
        clock,
        state,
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
}

struct DeviceActor<D: Driver> {
    id: DeviceId,
    config: D::Config,
    clock: Clock,
    state: watch::Sender<DeviceState>,
    /// Which attempt to connect comes next, for its [`backoff`].
    attempt: u32,
}

impl<D: Driver> DeviceActor<D> {
    async fn run(mut self) {
        loop {
            let driver = self.reconnect().await;
            self.serve(driver).await;
            self.state.send_replace(unavailable_state(self.clock));
        }
    }

    /// Connects, however many attempts it takes, and publishes the first readings.
    // Implements: device_actor.reconnect, device_actor.backoff, device_actor.state
    async fn reconnect(&mut self) -> D {
        // Why the last attempt failed, so an outage prints each reason once rather than every few seconds.
        let mut reported = String::new();
        loop {
            self.clock.sleep(backoff(self.attempt)).await;
            self.attempt = self.attempt.saturating_add(1);
            match connect::<D>(&self.config, self.clock).await {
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
                    self.state.send_replace(unavailable_state(self.clock));
                }
            }
        }
    }

    /// Polls and keeps the watchdog armed until a call to the driver fails.
    // Implements: device_actor.watchdog, device_actor.poll, device_actor.state
    async fn serve(&mut self, mut driver: D) {
        let mut refresh_at = self.clock.now() + WATCHDOG_REFRESH;
        let mut poll_at = self.clock.now() + POLL_PERIOD;
        loop {
            // Only waiting happens in the `select!`: the work below runs to its end, since a driver must not be cut off.
            let event = tokio::select! {
                biased;
                () = self.clock.sleep_until(refresh_at) => Event::RefreshWatchdog,
                () = self.clock.sleep_until(poll_at) => Event::Poll,
            };
            match event {
                Event::RefreshWatchdog => {
                    if driver.arm_watchdog(WATCHDOG_TIMEOUT).await.is_err() {
                        return;
                    }
                    refresh_at = self.clock.now() + WATCHDOG_REFRESH;
                }
                Event::Poll => {
                    let Ok(readings) = driver.read().await else {
                        return;
                    };
                    self.publish(readings);
                    // The connection works, so the next fault starts its backoff afresh.
                    self.attempt = 1;
                    poll_at = self.clock.now() + POLL_PERIOD;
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
// Implements: device_actor.connect, device_actor.connect_fails
async fn connect<D: Driver>(
    config: &D::Config,
    clock: Clock,
) -> Result<(D, Vec<CapabilityState>), CapabilityError> {
    let mut driver = D::connect(config, clock).await?;
    driver.arm_watchdog(WATCHDOG_TIMEOUT).await?;
    let readings = driver.read().await?;
    Ok((driver, readings))
}
