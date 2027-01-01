//! [`DeviceActor`], which connects to the device, serves its handles' requests, and connects again when it is lost.

use std::pin::pin;
use std::time::Duration;

use lab_capabilities::{CapabilityError, CapabilityState};
use lab_clock::{Clock, ClockTime};
use tokio::sync::mpsc;

use super::message::Message;
use super::request::{Handled, Request};
use super::state::{DeviceId, StatePublisher};
use super::watchdog::Watchdog;
use super::{Driver, StateSettings};

/// Polls in a row that may fail on replies that make no sense before the connection is given up.
const BAD_POLLS: u32 = 3;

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

/// What the actor does next while the device is available.
enum Event {
    RefreshWatchdog,
    Poll,
    Message(Message),
}

/// The device was lost, so its connection is of no more use; holds the read it was lost on, if any.
struct Lost(Option<Request>);

/// When the state is read next, and how the last reads went.
struct Polls {
    due: ClockTime,
    /// Polls in a row that failed on replies that make no sense.
    bad: u32,
}

/// The actor of one device, from when it starts until it panics.
pub(super) struct DeviceActor<'a, D: Driver> {
    pub(super) id: DeviceId,
    pub(super) config: D::Config,
    /// The device's comms watchdog, or `None` for a device without one.
    pub(super) watchdog: Option<Watchdog<D>>,
    pub(super) settings: StateSettings,
    pub(super) clock: Clock,
    pub(super) publisher: StatePublisher,
    pub(super) requests: &'a mut mpsc::Receiver<Message>,
    /// Which attempt to connect comes next, for its [`backoff`].
    pub(super) attempt: u32,
}

impl<D: Driver> DeviceActor<'_, D> {
    pub(super) async fn run(mut self) {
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
            let (clock, config, watchdog) = (self.clock, &self.config, self.watchdog.as_mut());
            let wait = backoff(self.attempt);
            self.attempt = self.attempt.saturating_add(1);
            let mut connecting = pin!(async move {
                clock.sleep(wait).await;
                connect(config, watchdog, clock).await
            });
            // The attempt goes on when the window ends during it.
            let connected = loop {
                let recovery_ends = sleep_until(clock, recover_until);
                let next_message = self.requests.recv();
                tokio::select! {
                    biased;
                    () = recovery_ends => {
                        recover_until = None;
                        self.publisher.unavailable();
                        if let Some(request) = unanswered.take() {
                            request.refuse();
                        }
                    }
                    connected = &mut connecting => break connected,
                    Some(message) = next_message, if recover_until.is_none() => message.refuse(),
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

    /// Serves requests, polls and keeps the watchdog armed, if there is one, until the device is lost; returns the read
    /// it was lost on.
    // Implements: device_actor.served, device_actor.lost, device_actor.whole_requests, device_actor.watchdog, device_actor.poll, device_actor.no_watchdog, device_actor.read_retried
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
        let mut polls = Polls {
            due: self.clock.now() + self.settings.poll(),
            bad: 0,
        };
        loop {
            // Each event's work runs to its end before the next wait, since a driver must not be cut off.
            let outcome = match self.next_event(polls.due).await {
                Event::RefreshWatchdog => self.refresh_watchdog(&mut driver).await,
                Event::Poll => self.poll(&mut driver, &mut polls).await,
                Event::Message(message) => handle(&mut driver, message).await,
            };
            if let Err(Lost(unanswered)) = outcome {
                return unanswered;
            }
        }
    }

    /// Waits for what to do next.
    /// The watchdog and the poll come first, so no number of requests can hold them up.
    // Implements: device_actor.watchdog, device_actor.poll, device_actor.no_watchdog
    async fn next_event(&mut self, poll_due: ClockTime) -> Event {
        let watchdog_due = self.watchdog.as_ref().and_then(Watchdog::due);
        let watchdog_tick = sleep_until(self.clock, watchdog_due);
        let poll_tick = sleep_until(self.clock, Some(poll_due));
        let next_message = self.requests.recv();
        tokio::select! {
            biased;
            () = watchdog_tick => Event::RefreshWatchdog,
            () = poll_tick => Event::Poll,
            Some(message) = next_message => Event::Message(message),
        }
    }

    /// Arms the watchdog again, if there is one, and schedules the next arming.
    // Implements: device_actor.watchdog, device_actor.garbled_echo
    async fn refresh_watchdog(&mut self, driver: &mut D) -> Result<(), Lost> {
        let Some(watchdog) = &mut self.watchdog else {
            return Ok(());
        };
        match watchdog.arm(driver).await {
            Ok(()) => watchdog.schedule_refresh(self.clock.now()),
            Err(CapabilityError::Unavailable(_)) => return Err(Lost(None)),
            Err(_) => watchdog.schedule_retry(self.clock.now(), self.settings.poll()),
        }
        Ok(())
    }

    /// Reads the device's state, publishes it and schedules the next poll.
    /// The device also counts as lost after [`BAD_POLLS`] bad polls in a row.
    // Implements: device_actor.poll, device_actor.garbled_replies
    async fn poll(&mut self, driver: &mut D, polls: &mut Polls) -> Result<(), Lost> {
        match driver.read().await {
            Ok(readings) => {
                self.publisher.available(readings);
                polls.bad = 0;
                // The connection works, so the next fault starts its backoff afresh.
                self.attempt = 1;
            }
            Err(CapabilityError::Unavailable(_)) => return Err(Lost(None)),
            Err(_) => {
                polls.bad += 1;
                if polls.bad == BAD_POLLS {
                    return Err(Lost(None));
                }
            }
        }
        polls.due = self.clock.now() + self.settings.poll();
        Ok(())
    }
}

/// Has the driver carry out a message's request, unless its caller withdrew it: they may already have done something
/// else about it.
// Implements: device_actor.served, device_actor.withdrawn_request
async fn handle<D: Driver>(driver: &mut D, message: Message) -> Result<(), Lost> {
    let Message::Request(request) = message;
    if request.is_abandoned() {
        return Ok(());
    }
    match driver.handle(request).await {
        Handled::Answered => Ok(()),
        Handled::Lost(unanswered) => Err(Lost(unanswered)),
    }
}

/// Connects and sets the device up, arms its watchdog, if it has one, and reads its state back: an open connection
/// alone does not show that the device answers, and it may have been switched off, or gone to its safe state, since it
/// was last read.
// Implements: device_actor.connect, device_actor.connect_fails
async fn connect<D: Driver>(
    config: &D::Config,
    watchdog: Option<&mut Watchdog<D>>,
    clock: Clock,
) -> Result<(D, Vec<CapabilityState>), CapabilityError> {
    let mut driver = D::connect(config, clock).await?;
    if let Some(watchdog) = watchdog {
        watchdog.arm(&mut driver).await?;
        watchdog.schedule_refresh(clock.now());
    }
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
