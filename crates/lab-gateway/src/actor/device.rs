//! [`DeviceActor`], which connects to the device, serves its handles' requests, and connects again when it is lost.

use std::pin::pin;
use std::time::Duration;

use lab_capabilities::{CapabilityError, CapabilityState};
use lab_clock::{Clock, ClockTime};

use super::message::Message;
use super::request::{Handled, Request};
use super::state::{DeviceId, StatePublisher};
use super::watchdog::Watchdog;
use super::{Driver, Kept, StateSettings};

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

/// The actor of one device, from when it starts until it panics.
pub(super) struct DeviceActor<'a, D: Driver> {
    pub(super) id: DeviceId,
    pub(super) config: D::Config,
    pub(super) settings: StateSettings,
    pub(super) clock: Clock,
    pub(super) publisher: StatePublisher,
    pub(super) kept: &'a mut Kept<D>,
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
            let (clock, config) = (self.clock, self.config.clone());
            let watchdog = self.kept.guard.watchdog.clone();
            let wait = backoff(self.attempt);
            self.attempt = self.attempt.saturating_add(1);
            let mut connecting = pin!(async move {
                clock.sleep(wait).await;
                connect(&config, watchdog.as_ref(), clock).await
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
                    Some(message) = self.kept.requests.recv(), if recover_until.is_none() => message.refuse(),
                }
            };
            match connected {
                Ok((driver, readings, armed_at)) => {
                    // Before the device is available, so no one sees it back and not yet in need of confirmation.
                    self.kept.guard.armed(armed_at, self.clock.now());
                    self.publish_guard();
                    self.publisher.available(readings);
                    return driver;
                }
                Err(error) => {
                    let why = error.to_string();
                    if why != reported {
                        eprintln!("lab-gateway: cannot connect to device {}: {why}", self.id);
                        reported = why;
                    }
                    self.kept.guard.check(self.clock.now());
                    self.publish_guard();
                    // Published again at each attempt, so whoever follows the state sees time pass during an outage.
                    if recover_until.is_none() {
                        self.publisher.unavailable();
                    }
                }
            }
        }
    }

    /// Whether the device may be started now.
    fn may_start(&mut self) -> bool {
        self.kept.guard.check(self.clock.now());
        self.publish_guard();
        !self.kept.guard.needs_confirmation()
    }

    /// Publishes a copy of the guard's answer, for clients.
    fn publish_guard(&self) {
        self.publisher
            .needs_confirmation(self.kept.guard.needs_confirmation());
    }

    /// Serves requests, polls and keeps the watchdog armed, if there is one, until the device is lost; returns the read
    /// it was lost on.
    // Implements: device_actor.served, device_actor.lost, device_actor.whole_requests, device_actor.withdrawn_request, device_actor.watchdog, device_actor.poll, device_actor.garbled_replies, device_actor.garbled_echo, device_actor.no_watchdog, device_actor.read_retried, device_actor.start_refused, device_actor.confirmed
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
        let mut poll_at = self.clock.now() + self.settings.poll();
        let mut bad_polls = 0;
        loop {
            let watchdog_due = self.kept.guard.watchdog.as_ref().and_then(Watchdog::due);
            // Only waiting happens in the `select!`: the work below runs to its end, since a driver must not be cut off.
            // The watchdog and the poll come first, so no number of requests can hold them up.
            let event = tokio::select! {
                biased;
                () = sleep_until(self.clock, watchdog_due) => Event::RefreshWatchdog,
                () = self.clock.sleep_until(poll_at) => Event::Poll,
                Some(message) = self.kept.requests.recv() => Event::Message(message),
            };
            match event {
                Event::RefreshWatchdog => {
                    let guard = &mut self.kept.guard;
                    if let Some(watchdog) = &mut guard.watchdog {
                        let sent = self.clock.now();
                        let armed = watchdog.arm(&mut driver).await;
                        if is_lost(&armed) {
                            return None;
                        }
                        let now = self.clock.now();
                        if armed.is_ok() {
                            guard.armed(sent, now);
                        } else {
                            watchdog.garbled(now, self.settings.poll());
                            guard.check(now);
                        }
                    }
                    self.publish_guard();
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
                Event::Message(Message::Request(request)) if request.is_abandoned() => {}
                Event::Message(Message::Request(request))
                    if request.starts_the_device() && !self.may_start() =>
                {
                    request.refuse_with(CapabilityError::NeedsConfirmation);
                }
                Event::Message(Message::Request(request)) => {
                    if let Handled::Lost(request) = driver.handle(request).await {
                        return request;
                    }
                }
                Event::Message(Message::ConfirmSafe(asked, responder)) => {
                    // A caller that gave up may not know it was taken, so its confirmation is not: it can ask again.
                    if !responder.is_closed() {
                        let counts = self.kept.guard.confirm_safe(asked, self.clock.now());
                        self.publish_guard();
                        let _ = responder.send(if counts {
                            Ok(())
                        } else {
                            Err(CapabilityError::Unavailable(
                                "its watchdog may have run out since it was confirmed: check it and confirm it again"
                                    .into(),
                            ))
                        });
                    }
                }
            }
        }
    }
}

/// Connects and sets the device up, arms its watchdog, if it has one, and reads its state back: an open connection
/// alone does not show that the device answers, and it may have been switched off, or gone to its safe state, since it
/// was last read.
/// Returns the driver, the readings, and when the arming was sent.
// Implements: device_actor.connect, device_actor.connect_fails
async fn connect<D: Driver>(
    config: &D::Config,
    watchdog: Option<&Watchdog<D>>,
    clock: Clock,
) -> Result<(D, Vec<CapabilityState>, ClockTime), CapabilityError> {
    let mut driver = D::connect(config, clock).await?;
    let armed_at = clock.now();
    if let Some(watchdog) = watchdog {
        watchdog.arm(&mut driver).await?;
    }
    let readings = driver.read().await?;
    Ok((driver, readings, armed_at))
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
