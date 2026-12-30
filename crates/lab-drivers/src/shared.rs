//! What drivers have in common between their devices' plain numbers and the lab's capabilities, whatever the vendor.

use lab_capabilities::CapabilityError;
use lab_quantities::InvalidQuantity;

/// A reading from the device as a quantity; a number the quantity refuses, such as a speed below zero, is the device
/// saying something impossible.
pub(crate) fn reading<Q>(
    value: f64,
    quantity: fn(f64) -> Result<Q, InvalidQuantity>,
) -> Result<Q, CapabilityError> {
    quantity(value).map_err(|e| CapabilityError::Device(format!("an impossible reading: {e}")))
}

#[cfg(test)]
mod tests {
    use lab_quantities::{RotationalSpeed, Temperature};

    use super::*;

    #[test]
    fn impossible_readings_are_device_errors() {
        assert_eq!(
            reading(80.0, Temperature::from_celsius).expect("a temperature"),
            Temperature::from_celsius(80.0).expect("a temperature")
        );
        let error = reading(-5.0, RotationalSpeed::from_rpm).expect_err("a negative speed");
        assert!(
            matches!(&error, CapabilityError::Device(why) if why == "an impossible reading: -5 rpm is not a valid rotational speed"),
            "{error:?}"
        );
    }
}
