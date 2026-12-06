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
    fn at(&self, real: Instant) -> Duration {
        self.virtual_time
            + real
                .saturating_duration_since(self.real)
                .mul_f64(self.speed)
    }
}

impl Clock {
    /// Starts at virtual time zero. The speed must pass [`check_speed`].
    pub fn new(speed: f64) -> Self {
        Self::starting_at(Instant::now(), speed)
    }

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

    fn at(&self, real: Instant) -> Duration {
        self.0.lock().unwrap().at(real)
    }

    /// Changes the speed from now on; virtual time already passed is kept.
    pub fn set_speed(&self, speed: f64) {
        self.set_speed_at(Instant::now(), speed);
    }

    fn set_speed_at(&self, real: Instant, speed: f64) {
        let mut state = self.0.lock().unwrap();
        *state = Anchor {
            real,
            virtual_time: state.at(real),
            speed,
        };
    }
}

/// A speed factor must be a positive, finite number.
pub fn check_speed(speed: f64) -> Result<f64, String> {
    if speed.is_finite() && speed > 0.0 {
        Ok(speed)
    } else {
        Err(format!("speed must be a positive number, got {speed}"))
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
    fn rejects_speeds_that_are_not_positive_and_finite() {
        assert_eq!(check_speed(60.0), Ok(60.0));
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(check_speed(bad).is_err(), "{bad}");
        }
    }
}
