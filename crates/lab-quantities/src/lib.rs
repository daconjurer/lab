//! The quantities a lab deals with, one strong type each, and the limits they are checked against.
//!
//! Each type is a quantity in its own right ([`Temperature`], [`RotationalSpeed`], [`Time`]), built from a
//! number in a named unit and read back in one, so a temperature can never be passed where a speed is expected, and a
//! value is never a bare number whose unit is a convention.
//! A type holds only what the quantity is: its constructors refuse anything else (NaN, infinities, a negative volume,
//! a temperature below absolute zero) with an [`InvalidQuantity`].
//! What a device accepts is a [`Limits`] the device reports, and what is safe in a given run is the domain safety
//! layer's, over many devices and the run's context: neither belongs to the type, which cannot know which device or
//! run it will meet.
//!
//! Dimensions and conversions are [`uom`]'s, kept private, so if the values move elsewhere only this crate changes.
//! A value shows in the unit the lab uses for it ("80 °C", "600 rpm", "20 s").
//!
//! The set holds what today's capabilities need, and this is where it grows: a type joins when a capability, recipe
//! parsing or the domain safety layer needs it.
//! The next ones expected are pressure, volume, volume rate, mass and amount of substance for the next devices, and a
//! temperature difference with checked arithmetic (a temperature minus a temperature, a rate over a time) for the
//! safety layer, each over its `uom` quantity, so only arithmetic that means something compiles.

#![warn(missing_docs)]

use std::fmt;
use std::time::Duration;

use uom::si::f64 as si;
use uom::si::{angular_velocity, thermodynamic_temperature, time};

/// What every quantity type is: a value that compares, shows with its unit, and is cheap to copy and share.
///
/// [`Limits`] and [`OutOfRange`] are generic over it, so a new quantity needs nothing else changed.
pub trait Quantity: Copy + PartialOrd + fmt::Debug + fmt::Display + Send + Sync + 'static {}

/// A number that is not a value of the quantity, such as a negative volume or NaN.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InvalidQuantity {
    /// The quantity, as "volume".
    pub quantity: &'static str,
    /// The number given.
    pub value: f64,
    /// The unit it was given in.
    pub unit: &'static str,
}

impl fmt::Display for InvalidQuantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} is not a valid {}",
            self.value, self.unit, self.quantity
        )
    }
}

impl std::error::Error for InvalidQuantity {}

/// Writes `value` to at most six decimals, without trailing zeros, then the unit's symbol: conversions through SI
/// base units leave noise in the last digits (80 °C reads back as 80.00000000000006).
fn write_value(f: &mut fmt::Formatter<'_>, value: f64, symbol: &str) -> fmt::Result {
    let text = format!("{value:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let text = if text == "-0" { "0" } else { text };
    write!(f, "{text} {symbol}")
}

/// Declares a quantity type over a `uom` quantity: its constructor and accessor in the lab's unit, its lowest valid
/// value in that unit (`None` for any finite value), and how it shows.
macro_rules! quantity {
    (
        $(#[$doc:meta])*
        $name:ident($inner:ident), $what:literal,
        $(#[$ctor_doc:meta])*
        $ctor:ident / $get:ident in $unit:path, $symbol:literal, lowest $lowest:expr
    ) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, PartialOrd)]
        pub struct $name(si::$inner);

        impl $name {
            $(#[$ctor_doc])*
            #[doc = concat!("Fails for NaN, infinities and anything below the lowest valid ", $what, ".")]
            pub fn $ctor(value: f64) -> Result<Self, InvalidQuantity> {
                let lowest: Option<f64> = $lowest;
                if value.is_finite() && lowest.is_none_or(|lowest| value >= lowest) {
                    Ok(Self(si::$inner::new::<$unit>(value)))
                } else {
                    Err(InvalidQuantity {
                        quantity: $what,
                        value,
                        unit: $symbol,
                    })
                }
            }

            #[doc = concat!("The ", $what, " in ", $symbol, ".")]
            pub fn $get(&self) -> f64 {
                self.0.get::<$unit>()
            }
        }

        impl Quantity for $name {}

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_value(f, self.$get(), $symbol)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), self)
            }
        }
    };
}

quantity! {
    /// A temperature, absolute: what a thermometer reads.
    Temperature(ThermodynamicTemperature), "temperature",
    /// A temperature in degrees Celsius.
    from_celsius / as_celsius in thermodynamic_temperature::degree_celsius, "°C", lowest Some(-273.15)
}

quantity! {
    /// How fast something turns, as a stirrer; never negative, so a direction, where a device has one, is separate.
    RotationalSpeed(AngularVelocity), "rotational speed",
    /// A rotational speed in revolutions per minute.
    from_rpm / as_rpm in angular_velocity::revolution_per_minute, "rpm", lowest Some(0.0)
}

quantity! {
    /// A span of time, as a hold or a timeout; converts to and from [`Duration`], the clock's type.
    Time(Time), "time",
    /// A time in seconds.
    from_seconds / as_seconds in time::second, "s", lowest Some(0.0)
}

impl Temperature {
    /// The temperature in kelvins.
    pub fn as_kelvin(&self) -> f64 {
        self.0.get::<thermodynamic_temperature::kelvin>()
    }

    /// The temperature in degrees Fahrenheit.
    pub fn as_fahrenheit(&self) -> f64 {
        self.0.get::<thermodynamic_temperature::degree_fahrenheit>()
    }
}

impl From<Duration> for Time {
    /// The same span as a time; it cannot fail, since a [`Duration`] is always finite and never negative.
    fn from(duration: Duration) -> Self {
        Self(si::Time::new::<time::second>(duration.as_secs_f64()))
    }
}

impl TryFrom<Time> for Duration {
    type Error = std::time::TryFromFloatSecsError;

    /// Fails only for a time too long for a [`Duration`].
    fn try_from(time: Time) -> Result<Self, Self::Error> {
        Duration::try_from_secs_f64(time.as_seconds())
    }
}

/// The values a device accepts, both ends included.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits<Q> {
    /// The lowest value accepted.
    pub min: Q,
    /// The highest value accepted.
    pub max: Q,
}

impl<Q: Quantity> Limits<Q> {
    /// Whether `value` is within the limits.
    pub fn contains(&self, value: Q) -> bool {
        self.min <= value && value <= self.max
    }

    /// `value` if it is within the limits, otherwise [`OutOfRange`].
    pub fn check(&self, value: Q) -> Result<Q, OutOfRange<Q>> {
        if self.contains(value) {
            Ok(value)
        } else {
            Err(OutOfRange {
                value,
                limits: *self,
            })
        }
    }
}

/// A value outside the [`Limits`] it was checked against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutOfRange<Q> {
    /// The value given.
    pub value: Q,
    /// The limits it is outside.
    pub limits: Limits<Q>,
}

impl<Q: Quantity> fmt::Display for OutOfRange<Q> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} is outside {} to {}",
            self.value, self.limits.min, self.limits.max
        )
    }
}

impl<Q: Quantity> std::error::Error for OutOfRange<Q> {}

#[cfg(test)]
mod tests {
    use super::*;

    fn celsius(value: f64) -> Temperature {
        Temperature::from_celsius(value).expect("a valid temperature")
    }

    #[test]
    fn constructors_refuse_what_the_quantity_is_not() {
        assert!(Temperature::from_celsius(-273.15).is_ok());
        assert_eq!(
            Temperature::from_celsius(-273.2),
            Err(InvalidQuantity {
                quantity: "temperature",
                value: -273.2,
                unit: "°C",
            })
        );
        assert!(RotationalSpeed::from_rpm(0.0).is_ok());
        assert!(RotationalSpeed::from_rpm(-1.0).is_err());
        assert!(Time::from_seconds(-0.1).is_err());
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(Temperature::from_celsius(value).is_err());
            assert!(RotationalSpeed::from_rpm(value).is_err());
            assert!(Time::from_seconds(value).is_err());
        }
    }

    #[test]
    fn values_show_in_the_labs_units_without_conversion_noise() {
        let shown = |value: &dyn fmt::Display| value.to_string();
        assert_eq!(shown(&celsius(80.0)), "80 °C");
        assert_eq!(shown(&celsius(0.0)), "0 °C");
        assert_eq!(
            shown(&RotationalSpeed::from_rpm(600.0).expect("a speed")),
            "600 rpm"
        );
        assert_eq!(shown(&Time::from_seconds(2.5).expect("a time")), "2.5 s");
        assert_eq!(format!("{:?}", celsius(80.0)), "Temperature(80 °C)");
        assert!((celsius(80.0).as_kelvin() - 353.15).abs() < 1e-9);
        assert!((celsius(100.0).as_fahrenheit() - 212.0).abs() < 1e-9);
        assert!((celsius(-40.0).as_fahrenheit() + 40.0).abs() < 1e-9);
    }

    #[test]
    fn time_converts_to_and_from_a_duration() {
        let time = Time::from(Duration::from_millis(1500));
        assert_eq!(time.as_seconds(), 1.5);
        assert_eq!(Duration::try_from(time), Ok(Duration::from_millis(1500)));
    }

    #[test]
    fn limits_check_both_ends_and_say_why_a_value_is_out() {
        let limits = Limits {
            min: celsius(0.0),
            max: celsius(310.0),
        };
        assert_eq!(limits.check(celsius(310.0)), Ok(celsius(310.0)));
        let error = limits
            .check(celsius(-1.0))
            .expect_err("-1 °C is below 0 °C");
        assert_eq!(error.to_string(), "-1 °C is outside 0 °C to 310 °C");
    }
}
