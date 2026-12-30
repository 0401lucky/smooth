//! Where pictures come from. A key is an app id, a path, or one of these prefixes.
use smooth_platform::image::Pixels;
use smooth_platform::{apps, image, vault, wins};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};

/// Pixels of an app icon; depends on how fine the screens are.
pub static SIZE: AtomicI32 = AtomicI32::new(64);

/// Do full squares get round corners?
pub static ROUND: AtomicBool = AtomicBool::new(false);

/// Pictures that came with notifications.
pub const FACE: &str = "face:";

/// Pictures to look at closely: only a few of them are kept.
pub const BIG: &str = "big:";

/// Capture size and palette together at enqueue time: a slow picture must not be inserted into a
/// new monitor/theme's cache. Non-packaged files don't depend on the palette.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Appearance {
    pub px: i32,
    pub round: bool,
    pub package_dark: Option<bool>,
    // Installed packages can change while workers still hold a previous version's art.
    pub packages: u64,
}
impl Appearance {
    pub fn current(package_dark: Option<bool>, packages: u64) -> Self {
        Self { px: SIZE.load(Relaxed), round: ROUND.load(Relaxed), package_dark, packages }
    }
    pub fn valid_for(self, key: &str, current: Self) -> bool {
        self.px == current.px && self.round == current.round && (self == current || !smooth_core::app_icon::packaged_id(key))
    }
}

pub fn package_versions(apps: &[apps::App]) -> std::collections::BTreeSet<(&str, &str)> {
    apps.iter().filter(|a| smooth_core::app_icon::packaged_id(&a.id)).map(|a| (a.id.as_str(), a.place.as_str())).collect()
}

/// Slow; runs on a worker thread. `window` is one of the app's, if it has any.
pub fn load(key: &str, window: Option<isize>, appearance: Appearance) -> Option<Pixels> {
    // Windows cannot look into the pictures that were copied.
    let ours = |p, max| vault::ours(p).then(|| image::decode(&vault::read(p).ok()?, max).ok()).flatten();
    if let Some(p) = key.strip_prefix("preview:") {
        return ours(p, 256).or_else(|| apps::preview(p, 256));
    }
    if let Some(p) = key.strip_prefix(BIG) {
        let big = crate::jobs::BIG;
        return ours(p, big).or_else(|| image::load(p, big).ok()).or_else(|| apps::preview(p, 256));
    }
    if let Some(p) = key.strip_prefix("wall:") {
        return image::load(p, 280).ok();
    }
    if let Some(p) = key.strip_prefix(FACE) {
        return crate::jobs::notes_permitted().then(|| image::load(p, 128).ok()).flatten();
    }
    if key.starts_with("tray:") || key.is_empty() {
        return None;
    }
    let round = |p| if appearance.round { image::round_off(p) } else { p };
    let ext = std::path::Path::new(key).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    // An icon chosen by the user.
    if key.contains(":\\") && ["png", "jpg", "jpeg", "ico", "webp", "bmp"].contains(&ext.as_str()) {
        return image::load(key, appearance.px.max(96) as u32).ok().map(round);
    }
    // Without an icon in the program Windows would only give a blank one.
    let own = window.filter(|_| matches!(ext.as_str(), "exe" | "lnk") && !apps::has_icon(key)).and_then(wins::icon);
    own.or_else(|| apps::icon_with_theme(key, appearance.px, appearance.package_dark)).or_else(|| apps::sender_icon(key)).or_else(|| window.and_then(wins::icon)).map(round)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_catalog_refresh_changes_the_generation_only_for_package_identity_or_place() {
        let app = |id: &str, place: &str| apps::App { id: id.into(), place: place.into(), ..Default::default() };
        let id = "Fixture_xxxxxxxxxxxxx!App";
        let first = vec![app(id, "v1"), app("Chrome", "elsewhere")];
        assert_eq!(package_versions(&first), package_versions(&[app("Ordinary.Exe", "v5"), app(id, "v1")]));
        assert_ne!(package_versions(&first), package_versions(&[app(id, "v2")]));
        assert_ne!(package_versions(&first), package_versions(&[]));
    }
    #[test]
    fn a_late_package_icon_cannot_overwrite_a_new_theme_or_size() {
        let app = "Fixture.App_xxxxxxxxxxxxx!App";
        let dark = Appearance { px: 64, round: false, package_dark: Some(true), packages: 2 };
        let light = Appearance { package_dark: Some(false), ..dark };
        let accessible = Appearance { package_dark: None, ..dark };
        let bigger = Appearance { px: 96, ..dark };
        let rounded = Appearance { round: true, ..dark };
        let upgraded = Appearance { packages: 3, ..dark };
        assert!(dark.valid_for(app, dark));
        for other in [light, accessible, bigger, upgraded, rounded] {
            assert!(!dark.valid_for(app, other));
            assert!(!other.valid_for(app, dark));
        }
        for key in [r"C:\Icons\ThemeIndependent.png", "Chrome.Work", "tray:3"] {
            assert!(dark.valid_for(key, light));
            assert!(dark.valid_for(key, upgraded));
            assert!(!dark.valid_for(key, bigger));
            assert!(!dark.valid_for(key, rounded));
        }
    }
}
