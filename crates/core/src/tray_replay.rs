//! A notification-area client, not its host, owns its icons. Ask it to re-add; never invent one.
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// These are opportunities to recover registrations, not a polling loop. After the
/// first announcement, catch client windows that weren't ready, then keep one repair
/// in reserve for a witnessed loss of the receiving position.
const GRACE: Duration = Duration::from_secs(8);
const COOLDOWN: Duration = Duration::from_secs(4);
const MAX_ROUNDS: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Only once per host, using the usual taskbar-created notification.
    Initial,
    /// Only application windows, not the shell itself.
    Recovery,
}

#[derive(Default)]
pub struct TrayReplay {
    explorer: Option<(isize, u32)>,
    rounds: u8,
    gap: bool,
    last: Option<Instant>,
}

impl TrayReplay {
    /// Observe the existing host timer (no extra worker or wakeup). A shell notification
    /// never resets the budget: e.g. on Windows 10 primary-display DPI changes also send
    /// TaskbarCreated. Only the verified primary Explorer window and its PID identify a generation.
    pub fn observe(&mut self, now: Instant, explorer: Option<(isize, u32)>, ours: bool, was_other: bool) -> Option<Request> {
        let Some(shell) = explorer else {
            // A transient lookup failure must not repeatedly replenish the same generation.
            self.gap = true;
            return None;
        };
        if self.explorer != Some(shell) {
            self.explorer = Some(shell);
            self.rounds = 0;
            self.gap = false;
        }
        self.gap |= was_other || !ours;
        if !ours || self.rounds >= MAX_ROUNDS || (self.rounds >= 2 && !self.gap) {
            return None;
        }
        let delay = if self.rounds == 1 { GRACE } else { COOLDOWN };
        if self.last.is_some_and(|last| now.saturating_duration_since(last) < delay) {
            return None;
        }
        // Do not reset the cooldown when Explorer is replaced in quick succession.
        let first = self.last.replace(now).is_none();
        self.rounds += 1;
        self.gap = false;
        Some(if first { Request::Initial } else { Request::Recovery })
    }
}

/// Message-only windows cannot receive HWND_BROADCAST or be visited by EnumWindows.
pub const MESSAGE_WINDOWS: usize = 512;
const TRIES: u8 = 2;
/// The existing recovery sweep has a finite per-window budget. A sibling's registration
/// is not evidence that this callback window re-registered, even in the same process.
#[derive(Default)]
pub struct Discovery {
    requests: HashMap<(isize, u32), u8>,
    scanned: bool,
}
impl Discovery {
    /// `windows` contains verified client HWND/PID pairs from one bounded enumeration;
    /// `registered` contains the callback HWND and PID of icons actually received.
    /// The first sweep asks every candidate. A later sweep leaves represented windows
    /// alone, but independent missing windows keep their opportunity.
    pub fn missing(&mut self, windows: impl IntoIterator<Item = (isize, u32)>, registered: impl IntoIterator<Item = (isize, u32)>) -> Vec<(isize, u32)> {
        let mut live = HashSet::new();
        let windows: Vec<_> = windows.into_iter().take(MESSAGE_WINDOWS).filter(|key| key.0 != 0 && key.1 != 0 && live.insert(*key)).collect();
        self.requests.retain(|key, _| live.contains(key));
        let known: HashSet<_> = if self.scanned { registered.into_iter().filter(|key| live.contains(key)).collect() } else { HashSet::new() };
        self.scanned = true;
        windows
            .into_iter()
            .filter(|key| {
                if known.contains(key) || (self.requests.len() >= MESSAGE_WINDOWS && !self.requests.contains_key(key)) {
                    return false;
                }
                let tries = self.requests.entry(*key).or_default();
                if *tries >= TRIES {
                    return false;
                }
                *tries += 1;
                true
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_warm_client_with_two_callbacks_retries_only_the_one_lost_in_the_route_gap() {
        let t = Instant::now();
        let mut replay = TrayReplay::default();
        let mut discovery = Discovery::default();
        let (a, b) = ((101, 7), (202, 7)); // one process, two independent registration windows
        let (shell, pid) = (80, 100);
        let generation = Some((shell, pid));
        assert_eq!(replay.observe(t, generation, true, false), Some(Request::Initial));
        // A broadcast cannot reach a message-only window. The two clients are first asked
        // by the bounded recovery, but only A makes it to our collector before the route changes.
        assert_eq!(replay.observe(at(t, 8), generation, true, false), Some(Request::Recovery));
        assert_eq!(discovery.missing([a, b], []), [a, b]);
        assert_eq!(replay.observe(at(t, 14), generation, false, true), None);
        assert_eq!(replay.observe(at(t, 16), generation, true, false), Some(Request::Recovery));
        assert_eq!(discovery.missing([a, b], [a]), [b], "A's icon cannot silence B on the same PID");
        assert!(discovery.missing([a, b], [a, b]).is_empty(), "the existing callbacks must not be asked again");
        assert_eq!(replay.observe(at(t, 24), generation, true, true), None);
    }

    #[test]
    fn discovery_retries_are_bounded_and_a_reused_handle_does_not_inherit_another_pid() {
        let mut discovery = Discovery::default();
        let (a, old, new) = ((1, 33), (2, 33), (2, 44));
        assert_eq!(discovery.missing([a, a, old, (0, 4), (3, 0)], []), [a, old], "enumeration churn must not duplicate a post");
        assert_eq!(discovery.missing([a, new], [a, old]), [new], "the old registration is not evidence for a successor");
        assert_eq!(discovery.missing([a, new], [a]), [new]);
        assert!(discovery.missing([a, new], [a]).is_empty());
        // A disappeared client frees its bounded record; a fresh enumeration can name another.
        assert!(discovery.missing([a], [a]).is_empty());
        assert_eq!(discovery.missing([a, old], [a]), [old]);
        let mut discovery = Discovery::default();
        let candidates = (1..=10_000).map(|h| (h, 99));
        let first = discovery.missing(candidates.clone(), []);
        assert_eq!(first.len(), MESSAGE_WINDOWS);
        assert_eq!(discovery.requests.len(), MESSAGE_WINDOWS);
        assert_eq!(discovery.missing(candidates.clone(), []), first);
        assert!(discovery.missing(candidates, []).is_empty());
    }

    #[test]
    fn the_first_message_sweep_respects_the_same_cooldown_when_a_timer_ticks_a_little_early() {
        let mut replay = TrayReplay::default();
        let t = Instant::now();
        assert_eq!(replay.observe(t, EXPLORER, true, false), Some(Request::Initial));
        // The first four maintenance messages happen just less than 8 seconds after the
        // actual announcement. An already-ready client's independent message-only callback
        // is not overdue until the next existing maintenance tick.
        for ms in [1999, 3999, 5999, 7999] {
            assert_eq!(replay.observe(t + Duration::from_millis(ms), EXPLORER, true, false), None);
        }
        assert_eq!(replay.observe(t + Duration::from_millis(9999), EXPLORER, true, false), Some(Request::Recovery));
    }

    #[test]
    fn transient_primary_lookup_failures_do_not_replenish_the_budget() {
        let mut r = TrayReplay::default();
        let t = Instant::now();
        let mut sent = 0;
        for second in 0..1_000 {
            let bar = if second % 2 == 0 { EXPLORER } else { None };
            sent += u32::from(r.observe(at(t, second), bar, true, false).is_some());
        }
        assert_eq!(sent, 3);
    }

    const EXPLORER: Option<(isize, u32)> = Some((80, 100));
    const NEXT: Option<(isize, u32)> = Some((80, 200)); // Even a reused HWND is another Explorer process.
    fn at(base: Instant, s: u64) -> Instant {
        base + Duration::from_secs(s)
    }

    #[test]
    fn no_real_primary_bar_or_not_the_receiver_must_not_consume_the_announcement() {
        let mut r = TrayReplay::default();
        let t = Instant::now();
        assert_eq!(r.observe(t, None, true, false), None, "the proxy by itself is not an Explorer desktop");
        assert_eq!(r.observe(at(t, 2), EXPLORER, false, true), None, "an owner would re-add to the wrong bar");
        assert_eq!(r.observe(at(t, 4), EXPLORER, true, true), Some(Request::Initial));
    }

    #[test]
    fn a_late_owner_gets_a_second_opportunity_even_if_no_icon_of_its_pid_is_known() {
        let mut r = TrayReplay::default();
        let t = Instant::now();
        assert_eq!(r.observe(t, EXPLORER, true, false), Some(Request::Initial));
        // Its earlier registration went to Explorer. Registration/scanning the owner's
        // process isn't our job: the only way this owner is observed is if it re-adds.
        let mut represented = false;
        for second in (2..=16).step_by(2) {
            if r.observe(at(t, second), EXPLORER, true, false).is_some() {
                represented = true;
            }
        }
        assert!(represented, "a late owner stayed missing until Smooth was restarted");
        for second in 17..5_000 {
            assert_eq!(r.observe(at(t, second), EXPLORER, true, false), None, "idle desktop must be quiet");
        }
    }

    #[test]
    fn route_loss_after_settling_can_be_repaired_only_after_our_receiver_is_back() {
        let mut r = TrayReplay::default();
        let t = Instant::now();
        assert_eq!(r.observe(t, EXPLORER, true, false), Some(Request::Initial));
        assert_eq!(r.observe(at(t, 12), EXPLORER, true, false), Some(Request::Recovery));
        assert_eq!(r.observe(at(t, 24), EXPLORER, false, true), None);
        assert_eq!(r.observe(at(t, 26), EXPLORER, true, false), Some(Request::Recovery));
        for second in 27..5_000 {
            assert_eq!(r.observe(at(t, second), EXPLORER, true, true), None, "per-generation limit even for repeated foreign raises");
        }
    }

    #[test]
    fn two_competing_receivers_cannot_drive_unlimited_requests() {
        let mut r = TrayReplay::default();
        let t = Instant::now();
        let mut sent = vec![];
        for tick in 0..50_000 {
            if let Some(pass) = r.observe(t + Duration::from_millis(tick), EXPLORER, true, true) {
                sent.push((tick, pass));
            }
        }
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[0], (0, Request::Initial));
        assert!(sent.windows(2).all(|pair| pair[1].0 - pair[0].0 >= 4_000));
    }

    #[test]
    fn restarted_explorer_gets_a_fresh_budget_but_not_a_new_desktop_broadcast_or_a_burst() {
        let mut r = TrayReplay::default();
        let t = Instant::now();
        assert_eq!(r.observe(t, EXPLORER, true, false), Some(Request::Initial));
        assert_eq!(r.observe(at(t, 8), EXPLORER, true, false), Some(Request::Recovery));
        assert_eq!(r.observe(at(t, 16), EXPLORER, true, true), Some(Request::Recovery));
        assert_eq!(r.observe(at(t, 17), NEXT, true, false), None);
        assert_eq!(r.observe(at(t, 22), NEXT, true, false), Some(Request::Recovery));
        assert_eq!(r.observe(at(t, 23), None, true, false), None);
        assert_eq!(r.observe(at(t, 24), NEXT, false, false), None);
        assert_eq!(r.observe(at(t, 30), NEXT, true, false), Some(Request::Recovery));
    }
}
