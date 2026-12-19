//! The lab gateway: one gateway runs one cell.
//!
//! Its core, in [`cell`], owns the cell's devices, the cell lease, runs and the safe state, and uses no protocol.
//! Around the core, the gateway runs one server per protocol it speaks, in [`servers`], each translating its protocol
//! onto the core and holding no state of its own.

pub mod cell;
pub mod servers;
