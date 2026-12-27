// A real AppsFolder entry and executable from a disposable GitHub Windows image. Only the two
// window identities are synthetic. Never run/look up a browser profile, open a site or change a pin.
use super::*;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;
use windows::core::{BSTR, HSTRING};
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_Arguments;
use windows::Win32::System::Variant::{VT_BSTR, VT_EMPTY, VT_LPWSTR};
use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};

// Report only a coarse metadata shape so the CI evidence distinguishes different Chrome installers.
fn argument_shape(id: &str) -> Option<&'static str> {
    let path = if id.contains(":\\") { id.to_owned() } else { format!("shell:AppsFolder\\{id}") };
    let item: IShellItem2 = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()?;
    let value = unsafe { item.GetProperty(&PKEY_Link_Arguments) }.ok()?;
    match value.vt() {
        VT_EMPTY => Some("empty"),
        VT_LPWSTR | VT_BSTR => match BSTR::try_from(&value).ok()?.to_string().as_str() {
            "" => Some("empty"),
            "--source-shortcut-location=start-menu" => Some("Start source marker only"),
            _ => Some("other"),
        },
        _ => None,
    }
}

#[test]
#[ignore = "explicit CI-only test of Google Chrome on a disposable GitHub-hosted Windows image"]
fn installed_chrome_start_entry_for_two_windows() {
    assert!(std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted") && std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true"), "requires a GitHub-hosted runner");
    let (tx, rx) = mpsc::sync_channel(1);
    os::util::thread("test installed Start entry", move || {
        let apps = os::apps::installed();
        let mut chrome = apps.iter().filter(|a| a.name == "Google Chrome");
        let entry = chrome.next().expect("the Windows CI image must provide the ordinary Google Chrome Start entry").clone();
        assert!(chrome.next().is_none(), "the clean image should have one ordinary Google Chrome entry");
        let shape = argument_shape(&entry.id).unwrap_or("unknown");
        tx.send((apps, entry, shape)).unwrap();
    });
    let (apps, chrome, shape) = rx.recv_timeout(Duration::from_secs(60)).expect("read the Windows Start catalog");
    let exe = Path::new(&chrome.target);
    let installed_exe = exe.is_file() && exe.file_name().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("chrome.exe"));
    println!("Real Google Chrome Start entry: target is an installed chrome.exe={installed_exe}; argument class={shape}; ordinary={}", chrome.plain_target);
    assert!(installed_exe && chrome.plain_target, "an installed Chrome Start entry must have a confirmed ordinary target; installer argument class={shape}");

    let mut st = state();
    st.apps = apps; // The whole real catalog participates, including any competing entries.
    group(&mut st, &[("SmoothTest.Chrome.ProfileA", &chrome.target), ("SmoothTest.Chrome.ProfileB", &chrome.target)]);
    let task = &st.tasks.iter().find(|t| t.windows.len() == 2).expect("two synthetic profile windows must share a task on the clean image").id;
    let start = rows(&st, 1, Menu::StartApp(chrome.id.clone()));
    let menu = rows(&st, 1, Menu::App(task.clone()));
    assert!(normal(&start).is_some_and(|(_, id)| id == chrome.id));
    assert!(normal(&menu) == Some(("Google Chrome", chrome.id.as_str())));
    assert!(matches!(&menu[0].icon, IconRef::App(i) if i == &chrome.id) && matches!(&menu[0].act, Act::Launch(i) if i == &chrome.id));
    assert!(matches!(&menu[1].act, Act::NewWindow(i) if i == task));
    assert!(menu.iter().any(|i| matches!(&i.act, Act::Windows(id) if id == task)));
}
