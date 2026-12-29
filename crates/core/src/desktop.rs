//! Which parts of the real desktop the shell is allowed to take. Trial is a
//! launch mode, not a setting: even a profile saved in replacement mode is safe.
use crate::config::{Config, Hide};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopMode {
    Trial,
    Alongside,
    Replace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shortcuts {
    pub win_only: bool,
    pub win: bool,
    pub alt_tab: bool,
    pub volume: bool,
    pub clips: bool,
    pub notes: bool,
}
impl Shortcuts {
    pub fn needs_hook(self) -> bool {
        // Notifications are gated by the Win shortcuts in the keyboard state machine.
        self.win_only || self.win || self.alt_tab || self.volume || self.clips
    }
}

impl DesktopMode {
    pub fn of(trial: bool, replace: bool) -> Self {
        if trial {
            Self::Trial
        } else if replace {
            Self::Replace
        } else {
            Self::Alongside
        }
    }
    /// Apply the requested ownership only outside a trial. In particular, do
    /// not even *restore* the taskbar if this process never owned it.
    pub fn apply_taskbar(self, change_ownership: impl FnOnce(bool)) {
        if self != Self::Trial {
            change_ownership(self == Self::Replace);
        }
    }
    /// A delayed taskbar/Explorer event may arrive after changing mode or losing the display.
    pub fn covers(self, display_available: bool) -> bool {
        self == Self::Replace && display_available
    }
    pub fn reserve(self, c: &Config) -> bool {
        self.reserve_on(c, c.bar.hide)
    }
    /// Auto-hide can differ per monitor. The trial must never reserve work area on any of them.
    pub fn reserve_on(self, c: &Config, hide: Hide) -> bool {
        self == Self::Replace && c.bar.reserve_space && hide == Hide::Never
    }
    pub fn shortcuts(self, c: &Config, game: bool) -> Shortcuts {
        if self == Self::Trial {
            return Shortcuts::default();
        }
        let g = &c.general;
        Shortcuts {
            win_only: game && g.win_key,
            win: !game && g.win_key,
            alt_tab: g.alt_tab,
            volume: !game && g.media_keys,
            clips: !game && g.clips_key && c.feeds.clipboard,
            notes: !game && c.home.notifications,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trial_overrides_a_fully_enabled_or_previously_replaced_desktop() {
        let c = Config::default();
        for replace in [false, true] {
            let mode = DesktopMode::of(true, replace);
            mode.apply_taskbar(|_| panic!("must not touch the taskbar or its journal"));
            assert!(!mode.reserve(&c));
            for ready in [false, true] {
                assert!(!mode.covers(ready), "a queued cover is inert in a trial");
            }
            for game in [false, true] {
                let keys = mode.shortcuts(&c, game);
                assert_eq!(keys, Shortcuts::default());
                assert!(!keys.needs_hook());
            }
        }
    }
    #[test]
    fn regular_and_game_modes_keep_their_shortcuts_independent_of_replacement() {
        let mut c = Config::default();
        for replace in [false, true] {
            let mode = DesktopMode::of(false, replace);
            let mut change = None;
            mode.apply_taskbar(|taking| change = Some(taking));
            assert_eq!(change, Some(replace));
            assert_eq!(mode.reserve(&c), replace);
            assert_eq!(mode.covers(true), replace);
            assert!(!mode.covers(false));
            let keys = mode.shortcuts(&c, false);
            assert_eq!(keys, Shortcuts { win_only: false, win: true, alt_tab: true, volume: true, clips: true, notes: true });
            assert!(keys.needs_hook());
            assert_eq!(mode.shortcuts(&c, true), Shortcuts { win_only: true, alt_tab: true, ..Shortcuts::default() });
        }
        c.bar.hide = Hide::Covered;
        assert!(!DesktopMode::Replace.reserve(&c));
        for mode in [DesktopMode::Trial, DesktopMode::Alongside, DesktopMode::Replace] {
            assert_eq!(mode.reserve_on(&c, Hide::Never), mode == DesktopMode::Replace);
            assert!(!mode.reserve_on(&c, Hide::Always) && !mode.reserve_on(&c, Hide::Covered));
        }
        c.general.win_key = false;
        c.general.alt_tab = false;
        c.general.media_keys = false;
        c.feeds.clipboard = false;
        assert!(!DesktopMode::Replace.shortcuts(&c, false).needs_hook());
        c.general.clips_key = false;
        c.feeds.clipboard = true;
        assert!(!DesktopMode::Replace.shortcuts(&c, false).needs_hook());
    }
}
