//! 0.5.1 -> 0.6 compatibility for ordinary settings and user-created data.
//! The five literals below were emitted by the production Config::save /
//! store::save of released fork commit 8fea0356183aa5aac00a312484c65ba698c2d300.
//! All names, app IDs, times and contents are synthetic. No installed app,
//! credentials, network requests, real notifications or user directories are used.

use smooth_core::{
    config::{Config, Island, Week},
    date::Date,
    store::{self, KeptTimer, OwnEvent, ScreenTime, Todo},
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const CONFIG: &str = r##"[general]
language = "en"
name = "Example"
size = "large"
replace_taskbar = false
win_key = false
alt_tab = true
media_keys = false
clips_key = false
clock = "h24"
week_starts_monday = false
welcomed = true
updates = false

[look]
theme = "light"
glass = "solid"
tint = 0.8
accent = "#336699"
font = "Example Font"
style = "calm"
speed = "snappy"
marquee = false
album_colour = false

[bar]
edge = "top"
order = [
    "apps",
    "memory",
    "status",
    "pill",
    "network",
    "tray",
]
all_screens = false
apps_on = "own"
floating_panels = true
hide = "covered"
reserve_space = false
icon_size = 30.0
magnify = false
middle_click_closes = true
labels = false
disk = "activity"
pins = [
    "app.synthetic.notes",
    "app.synthetic.files",
]
hidden_apps = ["app.synthetic.hidden"]
start_pins = []
tray_pins = ["app.synthetic.tray"]

[bar.icons]
"app.synthetic.notes" = "synthetic-icon.png"

[home]
media = true
timer = true
stash = true
todo = true
notifications = true
calendar = true
focus_minutes = 18

[weather]
units = "celsius"

[search]
engine = "google"
files = true
recent = true
all_apps = true

[alerts]
do_not_disturb = false
in_pill = true
codes = true
seconds = 6
agents = "off"
shots = true
muted = []

[games]
step_aside = true
exes = []

[feeds]
github = ""
calendars = []
clipboard = true

[ai]
t3 = true
codex = true
sources = []
number = "fullest"
count = "left"
detail = "rings"
warn = true

[ai.accounts]
"##;

const TODOS: &str = r##"[
  {
    "text": "Draft the example",
    "done": false,
    "day": {
      "y": 2026,
      "m": 3,
      "d": 15
    }
  },
  {
    "text": "First step",
    "done": true,
    "day": {
      "y": 2026,
      "m": 3,
      "d": 14
    }
  }
]"##;

const EVENTS: &str = r##"[
  {
    "title": "Example appointment",
    "start": 1773586800
  },
  {
    "title": "Another example",
    "start": 1773655200
  }
]"##;

const TIMER: &str = r##"{
  "total": 600,
  "left": 90000,
  "at": 1700000000,
  "paused": true,
  "focus": true
}"##;

const SCREEN: &str = r##"{
  "days": {
    "2026-03-14": {
      "Example Editor": 78
    },
    "2026-03-15": {
      "Example Files": 51,
      "Example Notes": 125
    }
  }
}"##;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!("smooth-v05-upgrade-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot make isolated fixture: {e}"),
            }
        }
    }

    fn write(&self, name: &str, bytes: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn table(path: &Path) -> toml::Table {
    std::fs::read_to_string(path).unwrap().parse().unwrap()
}

#[test]
fn old_config_keeps_appearance_pin_order_and_privacy_choices() {
    let root = Fixture::new();
    let path = root.write("config.toml", CONFIG);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), CONFIG);
    let config = Config::load(&path);

    // The existing app IDs, including deliberate empty Start pins, must keep
    // their exact order/case and not fall back to Windows taskbar pins.
    assert_eq!(config.bar.pins.as_deref().unwrap(), ["app.synthetic.notes", "app.synthetic.files"]);
    assert_eq!(config.bar.start_pins, Some(Default::default()));
    assert_eq!(config.bar.order, [Island::Apps, Island::Memory, Island::Status, Island::Pill, Island::Network, Island::Tray,]);
    // Show desktop is a new, opt-in island, not an automatic rearrangement.
    assert!(!config.bar.order.contains(&Island::ShowDesktop));
    assert!(!config.general.updates);
    assert!(!config.general.replace_taskbar);
    assert_eq!(config.look.accent, "#336699");
    assert_eq!(config.home.focus_minutes, 18);

    // Missing new keys default without rewriting the user's file at load.
    assert_eq!(std::fs::read_to_string(&path).unwrap(), CONFIG);
    assert!(!config.ai.claude);
    assert_eq!(config.general.week, Week::Sunday);
    config.save(&path).unwrap();
    let mut newer = table(&path);
    assert_eq!(newer["general"]["week"].as_str(), Some("sunday"), "the selected weekday must migrate, not default");
    assert_eq!(newer["ai"].as_table_mut().unwrap().remove("claude"), Some(toml::Value::Boolean(false)));
    assert_eq!(newer["ai"]["wsl"], toml::Value::Boolean(false));
    // Check EVERY v0.5 key. New sections/keys are allowed, but dropping an old field,
    // changing any pin/map, or restoring a permission fails the per-field comparison.
    for (section, values) in CONFIG.parse::<toml::Table>().unwrap() {
        for (key, value) in values.as_table().unwrap() {
            let expected = if section == "general" && key == "size" {
                assert_eq!(value.as_str(), Some("large"));
                toml::Value::Float(114.0) // The new percentage at the same physical size.
            } else {
                value.clone()
            };
            let actual = newer.get(&section).and_then(|s| s.get(key)).unwrap_or_else(|| panic!("missing old field {section}.{key}"));
            assert_eq!(*actual, expected, "{section}.{key}");
        }
    }
    assert_eq!(Config::load(&path), config);
    assert!(!path.with_extension("broken.toml").exists());
    assert!(!path.with_extension("tmp").exists());
}

// The relevant frozen v0.6.5 General schema (708f4fef): #[serde(default)],
// pub week_starts_monday: bool, default true. Unknown TOML fields are ignored
// by that version's General deserializer. Use precisely that consumer here.
#[derive(serde::Deserialize)]
#[serde(default)]
struct OldWeek {
    week_starts_monday: bool,
}
impl Default for OldWeek {
    fn default() -> Self {
        Self { week_starts_monday: true }
    }
}
fn back_to_old(path: &Path) -> bool {
    let general: OldWeek = table(path).remove("general").unwrap().try_into().unwrap();
    general.week_starts_monday
}

#[test]
fn legacy_weekday_round_trips_in_both_directions_and_rolls_back() {
    let root = Fixture::new();
    for (old, modern, name) in [(true, Week::Monday, "monday"), (false, Week::Sunday, "sunday")] {
        let input = CONFIG.replace("week_starts_monday = false", &format!("week_starts_monday = {old}"));
        let path = root.write("config.toml", &input);
        assert_eq!(back_to_old(&path), old);
        let new = Config::load(&path);
        assert_eq!(new.general.week, modern);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), input, "loading alone does not rewrite an old file");
        new.save(&path).unwrap();
        assert_eq!(table(&path)["general"]["week"].as_str(), Some(name));
        assert_eq!(back_to_old(&path), old, "the fallback executable reads the same explicit choice");
        assert_eq!(Config::load(&path), new, "modern reopen");
        // A legacy program saves its own schema again after rollback.
        let mut rollback = table(&path);
        rollback["general"].as_table_mut().unwrap().remove("week");
        std::fs::write(&path, toml::to_string_pretty(&rollback).unwrap()).unwrap();
        assert_eq!(Config::load(&path).general.week, modern, "upgrading again preserves the old choice");
        // Import and the file watcher receive older exports, too.
        let legacy_fragment = format!("[general]\nweek_starts_monday = {old}");
        assert_eq!(Config::default().changed(&legacy_fragment).unwrap().general.week, modern);
        assert_eq!(Config::given(&legacy_fragment).unwrap().general.week, modern);
        let conflicting = format!("[general]\nweek_starts_monday = {}\nweek = \"{name}\"", !old);
        assert_eq!(Config::parse(&conflicting).general.week, modern);
        assert_eq!(Config::default().changed(&conflicting).unwrap().general.week, modern);
    }
    assert!(Config::default().changed("[general]\nweek_starts_monday = \"not a boolean\"").is_none());
    for (modern, name) in [(Week::Auto, "auto"), (Week::Saturday, "saturday")] {
        let path = root.write("config.toml", "[general]\nweek_starts_monday = false");
        let mut new = Config::load(&path);
        new.general.week = modern;
        new.save(&path).unwrap();
        let saved = table(&path);
        assert_eq!(saved["general"]["week"].as_str(), Some(name));
        assert!(saved["general"].get("week_starts_monday").is_none(), "the legacy schema cannot represent this choice");
        assert_eq!(Config::load(&path).general.week, modern);
    }
}

#[test]
fn new_source_stays_off_when_absent_and_respects_explicit_choice() {
    // The privacy default must also hold for new installs and old configs
    // with both existing AI sources deliberately turned off.
    assert!(!Config::default().ai.claude);
    let disabled = CONFIG.replace("t3 = true", "t3 = false").replace("codex = true", "codex = false");
    let config = Config::parse(&disabled);
    assert!(!config.ai.claude);
    assert!(!config.ai.t3 && !config.ai.codex);
    for enabled in [false, true] {
        let explicit = disabled.replace("[ai]", &format!("[ai]\nclaude = {enabled}"));
        let c = Config::parse(&explicit);
        let root = Fixture::new();
        let path = root.write("config.toml", &explicit);
        c.save(&path).unwrap();
        let after = Config::load(&path);
        assert_eq!(after.ai.claude, enabled);
        assert!(!after.ai.t3 && !after.ai.codex);
    }
}

fn json_equal(path: &Path, expected: &str) {
    let result: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(result, serde_json::from_str::<serde_json::Value>(expected).unwrap());
    assert!(!path.with_extension("bad").exists());
    assert!(!path.with_extension("tmp").exists());
}

#[test]
fn old_user_data_is_read_without_mutation_and_survives_a_save() {
    let root = Fixture::new();
    let todos_path = root.write("todos.json", TODOS);
    let events_path = root.write("events.json", EVENTS);
    let timer_path = root.write("timer.json", TIMER);
    let screen_path = root.write("screen.json", SCREEN);

    let day = Date::new(2026, 3, 15);
    let todos: Vec<Todo> = store::load(&todos_path);
    let events: Vec<OwnEvent> = store::load(&events_path);
    let timer: KeptTimer = store::load(&timer_path);
    let screen: ScreenTime = store::load(&screen_path);
    assert_eq!(todos.len(), 2);
    assert_eq!(todos[0].text, "Draft the example");
    assert!(!todos[0].done);
    assert!(todos[1].done);
    assert_eq!(events[0].start, 1_773_586_800);
    assert_eq!(events[1].title, "Another example");
    assert_eq!(events.len(), 2);
    assert_eq!(timer.now(1_800_000_000), Some(90_000));
    assert!(timer.focus);
    assert_eq!(screen.total(day), 176);
    assert_eq!(screen.top(day, 1), vec![("Example Notes".to_owned(), 125)]);
    assert_eq!(screen.total(day.add(-1)), 78);

    for (path, original) in [(&todos_path, TODOS), (&events_path, EVENTS), (&timer_path, TIMER), (&screen_path, SCREEN)] {
        assert_eq!(std::fs::read_to_string(path).unwrap(), original);
    }
    store::save(&todos_path, &todos).unwrap();
    store::save(&events_path, &events).unwrap();
    store::save(&timer_path, &timer).unwrap();
    store::save(&screen_path, &screen).unwrap();
    json_equal(&todos_path, TODOS);
    json_equal(&events_path, EVENTS);
    json_equal(&timer_path, TIMER);
    json_equal(&screen_path, SCREEN);
    assert_eq!(store::load::<Vec<Todo>>(&todos_path), todos);
    assert_eq!(store::load::<Vec<OwnEvent>>(&events_path), events);
    assert_eq!(store::load::<KeptTimer>(&timer_path), timer);
    assert_eq!(store::load::<ScreenTime>(&screen_path).days, screen.days);
}

#[test]
fn previously_installed_status_line_does_not_opt_in_to_desktop_history() {
    let cfg = Config::parse(CONFIG);
    assert!(!cfg.ai.claude);
    assert!(cfg.ai.reads_claude_code(true), "preserve the user's installed 0.5 hook");
    assert!(!cfg.ai.reads_claude_code(false));
    let saved = Config::parse(&toml::to_string(&cfg).unwrap());
    assert!(saved.ai.reads_claude_code(true) && !saved.ai.claude);
    let off = Config::parse("[ai]\nclaude=false\nclaude_code=false");
    assert!(!off.ai.reads_claude_code(true) && !off.ai.claude);
    let desktop = Config::parse("[ai]\nclaude=true\nclaude_code=false");
    assert!(desktop.ai.claude && !desktop.ai.reads_claude_code(true));
}
