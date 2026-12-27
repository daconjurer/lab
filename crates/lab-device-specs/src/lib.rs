//! What each device says, from its manual: its protocol as data and pure functions, grouped by vendor
//! (`lab_device_specs::<vendor>::<device>`), as the drivers are.
//!
//! A device's protocol has two ends, and both read its spec here: the driver, which sends commands and parses replies,
//! and the simulator, which parses commands and sends replies, so the two cannot drift.
//! The specs know no lab (no capabilities, no units beyond the device's own numbers) and do no input/output: the crate
//! is `no_std` and depends only on `lab-transport-specs`, the definitions a spec is written in.
//!
//! The plan is to write device protocols as declarative specifications rather than hand-written input/output per
//! driver: a spec states the base protocol (framing, encoding, timeouts), the command set and its validation rules
//! (argument types, units, ranges and hardware limits), and validators, message builders and parsers are derived from
//! it.
//! This crate prototypes that for two devices, the IKA RCT digital and the Tricontinent C3000MP, so its shapes are
//! expected to change as more devices arrive.
//!
//! [`kind`] declares a device's kinds of command as an enum that lists its variants, whatever its protocol.
//! [`line`](mod@line) holds what every line device's spec shares: its kinds of command as data, and building, checking
//! and parsing commands and replies from them; [`dt`] does the same for syringe pumps, whose commands chain on a line
//! and whose replies carry a status.
//! Each device module holds only its format, ranges and table.

#![no_std]
#![warn(missing_docs)]

extern crate alloc;

pub mod dt;
pub mod ika;
pub mod kind;
pub mod line;
pub mod tricontinent;
