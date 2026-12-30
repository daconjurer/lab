//! The setup the simulator tests share: one simulated device on a virtual clock, and a client on that clock.
//!
//! Generic over the device: a test file names its client, which names its simulator model through [`SimClient`],
//! and gives its device's id and [`Timing`].

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]
#![allow(dead_code, reason = "each test file uses part of the shared setup")]

use std::fmt::Debug;
use std::marker::PhantomData;
use std::net::SocketAddr;
use std::time::Duration;

use lab_capabilities::conformance::Harness;
use lab_clock::Clock;
use labsim::{Device, Fault, FaultKind, SimControl, SimDevice, Simulator, Span};

#[cfg(feature = "ika-rct-digital")]
pub mod ika_rct_digital;
#[cfg(feature = "tricontinent-c3000mp")]
pub mod tricontinent_c3000mp;

/// A protocol client the simulator tests connect to its simulated device.
pub trait SimClient: Sized {
    /// The simulator's model of the device the client talks to.
    type Model: SimDevice;
    /// Why connecting failed.
    type Error: Debug;

    /// Connects to the device at `addr`, with `timeout` bounding every command on `clock`.
    fn connect(
        addr: SocketAddr,
        timeout: Duration,
        clock: Clock,
    ) -> impl Future<Output = Result<Self, Self::Error>>;
}

/// How a run paces time: the clock's speed, and the real-time budgets the tests' bounds come from.
/// The bounds are read on the run's virtual clock, so they depend on the speed and are only given through it.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// How many times faster than real time the run's clock goes.
    pub speed: f64,
    /// The client's timeout, in real time.
    pub timeout: Duration,
    /// How late a timeout may fire, in real time: virtual time runs on while the runtime wakes the timer and the test
    /// reads the clock.
    pub scheduling: Duration,
    /// Generous bound, in real time, for things that must happen, so slow CI machines do not flake.
    pub eventually: Duration,
}

/// The fastest pace the tests' bounds hold at, so the watchdog suite's 35 s of silence take under 2 s.
/// A timeout fired 31 to 55 ms late on the run's clock over 30 runs on a laptop, a few ms of real latency; the
/// scheduling allowance is about ten times that.
pub const TIMING: Timing = Timing {
    speed: 20.0,
    timeout: Duration::from_millis(100),
    scheduling: Duration::from_millis(25),
    eventually: Duration::from_secs(5),
};

/// A simulator hosting one device, and the clock it shares with every client; the simulator stops when dropped.
pub struct Run<C> {
    /// The run's clock, virtual at the timing's speed.
    pub clock: Clock,
    /// Kept for the test's length: dropping it stops the simulator.
    sim: Simulator,
    /// The device's name in the simulator.
    id: String,
    timing: Timing,
    client: PhantomData<C>,
}

impl<C: SimClient> Run<C> {
    /// Starts a simulator hosting `model` as `id`, on a clock at `timing`'s speed.
    pub async fn start(model: C::Model, id: &str, timing: Timing) -> Self {
        let clock = Clock::new(timing.speed).expect("the test speed is valid");
        let device = Device::new(id, 0, model);
        let sim = Simulator::start(0, clock, vec![device])
            .await
            .expect("the simulator starts on free ports");
        Self {
            clock,
            sim,
            id: id.to_owned(),
            timing,
            client: PhantomData,
        }
    }

    /// The client's timeout, on the run's clock.
    pub fn timeout(&self) -> Duration {
        self.on_clock(self.timing.timeout)
    }

    /// How late a timeout may fire, on the run's clock.
    pub fn scheduling(&self) -> Duration {
        self.on_clock(self.timing.scheduling)
    }

    /// The bound for things that must happen, on the run's clock.
    pub fn eventually(&self) -> Duration {
        self.on_clock(self.timing.eventually)
    }

    /// A new connection to the device, which may fail, as while it is offline.
    pub async fn try_connect(&self) -> Result<C, C::Error> {
        let addr = self
            .sim
            .device_addr(&self.id)
            .expect("the device is hosted");
        C::connect(addr, self.timeout(), self.clock).await
    }

    /// A new connection to the device, which must succeed.
    pub async fn connect(&self) -> C {
        self.try_connect()
            .await
            .expect("the simulated device accepts a connection")
    }

    /// Injects a fault into the device.
    pub fn fault(&self, kind: FaultKind, span: Span) {
        self.control()
            .inject_fault(&self.id, Fault { kind, span })
            .expect("the device is hosted");
    }

    /// What the device shows for `key` in the simulator's `state`.
    pub fn state(&self, key: &str) -> String {
        let state = self
            .control()
            .state(&self.id)
            .expect("the device shows its state");
        state
            .into_iter()
            .find_map(|(k, value)| (k == key).then_some(value))
            .unwrap_or_else(|| panic!("the state has no {key}"))
    }

    /// Every command the device received, in order.
    pub fn actions(&self) -> Vec<String> {
        self.control()
            .actions(&self.id)
            .expect("the device is hosted")
    }

    fn control(&self) -> &SimControl {
        self.sim.control()
    }

    /// A real-time `duration` on the run's clock.
    fn on_clock(&self, duration: Duration) -> Duration {
        duration.mul_f64(self.timing.speed)
    }
}

/// The conformance suites' harness, over the simulator's in-process control: a dropped connection, silence on the
/// run's clock, and the watchdog's trip read from the simulated device's state.
pub struct LabsimHarness<C> {
    pub run: Run<C>,
    /// The state entry, as key and value, the device shows once its watchdog tripped.
    pub tripped: (&'static str, &'static str),
}

impl<C: SimClient> Harness for LabsimHarness<C> {
    async fn break_connection(&mut self) {
        self.run.fault(FaultKind::Drop, Span::Once);
    }

    async fn stay_silent(&mut self, duration: Duration) {
        self.run.clock.sleep(duration).await;
    }

    async fn watchdog_tripped(&mut self) -> bool {
        let (key, value) = self.tripped;
        self.run.state(key) == value
    }
}
