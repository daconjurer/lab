//! The quantities a lab deals with, one strong type each, and the limits they are checked against.
//!
//! Each type is a quantity in its own right ([`Temperature`], [`RotationalSpeed`], [`Time`], [`Volume`],
//! [`FlowRate`]), built from a number in a named unit and read back in one, so a temperature can never be passed where a speed is expected, and a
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
//! The next ones expected are pressure, mass and amount of substance for the next devices, and a temperature difference with checked arithmetic (a temperature minus a temperature, a rate over a time) for the
//! safety layer, each over its `uom` quantity, so only arithmetic that means something compiles.

#![warn(missing_docs)]

// `uom::unit!` calls other macros of `uom` by their bare names.
#[macro_use]
extern crate uom;

use std::fmt;
use std::time::Duration;

use uom::si::f64 as si;
use uom::si::{angular_velocity, thermodynamic_temperature, time, volume};

unit! {
    system: uom::si;
    quantity: uom::si::volume_rate;

    /// Milliliters per minute, which `uom` lacks, defined by its value in m³/s.
    @milliliter_per_minute: 1.0_E-6 / 6.0_E1; "mL/min", "milliliter per minute", "milliliters per minute";
}

/// What every quantity type is: a value that compares, shows with its unit, and is cheap to copy and share.
///
/// [`Limits`] and its errors are generic over it, so a new quantity needs nothing else changed.
/// Only this crate's types implement it.
pub trait Quantity:
    Copy + PartialOrd + fmt::Debug + fmt::Display + Send + Sync + 'static + sealed::InLabUnit
{
}

mod sealed {
    /// The value in the unit the quantity shows in (°C, rpm, s): what [`Limits`](super::Limits) counts steps in.
    pub trait InLabUnit {
        fn in_lab_unit(&self) -> f64;
    }
}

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

/// `value` rounded to nine decimals, which drops the error a conversion through SI base units leaves in its last digits
/// (1500 rpm reads back as 1500.0000000000002), so a value made in the lab's unit reads back as itself and makes the
/// same quantity again; nine decimals is far finer than any instrument resolves.
/// A value too large for nine decimals in an `f64`, past about 9 million, is returned as it is.
/// Rounding a rounded value again changes nothing below 2^22 (4,194,304); above it an `f64` is too coarse for nine
/// decimals, and each call may move the value by 1e-9.
fn round_to_nine_decimals(value: f64) -> f64 {
    const SCALE: f64 = 1e9;
    let scaled = value * SCALE;
    if scaled.abs() < 2f64.powi(f64::MANTISSA_DIGITS as i32) {
        scaled.round() / SCALE
    } else {
        value
    }
}

/// Writes `value` to at most six decimals, without trailing zeros, then the unit's symbol, as people write a value.
fn write_value(f: &mut fmt::Formatter<'_>, value: f64, symbol: &str) -> fmt::Result {
    let text = format!("{value:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let text = if text == "-0" { "0" } else { text };
    write!(f, "{text} {symbol}")
}

/// Declares a quantity type over a `uom` quantity: its constructors and accessor in the lab's unit, its lowest valid
/// value in that unit (`None` for any finite value), and how it shows.
/// The whole-unit constructor takes a `u16`, which cannot fail because the lowest valid value is at most zero; the
/// build fails for a quantity where it is not.
macro_rules! quantity {
    (
        $(#[$doc:meta])*
        $name:ident($inner:ident), $what:literal,
        $(#[$ctor_doc:meta])*
        $ctor:ident, $whole:ident / $get:ident in $unit:path, $symbol:literal, lowest $lowest:expr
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

            #[doc = concat!("A whole number of ", $symbol, ", which is always a valid ", $what, ".")]
            pub fn $whole(value: u16) -> Self {
                const {
                    assert!(
                        match $lowest {
                            Some(lowest) => lowest <= 0.0,
                            None => true,
                        },
                        concat!("a ", $what, " can be below its lowest valid value from a u16"),
                    )
                };
                Self(si::$inner::new::<$unit>(f64::from(value)))
            }

            #[doc = concat!("The ", $what, " in ", $symbol, ".")]
            pub fn $get(&self) -> f64 {
                round_to_nine_decimals(self.0.get::<$unit>())
            }
        }

        impl Quantity for $name {}

        impl sealed::InLabUnit for $name {
            fn in_lab_unit(&self) -> f64 {
                self.$get()
            }
        }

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
    from_celsius, from_whole_celsius / as_celsius in thermodynamic_temperature::degree_celsius, "°C", lowest Some(-273.15)
}

quantity! {
    /// How fast something turns, as a stirrer; never negative, so a direction, where a device has one, is separate.
    RotationalSpeed(AngularVelocity), "rotational speed",
    /// A rotational speed in revolutions per minute.
    from_rpm, from_whole_rpm / as_rpm in angular_velocity::revolution_per_minute, "rpm", lowest Some(0.0)
}

quantity! {
    /// A span of time, as a hold or a timeout; converts to and from [`Duration`], the clock's type.
    Time(Time), "time",
    /// A time in seconds.
    from_seconds, from_whole_seconds / as_seconds in time::second, "s", lowest Some(0.0)
}

quantity! {
    /// A volume of liquid, as a syringe holds.
    Volume(Volume), "volume",
    /// A volume in millilitres.
    from_milliliters, from_whole_milliliters / as_milliliters in volume::milliliter, "mL", lowest Some(0.0)
}

quantity! {
    /// How fast a volume moves, as a pump's; never negative, so a direction, in or out, is separate.
    FlowRate(VolumeRate), "flow rate",
    /// A flow rate in millilitres per minute.
    from_milliliters_per_minute, from_whole_milliliters_per_minute / as_milliliters_per_minute in milliliter_per_minute, "mL/min", lowest Some(0.0)
}

impl Temperature {
    /// Standard ambient temperature, 25 °C (298.15 K), as IUPAC defines it for standard ambient temperature and
    /// pressure (SATP).
    /// A device that can only heat cannot hold anything below the room, so a heater's lowest target is this.
    pub const STANDARD_AMBIENT: Self = Self(si::ThermodynamicTemperature {
        dimension: std::marker::PhantomData,
        units: std::marker::PhantomData,
        value: 298.15,
    });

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

/// The values a device accepts: `min` to `max`, both ends included, and, when it has one, only whole numbers of
/// `step` from `min`.
///
/// A step is counted in the unit the quantity shows in, so a temperature's step of 1 °C is a step of 1 K; it is a
/// `Q` until the crate has interval types (a temperature difference), and only its size in that unit matters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits<Q> {
    /// The lowest value accepted.
    pub min: Q,
    /// The highest value accepted.
    pub max: Q,
    /// The resolution a device sets values to, if it has one, as 1 °C for a device that takes whole degrees.
    pub step: Option<Q>,
}

/// How far, as a fraction of the step count, a value may be from a whole number of steps and still be on one: counting
/// steps divides one `f64` by another, which can leave an error in the last digits.
const STEP_TOLERANCE: f64 = 1e-9;

impl<Q: Quantity> Limits<Q> {
    /// Whether `value` is within the limits, on a step if they have one.
    pub fn contains(&self, value: Q) -> bool {
        self.check(value).is_ok()
    }

    /// `value` if the limits accept it; otherwise why not, [`OutOfRange`] before [`OffStep`].
    pub fn check(&self, value: Q) -> Result<Q, LimitError<Q>> {
        if !(self.min <= value && value <= self.max) {
            return Err(LimitError::OutOfRange(OutOfRange {
                value,
                limits: *self,
            }));
        }
        if let Some(step) = self.step {
            let steps = (value.in_lab_unit() - self.min.in_lab_unit()) / step.in_lab_unit();
            if (steps - steps.round()).abs() > STEP_TOLERANCE * steps.abs().max(1.0) {
                return Err(LimitError::OffStep(OffStep {
                    value,
                    limits: *self,
                    step,
                }));
            }
        }
        Ok(value)
    }
}

impl<Q: Quantity> fmt::Display for Limits<Q> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} to {}", self.min, self.max)?;
        match self.step {
            Some(step) => write!(f, " in steps of {step}"),
            None => Ok(()),
        }
    }
}

/// Why [`Limits`] refused a value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LimitError<Q> {
    /// Below the lowest or above the highest value.
    OutOfRange(OutOfRange<Q>),
    /// Within the range, but not on a step.
    OffStep(OffStep<Q>),
}

impl<Q: Quantity> fmt::Display for LimitError<Q> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange(e) => e.fmt(f),
            Self::OffStep(e) => e.fmt(f),
        }
    }
}

impl<Q: Quantity> std::error::Error for LimitError<Q> {}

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

/// A value within its [`Limits`], but not a whole number of steps from the lowest value, as 80.5 °C for a device that
/// takes whole degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OffStep<Q> {
    /// The value given.
    pub value: Q,
    /// The limits it was checked against.
    pub limits: Limits<Q>,
    /// The step it is not on.
    pub step: Q,
}

impl<Q: Quantity> fmt::Display for OffStep<Q> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} is not a whole number of {} steps from {}",
            self.value, self.step, self.limits.min
        )
    }
}

impl<Q: Quantity> std::error::Error for OffStep<Q> {}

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
        assert!(Volume::from_milliliters(-0.1).is_err());
        assert!(FlowRate::from_milliliters_per_minute(-0.1).is_err());
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(Temperature::from_celsius(value).is_err());
            assert!(RotationalSpeed::from_rpm(value).is_err());
            assert!(Time::from_seconds(value).is_err());
        }
    }

    #[test]
    fn values_show_in_the_labs_units_without_conversion_error() {
        let shown = |value: &dyn fmt::Display| value.to_string();
        assert_eq!(shown(&celsius(80.0)), "80 °C");
        assert_eq!(shown(&celsius(0.0)), "0 °C");
        assert_eq!(
            shown(&RotationalSpeed::from_rpm(600.0).expect("a speed")),
            "600 rpm"
        );
        assert_eq!(shown(&Time::from_seconds(2.5).expect("a time")), "2.5 s");
        assert_eq!(format!("{:?}", celsius(80.0)), "Temperature(80 °C)");
        let volume = Volume::from_milliliters(0.25).expect("a volume");
        assert_eq!(shown(&volume), "0.25 mL");
        // 1.5 mL/s, which only the conversion through SI base units makes inexact.
        let rate = FlowRate::from_milliliters_per_minute(90.0).expect("a flow rate");
        assert_eq!(shown(&rate), "90 mL/min");
        assert!((rate.0.value - 1.5e-6).abs() < 1e-18);
        assert!((celsius(80.0).as_kelvin() - 353.15).abs() < 1e-9);
        assert!((celsius(100.0).as_fahrenheit() - 212.0).abs() < 1e-9);
        assert!((celsius(-40.0).as_fahrenheit() + 40.0).abs() < 1e-9);
    }

    #[test]
    fn a_value_in_the_labs_unit_reads_back_as_itself() {
        for whole in 0..=u16::MAX {
            let value = f64::from(whole);
            let speed = RotationalSpeed::from_whole_rpm(whole);
            assert_eq!(speed.as_rpm(), value);
            assert_eq!(RotationalSpeed::from_rpm(speed.as_rpm()), Ok(speed));
            let temperature = Temperature::from_whole_celsius(whole);
            assert_eq!(temperature.as_celsius(), value);
            assert_eq!(Time::from_whole_seconds(whole).as_seconds(), value);
        }
        assert_eq!(celsius(-273.15).as_celsius(), -273.15);
        assert_eq!(celsius(0.1).as_celsius(), 0.1);
        assert_eq!(
            RotationalSpeed::from_rpm(1e7).expect("a speed").as_rpm(),
            1e7
        );
    }

    #[test]
    fn rounding_a_rounded_value_again_changes_nothing() {
        // An irregular step, so the values carry many different decimals, up to just below 2^22.
        const STEP: f64 = 4.194_303_123_456_789;
        for i in 0..=1_000_000_u32 {
            for value in [f64::from(i) * STEP, -f64::from(i) * STEP] {
                let rounded = round_to_nine_decimals(value);
                assert_eq!(round_to_nine_decimals(rounded), rounded, "from {value}");
            }
        }
    }

    #[test]
    fn time_converts_to_and_from_a_duration() {
        let time = Time::from(Duration::from_millis(1500));
        assert_eq!(time.as_seconds(), 1.5);
        assert_eq!(Duration::try_from(time), Ok(Duration::from_millis(1500)));
    }

    #[test]
    fn standard_ambient_is_25_celsius() {
        assert!((Temperature::STANDARD_AMBIENT.as_kelvin() - 298.15).abs() < 1e-12);
        assert_eq!(Temperature::STANDARD_AMBIENT.to_string(), "25 °C");
    }

    #[test]
    fn limits_check_both_ends_and_say_why_a_value_is_out() {
        let limits = Limits {
            min: celsius(0.0),
            max: celsius(310.0),
            step: None,
        };
        assert_eq!(limits.check(celsius(310.0)), Ok(celsius(310.0)));
        assert_eq!(limits.check(celsius(80.5)), Ok(celsius(80.5)));
        let error = limits
            .check(celsius(-1.0))
            .expect_err("-1 °C is below 0 °C");
        assert!(matches!(error, LimitError::OutOfRange(_)));
        assert_eq!(error.to_string(), "-1 °C is outside 0 °C to 310 °C");
        assert_eq!(limits.to_string(), "0 °C to 310 °C");
    }

    #[test]
    fn a_step_counts_from_the_lowest_value_in_the_labs_unit() {
        let limits = Limits {
            min: Temperature::STANDARD_AMBIENT,
            max: celsius(310.0),
            step: Some(celsius(1.0)),
        };
        assert_eq!(limits.to_string(), "25 °C to 310 °C in steps of 1 °C");
        // Every whole degree survives the round trip through kelvins.
        for degrees in 25..=310 {
            let value = celsius(f64::from(degrees));
            assert_eq!(limits.check(value), Ok(value), "{value}");
        }
        let error = limits
            .check(celsius(80.5))
            .expect_err("80.5 °C is off the step");
        assert!(matches!(error, LimitError::OffStep(_)));
        assert_eq!(
            error.to_string(),
            "80.5 °C is not a whole number of 1 °C steps from 25 °C"
        );
        // Out of range wins over off the step.
        let error = limits.check(celsius(24.5)).expect_err("24.5 °C is out");
        assert!(matches!(error, LimitError::OutOfRange(_)));

        let speeds = Limits {
            min: RotationalSpeed::from_rpm(50.0).expect("a speed"),
            max: RotationalSpeed::from_rpm(1500.0).expect("a speed"),
            step: Some(RotationalSpeed::from_rpm(10.0).expect("a speed")),
        };
        assert!(speeds.contains(RotationalSpeed::from_rpm(60.0).expect("a speed")));
        assert!(!speeds.contains(RotationalSpeed::from_rpm(55.0).expect("a speed")));
    }
}
