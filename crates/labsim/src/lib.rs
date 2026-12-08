//! A lab simulator: hosts simulated devices, each on its own TCP device port speaking the device's real protocol,
//! plus one control port for the test harness (see [`control`]).
//! [`Simulator`] starts and serves them; the [`simulator`] module describes how device ports behave.
//!
//! Shared machinery for every device: virtual time with a speed factor ([`Clock`]), an action log of every command received,
//! and fault injection ([`Fault`]).
//!
//! To try it, start the sample configuration and drive it from Python (standard library only):
//!
//! ```text
//! cargo run -p labsim -- --config crates/labsim/examples/labsim.toml
//! python3 crates/labsim/examples/try.py
//! ```

#![warn(missing_docs)]

pub mod clock;
pub mod config;
pub mod control;
pub mod fault;
pub mod simulator;

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use clock::Clock;
pub use fault::{Fault, FaultKind, Span};
pub use simulator::{Device, GARBAGE, MAX_LINE, SimControl, SimDevice, Simulator};

/// Locks `mutex` even if a thread panicked while holding it, rather than panicking in turn.
/// The clock, the action logs and the fault slots change in a single assignment or push, so a panic cannot leave them
/// half-written; a device model that panics takes its device port down with it, so nothing reads that model again.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
