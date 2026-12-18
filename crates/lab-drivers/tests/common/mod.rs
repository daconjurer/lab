//! The setup the simulator tests share: one simulated RCT digital on a virtual clock, and a client on that clock.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]
#![allow(dead_code, reason = "each test file uses part of the shared setup")]

use std::time::Duration;

use lab_clock::Clock;
use lab_drivers::ika::rct_digital::{RctDigitalClient, RctDigitalError};
use labsim::ika::rct_digital::RctDigitalSim;
use labsim::{Device, Fault, FaultKind, SimControl, Simulator, Span};

/// The run's speed, the fastest a run may use, so the timings hold for any: the watchdog suite's 35 s of silence take
/// under 2 s.
pub const SPEED: f64 = 20.0;
/// The client's timeout on the run's clock: 100 ms of real time at [`SPEED`].
pub const TIMEOUT: Duration = Duration::from_secs(2);
/// How late a timeout may fire on the run's clock: virtual time runs on while the runtime wakes the timer and the test
/// reads the clock, so a few ms of real latency show as tens of ms here (31 to 55 ms over 30 runs on a laptop).
/// 500 ms of virtual time is 25 ms of real time, about ten times that.
pub const SCHEDULING: Duration = Duration::from_millis(500);
/// The device's name in the simulator.
pub const ID: &str = "rct-1";
/// Generous bound, in virtual time, for things that must happen, so slow CI machines do not flake: 5 s of real time.
pub const EVENTUALLY: Duration = Duration::from_secs(100);

/// A simulator hosting one RCT digital, and the clock it shares with every client; the simulator stops when dropped.
pub struct Run {
    /// The run's clock, virtual at [`SPEED`].
    pub clock: Clock,
    /// Kept for the test's length: dropping it stops the simulator.
    pub sim: Simulator,
}

impl Run {
    pub async fn start() -> Self {
        let clock = Clock::new(SPEED).expect("the test speed is valid");
        let device = Device::new(ID, 0, RctDigitalSim::default());
        let sim = Simulator::start(0, clock, vec![device])
            .await
            .expect("the simulator starts on free ports");
        Self { clock, sim }
    }

    pub fn control(&self) -> &SimControl {
        self.sim.control()
    }

    /// A new connection to the device, which may fail, as while it is offline.
    pub async fn try_connect(&self) -> Result<RctDigitalClient, RctDigitalError> {
        let addr = self.sim.device_addr(ID).expect("the device is hosted");
        RctDigitalClient::connect(addr, TIMEOUT, self.clock).await
    }

    /// A new connection to the device, which must succeed.
    pub async fn connect(&self) -> RctDigitalClient {
        self.try_connect()
            .await
            .expect("the simulated device accepts a connection")
    }

    /// Injects a fault into the device.
    pub fn fault(&self, kind: FaultKind, span: Span) {
        self.control()
            .inject_fault(ID, Fault { kind, span })
            .expect("the device is hosted");
    }

    /// What the device shows for `key` in the simulator's `state`.
    pub fn state(&self, key: &str) -> String {
        let state = self
            .control()
            .state(ID)
            .expect("the device shows its state");
        state
            .into_iter()
            .find_map(|(k, value)| (k == key).then_some(value))
            .unwrap_or_else(|| panic!("the state has no {key}"))
    }

    /// Every command the device received, in order.
    pub fn actions(&self) -> Vec<String> {
        self.control().actions(ID).expect("the device is hosted")
    }
}
