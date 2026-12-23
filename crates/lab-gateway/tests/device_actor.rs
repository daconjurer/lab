//! The actor against a fake driver, which can lose the device on demand, as no simulator can make a driver do.
//! Tokio's time is paused: it jumps to the next timer once every task waits, so a test's times are exact (to the
//! millisecond timers run at) and its outages take no real time.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lab_capabilities::{Capability, CapabilityError, CapabilityState, HeatingLimits, HeatingState};
use lab_clock::{Clock, ClockTime};
use lab_gateway::cell::actor::{DeviceTask, Driver, spawn};
use lab_gateway::cell::{DeviceHandle, DeviceState, Link};
use lab_quantities::{Limits, Temperature};

/// How long each call to the fake device takes.
const CALL: Duration = Duration::from_millis(100);

/// How far a timer may be off: tokio's run at a millisecond.
const TICK: Duration = Duration::from_millis(5);

/// What goes wrong with one call.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    /// The device stops answering: `Unavailable`.
    Lost,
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

    async fn arm_watchdog(&mut self, timeout: Duration) -> Result<(), CapabilityError> {
        assert_eq!(
            timeout,
            Duration::from_secs(30),
            "the watchdog is armed for 30 s"
        );
        self.call("arm").await
    }

    async fn read(&mut self) -> Result<Vec<CapabilityState>, CapabilityError> {
        self.call("poll").await?;
        Ok(readings())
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
    /// Starts the actor of a device whose connections fail after `connect_fails_after`, or work without it.
    fn start(connect_fails_after: Option<Duration>) -> Self {
        let clock = Clock::real();
        let device = Arc::new(Mutex::new(Device {
            connect_fails_after,
            ..Device::default()
        }));
        let id = "fake-1".parse().expect("a valid ID");
        let (handle, task) = spawn::<FakeDriver>(id, Arc::clone(&device), clock);
        Self {
            clock,
            device,
            handle,
            task,
        }
    }

    /// Starts the actor of a working device, and waits until it is connected.
    async fn connected() -> Self {
        let run = Self::start(None);
        run.until(Link::Connected).await;
        run
    }

    async fn until(&self, link: Link) -> DeviceState {
        self.handle
            .states()
            .wait_for(|state| state.link == link)
            .await
            .expect("the actor runs")
            .clone()
    }

    fn fault(&self, call: &'static str, fault: Fault) {
        lock(&self.device).faults.push((call, fault));
    }

    fn connections_fail_after(&self, after: Option<Duration>) {
        lock(&self.device).connect_fails_after = after;
    }

    /// Every link the device is published with, in order, from now on.
    fn record_links(&self) -> Arc<Mutex<Vec<Link>>> {
        let links = Arc::new(Mutex::new(Vec::new()));
        let mut states = self.handle.states();
        let record = Arc::clone(&links);
        tokio::spawn(async move {
            loop {
                let link = states.borrow_and_update().link;
                {
                    let mut links = record.lock().unwrap_or_else(PoisonError::into_inner);
                    if links.last() != Some(&link) {
                        links.push(link);
                    }
                }
                if states.changed().await.is_err() {
                    break;
                }
            }
        });
        links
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
    assert_eq!(run.handle.state().link, Link::Unavailable);
    let state = run.until(Link::Connected).await;
    assert_eq!(state.states, readings());
    assert_eq!(state.at, run.clock.timestamp());
    assert_eq!(run.calls(), ["connect", "arm", "poll"]);
    assert_eq!(run.handle.kind(), "fake");
    assert_eq!(run.handle.capabilities(), [Capability::Heating(limits())]);
}

/// Verifies: device_actor.connect_fails
#[tokio::test(start_paused = true)]
async fn a_device_that_fails_any_step_of_connecting_is_never_published_as_connected() {
    let steps = ["connect", "arm", "poll"];
    for (failing, step) in steps.iter().enumerate() {
        let run = Run::start(None);
        run.fault(step, Fault::Lost);
        let links = run.record_links();
        run.until(Link::Connected).await;
        let mut expected = steps[..=failing].to_vec();
        expected.extend(steps);
        assert_eq!(run.calls(), expected, "{step} failed");
        let links = links.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            *links,
            [Link::Unavailable, Link::Connected],
            "{step} failed"
        );
    }
}

/// Verifies: device_actor.watchdog, device_actor.poll, device_actor.state
#[tokio::test(start_paused = true)]
async fn the_watchdog_is_armed_every_5_s_and_the_state_read_every_second() {
    let run = Run::connected().await;
    run.clock.sleep(seconds(30.0)).await;
    // Each comes after its period, its own call and at most the other event's call in front of it.
    for (name, period) in [("arm", seconds(5.0)), ("poll", seconds(1.0))] {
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
    let age = run.clock.timestamp().duration_since(run.handle.state().at);
    let age = age.expect("the state is not in the future");
    assert!(age <= seconds(1.0) + 2 * CALL, "the state is {age:?} old");
}

/// Verifies: device_actor.state, device_actor.reconnect
#[tokio::test(start_paused = true)]
async fn a_lost_device_is_unavailable_without_readings_until_it_is_connected_again() {
    let run = Run::connected().await;
    run.connections_fail_after(Some(seconds(2.0)));
    run.fault("poll", Fault::Lost);
    let state = run.until(Link::Unavailable).await;
    assert_eq!(state.states, [], "an old reading cannot pass for a new one");
    run.connections_fail_after(None);
    let state = run.until(Link::Connected).await;
    assert_eq!(state.states, readings());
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
    let state = run.until(Link::Connected).await;
    assert_eq!(state.states, readings());
}

/// Verifies: device_actor.outage
#[tokio::test(start_paused = true)]
async fn a_10_s_outage_keeps_the_watchdog_armed_within_30_s() {
    // Attempts to connect refused at once, and ones that take up to the 5 s `Driver`'s contract allows.
    for attempt in [0.0, 2.0, 5.0] {
        let run = Run::connected().await;
        // Off the 5 s and 1 s periods, so the outage starts between two armings.
        run.clock.sleep(seconds(12.3)).await;
        run.connections_fail_after(Some(seconds(attempt)));
        run.fault("poll", Fault::Lost);
        run.until(Link::Unavailable).await;
        run.clock.sleep(seconds(10.0)).await;
        run.connections_fail_after(None);
        run.until(Link::Connected).await;
        let arms = run.times("arm");
        let longest = arms.windows(2).map(|pair| pair[1] - pair[0]).max();
        let longest = longest.expect("the watchdog was armed before and after the outage");
        assert!(
            longest < seconds(30.0),
            "with attempts of {attempt} s, the watchdog went {longest:?} without arming"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn dropping_the_task_stops_the_actor() {
    let Run {
        clock,
        device,
        handle: _,
        task,
    } = Run::connected().await;
    drop(task);
    let calls = lock(&device).calls.len();
    clock.sleep(seconds(60.0)).await;
    assert_eq!(lock(&device).calls.len(), calls);
}
