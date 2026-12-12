//! What each kind of transport is, as data: the definitions a device's spec is written in, with no behaviour.
//!
//! - [`line`](mod@line): line-based ASCII, one command and reply line at a time, such as NAMUR.
//!
//! What a transport does (connections, framing, timeouts, errors) lives in `lab-transport`, which reads these
//! definitions; devices' specs, in `lab-device-specs`, are written in them.
//! The crate is `no_std` and has no dependencies, so it cannot do input/output.

#![no_std]
#![warn(missing_docs)]

extern crate alloc;

pub mod line;
