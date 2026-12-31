//! The device actor: the one task that owns a device's driver and its connection.
//!
//! It carries out the requests of the device's handles one at a time, in order; reads the device's state at the period
//! its [`StateSettings`] give and publishes it; keeps its comms watchdog armed, if it has one, as its [`Watchdog`] says; and reconnects when the device stops answering.
//! Every timer runs on the clock it is given.
//!
//! A device that stops answering is [recovering](Availability::Recovering) for its [`StateSettings`]' recovery window: requests wait for it, so a
//! short fault reaches no caller but the one whose command it interrupted.
//! After that it is [unavailable](Availability::Unavailable) and requests fail at once, so a command never lands long after it
//! was asked for; the actor keeps reconnecting for as long as it takes.
//!
//! Every device [needs confirmation](DeviceState::needs_confirmation) when the gateway starts: requests that start it are
//! refused until a person confirms that it is safe.
//! So does one whose watchdog may have run out while the gateway could not arm it.

mod device;
mod guard;
mod handle;
mod message;
pub mod request;
mod state;
mod watchdog;

use std::sync::Arc;
use std::time::Duration;

use lab_capabilities::{Capability, CapabilityError, CapabilityState};
use lab_clock::Clock;
use tokio::sync::{Mutex, mpsc};
use tokio::task::JoinSet;

use device::DeviceActor;
use guard::SafetyGuard;
pub use handle::{DeviceHandle, HeatingHandle, HeatingRequests, StirringHandle, StirringRequests};
use message::Message;
use request::{Handled, Request};
use state::StatePublisher;
pub(crate) use state::unavailable;
pub use state::{Availability, DeviceId, DeviceState, InvalidDeviceId};
pub use watchdog::Watchdog;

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

/// Requests waiting for the actor; a caller waits to add one more.
const MAILBOX: usize = 8;

/// A driver as the actor runs it: how to connect to its device, and which of its capabilities each request goes to.
/// A driver whose device has a comms watchdog also implements [`CommsWatchdog`](lab_capabilities::CommsWatchdog), which
/// the actor keeps armed through the [`Watchdog`] given to [`spawn`].
///
/// Every method, and [`CommsWatchdog::arm`](lab_capabilities::CommsWatchdog::arm), must end by itself when the device
/// does not answer, with [`Unavailable`](CapabilityError::Unavailable), within a bound the driver's requirements state, such as its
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
/// its watchdog, if it has one.
#[derive(Debug)]
pub struct DeviceTask(#[expect(dead_code, reason = "held to stop the actor on drop")] JoinSet<()>);

/// Starts the actor of the device `id`, and returns the handle to it.
/// `watchdog` is `None` only for a device without one, which keeps doing what it was last told when the gateway is gone.
/// The device starts [unavailable](Availability::Unavailable), and the actor connects at once.
pub fn spawn<D: Driver>(
    id: DeviceId,
    config: D::Config,
    watchdog: Option<Watchdog<D>>,
    settings: StateSettings,
    clock: Clock,
) -> (DeviceHandle, DeviceTask) {
    let guard = SafetyGuard::new(watchdog);
    let (publisher, states) = StatePublisher::new(clock, guard.needs_confirmation());
    let (sender, requests) = mpsc::channel(MAILBOX);
    let handle =
        DeviceHandle::new(id.clone(), D::KIND, D::capabilities(), states).with_actor(sender, clock);
    let mut task = JoinSet::new();
    let kept = Kept { requests, guard };
    task.spawn(supervise(id, config, settings, clock, publisher, kept));
    (handle, DeviceTask(task))
}

/// Runs the actor, and starts it again if it panics; the handles stay valid, since the mailbox outlives it.
// Implements: device_actor.panic
async fn supervise<D: Driver>(
    id: DeviceId,
    config: D::Config,
    settings: StateSettings,
    clock: Clock,
    publisher: StatePublisher,
    kept: Kept<D>,
) {
    // Unlike the standard library's, tokio's mutex does not stay poisoned by the actor that panicked holding it.
    let kept = Arc::new(Mutex::new(kept));
    let mut attempt = 0;
    loop {
        let (device, config) = (id.clone(), config.clone());
        let (actor_publisher, kept) = (publisher.clone(), Arc::clone(&kept));
        // A set of one, so that stopping the supervisor stops the actor too.
        let mut actor = JoinSet::new();
        actor.spawn(async move {
            let mut kept = kept.lock().await;
            let actor = DeviceActor::<D> {
                id: device,
                config,
                settings,
                clock,
                publisher: actor_publisher,
                kept: &mut kept,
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

/// What outlives an actor that panics, in memory only: a gateway that starts again begins with a closed guard.
struct Kept<D> {
    requests: mpsc::Receiver<Message>,
    guard: SafetyGuard<D>,
}
