//! [`DeviceActor`], which connects to the device, serves its handles' requests, and connects again when it is lost.

use std::pin::pin;
use std::time::Duration;

use lab_capabilities::{CapabilityError, CapabilityState};
use lab_clock::{Clock, ClockTime};

use super::message::Message;
use super::request::{Handled, Request, Responder};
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

/// What the actor does next while the device is available, its watchdog aside.
enum Event {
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
    pub(super) settings: StateSettings,
    pub(super) clock: Clock,
    pub(super) publisher: StatePublisher,
    pub(super) kept: &'a mut Kept<D>,
    /// Which attempt to connect comes next, for its [`backoff`].
    pub(super) attempt: u32,
}

impl<D: Driver> DeviceActor<'_, D> {
    /// Runs the device, unwatched or watched with its comms `watchdog` if it has one.
    // Implements: device_actor.watchdog, device_actor.no_watchdog
    pub(super) async fn run(mut self) {
        // This actor's own: when it is due next is of no use to the one started after a panic, which arms it again.
        let mut watchdog = self.kept.guard.watchdog.clone();
        // Until when requests wait for the device; `None` while it is unavailable.
        let mut recover_until = None;
        // The read the device was lost on, to ask again.
        let mut unanswered = None;
        loop {
            let mut driver = self
                .reconnect(watchdog.as_mut(), recover_until, &mut unanswered)
                .await;
            if ask_again(&mut driver, unanswered.take()).await.is_ok() {
                let Lost(read) = match &mut watchdog {
                    Some(watchdog) => self.serve_watched(driver, watchdog).await,
                    None => self.serve(driver).await,
                };
                unanswered = read;
            }
            recover_until = Some(self.clock.now() + self.settings.recovery());
            self.publisher.recovering();
        }
    }

    /// Connects, however many attempts it takes, arming the device's `watchdog` if it has one, and publishes the first
    /// readings.
    /// Meanwhile requests wait until `recover_until`, and are refused from then on, or from the start if it is `None`.
    /// So is `unanswered`, the read the device was lost on: it is left in place, to ask again, only if the device is
    /// back in time.
    // Implements: device_actor.reconnect, device_actor.backoff, device_actor.recovering, device_actor.refusal, device_actor.refused
    async fn reconnect(
        &mut self,
        mut watchdog: Option<&mut Watchdog<D>>,
        mut recover_until: Option<ClockTime>,
        unanswered: &mut Option<Request>,
    ) -> D {
        // Why the last attempt failed, so an outage prints each reason once rather than every few seconds.
        let mut reported = String::new();
        loop {
            let (clock, config, watchdog) = (self.clock, &self.config, watchdog.as_deref_mut());
            let wait = backoff(self.attempt);
            self.attempt = self.attempt.saturating_add(1);
            let mut connecting = pin!(async move {
                clock.sleep(wait).await;
                connect(config, watchdog, clock).await
            });
            // The attempt goes on when the window ends during it.
            let connected = loop {
                let recovery_ends = sleep_until(clock, recover_until);
                let next_message = self.kept.requests.recv();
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

    /// Serves requests and polls until the device is lost.
    // Implements: device_actor.served, device_actor.lost, device_actor.whole_requests, device_actor.poll, device_actor.no_watchdog
    async fn serve(&mut self, mut driver: D) -> Lost {
        let mut polls = self.start_polls();
        loop {
            let event = self.next_event(polls.due).await;
            if let Err(lost) = self.work(event, &mut driver, &mut polls).await {
                return lost;
            }
        }
    }

    /// [`Self::serve`], while keeping the watchdog armed.
    /// Arming comes first, so neither the polls nor any number of requests can hold it up.
    // Implements: device_actor.served, device_actor.lost, device_actor.whole_requests, device_actor.watchdog, device_actor.poll
    async fn serve_watched(&mut self, mut driver: D, watchdog: &mut Watchdog<D>) -> Lost {
        let mut polls = self.start_polls();
        loop {
            let outcome = tokio::select! {
                biased;
                () = watchdog.refresh_due(self.clock) => self.refresh(watchdog, &mut driver).await,
                event = self.next_event(polls.due) => self.work(event, &mut driver, &mut polls).await,
            };
            if let Err(lost) = outcome {
                return lost;
            }
        }
    }

    /// The first poll is due a period from now: connecting has just read the state.
    fn start_polls(&self) -> Polls {
        Polls {
            due: self.clock.now() + self.settings.poll(),
            bad: 0,
        }
    }

    /// Waits for what to do next; no event is lost if the wait is dropped.
    /// The poll comes first, so no number of requests can hold it up.
    // Implements: device_actor.poll
    async fn next_event(&mut self, poll_due: ClockTime) -> Event {
        let poll_tick = sleep_until(self.clock, Some(poll_due));
        let next_message = self.kept.requests.recv();
        tokio::select! {
            biased;
            () = poll_tick => Event::Poll,
            Some(message) = next_message => Event::Message(message),
        }
    }

    /// Does an event's work, to its end: a driver must not be cut off.
    async fn work(&mut self, event: Event, driver: &mut D, polls: &mut Polls) -> Result<(), Lost> {
        match event {
            Event::Poll => self.poll(driver, polls).await,
            Event::Message(message) => self.handle(driver, message).await,
        }
    }

    /// Arms the watchdog again, and schedules the next arming.
    // Implements: device_actor.watchdog, device_actor.garbled_echo
    async fn refresh(&self, watchdog: &mut Watchdog<D>, driver: &mut D) -> Result<(), Lost> {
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

    /// Has the driver carry out a request, unless its caller withdrew it, since they may already have done something else
    /// about it, or it would start a device that no one confirmed; a confirmation is the actor's own to take.
    // Implements: device_actor.served, device_actor.withdrawn_request, device_actor.start_refused
    async fn handle(&mut self, driver: &mut D, message: Message) -> Result<(), Lost> {
        match message {
            Message::Request(request) if request.is_abandoned() => Ok(()),
            Message::Request(request)
                if request.starts_the_device() && self.kept.guard.needs_confirmation() =>
            {
                request.refuse_with(CapabilityError::NeedsConfirmation);
                Ok(())
            }
            Message::Request(request) => match driver.handle(request).await {
                Handled::Answered => Ok(()),
                Handled::Lost(unanswered) => Err(Lost(unanswered)),
            },
            Message::ConfirmSafe(responder) => {
                self.confirm_safe(responder);
                Ok(())
            }
        }
    }

    /// Opens the guard, and publishes that it is open.
    /// A caller that gave up may not know that its confirmation was taken, so it is not: it can ask again.
    // Implements: device_actor.confirmed
    fn confirm_safe(&mut self, responder: Responder<()>) {
        if responder.is_closed() {
            return;
        }
        let guard = &mut self.kept.guard;
        guard.confirm_safe();
        self.publisher
            .needs_confirmation(guard.needs_confirmation());
        let _ = responder.send(Ok(()));
    }
}

/// Asks again the read the device was lost on, if any.
/// Once only, so a read that always loses the device cannot hold it in a loop.
// Implements: device_actor.read_retried
async fn ask_again<D: Driver>(driver: &mut D, unanswered: Option<Request>) -> Result<(), Lost> {
    if let Some(request) = unanswered
        && let Handled::Lost(request) = driver.handle(request).await
    {
        if let Some(request) = request {
            request.refuse();
        }
        return Err(Lost(None));
    }
    Ok(())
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
