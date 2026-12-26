//! Test the real preference → locale → translated labels path without changing another test's display language.
use smooth_core::config::Config;
use smooth_core::i18n::{set_language, tr, Locale};
use std::collections::BTreeMap;

const PL: &str = include_str!("../src/pl.txt");
const ZH_CN: &str = include_str!("../src/zh-CN.txt");

// Named placeholders can be reordered by the translator, but not lost, renamed or repeated.
fn placeholders(mut text: &str) -> Vec<&str> {
    let mut result = Vec::new();
    while let Some((before, after)) = text.split_once('{') {
        assert!(!before.contains('}'), "unmatched closing brace: {text}");
        let (name, tail) = after.split_once('}').expect("unclosed translation placeholder");
        assert!(!name.contains('{'), "unclosed translation placeholder: {name}");
        result.push(name);
        text = tail;
    }
    assert!(!text.contains('}'), "unmatched closing brace: {text}");
    result.sort_unstable();
    result
}

fn entries(text: &str) -> BTreeMap<&str, &str> {
    let mut table = BTreeMap::new();
    for line in text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let (en, value) = line.split_once(" = ").unwrap_or_else(|| panic!("invalid translation line: {line}"));
        assert!(!en.is_empty() && !value.is_empty(), "{line}");
        assert_eq!(en.trim(), en, "{line}");
        assert_eq!(value.trim(), value, "{line}");
        assert_eq!(placeholders(en), placeholders(value), "lost or added placeholder: {line}");
        assert!(table.insert(en, value).is_none(), "duplicate key: {en}");
    }
    table
}

#[test]
fn chinese_covers_all_existing_polish_keys() {
    let (polish, chinese) = (entries(PL), entries(ZH_CN));
    for en in polish.keys() {
        assert!(chinese.contains_key(en), "missing Chinese translation: {en}");
    }
}

#[test]
fn quick_settings_follows_the_saved_choice_without_changing_english_keys() {
    let chinese = entries(ZH_CN);
    let polish = entries(PL);
    let keys = ["Quiet", "Focus", "Light", "Screenshot", "Colour picker", "Night light", "Cast", "Accessibility", "Bluetooth", "Sound", "Power", "In the background", "Pin icons"];
    let chinese_display = Locale::system("zh-Hans-SG", "en-US");
    // Includes switching away and back in the same process to exercise the cached tables.
    for (setting, display, locale) in [("auto", chinese_display, Locale::ZhCn), ("pl", chinese_display, Locale::Pl), ("en", chinese_display, Locale::En), ("zh-cn", Locale::En, Locale::ZhCn)] {
        let cfg = Config::parse(&format!("[general]\nlanguage = \"{setting}\""));
        let saved = Config::parse(&toml::to_string_pretty(&cfg).unwrap());
        assert_eq!(saved.general.language.resolve(display), locale);
        set_language(saved.general.language.resolve(display));
        for en in keys {
            let want = match locale {
                Locale::ZhCn => chinese[en],
                Locale::Pl => polish[en],
                Locale::En => en,
            };
            assert_eq!(tr(en), want);
            if locale == Locale::ZhCn {
                assert_ne!(tr(en), en, "{en} still appears in English");
            }
        }
        // App names, Wi-Fi networks, and unknown English keys are not looked up by value.
        assert_eq!(tr("Smooth QA • SSID"), "Smooth QA • SSID");
        assert_eq!(tr("Wi-Fi"), "Wi-Fi");
    }
    set_language(Locale::En);
}
