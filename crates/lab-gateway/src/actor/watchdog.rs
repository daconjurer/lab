//! [`Watchdog`], what the actor knows of its device's comms watchdog: how to arm it, when to do so next, and
//! whether it may have run out.

use std::pin::Pin;
use std::time::Duration;

use lab_capabilities::{CapabilityError, CommsWatchdog, WatchdogSettings};
use lab_clock::ClockTime;
use lab_quantities::Time;

/// [`CommsWatchdog::arm`] of the driver `D`, kept as a value so that the actor can run drivers that do not have it.
type Arm<D> = for<'a> fn(
    &'a mut D,
    Time,
) -> Pin<Box<dyn Future<Output = Result<(), CapabilityError>> + Send + 'a>>;

/// The comms watchdog of a device whose driver is `D`: the settings the actor arms it with, when it was last
/// armed, and when it is due next.
///
/// It reads no clock and holds no connection: the actor arms it and says how that went, and it says when the next
/// arming is due.
pub struct Watchdog<D> {
    settings: WatchdogSettings,
    arm: Arm<D>,
    /// When the last arming that the device answered was sent, the earliest it can have taken it; `None` until then.
    armed_at: Option<ClockTime>,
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
            armed_at: None,
            due: None,
        }
    }

    /// Arms the device's watchdog for the settings' timeout.
    pub(super) async fn arm(&self, driver: &mut D) -> Result<(), CapabilityError> {
        (self.arm)(driver, self.settings.timeout()).await
    }

    /// When to arm it next; `None` until it was armed once.
    pub(super) fn due(&self) -> Option<ClockTime> {
        self.due
    }

    /// The device answered at `now` the arming sent at `sent`, so it is due again a refresh after `now`.
    pub(super) fn armed(&mut self, sent: ClockTime, now: ClockTime) {
        self.armed_at = Some(sent);
        self.due = Some(now + self.settings.refresh());
    }

    /// The device's answer to an arming made no sense, so it may not have taken it: it is due again `retry` after `now`.
    pub(super) fn garbled(&mut self, now: ClockTime, retry: Duration) {
        self.due = Some(now + retry);
    }

    /// Whether the device may have gone unwatched for its whole timeout by `now`, so it may have switched itself off.
    pub(super) fn may_have_run_out(&self, now: ClockTime) -> bool {
        self.armed_at
            .is_none_or(|armed_at| now - armed_at >= self.shortest())
    }

    /// The shortest time after which it can run out: a device may round the timeout down to whole seconds.
    fn shortest(&self) -> Duration {
        // A timeout that is no duration cannot be counted, so the device is never taken as watched.
        Duration::try_from(self.settings.timeout()).map_or(Duration::ZERO, |timeout| {
            Duration::from_secs(timeout.as_secs())
        })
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

    /// The watchdog of a [`Fake`], armed for 30.9 s every 5 s.
    fn watchdog() -> Watchdog<Fake> {
        let timeout = Limits {
            min: time(1.0),
            max: time(600.0),
            step: None,
        };
        let settings = WatchdogSettings::new(
            time(30.9),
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
        assert_eq!(driver.0, [time(30.9)]);
    }

    #[test]
    fn it_is_due_a_refresh_after_an_arming_and_sooner_after_a_garbled_answer() {
        let mut watchdog = watchdog();
        assert_eq!(watchdog.due(), None);
        watchdog.armed(at(9), at(10));
        assert_eq!(watchdog.due(), Some(at(15)));
        watchdog.garbled(at(15), Duration::from_secs(1));
        assert_eq!(watchdog.due(), Some(at(16)));
        watchdog.armed(at(16), at(16));
        assert_eq!(watchdog.due(), Some(at(21)));
    }

    #[test]
    fn it_may_have_run_out_its_timeout_in_whole_seconds_after_the_last_arming_was_sent() {
        let mut watchdog = watchdog();
        assert!(watchdog.may_have_run_out(at(0)), "it was never armed");
        watchdog.armed(at(10), at(12));
        assert!(!watchdog.may_have_run_out(at(39)));
        assert!(watchdog.may_have_run_out(at(40)));
        // An arming that may not have been taken does not count.
        watchdog.garbled(at(39), Duration::from_secs(1));
        assert!(watchdog.may_have_run_out(at(40)));
    }
}
