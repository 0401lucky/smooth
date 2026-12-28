//! An app's own unpackaged-looking taskbar art. Never remove a background by guessing its colour.

/// A packaged AUMID, not an EXE, a shortcut path, a URL or an app's own arbitrary identifier.
/// This only avoids needless work; Windows and the exact application in its manifest establish identity.
pub fn packaged_id(id: &str) -> bool {
    let Some((family, app)) = id.split_once('!') else { return false };
    let Some((name, publisher)) = family.rsplit_once('_') else { return false };
    let simple = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    id.len() <= 130 && simple(name) && publisher.len() == 13 && publisher.bytes().all(|b| b.is_ascii_alphanumeric()) && simple(app)
}

/// Search one publisher-qualified set at a time. The original unplated form predates the
/// shell light theme; some apps (including Terminal) do not ship a separate light variant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskbarArt {
    Standard,
    Light,
    StandardOnLight,
}

impl TaskbarArt {
    pub fn for_theme(dark: bool) -> &'static [Self] {
        if dark {
            &[Self::Standard]
        } else {
            &[Self::Light, Self::StandardOnLight]
        }
    }

    /// Prefer a larger source to upscaling. Never crawl folders or try plain, high-contrast
    /// or explicitly theme-dark assets. All light-specific sizes precede the fallback.
    pub fn names(self, stem: &str, requested: u32) -> impl Iterator<Item = String> + '_ {
        unplated_names(stem, requested, self != Self::Light)
    }

    /// Never alter pixels. When using standard artwork *in place of* a light-specific asset,
    /// check that at least half the ink contrasts 3:1, per Microsoft's app icon design guidance:
    /// <https://learn.microsoft.com/en-us/windows/apps/design/iconography/app-icon-design#color-contrast>.
    /// Our conservative light reference is #e0e0e0, not a sample of the user's wallpaper or
    /// an imitation of Explorer. Ignore transparent padding, but not an otherwise empty canvas
    /// with a single dark speck: require contrasting ink across at least 1/32 of the image.
    pub fn accepts(self, pixels: &[[u8; 4]]) -> bool {
        if pixels.is_empty() || pixels.len() > 256 * 256 {
            return false;
        }
        if self != Self::StandardOnLight {
            return pixels.iter().any(|p| p[3] != 0);
        }
        use crate::color::{rgb, Color};
        const LIGHT: Color = rgb(0xe0e0e0);
        let max_luminance = (LIGHT.luminance() + 0.05) / 3.0 - 0.05;
        let (mut ink, mut contrasting) = (0u32, 0u32);
        for &[b, g, r, a] in pixels {
            if a == 0 {
                continue;
            }
            // WIC supplies premultiplied BGRA. Composite it exactly once, for this test only.
            let backdrop = LIGHT.r * (1.0 - f32::from(a) / 255.0);
            let channel = |v| f32::from(v) / 255.0 + backdrop;
            let painted = Color { r: channel(r), g: channel(g), b: channel(b), a: 1.0 };
            ink += u32::from(a);
            if painted.luminance() <= max_luminance {
                contrasting += u32::from(a);
            }
        }
        contrasting * 2 >= ink && contrasting * 32 >= 255 * pixels.len() as u32
    }
}

/// The original single-form filename query. For fallback ordering and readability use
/// [`TaskbarArt::for_theme`] rather than treating these as all of a package's choices.
pub fn unplated_names(stem: &str, requested: u32, standard: bool) -> impl Iterator<Item = String> + '_ {
    let mut sizes: [u32; 16] = [16, 20, 24, 30, 32, 36, 40, 44, 48, 60, 64, 72, 80, 96, 128, 256];
    sizes.sort_unstable_by_key(|&s| (s < requested, s.abs_diff(requested)));
    let alt = if standard { "altform-unplated" } else { "altform-lightunplated" };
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
    fn tries_whole_light_set_before_only_the_standard_unplated_set() {
        use TaskbarArt::*;
        assert_eq!(TaskbarArt::for_theme(true), &[Standard]);
        assert_eq!(TaskbarArt::for_theme(false), &[Light, StandardOnLight]);
        assert!(unplated_names("Logo", 32, false).eq(Light.names("Logo", 32)));
        assert!(unplated_names("Logo", 32, true).eq(Standard.names("Logo", 32)));
        for form in [Standard, Light, StandardOnLight] {
            let s: Vec<_> = form.names("One.Logo", 42).collect();
            let alt = if form == Light { "altform-lightunplated" } else { "altform-unplated" };
            assert_eq!(s[0], format!("One.Logo.targetsize-44_{alt}.png"));
            assert_eq!(s[1], format!("One.Logo.{alt}_targetsize-44.png"));
            assert_eq!(s.last().unwrap(), &format!("One.Logo.{alt}.png"));
            assert!(s.iter().all(|f| f.contains(alt) && !f.contains("contrast-") && !f.contains("theme-")));
            assert_eq!(s.len(), 33);
            assert_eq!(s.iter().collect::<std::collections::HashSet<_>>().len(), s.len());
        }
        assert!(Light.names("App", 64).next().unwrap().contains("targetsize-64_"));
        assert!(StandardOnLight.names("App", 512).next().unwrap().contains("targetsize-256_"));
    }

    #[test]
    fn standard_on_light_measures_painted_ink_not_hue_or_transparent_padding() {
        use TaskbarArt::*;
        let (white, black, clear) = ([255, 255, 255, 255], [0, 0, 0, 255], [0, 0, 0, 0]);
        assert!(!StandardOnLight.accepts(&[white; 16]));
        assert!(Light.accepts(&[white; 16]) && Standard.accepts(&[white; 16]));
        assert!(!Light.accepts(&[clear; 16]));
        assert!(StandardOnLight.accepts(&[[255, 0, 0, 255]; 16])); // Opaque publisher blue is legitimate.
        assert!(!StandardOnLight.accepts(&[[0, 0, 0, 40]; 16])); // Faint black is light after compositing.
        assert!(StandardOnLight.accepts(&[[0, 0, 0, 200]; 16]));
        let mut icon = [clear; 64];
        icon[0] = black;
        assert!(!StandardOnLight.accepts(&icon), "one stray speck is not a glyph");
        icon[1] = black;
        icon[2..4].fill(white);
        assert!(StandardOnLight.accepts(&icon), "half the visible ink and 1/32 of the canvas");
        icon[4] = white;
        assert!(!StandardOnLight.accepts(&icon), "less than half the visible ink");
        assert!(!StandardOnLight.accepts(&[]) && !StandardOnLight.accepts(&[clear; 16]));
    }
}
