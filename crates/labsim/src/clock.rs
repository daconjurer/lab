//! Virtual time: real time scaled by a speed factor that is fixed for the whole run.

use std::time::Duration;

use tokio::time::Instant;

/// Highest speed factor.
/// Round trips, scheduling and the OS do not speed up with virtual time, so above this they come too close to the
/// timeouts that clients set on it.
pub const MAX_SPEED: f64 = 20.0;

/// Virtual time since the simulator started, running `speed` times faster than real time.
#[derive(Debug)]
pub struct Clock {
    /// Real instant of virtual time zero.
    start: Instant,
    /// Virtual seconds per real second, fixed for the run.
    speed: f64,
}

impl Clock {
    /// Starts at virtual time zero; fails unless the speed is above 0 and at most [`MAX_SPEED`].
    pub fn new(speed: f64) -> Result<Self, String> {
        // Both comparisons are false for NaN.
        if speed > 0.0 && speed <= MAX_SPEED {
            Ok(Self {
                start: Instant::now(),
                speed,
            })
        } else {
            Err(format!(
                "speed must be above 0 and at most {MAX_SPEED}, got {speed}"
            ))
        }
    }

    /// Virtual time since the start.
    pub fn now(&self) -> Duration {
        self.at(Instant::now())
    }

    /// [`Clock::now`] at a given real instant, so tests need no sleeping.
    fn at(&self, real: Instant) -> Duration {
        real.saturating_duration_since(self.start)
            .mul_f64(self.speed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: Duration = Duration::from_secs(1);

    #[test]
    fn scales_real_time_by_the_speed() {
        let start = Instant::now();
        let clock = Clock { start, speed: 20.0 };
        assert_eq!(clock.at(start), Duration::ZERO);
        assert_eq!(clock.at(start + 2 * SEC), 40 * SEC);
    }

    #[test]
    fn fractional_speed_slows_time_down() {
        let start = Instant::now();
        let clock = Clock { start, speed: 0.5 };
        assert_eq!(clock.at(start + 4 * SEC), 2 * SEC);
    }

    #[test]
    fn rejects_speeds_outside_zero_to_the_cap() {
        assert!(Clock::new(1.0).is_ok());
        assert!(Clock::new(MAX_SPEED).is_ok());
        for bad in [0.0, -1.0, MAX_SPEED + 1.0, 1e300, f64::NAN, f64::INFINITY] {
            assert!(Clock::new(bad).is_err(), "{bad}");
        }
    }
}
