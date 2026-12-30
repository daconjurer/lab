//! Device drivers, grouped by vendor: one module per vendor, and inside it one module per driver
//! (`lab_drivers::<vendor>::<driver>`).
//!
//! A driver holds its device's protocol client, which maps the device's commands one to one with plain numbers and no
//! lab meaning, and the capability implementations built on it.
//! What drivers of any vendor have in common is in the private module `shared`.
//! Each driver picks its own transport, so one vendor's drivers may use different ones.
//!
//! Every driver is behind its own Cargo feature, `<vendor>-<driver>`, which turns on only that driver's dependencies.
//! All are on by default; a deployment builds a binary with only its cell's drivers, and so only their transports:
//!
//! ```toml
//! lab-drivers = { path = "../lab-drivers", default-features = false, features = ["ika-rct-digital"] }
//! ```

#![warn(missing_docs)]

pub mod ika;
#[cfg(any(feature = "ika-rct-digital", feature = "tricontinent-c3000mp"))]
mod shared;
pub mod tricontinent;
