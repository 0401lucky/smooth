// This probe runs on the Windows runner. ShellExecute opens real .lnk files, but the only
// application it can reach is a temporary, non-interactive recorder. No installed browser,
// real Start entries or profile settings are read or changed.
use super::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LIMIT: Duration = Duration::from_secs(15);

pub(super) struct Fixture(pub(super) PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        // The marker may arrive just before Windows releases the recorder's image.
        let end = Instant::now() + LIMIT;
        loop {
            match fs::remove_dir_all(&self.0) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(30)),
                Err(e) if !std::thread::panicking() => panic!("could not clean up the test folder: {e}"),
                Err(_) => break,
            }
        }
    }
}

fn received(file: &Path) -> String {
    let end = Instant::now() + LIMIT;
    loop {
        match fs::read_to_string(file) {
            Ok(s) => return s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && Instant::now() < end => std::thread::sleep(Duration::from_millis(30)),
            Err(e) => panic!("recorder did not report its arguments: {e}"),
        }
    }
}

pub(super) fn recorder(name: &str) -> (Fixture, PathBuf) {
    let path = std::env::temp_dir().join(format!("smooth menu test-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir(&path).unwrap();
    let tmp = Fixture(path);
    let source = tmp.0.join("recorder.rs");
    let exe = tmp.0.join(name);
    fs::write(
        &source,
        r#"#![windows_subsystem = "windows"]
fn main() {
    let exe = std::env::current_exe().unwrap();
    let out = exe.with_extension("writing");
    let args: Vec<_> = std::env::args().skip(1).collect();
    std::fs::write(&out, format!("{args:?}")).unwrap();
    std::fs::rename(out, exe.with_extension("received")).unwrap();
}
"#,
    )
    .unwrap();
    let built = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into())).args(["--edition", "2021", "-o"]).arg(&exe).arg(&source).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));

    (tmp, exe)
}

pub(super) fn expect_launch(id: String, exe: &Path, expected: &str) {
    let (tx, rx) = mpsc::sync_channel(1);
    os::util::thread("test bar launch", move || tx.send(os::apps::launch(&id, false)).unwrap());
    assert!(rx.recv_timeout(LIMIT).unwrap());
    let marker = exe.with_extension("received");
    assert_eq!(received(&marker), expected);
    fs::remove_file(marker).unwrap();
}

#[test]
fn running_task_menu_delivers_the_same_plain_arguments_as_start_and_keeps_the_specific_link() {
    let (tmp, exe) = recorder("sample.exe");
    let start = tmp.0.join("普通应用 Sample.lnk").to_str().unwrap().to_owned();
    let profile = tmp.0.join("专用入口 Sample.lnk").to_str().unwrap().to_owned();
    let target = exe.to_str().unwrap().to_owned();
    let mut st = state();
    app(&mut st, &start, "Sample app", &target, true);
    st.shortcuts.push(Shortcut { id: "Sample.Profile".into(), program: String::new(), file: profile.clone() });
    window(&mut st, &profile, "Sample.Profile", &target, 1);
    let bar = rows(&st, 1, Menu::App(profile.clone()));
    let start_menu = rows(&st, 1, Menu::StartApp(start.clone()));
    let from_start = normal(&start_menu).unwrap().1.to_owned();
    let from_bar = normal(&bar).expect("the running bar task must expose a normal launch").1.to_owned();
    let specific = bar.iter().find_map(|i| if let Act::NewWindow(t) = &i.act { Some(t.clone()) } else { None }).unwrap();
    assert_eq!((&from_start, &from_bar, &specific), (&start, &start, &profile));

    // Use the same COM-initialized worker and unelevated OS launch as the actual command.
    let (tx, rx) = mpsc::sync_channel(1);
    os::util::thread("test bar launch", move || {
        let r: os::Result<()> = (|| {
            os::apps::write_link(Path::new(&start), &target, "", "Synthetic normal application")?;
            os::apps::write_link(Path::new(&profile), &target, r#"--sample "profile 示例""#, "Synthetic specific application")?;
            Ok(())
        })();
        tx.send(r).unwrap();
    });
    rx.recv_timeout(LIMIT).unwrap().unwrap();
    for (id, expected) in [(from_start, "[]"), (from_bar, "[]"), (specific, r#"["--sample", "profile 示例"]"#)] {
        expect_launch(id, &exe, expected);
    }
}
