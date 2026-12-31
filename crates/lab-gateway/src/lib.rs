//! The lab gateway: one gateway runs one cell.
//!
//! Its core, in [`cell`], owns the cell's devices, the cell lease, runs and the safe state, and uses no protocol.
//! Around the core, the gateway runs one server per protocol it speaks, in [`servers`], each translating its protocol
//! onto the core and holding no state of its own.
//! Below it, [`devices`] names the drivers the gateway is built with, which the core knows only through a trait.
//! Beside the servers, [`telemetry`] shows and records the devices' states, which it only reads.
//! At startup, [`config`] reads the cell's `cell.toml`, and starts its devices for the core.

pub mod cell;
#[cfg(feature = "sim")]
pub mod clock;
pub mod config;
pub mod devices;
pub mod servers;
pub mod telemetry;
