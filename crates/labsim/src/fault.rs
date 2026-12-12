//! Fault injection: what goes wrong, for how long, and which command it hits.
//!
//! Faults model what a driver sees through a serial device server (see the plan's "Serial devices on a network").
//! Durations are on the run's clock, as is the client's timeout, so a fault means the same at any speed.

use std::time::Duration;

use lab_clock::ClockTime;

/// What goes wrong on the device port.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FaultKind {
    /// Close the connection instead of handling the command (device server or network down).
    Drop,
    /// Handle the command, but reply with junk bytes (line noise, wrong communication configurations, hardware issues).
    Garbage,
    /// Handle the command, but send the reply only after this delay.
    Slow(Duration),
    /// Keep the connection open and never answer (device switched off behind the device server).
    NoReply,
    /// Close the device port: drop the connection and refuse new ones until the fault ends.
    Offline,
}

/// How long a fault lasts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Span {
    /// The next command only.
    Once,
    /// Every command for this long, starting now.
    For(Duration),
}

/// A fault to inject into one device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fault {
    /// What goes wrong.
    pub kind: FaultKind,
    /// For how long.
    pub span: Span,
}

/// The fault a device has right now; a new fault replaces the old one.
#[derive(Debug, Default)]
pub(crate) struct FaultSlot(Option<(FaultKind, Option<ClockTime>)>);

impl FaultSlot {
    pub fn set(&mut self, fault: Fault, now: ClockTime) -> Result<(), String> {
        let until = match fault.span {
            Span::Once if fault.kind == FaultKind::Offline => {
                return Err("offline needs a duration: offline for <secs>".into());
            }
            Span::Once => None,
            Span::For(duration) => {
                Some(now.checked_add(duration).ok_or("fault duration too long")?)
            }
        };
        self.0 = Some((fault.kind, until));
        Ok(())
    }

    /// The fault that hits a command received now; a `once` fault is used up by it.
    pub fn on_command(&mut self, now: ClockTime) -> Option<FaultKind> {
        match self.0 {
            Some((kind, None)) => {
                self.0 = None;
                Some(kind)
            }
            Some((kind, Some(until))) if now < until => Some(kind),
            _ => {
                self.0 = None;
                None
            }
        }
    }

    /// When the device comes back, if it is offline now.
    pub fn offline_until(&self, now: ClockTime) -> Option<ClockTime> {
        match self.0 {
            Some((FaultKind::Offline, Some(until))) if now < until => Some(until),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: Duration = Duration::from_secs(1);

    fn fault(kind: FaultKind, span: Span) -> Fault {
        Fault { kind, span }
    }

    #[test]
    fn once_hits_the_next_command_only() {
        let now = ClockTime::START + SEC;
        let mut slot = FaultSlot::default();
        slot.set(fault(FaultKind::Garbage, Span::Once), now)
            .expect("a once fault is valid");
        assert_eq!(slot.on_command(now + 10 * SEC), Some(FaultKind::Garbage));
        assert_eq!(slot.on_command(now + 10 * SEC), None);
    }

    #[test]
    fn for_hits_every_command_until_it_ends() {
        let now = ClockTime::START + SEC;
        let mut slot = FaultSlot::default();
        slot.set(fault(FaultKind::NoReply, Span::For(2 * SEC)), now)
            .expect("a two-second fault is valid");
        assert_eq!(slot.on_command(now), Some(FaultKind::NoReply));
        assert_eq!(slot.on_command(now + SEC), Some(FaultKind::NoReply));
        assert_eq!(slot.on_command(now + 2 * SEC), None);
        assert_eq!(
            slot.on_command(now + SEC),
            None,
            "an ended fault stays ended"
        );
    }

    #[test]
    fn a_new_fault_replaces_the_old_one() {
        let now = ClockTime::START + SEC;
        let mut slot = FaultSlot::default();
        slot.set(fault(FaultKind::Drop, Span::For(SEC)), now)
            .expect("a one-second fault is valid");
        slot.set(fault(FaultKind::Slow(SEC), Span::Once), now)
            .expect("a once fault is valid");
        assert_eq!(slot.on_command(now), Some(FaultKind::Slow(SEC)));
        assert_eq!(slot.on_command(now), None);
    }

    #[test]
    fn offline_lasts_for_its_duration() {
        let now = ClockTime::START + SEC;
        let mut slot = FaultSlot::default();
        slot.set(fault(FaultKind::Offline, Span::For(3 * SEC)), now)
            .expect("offline with a duration is valid");
        assert_eq!(slot.offline_until(now + SEC), Some(now + 3 * SEC));
        assert_eq!(slot.offline_until(now + 3 * SEC), None);
    }

    #[test]
    fn offline_needs_a_duration() {
        let mut slot = FaultSlot::default();
        assert!(
            slot.set(
                fault(FaultKind::Offline, Span::Once),
                ClockTime::START + SEC
            )
            .is_err()
        );
        assert_eq!(slot.offline_until(ClockTime::START + SEC), None);
    }

    #[test]
    fn a_duration_past_the_clock_range_is_refused() {
        let mut slot = FaultSlot::default();
        assert!(
            slot.set(
                fault(FaultKind::Garbage, Span::For(Duration::MAX)),
                ClockTime::START + SEC
            )
            .is_err()
        );
        assert_eq!(slot.on_command(ClockTime::START + SEC), None);
    }

    #[test]
    fn other_faults_are_not_offline() {
        let now = ClockTime::START + SEC;
        let mut slot = FaultSlot::default();
        slot.set(fault(FaultKind::Drop, Span::For(SEC)), now)
            .expect("a one-second fault is valid");
        assert_eq!(slot.offline_until(now), None);
    }
}
