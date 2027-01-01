//! [`SafetyGuard`], which decides whether the actor may start its device.

use super::watchdog::Watchdog;

/// Whether the device may be started, and its comms watchdog, if it has one: what keeps it safe when no one looks.
///
/// When in doubt, the device is not started.
/// The guard begins closed, since a gateway that just started cannot know what happened to the device meanwhile, and
/// only a person opens it, by confirming that the device is safe; reconnecting never does.
/// It is the one owner of that answer: what the actor publishes is a copy for clients.
pub(super) struct SafetyGuard<D> {
    /// `None` for a device without one.
    pub(super) watchdog: Option<Watchdog<D>>,
    confirmed: bool,
}

impl<D> SafetyGuard<D> {
    /// The closed guard of a device with this watchdog, or without one.
    // Implements: device_actor.confirmed_at_start
    pub(super) fn new(watchdog: Option<Watchdog<D>>) -> Self {
        Self {
            watchdog,
            confirmed: false,
        }
    }

    /// Whether the guard is closed: the device is not started until a person confirms that it is safe.
    pub(super) fn needs_confirmation(&self) -> bool {
        !self.confirmed
    }

    /// Opens the guard: a person checked the device, and it is safe to start.
    pub(super) fn confirm_safe(&mut self) {
        self.confirmed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_closed_until_a_person_confirms_the_device() {
        let mut guard = SafetyGuard::<()>::new(None);
        assert!(guard.needs_confirmation());
        guard.confirm_safe();
        assert!(!guard.needs_confirmation());
    }
}
