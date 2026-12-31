//! [`SafetyGuard`], which decides whether the actor may start its device.

use lab_clock::ClockTime;

use super::watchdog::Watchdog;

/// Whether the device may be started, and its comms watchdog, if it has one: what keeps it safe when no one looks.
///
/// When in doubt, the device is not started.
/// The guard begins closed, since a gateway that just started cannot know what happened to the device meanwhile, and
/// only a person opens it, by confirming that the device is safe; reconnecting never does.
/// It closes again once the watchdog may have run out: the device may have switched itself off without being able to
/// report it, and a start would look accepted while it stays off.
/// It is the one owner of that answer: what the actor publishes is a copy for clients.
pub(super) struct SafetyGuard<D> {
    /// `None` for a device without one.
    pub(super) watchdog: Option<Watchdog<D>>,
    confirmed: bool,
    /// When the watchdog was last found to have possibly run out; a confirmation from before then does not count.
    ran_out_at: Option<ClockTime>,
}

impl<D> SafetyGuard<D> {
    /// The closed guard of a device with this watchdog, or without one.
    // Implements: device_actor.confirmed_at_start
    pub(super) fn new(watchdog: Option<Watchdog<D>>) -> Self {
        Self {
            watchdog,
            confirmed: false,
            ran_out_at: None,
        }
    }

    /// Whether the guard is closed: the device is not started until a person confirms that it is safe.
    pub(super) fn needs_confirmation(&self) -> bool {
        !self.confirmed
    }

    /// The device answered at `now` an arming of its watchdog, if it has one, sent at `sent`.
    /// That starts the watchdog afresh, so whether it ran out before is checked first.
    pub(super) fn armed(&mut self, sent: ClockTime, now: ClockTime) {
        self.check(now);
        if let Some(watchdog) = &mut self.watchdog {
            watchdog.armed(sent, now);
        }
    }

    /// Closes the guard if the watchdog may have run out by `now`.
    // Implements: device_actor.watchdog_ran_out
    pub(super) fn check(&mut self, now: ClockTime) {
        let ran_out = |watchdog: &Watchdog<D>| watchdog.may_have_run_out(now);
        if self.watchdog.as_ref().is_some_and(ran_out) {
            self.confirmed = false;
            self.ran_out_at = Some(now);
        }
    }

    /// Opens the guard, for a person who said at `asked` that they checked the device and it is safe to start; `now` is
    /// when the actor got to it.
    /// Returns whether it counts: not if the watchdog may have run out since, or is still not armed again.
    pub(super) fn confirm_safe(&mut self, asked: ClockTime, now: ClockTime) -> bool {
        self.check(now);
        let unwatched = |watchdog: &Watchdog<D>| watchdog.may_have_run_out(now);
        if self.watchdog.as_ref().is_some_and(unwatched)
            || self.ran_out_at.is_some_and(|ran_out_at| asked < ran_out_at)
        {
            return false;
        }
        self.confirmed = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_closed_until_a_person_confirms_the_device() {
        let mut guard = SafetyGuard::<()>::new(None);
        assert!(guard.needs_confirmation());
        assert!(guard.confirm_safe(ClockTime::START, ClockTime::START));
        assert!(!guard.needs_confirmation());
    }
}
