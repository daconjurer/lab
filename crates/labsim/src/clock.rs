//! Virtual time: wall-clock time scaled by a speed factor that can change while the simulator runs.

use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

/// Virtual time since the simulator started, running `speed` times faster than real time.
#[derive(Debug)]
pub struct Clock(Mutex<Anchor>);

/// The clock's anchor: virtual time is measured from here, and a speed change moves it.
#[derive(Debug, Clone, Copy)]
struct Anchor {
    /// Wall-clock instant of the last speed change (or of the start).
    real: Instant,
    /// Virtual time at `real`.
    virtual_time: Duration,
    /// Virtual seconds per wall-clock second since `real`.
    speed: f64,
}

impl Anchor {
    /// Virtual time at the real instant `real`; an instant before the anchor counts as the anchor itself.
    fn at(&self, real: Instant) -> Duration {
        self.virtual_time
            + real
                .saturating_duration_since(self.real)
                .mul_f64(self.speed)
    }
}

impl Clock {
    /// Starts at virtual time zero; fails unless the speed is above 0 and at most [`MAX_SPEED`].
    pub fn new(speed: f64) -> Result<Self, String> {
        Ok(Self::starting_at(Instant::now(), check_speed(speed)?))
    }

    /// [`Clock::new`] with the start instant given and the speed unchecked, so tests can use exact instants.
    fn starting_at(real: Instant, speed: f64) -> Self {
        Self(Mutex::new(Anchor {
            real,
            virtual_time: Duration::ZERO,
            speed,
        }))
    }

    /// Virtual time since the start.
    pub fn now(&self) -> Duration {
        self.at(Instant::now())
    }

    /// [`Clock::now`] at a given real instant, so tests need no sleeping.
    fn at(&self, real: Instant) -> Duration {
        crate::lock(&self.0).at(real)
    }

    /// Changes the speed from now on, keeping virtual time already passed; fails unless above 0 and at most [`MAX_SPEED`].
    pub fn set_speed(&self, speed: f64) -> Result<(), String> {
        self.set_speed_at(Instant::now(), check_speed(speed)?);
        Ok(())
    }

    /// [`Clock::set_speed`] at a given real instant; the caller has checked the speed.
    fn set_speed_at(&self, real: Instant, speed: f64) {
        let mut anchor = crate::lock(&self.0);
        *anchor = Anchor {
            real,
            virtual_time: anchor.at(real),
            speed,
        };
    }
}

/// Highest speed factor: one virtual day per real second.
/// It also keeps virtual time millions of years away from overflowing a `Duration`, whose arithmetic panics.
pub const MAX_SPEED: f64 = 86_400.0;

fn check_speed(speed: f64) -> Result<f64, String> {
    // Both comparisons are false for NaN.
    if speed > 0.0 && speed <= MAX_SPEED {
        Ok(speed)
    } else {
        Err(format!(
            "speed must be above 0 and at most {MAX_SPEED}, got {speed}"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: Duration = Duration::from_secs(1);

    #[test]
    fn scales_real_time_by_the_speed() {
        let start = Instant::now();
        let clock = Clock::starting_at(start, 60.0);
        assert_eq!(clock.at(start), Duration::ZERO);
        assert_eq!(clock.at(start + 2 * SEC), 120 * SEC);
    }

    #[test]
    fn speed_change_keeps_the_time_already_passed() {
        let start = Instant::now();
        let clock = Clock::starting_at(start, 10.0);
        clock.set_speed_at(start + 3 * SEC, 2.0);
        assert_eq!(clock.at(start + 3 * SEC), 30 * SEC);
        assert_eq!(clock.at(start + 5 * SEC), 34 * SEC);
    }

    #[test]
    fn fractional_speed_slows_time_down() {
        let start = Instant::now();
        let clock = Clock::starting_at(start, 0.5);
        assert_eq!(clock.at(start + 4 * SEC), 2 * SEC);
    }

    #[test]
    fn rejects_speeds_outside_zero_to_one_day_per_second() {
        assert_eq!(check_speed(60.0), Ok(60.0));
        assert_eq!(check_speed(MAX_SPEED), Ok(MAX_SPEED));
        for bad in [0.0, -1.0, MAX_SPEED + 1.0, 1e300, f64::NAN, f64::INFINITY] {
            assert!(check_speed(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_poisoned_lock_still_tells_the_time() {
        let start = Instant::now();
        let clock = Clock::starting_at(start, 2.0);
        let _ = std::panic::catch_unwind(|| {
            let _anchor = clock.0.lock();
            panic!("poisoning the clock's lock on purpose");
        });
        assert!(clock.0.is_poisoned());
        assert_eq!(clock.at(start + SEC), 2 * SEC);
        clock.set_speed_at(start + SEC, 4.0);
        assert_eq!(clock.at(start + 2 * SEC), 6 * SEC);
    }
}
