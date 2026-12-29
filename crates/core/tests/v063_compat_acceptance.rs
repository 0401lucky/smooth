//! Handcrafted v0.6.3 schema fixture, synthetic only. This is a model boundary check,
//! not a substitute for the actual installed and portable GUI upgrade on a hosted Windows runner.
use smooth_core::config::{Config, Island, Tile, Zone};

const OLD: &str = r#"
[general]
language = "zh-CN"
name = "Synthetic Win10"
updates = false
size = "larger"
replace_taskbar = false
[look]
theme = "light"
[bar]
order = ["disk", "tray", "status", "pill", "apps", "show-desktop"]
all_screens = false
pins = ["A-APP", "B-APP"]
start_pins = []
tray_pins = ["guid:00000000-0000-0000-0000-000000000001", "app:sample:42"]
[bar.icons]
A-APP = "synthetic.png"
[home]
notifications = false
[alerts]
codes = false
in_pill = false
[feeds]
github = ""
calendars = []
clipboard = false
[ai]
claude = false
claude_code = false
codex = false
t3 = false
sources = []
"#;

fn assert_synthetic_profile(c: &Config) {
    assert_eq!(c.general.language, "zh-cn");
    assert_eq!(c.general.name, "Synthetic Win10");
    assert_eq!(c.general.size, 130.0);
    assert!(!c.general.updates && !c.general.replace_taskbar);
    let b = &c.bar;
    assert!(!b.all_screens);
    assert_eq!(b.pins.as_deref().unwrap(), ["A-APP", "B-APP"]);
    assert_eq!(b.start_pins.as_ref().unwrap().0.len(), 0);
    assert_eq!(b.tray_pins, ["guid:00000000-0000-0000-0000-000000000001", "app:sample:42"]);
    assert_eq!(b.icons.get("A-APP").unwrap(), "synthetic.png");
    assert_eq!(b.zone(Island::ShowDesktop), Some(Zone::Right));
    assert_eq!(b.zone(Island::Tray), Some(Zone::Middle));
    assert_eq!(b.order, [Island::Disk, Island::Tray, Island::Status, Island::Pill, Island::Apps]);
    assert!(!c.feeds.clipboard && !c.reads_notifications() && !c.ai.codex && !c.ai.t3 && !c.ai.claude);
    assert!(!c.ai.wsl);
    assert!(!c.ai.reads_claude_code(true)); // even if the old hook is still present
    assert!(c.ai.sources.is_empty() && c.feeds.github.is_empty() && c.feeds.calendars.is_empty());
    for tile in [Tile::DarkMode, Tile::Airplane, Tile::Hotspot, Tile::Vpn, Tile::BatterySaver, Tile::Microphones] {
        assert!(!c.quick.tiles.contains(&tile), "upstream system control {tile:?} was not previously selected");
    }
}

#[test]
fn old_one_row_and_opt_outs_survive_the_new_three_zone_schema_and_export_import() {
    let base = Config::parse(OLD);
    assert_synthetic_profile(&base);
    let imported = Config::given(&format!("\u{feff}{OLD}")).unwrap();
    assert_synthetic_profile(&imported);
    let exported = imported.text().unwrap();
    let again = Config::given(&exported).unwrap();
    assert_eq!(again, imported);
    assert_synthetic_profile(&again);
    assert!(Config::given("[unrelated]\nlabel = 'synthetic'").is_none());
}

#[test]
fn old_size_names_do_not_reset_neighboring_privacy_or_layout_preferences() {
    for (name, percent) in [("small", 88.0), ("normal", 100.0), ("large", 114.0), ("larger", 130.0)] {
        let c = Config::parse(&OLD.replace("size = \"larger\"", &format!("size = \"{name}\"")));
        assert_eq!(c.general.size, percent, "{name}");
        assert!(!c.general.updates && !c.general.replace_taskbar);
        assert_eq!(c.bar.zone(Island::Tray), Some(Zone::Middle));
        assert!(!c.feeds.clipboard && !c.reads_notifications() && !c.ai.reads_claude_code(true));
    }
}

#[test]
fn live_partial_external_edits_never_reset_absent_sources_or_other_user_choices() {
    let current = Config::parse(OLD);
    let changed = current.changed("[bar]\ndistance = 7.0").unwrap();
    assert_synthetic_profile(&changed);
    assert_eq!(changed.bar.distance, 7.0);
    for text in ["[unrelated]\nkey='value'", "[unknown]", "[general]\nunknown = true", "[ai]\nwsl = ", "[ai]\ncodex = 'wrong'"] {
        assert!(current.changed(text).is_none(), "{text}");
    }
    let wsl = current.changed("[ai]\nwsl = true").unwrap();
    assert!(wsl.ai.wsl && !wsl.ai.t3 && !wsl.ai.claude);
    assert!(wsl.changed("[general]\nname='Example'").unwrap().ai.wsl);
    let disabled = wsl.changed("[ai]\nwsl = false").unwrap();
    assert_synthetic_profile(&disabled);
}

#[test]
fn import_live_and_cli_read_the_same_encodings_without_modifying_the_source() {
    use smooth_core::{config::read_language, store::settings_text};
    use std::{fs, io::ErrorKind};
    let dir = std::env::temp_dir().join(format!("smooth-064-settings-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("external.toml");
    let original = Config::parse(OLD);
    let edit = "[general]\nlanguage = 'zh-CN'\nname = '合成配置🦀'";
    let utf16 = [0xff, 0xfe].into_iter().chain(edit.encode_utf16().flat_map(u16::to_le_bytes)).collect::<Vec<_>>();
    for bytes in [edit.as_bytes().to_vec(), [b"\xef\xbb\xbf".as_slice(), edit.as_bytes()].concat(), utf16] {
        fs::write(&file, &bytes).unwrap();
        let text = settings_text(&file).unwrap();
        for after in [original.changed(&text), original.imported(&text)] {
            let c = after.unwrap();
            assert_eq!(c.general.name, "合成配置🦀");
            assert_eq!(c.general.language, "zh-cn");
            assert!(!c.ai.t3 && !c.ai.codex && !c.ai.wsl && !c.ai.claude && !c.reads_notifications());
        }
        assert_eq!(read_language(&file), "zh-cn");
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
    for bytes in [vec![0x81], vec![0xff, 0xfe, 0x42], vec![0xff, 0xfe, 0, 0xd8], vec![b'a'; 4 * 1024 * 1024 + 1]] {
        fs::write(&file, &bytes).unwrap();
        assert_eq!(settings_text(&file).unwrap_err().kind(), ErrorKind::InvalidData);
        assert_eq!(read_language(&file), "auto");
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn legacy_live_replacement_and_new_partial_edits_do_not_confuse_zone_ownership() {
    let current = Config::default();
    let after = current.changed(OLD).unwrap();
    assert_synthetic_profile(&after);
    assert_eq!(after.bar, Config::parse(OLD).bar);
    // A contemporary edit of the middle row alone is not evidence of the old single-row schema.
    let modern = current.changed("[bar]\norder = ['apps', 'show-desktop']").unwrap();
    assert_eq!(modern.bar.zone(Island::ShowDesktop), Some(Zone::Middle));
}
