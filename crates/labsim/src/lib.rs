//! A lab simulator: hosts simulated devices, each on its own TCP device port speaking the device's real protocol,
//! plus one control port for the test harness (see [`control`]).
//! [`Simulator`] starts and serves them; the [`simulator`] module describes how device ports behave.
//!
//! Devices: [`echo`], the IKA RCT digital hotplate stirrer ([`ika::rct_digital`]), and the Tricontinent C3000MP syringe
//! pump ([`tricontinent::c3000mp`]).
//!
//! Shared machinery for every device: the run's clock (`lab_clock::Clock`, virtual time at a fixed speed), an action
//! log of every command received, and fault injection ([`Fault`]).
//!
//! To try it, start the sample configuration and drive it from Python (standard library only):
//!
//! ```text
//! cargo run -p labsim -- --config crates/labsim/examples/labsim.toml
//! uv run crates/labsim/examples/try.py
//! ```

#![warn(missing_docs)]

pub mod config;
pub mod control;
pub mod devices;
pub mod echo;
pub mod fault;
pub mod ika;
pub mod simulator;
pub mod tricontinent;

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use fault::{Fault, FaultKind, Span};
pub use simulator::{Device, GARBAGE, SimControl, SimDevice, Simulator};

/// Locks `mutex` even if a thread panicked while holding it, rather than panicking in turn.
/// The action logs and the fault slots change in a single assignment or push, so a panic cannot leave them
/// half-written; a device model that panics takes its device port down with it, and the control port's `state` refuses
/// to read it, so nothing reads that model again.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
