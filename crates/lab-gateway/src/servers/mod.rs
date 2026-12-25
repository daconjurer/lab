//! The servers a gateway runs, one module per protocol, each behind a Cargo feature of the same name, as drivers are in
//! `lab-drivers`: a cell's gateway is built with only the protocols it serves.

#[cfg(feature = "cell-api")]
pub mod cell_api;
