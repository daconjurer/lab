//! The one clock of a run: every component that waits, times out or timestamps takes a [`Clock`] as an argument and
//! never reads the system time itself.
//!
//! In production the clock is real ([`Clock::real`]).
//! Under simulation every component (the simulator, drivers, actors and the runner) shares one virtual clock that runs
//! a fixed number of times faster than real time ([`Clock::new`]), so a simulated run keeps production's relative
//! timings: timeouts, pacing, polls, watchdogs and fault durations all scale together.
//!
//! A point in time on the clock is a [`ClockTime`], as an `Instant` is on the system's clock; spans of time, such as
//! timeouts, gaps and fault durations, stay [`Duration`]s.
//! Clippy's `disallowed-methods` (the workspace's `clippy.toml`) keeps every other crate from reading the system time or
//! using tokio's timers directly.

#![warn(missing_docs)]
// The one crate allowed to read the system time and use tokio's timers.
#![allow(clippy::disallowed_methods)]

use std::future::IntoFuture;
use std::ops::{Add, Sub};
use std::time::{Duration, SystemTime};

use tokio::time::Instant;
pub use tokio::time::error::Elapsed;

/// Highest speed.
/// Round trips, scheduling and the OS do not speed up with virtual time, so above this they come too close to the
/// smallest timers that run on it, such as a 1 s client timeout.
pub const MAX_SPEED: f64 = 20.0;

/// Time since a start, running `speed` times faster than real time; the real clock is speed 1.
///
/// A clock is three numbers, so it is `Copy`: pass it to every component of the run.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    /// Real instant of virtual time zero.
    start: Instant,
    /// Wall-clock time at the start, for timestamps.
    start_wall: SystemTime,
    /// Virtual seconds per real second, fixed for the run.
    speed: f64,
}

impl Clock {
    /// Real time, starting now: production's clock.
    pub fn real() -> Self {
        Self {
            start: Instant::now(),
            start_wall: SystemTime::now(),
            speed: 1.0,
        }
    }

    /// Virtual time starting now, `speed` times faster than real time; fails unless the speed is above 0 and at most
    /// [`MAX_SPEED`].
    pub fn new(speed: f64) -> Result<Self, String> {
        // Both comparisons are false for NaN.
        if speed > 0.0 && speed <= MAX_SPEED {
            Ok(Self {
                speed,
                ..Self::real()
            })
        } else {
            Err(format!(
                "speed must be above 0 and at most {MAX_SPEED}, got {speed}"
            ))
        }
    }

    /// A clock in step with another process's, such as the simulator's: it starts now, at the other clock's `timestamp`
    /// and `speed`, as just read from it; fails on a speed [`Clock::new`] refuses.
    ///
    /// Timestamps then agree to within the time the reading took to arrive, multiplied by the speed.
    /// [`ClockTime`]s do not: each clock counts them from its own start, so only timestamps cross processes.
    pub fn anchored(timestamp: SystemTime, speed: f64) -> Result<Self, String> {
        Ok(Self {
            start_wall: timestamp,
            ..Self::new(speed)?
        })
    }

    /// Virtual seconds per real second.
    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// The time now on this clock.
    pub fn now(&self) -> ClockTime {
        self.at(Instant::now())
    }

    /// Wall-clock time now on this clock: the wall-clock time at the start plus the time the clock has run since.
    /// Telemetry and recordings are stamped with it, so a simulated run's timestamps keep its virtual timings.
    pub fn timestamp(&self) -> SystemTime {
        self.start_wall + self.now().since_start()
    }

    /// Waits for `duration` of virtual time.
    pub async fn sleep(&self, duration: Duration) {
        tokio::time::sleep(self.in_real_time(duration)).await;
    }

    /// Waits until `deadline` on this clock; returns at once if it has passed.
    pub async fn sleep_until(&self, deadline: ClockTime) {
        match self
            .start
            .checked_add(self.in_real_time(deadline.since_start()))
        {
            Some(real) => tokio::time::sleep_until(real).await,
            // Past the end of the clock's range: never.
            None => tokio::time::sleep(Duration::MAX).await,
        }
    }

    /// Runs `future` for at most `duration` of virtual time.
    pub async fn timeout<F: IntoFuture>(
        &self,
        duration: Duration,
        future: F,
    ) -> Result<F::Output, Elapsed> {
        tokio::time::timeout(self.in_real_time(duration), future).await
    }

    /// [`Clock::now`] at a given real instant, so tests need no sleeping.
    fn at(&self, real: Instant) -> ClockTime {
        ClockTime(
            real.saturating_duration_since(self.start)
                .mul_f64(self.speed),
        )
    }

    /// How long `virtual_time` lasts in real time; saturates, as tokio treats a huge duration as "never".
    fn in_real_time(&self, virtual_time: Duration) -> Duration {
        Duration::try_from_secs_f64(virtual_time.as_secs_f64() / self.speed)
            .unwrap_or(Duration::MAX)
    }
}

/// A point in time on a run's [`Clock`]: how long the clock had run since its start.
///
/// It is to a `Clock` what an `Instant` is to the system's clock: [`Clock::now`] returns one, [`Clock::sleep_until`]
/// takes one, a time plus a `Duration` is a later time, and the difference of two times is a `Duration`.
/// Arithmetic saturates rather than panics: a time past the clock's range means "never".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ClockTime(Duration);

impl ClockTime {
    /// The clock's start.
    pub const START: Self = Self(Duration::ZERO);

    /// How long the clock had run at this time.
    pub const fn since_start(self) -> Duration {
        self.0
    }

    /// This time plus `duration`, or `None` past the clock's range.
    pub fn checked_add(self, duration: Duration) -> Option<Self> {
        self.0.checked_add(duration).map(Self)
    }
}

impl Add<Duration> for ClockTime {
    type Output = Self;

    /// Saturates at the end of the clock's range.
    fn add(self, duration: Duration) -> Self {
        Self(self.0.saturating_add(duration))
    }
}

impl Sub for ClockTime {
    type Output = Duration;

    /// Zero if `earlier` is in fact later.
    fn sub(self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: Duration = Duration::from_secs(1);
    const START: ClockTime = ClockTime::START;

    fn clock(speed: f64) -> Clock {
        Clock {
            speed,
            ..Clock::real()
        }
    }

    #[test]
    fn scales_real_time_by_the_speed() {
        let clock = clock(20.0);
        assert_eq!(clock.at(clock.start), START);
        assert_eq!(clock.at(clock.start + 2 * SEC), START + 40 * SEC);
        assert_eq!(clock.in_real_time(40 * SEC), 2 * SEC);
    }

    #[test]
    fn fractional_speed_slows_time_down() {
        let clock = clock(0.5);
        assert_eq!(clock.at(clock.start + 4 * SEC), START + 2 * SEC);
        assert_eq!(clock.in_real_time(2 * SEC), 4 * SEC);
    }

    #[test]
    fn the_real_clock_runs_at_speed_one() {
        let clock = Clock::real();
        assert_eq!(clock.speed(), 1.0);
        assert_eq!(clock.at(clock.start + 3 * SEC), START + 3 * SEC);
    }

    #[test]
    fn huge_durations_saturate_instead_of_panicking() {
        assert_eq!(clock(0.5).in_real_time(Duration::MAX), Duration::MAX);
    }

    #[test]
    fn clock_times_add_and_subtract_like_instants() {
        let later = START + 5 * SEC;
        assert_eq!(later.since_start(), 5 * SEC);
        assert_eq!(later - (START + 2 * SEC), 3 * SEC);
        assert_eq!(START - later, Duration::ZERO, "saturates");
        assert_eq!(later + Duration::MAX, START + Duration::MAX, "saturates");
        assert_eq!(later.checked_add(Duration::MAX), None);
        assert!(START < later);
    }

    #[test]
    fn rejects_speeds_outside_zero_to_the_cap() {
        assert!(Clock::new(1.0).is_ok());
        assert!(Clock::new(MAX_SPEED).is_ok());
        for bad in [0.0, -1.0, MAX_SPEED + 1.0, 1e300, f64::NAN, f64::INFINITY] {
            assert!(Clock::new(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn timers_run_on_virtual_time() {
        let clock = Clock::new(20.0).expect("speed 20 is valid");
        let real = Instant::now();
        clock.sleep(10 * SEC).await;
        assert_eq!(Instant::now() - real, SEC / 2);
        clock.sleep_until(START + 30 * SEC).await;
        assert_eq!(clock.now(), START + 30 * SEC);
        clock.sleep_until(START + SEC).await;
        assert_eq!(
            clock.now(),
            START + 30 * SEC,
            "a past deadline returns at once"
        );
        let slow = clock.sleep(5 * SEC);
        assert!(clock.timeout(4 * SEC, slow).await.is_err());
        assert_eq!(clock.timeout(4 * SEC, async { 7 }).await, Ok(7));
    }

    #[tokio::test(start_paused = true)]
    async fn timestamps_follow_virtual_time() {
        let clock = Clock::new(20.0).expect("speed 20 is valid");
        clock.sleep(60 * SEC).await;
        assert_eq!(
            clock
                .timestamp()
                .duration_since(clock.start_wall)
                .expect("the timestamp is after the start"),
            60 * SEC
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_anchored_clock_carries_on_from_the_timestamp_at_its_speed() {
        let timestamp = SystemTime::UNIX_EPOCH + 1000 * SEC;
        let clock = Clock::anchored(timestamp, 20.0).expect("speed 20 is valid");
        assert_eq!(clock.now(), START);
        assert_eq!(clock.timestamp(), timestamp);
        tokio::time::sleep(SEC).await;
        assert_eq!(clock.timestamp(), timestamp + 20 * SEC);
        assert!(Clock::anchored(timestamp, 0.0).is_err());
    }
}
