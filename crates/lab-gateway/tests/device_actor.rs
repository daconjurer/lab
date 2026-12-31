//! The actor against a fake driver, which can hang, panic and lose the device on demand, as no simulator can make a
//! driver do.
//! Tokio's time is paused: it jumps to the next timer once every task waits, so a test's times are exact (to the
//! millisecond timers run at) and its outages take no real time.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lab_capabilities::heating::v1::{Heating, HeatingLimits, HeatingState};
use lab_capabilities::{
    Capability, CapabilityError, CapabilityState, CommsWatchdog, CommsWatchdogLimits, Limited,
    WatchdogSettings,
};
use lab_clock::{Clock, ClockTime};
use lab_gateway::actor::request::{Handled, Request};
use lab_gateway::actor::{
    Availability, DeviceHandle, DeviceState, DeviceTask, Driver, HeatingHandle, StateSettings,
    Watchdog, spawn,
};
use lab_quantities::{Limits, Temperature, Time};
use tokio::task::JoinSet;

/// How long each call to the fake device takes.
const CALL: Duration = Duration::from_millis(100);

/// How far a timer may be off: tokio's run at a millisecond.
const TICK: Duration = Duration::from_millis(5);

/// What goes wrong with one call.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    /// The device stops answering: `Unavailable`.
    Lost,
    /// The reply makes no sense: `Device`.
    Garbled,
    Panic,
}

/// The fake device, shared by its driver and the test.
#[derive(Default)]
struct Device {
    /// Every call that reached the driver, in order, and when.
    calls: Vec<(ClockTime, &'static str)>,
    /// Faults waiting for a call of that name, one call each.
    faults: Vec<(&'static str, Fault)>,
    /// While set, connecting takes this long and fails.
    connect_fails_after: Option<Duration>,
    /// The timeout of every arming of the watchdog, in order.
    timeouts: Vec<Time>,
    target: Option<Temperature>,
}

type Shared = Arc<Mutex<Device>>;

fn lock(device: &Mutex<Device>) -> MutexGuard<'_, Device> {
    device.lock().unwrap_or_else(PoisonError::into_inner)
}

struct FakeDriver {
    device: Shared,
    clock: Clock,
}

impl FakeDriver {
    async fn call(&self, name: &'static str) -> Result<(), CapabilityError> {
        let fault = {
            let mut device = lock(&self.device);
            device.calls.push((self.clock.now(), name));
            let waiting = device.faults.iter().position(|(call, _)| *call == name);
            waiting.map(|i| device.faults.remove(i).1)
        };
        self.clock.sleep(CALL).await;
        match fault {
            None => Ok(()),
            Some(Fault::Lost) => Err(CapabilityError::Unavailable("lost".into())),
            Some(Fault::Garbled) => Err(CapabilityError::Device("garbled".into())),
            Some(Fault::Panic) => panic!("the fake driver panics, as the test asked"),
        }
    }
}

impl Driver for FakeDriver {
    type Config = Shared;
    const KIND: &'static str = "fake";

    fn capabilities() -> Vec<Capability> {
        vec![Capability::Heating(limits())]
    }

    async fn connect(device: &Shared, clock: Clock) -> Result<Self, CapabilityError> {
        let driver = Self {
            device: Arc::clone(device),
            clock,
        };
        let fails_after = lock(device).connect_fails_after;
        match fails_after {
            None => driver.call("connect").await?,
            Some(after) => {
                lock(device).calls.push((clock.now(), "connect"));
                clock.sleep(after).await;
                return Err(CapabilityError::Unavailable("no connection".into()));
            }
        }
        Ok(driver)
    }

    async fn read(&mut self) -> Result<Vec<CapabilityState>, CapabilityError> {
        self.call("poll").await?;
        Ok(readings())
    }

    async fn handle(&mut self, request: Request) -> Handled {
        match request {
            Request::Heating(request) => request.run(self).await,
            Request::Stirring(_) => {
                request.refuse();
                Handled::Answered
            }
        }
    }
}

impl CommsWatchdog for FakeDriver {
    async fn arm(&mut self, timeout: Time) -> Result<(), CapabilityError> {
        lock(&self.device).timeouts.push(timeout);
        self.call("arm").await
    }
}

impl Limited<CommsWatchdogLimits> for FakeDriver {
    fn limits() -> CommsWatchdogLimits {
        CommsWatchdogLimits {
            timeout: Limits {
                min: time(1.0),
                max: time(600.0),
                step: None,
            },
        }
    }
}

fn time(seconds: f64) -> Time {
    Time::from_seconds(seconds).expect("a time")
}

/// Settings that arm the fake's watchdog for `timeout` every `refresh`, read its state every `poll`, and wait the
/// gateway's usual 5 s for it once it is lost.
fn settings(timeout: f64, refresh: f64, poll: f64) -> (WatchdogSettings, StateSettings) {
    let watchdog = WatchdogSettings::new(
        time(timeout),
        Duration::from_secs_f64(refresh),
        FakeDriver::limits(),
    )
    .expect("settings within the fake's limits");
    let state = StateSettings::new(Duration::from_secs_f64(poll), Duration::from_secs(5))
        .expect("a poll period");
    (watchdog, state)
}

impl Heating for FakeDriver {
    async fn set_target_temperature(&mut self, target: Temperature) -> Result<(), CapabilityError> {
        self.call("set").await?;
        lock(&self.device).target = Some(target);
        Ok(())
    }

    async fn stop_heating(&mut self) -> Result<(), CapabilityError> {
        self.call("stop").await
    }

    async fn target_temperature(&mut self) -> Result<Temperature, CapabilityError> {
        self.call("target").await?;
        Ok(lock(&self.device).target.unwrap_or(celsius(0.0)))
    }

    async fn temperature(&mut self) -> Result<Temperature, CapabilityError> {
        self.call("temperature").await?;
        Ok(celsius(21.0))
    }
}

fn celsius(value: f64) -> Temperature {
    Temperature::from_celsius(value).expect("a temperature")
}

fn limits() -> HeatingLimits {
    HeatingLimits {
        target: Limits {
            min: celsius(25.0),
            max: celsius(310.0),
            step: None,
        },
    }
}

fn readings() -> Vec<CapabilityState> {
    vec![CapabilityState::Heating(HeatingState {
        target: celsius(40.0),
        temperature: celsius(21.0),
    })]
}

/// A running actor and its fake device.
struct Run {
    clock: Clock,
    device: Shared,
    handle: DeviceHandle,
    task: DeviceTask,
}

impl Run {
    /// Starts the actor of a device whose connections fail after `connect_fails_after`, or work without it, with the
    /// gateway's usual settings: a 30 s watchdog armed every 5 s, and a poll every second.
    fn start(connect_fails_after: Option<Duration>) -> Self {
        Self::start_with(connect_fails_after, settings(30.0, 5.0, 1.0))
    }

    /// [`Run::start`], with these settings.
    fn start_with(
        connect_fails_after: Option<Duration>,
        (watchdog, state): (WatchdogSettings, StateSettings),
    ) -> Self {
        Self::spawn(connect_fails_after, Some(Watchdog::new(watchdog)), state)
    }

    /// Starts the actor of a device with this watchdog, or without one.
    fn spawn(
        connect_fails_after: Option<Duration>,
        watchdog: Option<Watchdog<FakeDriver>>,
        state: StateSettings,
    ) -> Self {
        let clock = Clock::real();
        let device = Arc::new(Mutex::new(Device {
            connect_fails_after,
            ..Device::default()
        }));
        let id = "fake-1".parse().expect("a valid ID");
        let (handle, task) = spawn::<FakeDriver>(id, Arc::clone(&device), watchdog, state, clock);
        Self {
            clock,
            device,
            handle,
            task,
        }
    }

    /// Starts the actor of a working device, waits until it is available, and confirms that it is safe, as a person does
    /// after every start of the gateway.
    async fn available() -> Self {
        let run = Self::start(None);
        run.until(Availability::Available).await;
        run.confirm_safe().await.expect("the confirmation is taken");
        run
    }

    async fn confirm_safe(&self) -> Result<(), CapabilityError> {
        self.handle.confirm_safe().await
    }

    /// Loses the device for `outage` from its next poll, and waits until it is back.
    async fn lose_for(&self, outage: Duration) {
        self.connections_fail_after(Some(Duration::ZERO));
        self.fault("poll", Fault::Lost);
        self.until(Availability::Recovering).await;
        self.clock.sleep(outage).await;
        self.connections_fail_after(None);
        self.until(Availability::Available).await;
    }

    async fn until(&self, availability: Availability) -> DeviceState {
        self.handle
            .states()
            .wait_for(|state| state.availability == availability)
            .await
            .expect("the actor runs")
            .clone()
    }

    fn heating(&self) -> HeatingHandle {
        self.handle.heating().expect("the fake can heat")
    }

    fn fault(&self, call: &'static str, fault: Fault) {
        lock(&self.device).faults.push((call, fault));
    }

    fn connections_fail_after(&self, after: Option<Duration>) {
        lock(&self.device).connect_fails_after = after;
    }

    /// Every availability the device is published with, in order, from now on.
    fn record_availabilities(&self) -> Arc<Mutex<Vec<Availability>>> {
        let availabilities = Arc::new(Mutex::new(Vec::new()));
        let mut states = self.handle.states();
        let record = Arc::clone(&availabilities);
        tokio::spawn(async move {
            loop {
                let availability = states.borrow_and_update().availability;
                {
                    let mut availabilities = record.lock().unwrap_or_else(PoisonError::into_inner);
                    if availabilities.last() != Some(&availability) {
                        availabilities.push(availability);
                    }
                }
                if states.changed().await.is_err() {
                    break;
                }
            }
        });
        availabilities
    }

    /// The names of the calls that reached the driver, in order.
    fn calls(&self) -> Vec<&'static str> {
        lock(&self.device).calls.iter().map(|call| call.1).collect()
    }

    /// When each call of that name reached the driver.
    fn times(&self, name: &str) -> Vec<ClockTime> {
        let device = lock(&self.device);
        let calls = device.calls.iter().filter(|(_, call)| *call == name);
        calls.map(|(at, _)| *at).collect()
    }
}

fn assert_unavailable<T: std::fmt::Debug>(result: Result<T, CapabilityError>) {
    assert!(
        matches!(result, Err(CapabilityError::Unavailable(_))),
        "got {result:?}"
    );
}

fn assert_needs_confirmation<T: std::fmt::Debug>(result: Result<T, CapabilityError>) {
    assert!(
        matches!(result, Err(CapabilityError::NeedsConfirmation)),
        "got {result:?}"
    );
}

fn assert_reads(result: Result<Temperature, CapabilityError>, expected: f64) {
    assert_eq!(result.expect("the read is answered"), celsius(expected));
}

fn assert_near(actual: Duration, expected: Duration) {
    assert!(
        actual.abs_diff(expected) <= TICK,
        "took {actual:?}, expected {expected:?}"
    );
}

fn seconds(value: f64) -> Duration {
    Duration::from_secs_f64(value)
}

/// Verifies: device_actor.connect, device_actor.state
#[tokio::test(start_paused = true)]
async fn connecting_arms_the_watchdog_and_publishes_the_readings() {
    let run = Run::start(None);
    assert_eq!(run.handle.state().availability, Availability::Unavailable);
    let state = run.until(Availability::Available).await;
    assert_eq!(state.states, readings());
    assert_eq!(state.at, run.clock.timestamp());
    assert_eq!(run.calls(), ["connect", "arm", "poll"]);
    assert_eq!(run.handle.kind(), "fake");
    assert_eq!(run.handle.capabilities(), [Capability::Heating(limits())]);
    assert!(run.handle.stirring().is_none(), "the fake cannot stir");
}

/// Verifies: device_actor.connect_fails
#[tokio::test(start_paused = true)]
async fn a_device_that_fails_any_step_of_connecting_is_never_published_as_available() {
    let steps = ["connect", "arm", "poll"];
    for (failing, step) in steps.iter().enumerate() {
        let run = Run::start(None);
        run.fault(step, Fault::Lost);
        let availabilities = run.record_availabilities();
        run.until(Availability::Available).await;
        let mut expected = steps[..=failing].to_vec();
        expected.extend(steps);
        assert_eq!(run.calls(), expected, "{step} failed");
        let availabilities = availabilities
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            *availabilities,
            [Availability::Unavailable, Availability::Available],
            "{step} failed"
        );
    }
}

/// Runs an available device for 60 s with these settings, and checks the actor kept to them: each arming for `timeout`,
/// and each arming and poll after its period, its own call and at most the other event's call in front of it.
async fn keeps_to(timeout: f64, refresh: f64, poll: f64) {
    let run = Run::start_with(None, settings(timeout, refresh, poll));
    run.until(Availability::Available).await;
    run.clock.sleep(seconds(60.0)).await;
    for (name, period) in [("arm", seconds(refresh)), ("poll", seconds(poll))] {
        let times = run.times(name);
        assert!(times.len() > 5, "{name} ran {} times", times.len());
        for pair in times.windows(2) {
            let gap = pair[1] - pair[0];
            assert!(
                gap >= period && gap <= period + 2 * CALL + TICK,
                "{name} waited {gap:?}"
            );
        }
    }
    let timeouts = lock(&run.device).timeouts.clone();
    assert!(
        timeouts.iter().all(|armed| *armed == time(timeout)),
        "armed with {timeouts:?}"
    );
    let age = run.clock.timestamp().duration_since(run.handle.state().at);
    let age = age.expect("the state is not in the future");
    assert!(age <= seconds(poll) + 2 * CALL, "the state is {age:?} old");
}

/// Verifies: device_actor.watchdog, device_actor.poll, device_actor.state
#[tokio::test(start_paused = true)]
async fn the_watchdog_is_armed_for_30_s_every_5_s_and_the_state_read_every_second() {
    keeps_to(30.0, 5.0, 1.0).await;
}

/// Verifies: device_actor.watchdog, device_actor.poll
#[tokio::test(start_paused = true)]
async fn the_watchdog_and_the_polls_keep_to_the_settings_they_are_given() {
    keeps_to(60.0, 10.0, 2.0).await;
}

/// Verifies: device_actor.no_watchdog, device_actor.connect, device_actor.poll, device_actor.reconnect
#[tokio::test(start_paused = true)]
async fn a_device_without_a_watchdog_is_polled_and_served_and_never_armed() {
    let (_, state) = settings(30.0, 5.0, 1.0);
    let run = Run::spawn(None, None, state);
    run.until(Availability::Available).await;
    assert_eq!(run.calls(), ["connect", "poll"]);
    run.fault("poll", Fault::Lost);
    run.until(Availability::Recovering).await;
    run.until(Availability::Available).await;
    run.clock.sleep(seconds(60.0)).await;
    assert_reads(run.heating().temperature().await, 21.0);
    let polls = run.times("poll").len();
    assert!(polls > 50, "polled {polls} times");
    assert_eq!(run.times("connect").len(), 2);
    assert_eq!(run.times("arm"), []);
}

/// Verifies: device_actor.state, device_actor.reconnect
#[tokio::test(start_paused = true)]
async fn a_lost_device_is_unavailable_without_readings_until_it_is_available_again() {
    let run = Run::available().await;
    run.connections_fail_after(Some(seconds(2.0)));
    run.fault("poll", Fault::Lost);
    let state = run.until(Availability::Unavailable).await;
    assert_eq!(state.states, [], "an old reading cannot pass for a new one");
    run.connections_fail_after(None);
    let state = run.until(Availability::Available).await;
    assert_eq!(state.states, readings());
}

/// Verifies: device_actor.served
#[tokio::test(start_paused = true)]
async fn requests_reach_the_device_and_are_answered() {
    let run = Run::available().await;
    let mut heating = run.heating();
    heating
        .set_target_temperature(celsius(60.0))
        .await
        .expect("the target is set");
    assert_reads(heating.target_temperature().await, 60.0);
    assert_reads(heating.temperature().await, 21.0);
    heating.stop_heating().await.expect("heating stops");
}

#[tokio::test(start_paused = true)]
async fn a_target_off_the_limits_is_refused_before_it_reaches_the_actor() {
    let run = Run::available().await;
    let result = run.heating().set_target_temperature(celsius(400.0)).await;
    assert!(
        matches!(result, Err(CapabilityError::OutOfRange(_))),
        "{result:?}"
    );
    assert_eq!(
        run.times("set").len(),
        0,
        "the refused target reached the device"
    );
}

/// Verifies: device_actor.read_retried
#[tokio::test(start_paused = true)]
async fn a_read_in_flight_is_asked_again_after_a_short_fault() {
    let run = Run::available().await;
    run.fault("temperature", Fault::Lost);
    let asked = run.clock.now();
    assert_reads(run.heating().temperature().await, 21.0);
    // The lost call, the first backoff, then connect, arm, poll and the read again.
    assert_near(run.clock.now() - asked, seconds(0.5) + 5 * CALL);
    assert_eq!(run.times("temperature").len(), 2);
}

/// Verifies: device_actor.read_retried
#[tokio::test(start_paused = true)]
async fn a_read_that_loses_the_device_twice_fails() {
    let run = Run::available().await;
    run.fault("temperature", Fault::Lost);
    run.fault("temperature", Fault::Lost);
    assert_unavailable(run.heating().temperature().await);
    assert_eq!(run.times("temperature").len(), 2);
}

/// Verifies: device_actor.command_not_resent
#[tokio::test(start_paused = true)]
async fn a_command_in_flight_fails_at_once_and_is_never_sent_again() {
    let run = Run::available().await;
    run.fault("set", Fault::Lost);
    let asked = run.clock.now();
    assert_unavailable(run.heating().set_target_temperature(celsius(60.0)).await);
    assert_near(run.clock.now() - asked, CALL);
    run.until(Availability::Available).await;
    run.clock.sleep(seconds(60.0)).await;
    assert_eq!(run.times("set").len(), 1);
}

/// Verifies: device_actor.recovering, device_actor.lost, device_actor.state
#[tokio::test(start_paused = true)]
async fn while_recovering_the_readings_stay_and_commands_wait() {
    let run = Run::available().await;
    let before = run.handle.state();
    run.fault("poll", Fault::Lost);
    let recovering = run.until(Availability::Recovering).await;
    assert_eq!(recovering.states, before.states);
    assert_eq!(recovering.at, before.at, "the readings are not new");
    run.heating()
        .set_target_temperature(celsius(60.0))
        .await
        .expect("the command waits for the device");
    assert_eq!(run.handle.state().availability, Availability::Available);
    assert_eq!(run.times("set").len(), 1);
}

/// Verifies: device_actor.refusal, device_actor.state
#[tokio::test(start_paused = true)]
async fn waiting_requests_are_refused_when_the_window_ends_even_during_an_attempt() {
    let run = Run::available().await;
    run.connections_fail_after(Some(seconds(30.0)));
    run.fault("temperature", Fault::Lost);
    let asked = run.clock.now();
    let mut reader = run.heating();
    let read = tokio::spawn(async move { reader.temperature().await });
    run.until(Availability::Recovering).await;
    assert_unavailable(run.heating().set_target_temperature(celsius(60.0)).await);
    assert_near(run.clock.now() - asked, CALL + seconds(5.0));
    assert_unavailable(read.await.expect("the read ends"));
    assert_near(run.clock.now() - asked, CALL + seconds(5.0));
    let state = run.handle.state();
    assert_eq!(state.availability, Availability::Unavailable);
    assert_eq!(state.states, [], "an old reading cannot pass for a new one");
    assert_eq!(run.times("set"), [], "the command never reached the device");
}

/// Verifies: device_actor.refused
#[tokio::test(start_paused = true)]
async fn while_unavailable_requests_fail_at_once() {
    let run = Run::start(Some(seconds(30.0)));
    // In the middle of an attempt to connect.
    run.clock.sleep(seconds(10.0)).await;
    let asked = run.clock.now();
    assert_unavailable(run.heating().set_target_temperature(celsius(60.0)).await);
    assert_unavailable(run.heating().temperature().await);
    assert_near(run.clock.now() - asked, Duration::ZERO);
}

/// Verifies: device_actor.backoff, device_actor.reconnect
#[tokio::test(start_paused = true)]
async fn attempts_to_connect_back_off_and_show_time_passing_until_the_device_returns() {
    let run = Run::start(Some(Duration::ZERO));
    run.clock.sleep(seconds(13.0)).await;
    let attempts = run.times("connect");
    for (at, expected) in attempts.iter().zip([0.0, 0.5, 1.5, 3.5, 7.5, 12.5]) {
        assert_near(at.since_start(), seconds(expected));
    }
    assert_eq!(attempts.len(), 6);
    let published = run.clock.timestamp().duration_since(run.handle.state().at);
    assert_near(
        published.expect("the state is not in the future"),
        seconds(0.5),
    );

    run.connections_fail_after(None);
    run.until(Availability::Available).await;
    assert_reads(run.heating().temperature().await, 21.0);
}

/// Verifies: device_actor.garbled_replies
#[tokio::test(start_paused = true)]
async fn one_garbled_poll_is_ridden_out_and_three_in_a_row_drop_the_connection() {
    let run = Run::available().await;
    run.fault("poll", Fault::Garbled);
    run.fault("poll", Fault::Garbled);
    run.clock.sleep(seconds(10.0)).await;
    assert_eq!(run.times("connect").len(), 1);

    for _ in 0..3 {
        run.fault("poll", Fault::Garbled);
    }
    run.until(Availability::Recovering).await;
    run.until(Availability::Available).await;
    assert_eq!(run.times("connect").len(), 2);
}

/// Verifies: device_actor.garbled_echo
#[tokio::test(start_paused = true)]
async fn a_garbled_watchdog_echo_is_armed_again_soon() {
    let run = Run::available().await;
    run.fault("arm", Fault::Garbled);
    run.clock.sleep(seconds(7.0)).await;
    let armed = run.times("arm");
    assert_eq!(armed.len(), 3);
    assert_near(armed[2] - armed[1], CALL + seconds(1.0));
    assert_eq!(run.times("connect").len(), 1);
}

/// Verifies: device_actor.watchdog, device_actor.poll
#[tokio::test(start_paused = true)]
async fn a_flood_of_requests_holds_up_neither_the_watchdog_nor_the_polls() {
    let run = Run::available().await;
    let mut clients = JoinSet::new();
    for _ in 0..16 {
        let mut heating = run.heating();
        clients.spawn(async move { while heating.temperature().await.is_ok() {} });
    }
    run.clock.sleep(seconds(60.0)).await;
    // Each comes after its period, its own call and at most the request and the other event in front of it.
    for (name, period) in [("arm", seconds(5.0)), ("poll", seconds(1.0))] {
        let times = run.times(name);
        assert!(times.len() > 10, "{name} ran {} times", times.len());
        for pair in times.windows(2) {
            let gap = pair[1] - pair[0];
            assert!(gap <= period + 3 * CALL + TICK, "{name} waited {gap:?}");
        }
    }
    assert!(run.times("temperature").len() > 100, "the flood was served");
}

/// Verifies: device_actor.withdrawn_request
#[tokio::test(start_paused = true)]
async fn a_request_withdrawn_before_it_starts_never_reaches_the_device() {
    let run = Run::available().await;
    let mut first = run.heating();
    let busy = tokio::spawn(async move { first.temperature().await });
    run.clock.sleep(CALL / 2).await;
    let mut second = run.heating();
    let waited = run
        .clock
        .timeout(CALL / 4, second.set_target_temperature(celsius(60.0)))
        .await;
    assert!(
        waited.is_err(),
        "the device was busy with the first request"
    );
    busy.await.expect("the read ends").expect("the read works");
    run.clock.sleep(seconds(10.0)).await;
    assert_eq!(run.times("set"), []);
}

/// Verifies: device_actor.whole_requests
#[tokio::test(start_paused = true)]
async fn a_request_that_started_runs_whole_without_its_caller() {
    let run = Run::available().await;
    let mut heating = run.heating();
    let waited = run
        .clock
        .timeout(CALL / 2, heating.set_target_temperature(celsius(60.0)))
        .await;
    assert!(
        waited.is_err(),
        "the call takes longer than its caller waits"
    );
    assert_reads(heating.target_temperature().await, 60.0);
}

/// Verifies: device_actor.outage
#[tokio::test(start_paused = true)]
async fn a_10_s_outage_keeps_the_watchdog_armed_within_30_s() {
    // Attempts to connect refused at once, and ones that take up to the 5 s `Driver`'s contract allows.
    for attempt in [0.0, 2.0, 5.0] {
        let run = Run::available().await;
        // Off the 5 s and 1 s periods, so the outage starts between two armings.
        run.clock.sleep(seconds(12.3)).await;
        run.connections_fail_after(Some(seconds(attempt)));
        run.fault("poll", Fault::Lost);
        run.until(Availability::Recovering).await;
        run.clock.sleep(seconds(10.0)).await;
        run.connections_fail_after(None);
        run.until(Availability::Available).await;
        let arms = run.times("arm");
        let longest = arms.windows(2).map(|pair| pair[1] - pair[0]).max();
        let longest = longest.expect("the watchdog was armed before and after the outage");
        assert!(
            longest < seconds(30.0),
            "with attempts of {attempt} s, the watchdog went {longest:?} without arming"
        );
    }
}

/// Verifies: device_actor.lost
#[tokio::test(start_paused = true)]
async fn a_device_lost_on_any_call_is_recovering() {
    for call in ["poll", "arm", "temperature"] {
        let run = Run::available().await;
        let availabilities = run.record_availabilities();
        run.fault(call, Fault::Lost);
        // A read for the request to lose the device on; the polls and the armings come by themselves.
        let mut reader = run.heating();
        let read = tokio::spawn(async move { reader.temperature().await });
        run.until(Availability::Recovering).await;
        run.until(Availability::Available).await;
        read.await
            .expect("the read ends")
            .expect("the read is asked again");
        let availabilities = availabilities
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            *availabilities,
            [
                Availability::Available,
                Availability::Recovering,
                Availability::Available
            ],
            "lost on {call}"
        );
    }
}

/// Starts are refused without reaching the device, while reads and stops are carried out, until a person confirms it.
async fn starts_only_once_confirmed(run: &Run) {
    assert!(run.handle.state().needs_confirmation);
    run.until(Availability::Available).await;
    assert!(run.handle.state().needs_confirmation);
    let mut heating = run.heating();
    let sent = run.times("set").len();
    assert_needs_confirmation(heating.set_target_temperature(celsius(60.0)).await);
    assert_eq!(run.times("set").len(), sent, "the start reached the device");
    assert_reads(heating.temperature().await, 21.0);
    heating.stop_heating().await.expect("heating stops");

    run.confirm_safe().await.expect("the confirmation is taken");
    assert!(!run.handle.state().needs_confirmation);
    heating
        .set_target_temperature(celsius(60.0))
        .await
        .expect("the target is set");
    assert_eq!(run.times("set").len(), sent + 1);
}

/// Verifies: device_actor.confirmed_at_start, device_actor.start_refused, device_actor.confirmed
#[tokio::test(start_paused = true)]
async fn a_device_is_not_started_until_a_person_confirms_it() {
    starts_only_once_confirmed(&Run::start(None)).await;
}

/// Verifies: device_actor.confirmed_at_start, device_actor.start_refused, device_actor.confirmed
#[tokio::test(start_paused = true)]
async fn a_device_without_a_watchdog_is_not_started_until_a_person_confirms_it() {
    let (_, state) = settings(30.0, 5.0, 1.0);
    starts_only_once_confirmed(&Run::spawn(None, None, state)).await;
}

/// Verifies: device_actor.confirmed
#[tokio::test(start_paused = true)]
async fn reconnecting_does_not_confirm_a_device() {
    let run = Run::start(None);
    run.until(Availability::Available).await;
    run.fault("poll", Fault::Lost);
    run.until(Availability::Recovering).await;
    run.until(Availability::Available).await;
    assert_needs_confirmation(run.heating().set_target_temperature(celsius(60.0)).await);
}

/// Verifies: device_actor.confirmed
#[tokio::test(start_paused = true)]
async fn an_unavailable_device_cannot_be_confirmed() {
    let run = Run::start(Some(Duration::ZERO));
    run.clock.sleep(seconds(1.0)).await;
    assert_unavailable(run.confirm_safe().await);
    run.connections_fail_after(None);
    run.until(Availability::Available).await;
    assert!(run.handle.state().needs_confirmation);
}

/// Verifies: device_actor.watchdog_ran_out, device_actor.start_refused, device_actor.confirmed
#[tokio::test(start_paused = true)]
async fn a_device_back_after_its_watchdog_s_timeout_is_not_started_until_a_person_confirms_it() {
    let run = Run::available().await;
    run.lose_for(seconds(31.0)).await;
    starts_only_once_confirmed(&run).await;
}

/// Verifies: device_actor.watchdog_ran_out
#[tokio::test(start_paused = true)]
async fn a_device_back_before_its_watchdog_s_timeout_is_started_at_once() {
    let run = Run::available().await;
    run.lose_for(seconds(15.0)).await;
    assert!(!run.handle.state().needs_confirmation);
    run.heating()
        .set_target_temperature(celsius(60.0))
        .await
        .expect("the target is set");
}

/// The connection is up all along, and only the armings fail.
/// Verifies: device_actor.watchdog_ran_out, device_actor.start_refused
#[tokio::test(start_paused = true)]
async fn a_connected_device_whose_armings_fail_past_the_timeout_is_not_started() {
    let run = Run::available().await;
    for _ in 0..100 {
        run.fault("arm", Fault::Garbled);
    }
    run.clock.sleep(seconds(29.0)).await;
    let mut heating = run.heating();
    heating
        .set_target_temperature(celsius(60.0))
        .await
        .expect("the watchdog is still running");
    run.clock.sleep(seconds(2.0)).await;
    assert_needs_confirmation(heating.set_target_temperature(celsius(80.0)).await);
    // No one can vouch for a device that is still unwatched.
    assert_unavailable(run.confirm_safe().await);
    assert_needs_confirmation(heating.set_target_temperature(celsius(80.0)).await);
    assert_eq!(run.times("set").len(), 1);
    assert_eq!(run.times("connect").len(), 1);
}

/// A device may count its timeout in whole seconds, so 30.9 s can end after 30 s.
/// Verifies: device_actor.watchdog_ran_out
#[tokio::test(start_paused = true)]
async fn a_fractional_timeout_is_taken_as_the_whole_seconds_a_device_may_round_it_to() {
    for (timeout, ran_out) in [(30.9, true), (31.0, false)] {
        // Armed every 30.3 s: later than 30 s, and sooner than 31 s.
        let run = Run::start_with(None, settings(timeout, 30.3, 1.0));
        run.until(Availability::Available).await;
        run.confirm_safe().await.expect("the confirmation is taken");
        run.clock.sleep(seconds(31.5)).await;
        assert_eq!(run.times("arm").len(), 2);
        assert_eq!(
            run.handle.state().needs_confirmation,
            ran_out,
            "{timeout} s"
        );
    }
}

/// Confirmed while the device recovers, before its watchdog's timeout was found to have passed.
/// Verifies: device_actor.confirmed, device_actor.watchdog_ran_out
#[tokio::test(start_paused = true)]
async fn a_confirmation_from_before_the_watchdog_ran_out_does_not_count() {
    let run = Run::start_with(None, settings(4.0, 3.0, 1.0));
    run.until(Availability::Available).await;
    run.confirm_safe().await.expect("the confirmation is taken");
    run.clock.sleep(seconds(1.5)).await;
    run.connections_fail_after(Some(Duration::ZERO));
    run.fault("poll", Fault::Lost);
    run.until(Availability::Recovering).await;
    let handle = run.handle.clone();
    let early = tokio::spawn(async move { handle.confirm_safe().await });
    run.clock.sleep(seconds(2.0)).await;
    assert_eq!(run.handle.state().availability, Availability::Recovering);
    run.connections_fail_after(None);
    run.until(Availability::Available).await;

    assert_unavailable(early.await.expect("the confirmation is answered"));
    starts_only_once_confirmed(&run).await;
}

/// The connection is up all along, and no one tries a start.
/// Verifies: device_actor.watchdog_ran_out
#[tokio::test(start_paused = true)]
async fn a_connected_device_whose_armings_fail_past_the_timeout_shows_that_it_needs_confirmation() {
    let run = Run::available().await;
    for _ in 0..100 {
        run.fault("arm", Fault::Garbled);
    }
    run.clock.sleep(seconds(29.0)).await;
    assert!(!run.handle.state().needs_confirmation);
    run.clock.sleep(seconds(3.0)).await;
    let state = run.handle.state();
    assert_eq!(state.availability, Availability::Available);
    assert!(state.needs_confirmation);
}

/// Verifies: device_actor.watchdog_ran_out
#[tokio::test(start_paused = true)]
async fn an_outage_past_the_watchdog_s_timeout_shows_that_the_device_needs_confirmation() {
    let run = Run::available().await;
    run.connections_fail_after(Some(Duration::ZERO));
    run.fault("poll", Fault::Lost);
    run.until(Availability::Unavailable).await;
    run.clock.sleep(seconds(15.0)).await;
    assert!(!run.handle.state().needs_confirmation);
    run.clock.sleep(seconds(20.0)).await;
    let state = run.handle.state();
    assert_eq!(state.availability, Availability::Unavailable);
    assert!(state.needs_confirmation);
}

/// Verifies: device_actor.panic
#[tokio::test(start_paused = true)]
async fn a_panic_does_not_confirm_a_device() {
    let run = Run::start(None);
    run.until(Availability::Available).await;
    run.fault("poll", Fault::Panic);
    run.until(Availability::Unavailable).await;
    run.until(Availability::Available).await;
    assert_needs_confirmation(run.heating().set_target_temperature(celsius(60.0)).await);
}

/// Verifies: device_actor.panic
#[tokio::test(start_paused = true)]
async fn a_panic_outside_a_request_restarts_the_actor() {
    // While connecting, and once available, from a poll and from an arming.
    for (available, call) in [(false, "connect"), (true, "poll"), (true, "arm")] {
        let run = if available {
            Run::available().await
        } else {
            Run::start(None)
        };
        let availabilities = run.record_availabilities();
        run.fault(call, Fault::Panic);
        run.until(Availability::Unavailable).await;
        run.until(Availability::Available).await;
        assert_eq!(
            run.times("connect").len(),
            2,
            "a new actor connected after {call}"
        );
        assert_reads(run.heating().temperature().await, 21.0);
        assert!(
            availabilities
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .ends_with(&[Availability::Unavailable, Availability::Available]),
            "panicked in {call}"
        );
    }
}

/// Verifies: device_actor.panic
#[tokio::test(start_paused = true)]
async fn after_a_panic_the_same_handle_works_again() {
    let run = Run::available().await;
    run.fault("set", Fault::Panic);
    assert_unavailable(run.heating().set_target_temperature(celsius(60.0)).await);
    let state = run.until(Availability::Unavailable).await;
    assert_eq!(state.states, []);
    assert_unavailable(run.heating().temperature().await);
    run.until(Availability::Available).await;
    assert_reads(run.heating().temperature().await, 21.0);
    assert_eq!(run.times("set").len(), 1);
    // The new actor knows that a person confirmed the device.
    run.heating()
        .set_target_temperature(celsius(60.0))
        .await
        .expect("the target is set");
}

/// Verifies: device_actor.stopped, device_actor.stopped_unavailable
#[tokio::test(start_paused = true)]
async fn dropping_the_task_stops_the_actor() {
    let Run {
        clock,
        device,
        handle,
        task,
    } = Run::available().await;
    let mut states = handle.states();
    drop(task);
    let state = states
        .wait_for(|state| state.availability == Availability::Unavailable)
        .await
        .expect("the stopped actor published the device as unavailable")
        .clone();
    assert_eq!(state.states, []);
    assert_eq!(handle.state(), state);
    let mut heating = handle.heating().expect("the fake can heat");
    assert_unavailable(heating.temperature().await);
    let calls = lock(&device).calls.len();
    clock.sleep(seconds(60.0)).await;
    assert_eq!(lock(&device).calls.len(), calls);
}
