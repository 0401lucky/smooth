// The real task menu and Start command, using only made-up catalog entries and windows.
use super::*;
use smooth_core::config::{AppsOn, Config};
use smooth_core::tasks::{Shortcut, Task, EXPLORER};
use smooth_platform as os;

fn state() -> State {
    let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
    st.main = 1;
    st.cfg.bar.all_screens = true;
    st.cfg.bar.apps_on = AppsOn::Own;
    st
}

fn app(st: &mut State, id: &str, name: &str, target: &str, plain: bool) {
    st.apps.push(os::apps::App { id: id.into(), name: name.into(), target: target.into(), plain_target: plain, ..Default::default() });
}

fn window(st: &mut State, owner: &str, aumid: &str, exe: &str, monitor: isize) {
    let hwnd = 100 + st.wins.len() as isize;
    st.wins.push(os::wins::Win { hwnd, pid: 1, title: "Sample window".into(), aumid: aumid.into(), exe: exe.into(), minimized: true, monitor });
    st.owner.insert(hwnd, owner.into());
    if let Some(task) = st.tasks.iter_mut().find(|t| t.id == owner) {
        task.windows.push(hwnd);
    } else {
        st.tasks.push(Task { id: owner.into(), windows: vec![hwnd], pinned: true });
    }
}

/// Capture synthetic windows, then use the same owner resolver and arrangement as App::windows.
fn group(st: &mut State, list: &[(&str, &str)]) {
    st.wins.clear();
    st.owner.clear();
    let apps: Vec<_> = st.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
    let mut pairs = Vec::new();
    for (i, &(aumid, exe)) in list.iter().enumerate() {
        let hwnd = 100 + i as isize;
        let id = smooth_core::tasks::window_task(aumid, exe, &st.shortcuts, &apps).to_owned();
        pairs.push((hwnd, id.clone()));
        st.owner.insert(hwnd, id);
        st.wins.push(os::wins::Win { hwnd, pid: 1, title: "Test window".into(), aumid: aumid.into(), exe: exe.into(), minimized: false, monitor: 1 });
    }
    let pins = st.pins().to_vec();
    st.tasks = smooth_core::tasks::arrange(&mut st.order, &pins, &pairs, &st.cfg.bar.hidden_apps);
}

fn rows(st: &State, monitor: isize, menu: Menu) -> Vec<Item> {
    items(st, Ctx { monitor, ..crate::ui::tests::screen(1080.0) }, &menu).into_iter().flatten().collect()
}

fn normal(menu: &[Item]) -> Option<(&str, &str)> {
    let mut normal = menu.iter().filter_map(|i| match &i.act {
        Act::Launch(id) => Some((i.label.as_str(), id.as_str())),
        _ => None,
    });
    let first = normal.next();
    assert!(normal.next().is_none(), "only one normal launch row");
    first
}

#[test]
fn each_monitor_offers_the_actual_start_entry_without_redirecting_task_commands() {
    const PIN: &str = r"C:\Pins\Sample work.lnk";
    const EXE: &str = r"C:\Vendor\Sample.exe";
    let mut st = state();
    let id = "Example.Sample";
    let name = "样例 / Sample Browser";
    app(&mut st, id, name, EXE, true);
    st.shortcuts.push(Shortcut { id: "Example.Sample.Work".into(), program: String::new(), file: PIN.into() });
    window(&mut st, PIN, "Example.Sample.Work", EXE, 1);
    window(&mut st, PIN, "Example.Sample.Work", EXE, 2);
    let start = rows(&st, 1, Menu::StartApp(id.into()));
    for monitor in [1, 2] {
        let bar = rows(&st, monitor, Menu::App(PIN.into()));
        assert_eq!(normal(&bar), Some((name, normal(&start).unwrap().1)));
        assert!(matches!(&bar[0].icon, IconRef::App(i) if i == id));
        assert!(bar.iter().any(|i| matches!(&i.act, Act::NewWindow(t) if t == PIN)));
        assert!(bar.iter().any(|i| matches!(&i.act, Act::Admin(t) if t == PIN)));
        assert!(bar.iter().any(|i| matches!(&i.act, Act::Unpin(t) if t == PIN)));
        assert!(bar.iter().any(|i| matches!(&i.act, Act::CloseApp(t) if t == PIN)));
        assert!(bar.iter().any(|i| matches!(&i.act, Act::HideApp(t) if t == PIN)));
        assert!(bar.iter().any(|i| matches!(&i.act, Act::EndTask(t) if t == PIN)));
    }
    // An unseen conflicting window on another monitor invalidates the fallback on both.
    st.wins[1].exe = r"C:\Other\Sample.exe".into();
    for monitor in [1, 2] {
        assert_eq!(normal(&rows(&st, monitor, Menu::App(PIN.into()))), None);
    }
}

#[test]
fn exact_registered_targets_keep_their_identity_and_closed_pins_open_as_before() {
    let mut st = state();
    let exe = r"C:\Sample\app.exe";
    for (id, name, program, plain) in [("Sample.PinnedWork", "Sample Work", exe, false), ("Family_x!Sample", "Sample Store App", "", false), (EXPLORER, "Explorer", "", false)] {
        app(&mut st, id, name, program, plain);
        let closed = rows(&st, 1, Menu::App(id.into()));
        assert_eq!(normal(&closed), Some((tr("Open"), id)));
        assert!(!closed.iter().any(|i| matches!(&i.act, Act::NewWindow(_))));
        window(&mut st, id, id, program, 1);
        let bar = rows(&st, 1, Menu::App(id.into()));
        let start = rows(&st, 1, Menu::StartApp(id.into()));
        assert_eq!(normal(&bar), Some((name, normal(&start).unwrap().1)));
        assert_eq!(bar.iter().any(|i| matches!(&i.act, Act::EndTask(_))), id != EXPLORER);
    }
}

#[test]
fn missing_ambiguous_or_game_rows_never_guess_an_application() {
    let mut st = state();
    let exe = r"C:\Tests\shared.exe";
    let pin = r"C:\Pins\Unknown.lnk";
    window(&mut st, pin, "Unknown", exe, 1);
    assert_eq!(normal(&rows(&st, 1, Menu::App(pin.into()))), None);
    app(&mut st, "Specific", "Only with arguments", exe, false);
    assert_eq!(normal(&rows(&st, 1, Menu::App(pin.into()))), None);
    app(&mut st, "One", "Same display name", exe, true);
    app(&mut st, "Two", "Same display name", exe, true);
    let ambiguous = rows(&st, 1, Menu::App(pin.into()));
    assert_eq!(normal(&ambiguous), None);
    assert!(ambiguous.iter().any(|i| matches!(&i.act, Act::NewWindow(id) if id == pin)));
    let game = "steam://rungameid/123";
    app(&mut st, game, "Example game", "", false);
    window(&mut st, game, "", "", 1);
    let playing = rows(&st, 1, Menu::App(game.into()));
    assert_eq!(normal(&playing), None);
    assert!(!playing.iter().any(|i| matches!(&i.act, Act::NewWindow(_) | Act::Admin(_))));
}

#[test]
fn an_open_menu_tracks_the_catalog_even_when_the_label_does_not_change() {
    use crate::views::{topic, topics};
    let mut st = state();
    let profile = r"C:\Pins\Profile.lnk";
    let exe = r"C:\Sample\sample.exe";
    window(&mut st, profile, "Sample.Profile", exe, 1);
    let menu = Menu::App(profile.into());
    let refresh = topics(&What::Menu(menu.clone()));
    for bit in [topic::APPS, topic::ICONS, topic::VIEW] {
        assert_ne!(refresh & bit, 0);
    }
    assert_eq!(normal(&rows(&st, 1, menu.clone())), None);
    app(&mut st, "Before", "Sample", exe, true);
    assert_eq!(normal(&rows(&st, 1, menu.clone())), Some(("Sample", "Before")));
    st.apps[0].id = "After".into();
    st.cfg.bar.icons.insert("After".into(), "fixture.png".into());
    let updated = rows(&st, 1, menu);
    assert_eq!(normal(&updated), Some(("Sample", "After")));
    assert!(matches!(&updated[0].icon, IconRef::App(key) if key == "fixture.png"));
}

#[test]
fn profiles_in_one_running_browser_do_not_hide_its_ordinary_start_entry() {
    let exe = r"C:\Apps\Sample\browser.exe";
    let browser = "Sample.Browser";
    let mut st = state();
    app(&mut st, browser, "Sample Browser", exe, true);
    window(&mut st, browser, "Unregistered.Work", exe, 1);
    window(&mut st, browser, "Unregistered.Personal", exe, 2);
    for extra in [None, Some(browser)] {
        if let Some(aumid) = extra {
            window(&mut st, browser, aumid, exe, 2);
        }
        for monitor in [1, 2] {
            assert_eq!(normal(&rows(&st, monitor, Menu::App(browser.into()))), Some(("Sample Browser", browser)));
        }
    }
    // Catalogued PWA / profiles are real identities, not just alternate spellings for
    // the same executable. Even a browser task's own ID must not override them.
    app(&mut st, "Registered.WebApp", "Sample web app", exe, false);
    window(&mut st, browser, "Registered.WebApp", exe, 2);
    for monitor in [1, 2] {
        assert_eq!(normal(&rows(&st, monitor, Menu::App(browser.into()))), None);
    }
}

#[test]
fn a_full_running_task_menu_still_reaches_its_last_action_on_a_scaled_screen() {
    use crate::layout;
    let mut st = state();
    let pin = r"C:\Pins\Sample.lnk";
    let exe = r"C:\Sample\sample.exe";
    window(&mut st, pin, "Sample.Work", exe, 1);
    window(&mut st, pin, "Sample.Work", exe, 1);
    let menu = Menu::App(pin.into());
    let small = Ctx { apps: 1, monitor: 1, w: 640., h: 360. }; // 1280 x 720 at 200%
    let large = Ctx { w: 1920., h: 1080., ..small };
    let old_height = heights(large, &menu, &items(&st, small, &menu)).1;
    app(&mut st, "Sample", "Sample", exe, true);
    let entries = items(&st, small, &menu);
    assert_eq!(entries.iter().flatten().count(), 10, "launch, location, all windows, pin and both close actions");
    let (row, h) = heights(small, &menu, &entries);
    assert!((22.0..ROW).contains(&row));
    let max_h = small.h - 2.0 * layout::MARGIN;
    assert!(h <= max_h + 0.01);
    for (x, y) in [(2., 358.), (638., 2.), (638., 358.)] {
        let r = layout::at(&st, small, x, y, (240., h));
        assert!(r.x >= layout::MARGIN && r.right() <= small.w - layout::MARGIN && r.y >= layout::MARGIN && r.bottom() <= small.h - layout::MARGIN + 0.01);
    }
    assert_eq!(heights(large, &menu, &entries), (ROW, old_height + ROW));
}

#[test]
fn app_jumps_keep_both_launch_actions_in_reach_and_overlong_menus_scroll() {
    let mut st = state();
    let exe = r"C:\Apps\Browser\chrome.exe";
    app(&mut st, "Chrome", "Google Chrome", exe, true);
    window(&mut st, "Chrome", "Chrome", exe, 1);
    st.jumps = vec![jumps::Group { title: "Recent".into(), jumps: (0..12).map(|n| jumps::Jump { label: format!("Folder {n}"), exe: exe.into(), args: String::new() }).collect() }];
    let m = Menu::App("Chrome".into());
    let small = Ctx { apps: 1, monitor: 1, w: 640.0, h: 240.0 };
    let entries = items(&st, small, &m);
    let rows: Vec<_> = entries.iter().flatten().collect();
    assert!(matches!(&rows[0].act, Act::Launch(id) if id == "Chrome"));
    assert!(matches!(&rows[1].act, Act::NewWindow(id) if id == "Chrome"));
    assert!(rows.iter().any(|i| matches!(i.act, Act::Jump(_, _))));
    assert!(matches!(&rows.last().unwrap().act, Act::CloseApp(id) if id == "Chrome"));
    assert!(scrolls(small, &m, &entries));
    let (row, h) = heights(small, &m, &entries);
    assert_eq!(row, ROW);
    assert!(h <= small.h - 2.0 * crate::layout::MARGIN && h < height(&entries, row));
}

// The language list shares the menu renderer with running applications. A blank marker is
// not a glyph to draw, and each selection belongs to the corresponding locale, not an app.
#[test]
fn language_menu_keeps_only_the_selected_check_and_its_own_actions() {
    let mut st = state();
    let locales = smooth_core::i18n::locales();
    for selected in [smooth_core::i18n::AUTO, "zh-cn", "zh-tw"] {
        st.cfg.general.language = selected.into();
        let entries = rows(&st, 1, Menu::Language);
        assert_eq!(entries.len(), 1 + locales.len());
        let options = std::iter::once((smooth_core::i18n::AUTO, tr("Auto"))).chain(locales.iter().map(|l| (l.code, l.name())));
        for (entry, (code, name)) in entries.iter().zip(options) {
            assert_eq!(entry.label, name);
            assert_eq!(entry.icon, IconRef::Glyph(if selected == code { g::CHECK } else { NONE }));
            let Act::Set(select) = &entry.act else { panic!("a language row should choose a language") };
            let mut config = Config::default();
            select(&mut config);
            assert_eq!(config.general.language, code);
        }
    }
}

mod chrome_menu;
mod hosted_chrome;
mod native;
