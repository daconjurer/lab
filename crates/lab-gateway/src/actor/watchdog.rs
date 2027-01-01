//! [`Watchdog`], what the actor knows of its device's comms watchdog: how to arm it, and when to do so next.

use std::pin::Pin;
use std::time::Duration;

use lab_capabilities::{CapabilityError, CommsWatchdog, WatchdogSettings};
use lab_clock::{Clock, ClockTime};
use lab_quantities::Time;

/// [`CommsWatchdog::arm`] of the driver `D`, kept as a value so that the actor can run drivers that do not have it.
type Arm<D> = for<'a> fn(
    &'a mut D,
    Time,
) -> Pin<Box<dyn Future<Output = Result<(), CapabilityError>> + Send + 'a>>;

/// The comms watchdog of a device whose driver is `D`: the settings the actor arms it with, and when it is due next.
///
/// It holds no connection: the actor arms it and says how that went, and it says when the next arming is due.
pub struct Watchdog<D> {
    settings: WatchdogSettings,
    arm: Arm<D>,
    /// `None` until it was armed once.
    due: Option<ClockTime>,
}

impl<D> Watchdog<D> {
    /// The watchdog of a device whose driver has one, so no other driver can be given one.
    /// `settings` must be made from the driver's [`CommsWatchdogLimits`](lab_capabilities::CommsWatchdogLimits).
    pub fn new(settings: WatchdogSettings) -> Self
    where
        D: CommsWatchdog,
    {
        Self {
            settings,
            arm: |driver, timeout| Box::pin(driver.arm(timeout)),
            due: None,
        }
    }

    /// Arms the device's watchdog for the settings' timeout.
    pub(super) async fn arm(&self, driver: &mut D) -> Result<(), CapabilityError> {
        (self.arm)(driver, self.settings.timeout()).await
    }

    /// Waits until it must be armed again: at once if it never was.
    pub(super) async fn refresh_due(&self, clock: Clock) {
        if let Some(due) = self.due {
            clock.sleep_until(due).await;
        }
    }

    /// It was armed, so it is due again a refresh after `now`.
    pub(super) fn schedule_refresh(&mut self, now: ClockTime) {
        self.due = Some(now + self.settings.refresh());
    }

    /// The device's answer to an arming made no sense, so it may not have taken it: it is due again `retry` after `now`.
    pub(super) fn schedule_retry(&mut self, now: ClockTime, retry: Duration) {
        self.due = Some(now + retry);
    }
}

// Not derived, which would ask the same of `D`.
impl<D> Clone for Watchdog<D> {
    fn clone(&self) -> Self {
        Self { ..*self }
    }
}

#[cfg(test)]
mod tests {
    use lab_capabilities::CommsWatchdogLimits;
    use lab_quantities::Limits;

    use super::*;

    /// A driver that keeps the timeouts it was armed with.
    #[derive(Default)]
    struct Fake(Vec<Time>);

    impl CommsWatchdog for Fake {
        async fn arm(&mut self, timeout: Time) -> Result<(), CapabilityError> {
            self.0.push(timeout);
            Ok(())
        }
    }

    fn time(seconds: f64) -> Time {
        Time::from_seconds(seconds).expect("a time")
    }

    /// The watchdog of a [`Fake`], armed for 30 s every 5 s.
    fn watchdog() -> Watchdog<Fake> {
        let timeout = Limits {
            min: time(1.0),
            max: time(600.0),
            step: None,
        };
        let settings = WatchdogSettings::new(
            time(30.0),
            Duration::from_secs(5),
            CommsWatchdogLimits { timeout },
        );
        Watchdog::new(settings.expect("settings within the limits"))
    }

    fn at(seconds: u64) -> ClockTime {
        ClockTime::START + Duration::from_secs(seconds)
    }

    #[tokio::test]
    async fn it_is_armed_for_the_settings_timeout() {
        let mut driver = Fake::default();
        watchdog().arm(&mut driver).await.expect("it is armed");
        assert_eq!(driver.0, [time(30.0)]);
    }

    #[test]
    fn it_is_due_a_refresh_after_an_arming_and_sooner_after_a_garbled_answer() {
        let mut watchdog = watchdog();
        assert_eq!(watchdog.due, None);
        watchdog.schedule_refresh(at(10));
        assert_eq!(watchdog.due, Some(at(15)));
        watchdog.schedule_retry(at(15), Duration::from_secs(1));
        assert_eq!(watchdog.due, Some(at(16)));
        watchdog.schedule_refresh(at(16));
        assert_eq!(watchdog.due, Some(at(21)));
    }
}
