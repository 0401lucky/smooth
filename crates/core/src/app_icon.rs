//! An app's own unpackaged-looking taskbar art. Never remove a background by guessing its colour.

/// A packaged AUMID, not an EXE, a shortcut path, a URL or an app's own arbitrary identifier.
/// This only avoids needless work; Windows and the exact application in its manifest establish identity.
pub fn packaged_id(id: &str) -> bool {
    let Some((family, app)) = id.split_once('!') else { return false };
    let Some((name, publisher)) = family.rsplit_once('_') else { return false };
    let simple = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    id.len() <= 130 && simple(name) && publisher.len() == 13 && publisher.bytes().all(|b| b.is_ascii_alphanumeric()) && simple(app)
}

/// Only the publisher's explicit taskbar art for this background. Don't guess the colour of an
/// unlabelled, differently themed, or high-contrast logo. The shell remains the fallback.
/// The recommended target sizes bound both lookups and memory; never crawl an assets folder.
pub fn unplated_names(stem: &str, requested: u32, dark: bool) -> impl Iterator<Item = String> + '_ {
    let mut sizes: [u32; 16] = [16, 20, 24, 30, 32, 36, 40, 44, 48, 60, 64, 72, 80, 96, 128, 256];
    sizes.sort_unstable_by_key(|&s| (s < requested, s.abs_diff(requested)));
    let alt = if dark { "altform-unplated" } else { "altform-lightunplated" };
    sizes.into_iter().flat_map(move |s| [format!("{stem}.targetsize-{s}_{alt}.png"), format!("{stem}.{alt}_targetsize-{s}.png")]).chain(std::iter::once_with(move || format!("{stem}.{alt}.png")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_package_shaped_ids_are_candidates() {
        for id in ["A.B-1_xxxxxxxxxxxxx!One", "Pkg_1234567890123!With.Dash-2"] {
            assert!(packaged_id(id));
        }
        for id in ["", "Chrome", "Chrome.UserData.Profile", "Pkg!App", "Pkg_bad!One", "Pkg_1234567890123!A!B", r"C:\Foo_1234567890123!App.exe", "preview:Pkg_1234567890123!App"] {
            assert!(!packaged_id(id), "{id}");
        }
    }
    #[test]
    fn only_theme_correct_publisher_assets_are_tried() {
        for dark in [true, false] {
            let s: Vec<_> = unplated_names("One.Logo", 42, dark).collect();
            let alt = if dark { "altform-unplated" } else { "altform-lightunplated" };
            assert_eq!(s[0], format!("One.Logo.targetsize-44_{alt}.png"));
            assert_eq!(s[1], format!("One.Logo.{alt}_targetsize-44.png"));
            assert_eq!(s.last().unwrap(), &format!("One.Logo.{alt}.png"));
            assert!(s.iter().all(|f| f.contains(alt)));
            assert_eq!(s.len(), 33);
            assert_eq!(s.iter().collect::<std::collections::HashSet<_>>().len(), s.len());
        }
        assert!(unplated_names("App", 64, false).next().unwrap().contains("targetsize-64_"));
        assert!(unplated_names("App", 512, true).next().unwrap().contains("targetsize-256_"));
    }
}
