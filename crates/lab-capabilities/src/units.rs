//! Values with their units, and the limits a device accepts them within.

use std::fmt;
use std::time::Duration;

/// A temperature in degrees Celsius.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Celsius(pub f64);

/// A rotational speed in revolutions per minute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rpm(pub u32);

impl fmt::Display for Celsius {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} °C", self.0)
    }
}

impl fmt::Display for Rpm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} rpm", self.0)
    }
}

/// Any value a capability takes, with its unit: what an [`OutOfRange`] error carries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Quantity {
    /// A temperature.
    Temperature(Celsius),
    /// A rotational speed.
    Speed(Rpm),
    /// A span of time, such as a watchdog timeout.
    Duration(Duration),
}

impl From<Celsius> for Quantity {
    fn from(value: Celsius) -> Self {
        Self::Temperature(value)
    }
}

impl From<Rpm> for Quantity {
    fn from(value: Rpm) -> Self {
        Self::Speed(value)
    }
}

impl From<Duration> for Quantity {
    fn from(value: Duration) -> Self {
        Self::Duration(value)
    }
}

impl fmt::Display for Quantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Temperature(value) => value.fmt(f),
            Self::Speed(value) => value.fmt(f),
            Self::Duration(value) => write!(f, "{} s", value.as_secs_f64()),
        }
    }
}

/// A value outside the [`Limits`] it was checked against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutOfRange {
    /// The value given.
    pub value: Quantity,
    /// The lowest value accepted.
    pub min: Quantity,
    /// The highest value accepted.
    pub max: Quantity,
}

impl fmt::Display for OutOfRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} is outside {} to {}", self.value, self.min, self.max)
    }
}

impl std::error::Error for OutOfRange {}

/// The values a device accepts, both ends included.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits<T> {
    /// The lowest value accepted.
    pub min: T,
    /// The highest value accepted.
    pub max: T,
}

impl<T: PartialOrd + Copy + Into<Quantity>> Limits<T> {
    /// Whether `value` is within the limits; never for a value that does not compare, such as a NaN temperature.
    pub fn contains(&self, value: T) -> bool {
        self.min <= value && value <= self.max
    }

    /// `value` if it is within the limits, otherwise [`OutOfRange`]: what a capability implementation calls before
    /// anything reaches its device.
    pub fn check(&self, value: T) -> Result<T, OutOfRange> {
        if self.contains(value) {
            Ok(value)
        } else {
            Err(OutOfRange {
                value: value.into(),
                min: self.min.into(),
                max: self.max.into(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOTPLATE: Limits<Celsius> = Limits {
        min: Celsius(0.0),
        max: Celsius(310.0),
    };

    #[test]
    fn check_accepts_both_ends_and_rejects_just_outside() {
        assert_eq!(HOTPLATE.check(Celsius(0.0)), Ok(Celsius(0.0)));
        assert_eq!(HOTPLATE.check(Celsius(310.0)), Ok(Celsius(310.0)));
        assert_eq!(
            HOTPLATE.check(Celsius(310.5)),
            Err(OutOfRange {
                value: Quantity::Temperature(Celsius(310.5)),
                min: Quantity::Temperature(Celsius(0.0)),
                max: Quantity::Temperature(Celsius(310.0)),
            })
        );
        assert!(!HOTPLATE.contains(Celsius(-0.1)));
    }

    #[test]
    fn nan_is_never_within_limits() {
        assert!(!HOTPLATE.contains(Celsius(f64::NAN)));
    }

    #[test]
    fn out_of_range_says_the_value_and_limits_with_units() {
        let limits = Limits {
            min: Duration::from_secs(20),
            max: Duration::from_secs(1500),
        };
        let error = limits
            .check(Duration::from_secs(10))
            .expect_err("10 s is below the watchdog's 20 s");
        assert_eq!(error.to_string(), "10 s is outside 20 s to 1500 s");
    }
}
