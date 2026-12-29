// Native Shell shortcuts and offscreen visuals only. Never touch a user's Start menu or browser.
use super::*;
use smooth_compose::Gfx;
use smooth_core::config::Island;
use std::path::Path;
use windows::core::HSTRING;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};

fn shortcut(dir: &Path, name: &str, exe: &Path, args: &str) -> os::apps::App {
    let path = dir.join(format!("{name}.lnk"));
    os::apps::write_link(&path, exe.to_str().unwrap(), args, "Synthetic Start entry").unwrap();
    let shell: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path.to_str().unwrap()), None) }.unwrap();
    let (mut app, _) = os::apps::catalog_entry(&shell).expect("read the actual link by the same path as the Start catalog");
    // A temporary .lnk is not registered under AppsFolder. ShellExecute its actual absolute
    // path; its display name, executable, and launch classification are untouched.
    app.id = path.to_str().unwrap().to_owned();
    assert!(app.name.starts_with(name));
    assert_eq!(std::fs::canonicalize(&app.target).unwrap(), std::fs::canonicalize(exe).unwrap(), "Windows may expand an 8.3 temporary path while reading its link");
    app
}

fn spots(gfx: &Gfx, st: &State, what: &What) -> Vec<Spot> {
    let ctx = Ctx { apps: 10, monitor: 1, w: 1280., h: 720. };
    let (w, h) = crate::views::size(st, &gfx.shared, ctx, what);
    let mut spots = Vec::new();
    gfx.offscreen(w.ceil() as u32, h.ceil() as u32, 1., |p| spots = crate::render::view(p, st, ctx, what, rect(0., 0., w, h), 0.).spots).unwrap();
    spots
}

// In the bar and a context menu the topmost spot under the pointer receives the button.
fn hit(spots: &[Spot], r: smooth_core::Rect) -> &Spot {
    spots.iter().rfind(|s| s.r.contains(r.cx(), r.cy())).unwrap()
}

fn right_click(gfx: &Gfx, st: &State, id: &str) -> Vec<Spot> {
    let bar = spots(gfx, st, &What::Island(Island::Apps));
    let button = bar.iter().find(|s| matches!(&s.act, Act::App(a) if a == id)).expect("grouped task on the bar");
    let Act::Open(menu) = &hit(&bar, button.r).alt else { panic!("bar task has no right-click action") };
    assert_eq!(menu, &What::Menu(Menu::App(id.into())));
    spots(gfx, st, menu)
}

#[test]
fn chromes_multiwindow_bar_menu_keeps_its_name_and_both_click_targets() {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.unwrap();
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() }
        }
    }
    let _apartment = Apartment;
    let _queue =
        unsafe { CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA }) }
            .unwrap();
    let gfx = Gfx::new().unwrap();
    let (tmp, exe) = native::recorder("chrome.exe");
    let firefox = tmp.0.join("firefox.exe");
    std::fs::copy(&exe, &firefox).unwrap();
    let tag = "--source-shortcut-location=start-menu";
    let tagged = r#"["--source-shortcut-location=start-menu"]"#;
    let chrome = shortcut(&tmp.0, "Google Chrome", &exe, tag);
    let control = shortcut(&tmp.0, "Firefox", &firefox, "");
    let pwa = shortcut(&tmp.0, "Example PWA", &exe, "--source-shortcut-location=start-menu --app-id=Example");
    let profile = shortcut(&tmp.0, "Example profile", &exe, "--profile-directory=Example");
    let chrome_id = chrome.id.clone();
    let mut st = state();
    st.cfg.bar.pins = Some(vec![chrome_id.clone()]);
    st.apps = vec![chrome.clone(), control.clone()];
    let program = chrome.target.as_str();
    let windows = [("Synthetic.Profile.A", program), ("Synthetic.Profile.B", program), (control.id.as_str(), control.target.as_str())];
    group(&mut st, &windows);
    assert!(st.tasks.iter().any(|t| t.id == chrome_id && t.pinned && t.windows.len() == 2));
    let control_menu = right_click(&gfx, &st, &control.id);
    assert_eq!(control_menu[0].label, control.name);
    assert!(matches!(&control_menu[0].act, Act::Launch(id) if id == &control.id));
    assert!(!control_menu.iter().any(|s| matches!(s.act, Act::Windows(_))));

    let menu = right_click(&gfx, &st, &chrome_id);
    let first = hit(&menu, menu[0].r);
    let second = hit(&menu, menu[1].r);
    assert_eq!(first.label, chrome.name, "the first row must be the ordinary Google Chrome Start link, not New window");
    assert!(matches!(&first.act, Act::Launch(id) if id == &chrome_id));
    assert_eq!(second.label, tr("New window"));
    assert!(matches!(&second.act, Act::NewWindow(id) if id == &chrome_id));
    assert!(matches!(&rows(&st, 1, Menu::App(chrome_id.clone()))[0].icon, IconRef::App(id) if id == &chrome_id));
    assert!(menu.iter().any(|s| matches!(&s.act, Act::Windows(id) if id == &chrome_id)));
    assert!(menu.iter().any(|s| s.label == tr("Close all windows") && matches!(&s.act, Act::CloseApp(id) if id == &chrome_id)));
    let start = spots(&gfx, &st, &What::Menu(Menu::StartApp(chrome_id.clone())));
    for act in [&hit(&start, start[0].r).act, &first.act, &second.act] {
        let (Act::Launch(id) | Act::NewWindow(id)) = act else { panic!("missing launch action") };
        native::expect_launch(id.clone(), &exe, tagged);
    }

    // A pinned profile must retain its own New window arguments alongside the normal Start action.
    st.shortcuts.push(Shortcut { id: "Synthetic.Profile.A".into(), program: String::new(), file: profile.id.clone() });
    group(&mut st, &windows[..1]);
    let menu = right_click(&gfx, &st, &profile.id);
    assert!(matches!(&hit(&menu, menu[0].r).act, Act::Launch(id) if id == &chrome_id));
    let Act::NewWindow(id) = &hit(&menu, menu[1].r).act else { panic!("expected the profile's own action") };
    native::expect_launch(id.clone(), &exe, r#"["--profile-directory=Example"]"#);

    // An explicitly registered web app with the same chrome.exe is a different task. The new
    // window-icon refresh in v0.6 must see just that newly opened app, not reopen the browser.
    st.shortcuts.clear();
    st.apps = vec![chrome.clone(), pwa.clone()];
    group(&mut st, &windows[..2]);
    let before = st.tasks.clone();
    group(&mut st, &[windows[0], windows[1], (pwa.id.as_str(), program)]);
    assert_eq!(smooth_core::tasks::opened(&before, &st.tasks).map(|t| t.id.as_str()).collect::<Vec<_>>(), [pwa.id.as_str()]);
    let browser_menu = right_click(&gfx, &st, &chrome_id);
    assert!(matches!(&hit(&browser_menu, browser_menu[0].r).act, Act::Launch(id) if id == &chrome_id));
    let web_menu = right_click(&gfx, &st, &pwa.id);
    assert_eq!(web_menu[0].label, pwa.name);
    assert!(matches!(&hit(&web_menu, web_menu[0].r).act, Act::Launch(id) if id == &pwa.id));
    let Act::NewWindow(id) = &hit(&web_menu, web_menu[1].r).act else { panic!("missing the web app's own new window target") };
    assert_eq!(id, &pwa.id);
    native::expect_launch(id.clone(), &exe, r#"["--source-shortcut-location=start-menu", "--app-id=Example"]"#);

    // A source marker plus another argument is not an ordinary target even when it is the only candidate.
    st.apps = vec![pwa.clone()];
    group(&mut st, &windows[..2]);
    let menu = right_click(&gfx, &st, &pwa.id);
    assert!(matches!(&menu[0].act, Act::NewWindow(id) if id == &pwa.id));
    assert!(!menu.iter().any(|s| matches!(s.act, Act::Launch(_))));
}
