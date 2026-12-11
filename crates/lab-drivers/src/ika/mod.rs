//! IKA devices, one module per driver.
//!
//! Each driver uses the transport its device speaks; nothing here assumes every IKA device speaks the same one.

#[cfg(feature = "ika-rct-digital")]
pub mod rct_digital;
