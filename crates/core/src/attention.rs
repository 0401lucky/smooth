//! A shell flash belongs to a task *window*, not to every window of the sending app.
//! Keep only live requests, never a history of notifications or application data.
use std::collections::HashMap;
use std::time::Instant;

/// Real handles can be recycled. The shell's create/destroy notifications distinguish
/// lifetimes on the same thread; this stamp also rejects reuse across processes/threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Window {
    pub hwnd: isize,
    pub pid: u32,
    pub tid: u32,
}

#[derive(Debug)]
struct Request {
    task: Window,
    direct: bool,
    // An owned dialog can request a flash on the button of its owner.
    sources: Vec<Window>,
    since: Instant,
}

/// Never evict a still-pending reminder for a stream of new or repeated flashes.
const MAX_TASKS: usize = 128;
const MAX_SOURCES: usize = 8;

#[derive(Debug, Default)]
pub struct Attention {
    requests: HashMap<isize, Request>,
}

impl Attention {
    /// Returns true if the set changed, including a newly tracked source on an already
    /// highlighted task. Repeated flashes never restart the animation or push the timestamp.
    pub fn request(&mut self, source: Window, task: Window, foreground: Option<isize>, now: Instant) -> bool {
        if foreground == Some(task.hwnd) || source.hwnd == 0 || task.hwnd == 0 || source.pid == 0 || source.tid == 0 || task.pid == 0 || task.tid == 0 {
            return false;
        }
        if let Some(r) = self.requests.get(&task.hwnd) {
            if r.task == task && (if source == task { r.direct } else { r.sources.contains(&source) }) {
                return false;
            }
        }
        // The same source may acquire a new owner while it is alive. It cannot leave
        // a second highlighted button behind, even if its new group is at capacity.
        let mut moved = false;
        self.requests.retain(|&h, r| {
            if h != task.hwnd {
                if h == source.hwnd && r.direct {
                    r.direct = false;
                    moved = true;
                }
                let n = r.sources.len();
                r.sources.retain(|w| w.hwnd != source.hwnd);
                moved |= n != r.sources.len();
            }
            r.direct || !r.sources.is_empty()
        });
        if !self.requests.contains_key(&task.hwnd) && self.requests.len() >= MAX_TASKS {
            return moved;
        }
        let r = self.requests.entry(task.hwnd).or_insert_with(|| Request { task, direct: false, sources: vec![], since: now });
        if r.task != task {
            *r = Request { task, direct: false, sources: vec![], since: now };
        }
        // A flood of dialogs must never displace a genuine request from the task itself.
        if source == task {
            r.direct = true;
        } else if let Some(old) = r.sources.iter_mut().find(|w| w.hwnd == source.hwnd) {
            *old = source;
        } else if r.sources.len() < MAX_SOURCES {
            r.sources.push(source);
        } else {
            return moved;
        }
        true
    }
    /// Only the task window that actually received focus is acknowledged.
    pub fn activated(&mut self, task: isize) -> bool {
        self.requests.remove(&task).is_some()
    }
    /// A lifetime ended (or the handle was just created anew). A sibling's own request survives.
    pub fn gone(&mut self, hwnd: isize) -> bool {
        let mut changed = self.requests.remove(&hwnd).is_some();
        self.requests.retain(|_, r| {
            let n = r.sources.len();
            r.sources.retain(|w| w.hwnd != hwnd);
            changed |= r.sources.len() != n;
            r.direct || !r.sources.is_empty()
        });
        changed
    }
    /// A thread-scoped destroy notification can arrive after its source was removed.
    pub fn dialog_gone(&mut self, source: Window) -> bool {
        let mut changed = false;
        self.requests.retain(|_, r| {
            let n = r.sources.len();
            r.sources.retain(|&w| w != source);
            changed |= r.sources.len() != n;
            r.direct || !r.sources.is_empty()
        });
        changed
    }
    /// Invoked when the task list changes, not on a timer.
    pub fn reconcile(&mut self, listed: impl Fn(isize) -> bool, live: impl Fn(Window) -> bool, still_owned: impl Fn(Window, Window) -> bool) -> bool {
        let mut changed = false;
        self.requests.retain(|&h, r| {
            if !listed(h) || !live(r.task) {
                changed = true;
                return false;
            }
            let n = r.sources.len();
            r.sources.retain(|&w| live(w) && still_owned(w, r.task));
            changed |= r.sources.len() != n;
            r.direct || !r.sources.is_empty()
        });
        changed
    }
    /// While a grouped button still has any outstanding requests its finite animation
    /// is one episode, even if independent windows request attention or close in succession.
    pub fn group(&mut self, owners: &HashMap<isize, String>) {
        if self.requests.len() < 2 {
            return;
        }
        let mut first = HashMap::new();
        for (&h, r) in &self.requests {
            if let Some(id) = owners.get(&h) {
                first.entry(id).and_modify(|t: &mut Instant| *t = (*t).min(r.since)).or_insert(r.since);
            }
        }
        for (&h, r) in &mut self.requests {
            if let Some(t) = owners.get(&h).and_then(|id| first.get(id)) {
                r.since = *t;
            }
        }
    }
    pub fn since(&self, windows: &[isize]) -> Option<Instant> {
        windows.iter().filter_map(|h| self.requests.get(h).map(|r| r.since)).min()
    }
    /// Owned sources may not get a shell destroy event; observe only their lifetimes.
    pub fn dialogs(&self) -> impl Iterator<Item = Window> + '_ {
        self.requests.values().flat_map(|r| r.sources.iter().copied())
    }
}

/// On a taskbar, an owned WS_EX_APPWINDOW can have its *own* button. Prefer the exact
/// task, then the nearest owner that has one. Broken chains cannot cause an unbounded walk.
pub fn task_owner(mut top: isize, is_task: impl Fn(isize) -> bool, owner: impl Fn(isize) -> isize) -> Option<isize> {
    for _ in 0..32 {
        if top == 0 {
            break;
        }
        if is_task(top) {
            return Some(top);
        }
        top = owner(top);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn w(hwnd: isize) -> Window {
        Window { hwnd, pid: 2, tid: 3 }
    }
    #[test]
    fn owner_is_nearest_actual_task_not_root_or_process_group() {
        assert_eq!(task_owner(8, |h| matches!(h, 7 | 4), |h| h - 1), Some(7));
        assert_eq!(task_owner(8, |h| matches!(h, 8 | 5), |h| h - 1), Some(8));
        assert_eq!(task_owner(8, |_| false, |_| 0), None);
        assert_eq!(task_owner(8, |_| false, |h| h), None);
    }
    #[test]
    fn duplicate_flashes_do_not_restart_or_clear_a_sibling_in_the_same_group() {
        let mut a = Attention::default();
        let now = Instant::now();
        let later = now + Duration::from_secs(42);
        assert!(!a.request(w(9), w(7), Some(7), now));
        assert!(a.request(w(9), w(7), Some(20), now));
        assert!(!a.request(w(9), w(7), Some(20), later));
        assert_eq!(a.since(&[7]), Some(now));
        assert!(a.request(w(8), w(8), None, later));
        assert_eq!(a.since(&[7, 8]), Some(now));
        a.group(&[(7, "same".into()), (8, "same".into())].into());
        assert_eq!(a.since(&[7, 8]), Some(now));
        assert_eq!(a.since(&[8]), Some(now));
        assert!(!a.activated(20));
        assert!(a.activated(8));
        assert_eq!(a.since(&[7, 8]), Some(now));
        assert!(a.activated(7));
        assert_eq!(a.since(&[7, 8]), None);
    }
    #[test]
    fn disappearing_owned_source_leaves_only_genuine_other_requests() {
        let (mut a, now) = (Attention::default(), Instant::now());
        assert!(a.request(w(10), w(7), None, now));
        assert!(a.request(w(9), w(7), None, now));
        assert_eq!(a.dialogs().count(), 2);
        assert!(a.gone(10));
        assert_eq!(a.since(&[7]), Some(now));
        assert!(a.reconcile(|_| true, |win| win != w(9), |_, _| true));
        assert_eq!(a.since(&[7]), None);
        assert!(a.request(w(7), w(7), None, now));
        assert_eq!(a.dialogs().count(), 0);
        assert!(a.gone(7));
        assert_eq!(a.since(&[7]), None);
    }
    #[test]
    fn handle_reuse_and_loss_of_task_identity_do_not_transfer_attention() {
        let (mut a, now) = (Attention::default(), Instant::now());
        let other = Window { pid: 32, ..w(7) };
        a.request(w(7), w(7), None, now);
        assert!(a.reconcile(|_| true, |win| win == other, |_, _| true));
        assert_eq!(a.since(&[7]), None);
        a.request(other, other, None, now);
        assert!(a.reconcile(|_| false, |_| true, |_, _| true));
        assert_eq!(a.since(&[7]), None);
    }
    #[test]
    fn a_dialog_changes_owners_and_a_tasks_direct_request_outlives_a_full_set_of_dialogs() {
        let (mut a, now) = (Attention::default(), Instant::now());
        a.request(w(10), w(1), None, now);
        a.request(w(10), w(2), None, now);
        assert_eq!(a.since(&[1]), None);
        assert!(a.reconcile(|_| true, |_| true, |_, _| false));
        for i in 0..MAX_SOURCES {
            a.request(w(3 + i as isize), w(1), None, now);
        }
        assert!(a.request(w(1), w(1), None, now));
        for i in 0..MAX_SOURCES {
            a.gone(3 + i as isize);
        }
        assert_eq!(a.since(&[1]), Some(now));
        assert!(a.activated(1));
    }
    #[test]
    fn capacity_is_bounded_and_recovers_without_evicting_a_live_request() {
        let (mut a, now) = (Attention::default(), Instant::now());
        for n in 1..=MAX_TASKS as isize {
            assert!(a.request(w(n), w(n), None, now));
        }
        for n in 0..100_000 {
            assert!(!a.request(w(n + 1000), w(n + 1000), None, now));
        }
        for i in 1..=MAX_SOURCES {
            assert!(a.request(w(1000 + i as isize), w(1), None, now));
        }
        assert!(!a.request(w(2000), w(1), None, now));
        assert_eq!(a.dialogs().count(), MAX_SOURCES);
        assert!(a.gone(1));
        assert!(a.request(w(2000), w(2000), None, now));
        assert!(a.reconcile(|_| false, |_| true, |_, _| true));
        assert!(a.requests.is_empty());
        assert_eq!(a.dialogs().count(), 0);
    }
}
