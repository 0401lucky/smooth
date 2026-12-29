//! Mirror actual brightness changes in Smooth. The native indicator is owned by Windows.
//! Its class and screen position aren't proof of its purpose or of ownership: the same
//! surface also shows other system messages. Do not enumerate, hide, restyle or restore it.
use crate::Post;
use std::cell::RefCell;

#[derive(Default)]
struct Indicator {
    notify: Option<Post<u8>>,
    last: Option<u8>,
}
impl Indicator {
    fn replace(&mut self, on: bool, post: impl FnOnce() -> Post<u8>) {
        if !on {
            self.notify = None;
            self.last = None;
        } else if self.notify.is_none() {
            self.notify = Some(post());
        }
    }
    fn reading(&mut self, level: u8, changed: bool) -> Option<(Post<u8>, u8)> {
        let post = self.notify.as_ref()?;
        let level = level.min(100);
        let last = self.last.replace(level);
        (changed && last != Some(level)).then(|| (post.clone(), level))
    }
}

// Configuration and power notifications both arrive on the shell UI thread. No background
// window, timer, keyboard listener or cross-process restoration is required.
thread_local!(static INDICATOR: RefCell<Indicator> = RefCell::new(Indicator::default()));

pub fn replace(on: bool, post: impl FnOnce() -> Post<u8>) {
    INDICATOR.with_borrow_mut(|state| state.replace(on, post));
}
pub fn stop() {
    INDICATOR.with_borrow_mut(|state| *state = Indicator::default());
}
/// The first power reading seeds the display; only a reported change posts a notification.
pub fn told(level: u8, changed: bool) {
    if let Some((post, level)) = INDICATOR.with_borrow_mut(|state| state.reading(level, changed)) {
        post(level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn only_enabled_changes_are_reported_and_receivers_do_not_accumulate() {
        let mut state = Indicator::default();
        assert!(state.reading(50, true).is_none());
        state.replace(true, || Arc::new(|_| {}));
        state.replace(true, || panic!("already subscribed"));
        assert!(state.reading(50, false).is_none());
        assert_eq!(state.reading(75, true).map(|r| r.1), Some(75));
        assert!(state.reading(75, true).is_none());
        assert_eq!(state.reading(150, true).map(|r| r.1), Some(100));
        state.replace(false, || unreachable!());
        assert!(state.reading(30, true).is_none());
        state.replace(true, || Arc::new(|_| {}));
        assert!(state.reading(30, false).is_none());
        assert_eq!(state.reading(25, true).map(|r| r.1), Some(25));
    }
}
