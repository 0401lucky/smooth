//! Synthetic v0.6.4 exports: no real accounts, notification store or settings are read.
use smooth_core::{
    agents::Maker,
    config::{Agents, Config},
    start::Tile,
};

const OLD: &str = r#"
[general]
language = "zh-CN"
name = "测试资料"
[bar]
pins = ["synthetic-editor", "synthetic-browser"]
start_pins = ["synthetic-browser", "synthetic-editor", "synthetic-other"]
tray_pins = ["app:synthetic:7"]
[home]
notifications = false
[alerts]
codes = false
in_pill = false
agents = "off"
[feeds]
clipboard = false
[ai]
t3 = false
claude = false
claude_code = false
codex = false
"#;

fn old_choices(c: &Config) {
    assert_eq!(c.general.language, "zh-cn");
    assert_eq!(c.general.name, "测试资料");
    assert_eq!(c.bar.pins.as_deref().unwrap(), ["synthetic-editor", "synthetic-browser"]);
    assert_eq!(c.bar.tray_pins, ["app:synthetic:7"]);
    assert!(!c.reads_notifications() && !c.reads_badges() && !c.feeds.clipboard);
    assert!(!c.ai.claude && !c.ai.reads_claude_code(true) && !c.ai.codex && !c.ai.t3 && !c.ai.wsl);
    assert!(!c.ai.ask_claude && !c.ai.ask_codex && !c.ai.orca);
    assert!(!c.pill.lyrics && !c.search.everything && !c.alerts.downloads);
    assert!(Maker::ALL.iter().all(|maker| c.alerts.of(*maker) == Agents::Off));
}

#[test]
fn old_pin_strings_become_real_tiles_and_folder_edits_do_not_touch_sources() {
    let original = Config::parse(OLD);
    for mut c in [original.clone(), Config::given(OLD).unwrap(), Config::default().imported(OLD).unwrap()] {
        old_choices(&c);
        let pins = c.bar.start_pins.as_mut().unwrap();
        let tile = |id: &str| Tile::App(format!("synthetic-{id}"));
        assert_eq!(pins.tiles(None).unwrap(), [tile("browser"), tile("editor"), tile("other")]);
        assert!(pins.group(&tile("browser"), &tile("editor"), "办公"));
        let top = pins.tiles(None).unwrap();
        assert_eq!(top.len(), 2);
        let folder_id = top.iter().find_map(|t| if let Tile::Folder(id) = t { Some(*id) } else { None }).unwrap();
        let inside = pins.tiles(Some(folder_id)).unwrap();
        assert_eq!(inside.len(), 2);
        assert!(inside.contains(&tile("browser")) && inside.contains(&tile("editor")));
        for again in [Config::parse(&c.text().unwrap()), c.imported("[look]\nshadows = 24.0").unwrap(), c.reset(&["look.shadows", "search.start_size", "bar.order"])] {
            old_choices(&again);
            assert_eq!(again.bar.start_pins, c.bar.start_pins);
            assert_eq!(again.bar.start_pins.as_ref().unwrap().tiles(Some(folder_id)).unwrap(), inside);
        }
    }
}

#[test]
fn disabling_notification_reading_also_disables_the_new_badge_database_reader() {
    let mut c = Config::parse(OLD);
    assert!(c.bar.badges, "native icon overlays remain a separate presentation option");
    assert!(!c.reads_badges(), "a default-on visual setting cannot reopen a disabled source");
    for field in ["home.notifications", "alerts.in_pill", "alerts.codes"] {
        c = c.with(&format!("{field} = true")).unwrap();
        assert!(c.reads_badges() && c.reads_notifications(), "{field}");
        let hidden = c.with("bar.badges = false").unwrap();
        assert!(!hidden.reads_badges() && hidden.reads_notifications());
        c = c.with(&format!("{field} = false")).unwrap();
        assert!(!c.reads_badges() && !c.reads_notifications(), "{field}");
    }
}

#[test]
fn reset_can_turn_an_explicit_source_off_but_cannot_reenable_a_connected_legacy_hook() {
    for current in [None, Some(false), Some(true)] {
        let mut c = Config::parse(OLD);
        c.ai.claude_code = current;
        c.ai.wsl = true;
        c.ai.ask_codex = true;
        let changed = c.reset(&["ai.claude_code", "ai.wsl", "ai.ask_codex"]);
        assert_eq!(changed.ai.claude_code, current.map(|_| false));
        assert_eq!(changed.ai.reads_claude_code(true), current.is_none());
        assert!(!changed.ai.wsl && !changed.ai.ask_codex);
        assert_eq!(Config::parse(&changed.text().unwrap()), changed);
        assert_eq!(c.reset(&["look.shadows"]).ai, c.ai);
    }
}

#[test]
fn source_switches_remain_independent_after_live_edit_import_and_restart() {
    let old = Config::parse(OLD);
    for update in ["ai.ask_codex = true", "ai.ask_claude = true", "ai.orca = true", "ai.wsl = true"] {
        for c in [old.changed(update).unwrap(), old.imported(update).unwrap()] {
            assert!(!c.ai.claude && !c.ai.codex && !c.ai.t3 && !c.ai.reads_claude_code(true));
            assert_eq!([c.ai.ask_codex, c.ai.ask_claude, c.ai.orca, c.ai.wsl].into_iter().filter(|on| *on).count(), 1);
            assert!(!c.reads_notifications());
            assert_eq!(Config::parse(&c.text().unwrap()), c);
        }
    }
}
