//! Everything written outside the data folder: starting with Windows, the installed copy, and
//! the connection to Claude Code. All of it belongs to the current user and can be undone.
use crate::win::{call, Call};
use smooth_core::i18n::tr;
use smooth_core::store::{self, write_atomic};
use smooth_core::APP;
use smooth_platform::{apps, taskbar, util};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use windows::core::{w, Error, HSTRING};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS};
use windows::Win32::UI::WindowsAndMessaging::*;

type Done = windows::core::Result<()>;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Task Manager's switch for it.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const REMOVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Smooth";

fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}
fn wrong(m: impl std::fmt::Display) -> Error {
    Error::new(E_FAIL, m.to_string())
}

/// Whether what stands there still starts something.
fn starts(entry: &str) -> bool {
    let there = |p: &str| Path::new(p).is_file();
    there(&smooth_core::removal::split(entry, there).0)
}
pub fn autostart() -> bool {
    let off = util::reg_bytes(HKEY_CURRENT_USER, APPROVED, APP).is_some_and(|b| b.first().is_some_and(|b| b & 1 != 0));
    !off && util::reg_text(HKEY_CURRENT_USER, RUN, APP).is_some_and(|e| starts(&e))
}
/// The copy that was to start with Windows is gone or lies elsewhere now: then it is this one. Another copy that is
/// still there was chosen, and stays.
pub fn mend_autostart() {
    if util::reg_text(HKEY_CURRENT_USER, RUN, APP).is_some_and(|e| !starts(&e)) {
        let _ = util::reg_set_text(HKEY_CURRENT_USER, RUN, APP, &format!("\"{}\"", exe().display()));
    }
}
pub fn set_autostart(on: bool) -> Done {
    util::reg_delete(HKEY_CURRENT_USER, APPROVED, APP);
    if on {
        util::reg_set_text(HKEY_CURRENT_USER, RUN, APP, &format!("\"{}\"", exe().display()))
    } else {
        util::reg_delete(HKEY_CURRENT_USER, RUN, APP);
        Ok(())
    }
}

fn folder(var: &str, rest: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_default()).join(rest)
}
fn home() -> PathBuf {
    folder("LOCALAPPDATA", r"Programs\Smooth")
}
fn shortcut() -> PathBuf {
    folder("APPDATA", r"Microsoft\Windows\Start Menu\Programs\Smooth.lnk")
}

/// Ask the running copy to leave, and wait until its file is free.
fn stop(file: &Path) -> Done {
    call(Call::Quit);
    for _ in 0..60 {
        if !file.exists() || std::fs::OpenOptions::new().write(true).open(file).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(wrong(tr("Smooth is still running")))
}

/// Whether this is the installed copy, and not one that runs from where it was downloaded to.
pub fn installed() -> bool {
    exe() == home().join("smooth.exe")
}
/// Install from inside the running program. A second process does it, as this one has to leave for the installed copy.
pub fn begin() -> Done {
    Command::new(exe()).arg("--install").spawn().map(drop).map_err(wrong)
}
/// Copy this program to the user's programs, with a shortcut and an entry in Installed apps.
pub fn install() -> Done {
    // Shortcuts are written by a COM object.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let (from, to) = (exe(), home().join("smooth.exe"));
    if from != to {
        stop(&to)?;
        std::fs::create_dir_all(home()).map_err(wrong)?;
        std::fs::copy(&from, &to).map_err(wrong)?;
    }
    let path = to.to_string_lossy();
    apps::write_link(&shortcut(), &path, "", tr("A shell for Windows 11"))?;
    let size = to.metadata().map(|m| m.len() / 1024).unwrap_or(0) as u32;
    for (k, v) in [
        ("DisplayName", APP),
        ("DisplayVersion", env!("CARGO_PKG_VERSION")),
        ("Publisher", env!("CARGO_PKG_AUTHORS")),
        ("DisplayIcon", &path),
        ("InstallLocation", &home().to_string_lossy()),
        ("UninstallString", &format!("\"{path}\" --uninstall")),
    ] {
        util::reg_set_text(HKEY_CURRENT_USER, REMOVE, k, v)?;
    }
    for (k, v) in [("EstimatedSize", size), ("NoModify", 1), ("NoRepair", 1)] {
        util::reg_set_u32(HKEY_CURRENT_USER, REMOVE, k, v)?;
    }
    if from != to {
        // From now on Windows starts the installed copy, not the downloaded one.
        if util::reg_text(HKEY_CURRENT_USER, RUN, APP).is_some() {
            util::reg_set_text(HKEY_CURRENT_USER, RUN, APP, &format!("\"{path}\""))?;
        }
        let spawn = |flags: u32| Command::new(&to).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags).spawn();
        let base = CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0;
        spawn(base | CREATE_BREAKAWAY_FROM_JOB.0).or_else(|_| spawn(base)).map_err(wrong)?;
    }
    Ok(())
}

/// After an update: *Installed apps* in Windows should show the version that is there now.
pub fn refresh() {
    let to = home().join("smooth.exe");
    if exe() != to || util::reg_text(HKEY_CURRENT_USER, REMOVE, "DisplayVersion").is_none() {
        return;
    }
    let size = to.metadata().map(|m| m.len() / 1024).unwrap_or(0) as u32;
    let _ = util::reg_set_text(HKEY_CURRENT_USER, REMOVE, "DisplayVersion", env!("CARGO_PKG_VERSION"));
    let _ = util::reg_set_u32(HKEY_CURRENT_USER, REMOVE, "EstimatedSize", size);
}

/// Undo all of it. Settings and lists are deleted only when the user says so.
pub fn uninstall() -> Done {
    let ask = |text: &str, kind| unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(APP), kind | MB_SETFOREGROUND) };
    if ask(tr("Remove Smooth from this computer?"), MB_YESNO | MB_ICONQUESTION) != IDYES {
        return Ok(());
    }
    let to = home().join("smooth.exe");
    call(Call::Quit);
    std::thread::sleep(Duration::from_millis(1500));
    taskbar::restore();
    // A custom SMOOTH_HOME may contain unrelated files. Uninstall does not mean clearing that directory.
    let ours = std::env::var_os("SMOOTH_HOME").is_none() && util::data_dir().exists();
    if restore_claude_hook().unwrap_or(false) && ours {
        // Only remove the backups after actually restoring our own direct command.
        for f in [earlier_line(), before_us(&claude_settings())] {
            let _ = std::fs::remove_file(f);
        }
    }
    set_autostart(false)?;
    let _ = std::fs::remove_file(shortcut());
    crate::update::clean_beside(&to);
    util::reg_delete_tree(HKEY_CURRENT_USER, REMOVE);
    if ours && ask(tr("Delete your settings, notes and lists too?"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES {
        let _ = std::fs::remove_dir_all(util::data_dir());
    } else if ours {
        smooth_core::store::forget(&util::data_dir());
    }
    ask(tr("Smooth has been removed."), MB_OK | MB_ICONINFORMATION);
    if exe() == to {
        // A running program cannot delete itself, so a command does it a moment later:
        // this one file, and its folder if nothing else is in it.
        let line = format!("/C ping -n 4 127.0.0.1 >nul & del /q \"{}\" & rmdir \"{}\"", to.display(), home().display());
        Command::new(util::system("cmd.exe")).raw_arg(line).current_dir(std::env::temp_dir()).creation_flags(CREATE_NO_WINDOW.0).spawn().map_err(wrong)?;
    } else {
        let _ = std::fs::remove_file(&to);
        let _ = std::fs::remove_dir(home());
    }
    Ok(())
}

pub fn failed(e: &Error) {
    if std::env::var_os("SMOOTH_TEST").is_some() {
        return eprintln!("{e}");
    }
    unsafe {
        MessageBoxW(None, &HSTRING::from(e.message()), w!("Smooth"), MB_OK | MB_ICONERROR);
    }
}

// Claude Code tells its status line command how much of the limits is used. Being that command
// is the documented way to know, and needs no access to the user's account.

const FLAG: &str = "--claude-statusline";

fn claude_settings() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| folder("USERPROFILE", ".claude")).join("settings.json")
}
/// Whose limits a status line tells. Who has several accounts gives each a folder of its own; the usual one is where every program is sent.
fn claude_account() -> String {
    let usual = util::reg_text(HKEY_CURRENT_USER, "Environment", "CLAUDE_CONFIG_DIR").map_or_else(|| folder("USERPROFILE", ".claude"), PathBuf::from);
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).filter(|d| *d != usual);
    dir.map_or(String::new(), |d| smooth_core::usage::claude_account(&d.to_string_lossy()))
}
/// How the settings of Claude Code were before Smooth first changed them.
fn before_us(settings: &Path) -> PathBuf {
    settings.with_extension("json.before-smooth")
}
/// The status line the user had before, which keeps working.
fn earlier_line() -> PathBuf {
    util::data_dir().join("claude-line.txt")
}
fn read_settings() -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let p = claude_settings();
    match std::fs::read_to_string(&p) {
        Ok(t) if t.trim().is_empty() => Ok(Default::default()),
        Ok(t) => match serde_json::from_str(t.trim_start_matches('\u{feff}')) {
            Ok(serde_json::Value::Object(m)) => Ok(m),
            // Better not to touch a file we do not understand.
            _ => Err(format!("{}: {}", tr("This file cannot be read"), p.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e.to_string()),
    }
}
fn write_settings(m: serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(m)).map_err(|e| e.to_string())?;
    write_atomic(&claude_settings(), (text + "\n").as_bytes()).map_err(|e| e.to_string())
}
fn line_of(m: &serde_json::Map<String, serde_json::Value>) -> Option<&str> {
    m.get("statusLine")?.get("command")?.as_str()
}
/// Connected, and to a copy of Smooth that is still there: whoever moves or deletes it can connect again.
pub fn claude_ready() -> bool {
    read_settings().is_ok_and(|m| line_of(&m).is_some_and(|l| l.contains(FLAG) && copy(l).is_none_or(|p| p.is_file())))
}
/// Which copy of Smooth a status line runs. `None` if that is not plain to see: whoever has put a command of their own around it knows better.
fn copy(line: &str) -> Option<&Path> {
    let before = line.split_once(FLAG)?.0.trim();
    let p = before.strip_prefix('"').and_then(|p| p.strip_suffix('"')).unwrap_or(before);
    (Path::new(p).is_absolute() && !p.contains('"') && p.matches(':').count() == 1).then_some(Path::new(p))
}
/// Called only when the user asks for it.
pub fn claude_setup() -> Result<(), String> {
    let mut m = read_settings()?;
    let p = claude_settings();
    if !p.parent().is_some_and(|d| d.is_dir()) {
        return Err(tr("Claude Code was not found on this computer").into());
    }
    match line_of(&m) {
        Some(c) if c.contains(FLAG) => {}
        Some(c) => write_atomic(&earlier_line(), c.as_bytes()).map_err(|e| e.to_string())?,
        None => {
            let _ = std::fs::remove_file(earlier_line());
        }
    }
    let copy = before_us(&p);
    if p.exists() && !copy.exists() {
        std::fs::copy(&p, &copy).map_err(|e| e.to_string())?;
    }
    // Runs in whatever shell Claude Code uses: forward slashes work in all of them.
    let path = util::short_path(&exe()).replace('\\', "/");
    let path = if path.contains(' ') { format!("\"{path}\"") } else { path };
    let mut line = m.get("statusLine").and_then(|l| l.as_object()).cloned().unwrap_or_default();
    line.insert("type".into(), "command".into());
    line.insert("command".into(), format!("{path} {FLAG}").into());
    m.insert("statusLine".into(), line.into());
    write_settings(m)
}
/// A compound command is the user's own, not a direct command that setup wrote.
fn restore_line(m: &mut serde_json::Map<String, serde_json::Value>, previous: &Path) -> Result<bool, String> {
    let direct = |line: &str| {
        let Some((command, tail)) = line.split_once(FLAG) else { return false };
        let arg = command.trim();
        tail.trim().is_empty()
            && command.ends_with(char::is_whitespace)
            && (arg.starts_with('"') || !arg.chars().any(char::is_whitespace))
            && copy(line).and_then(Path::extension).and_then(|s| s.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    };
    if !line_of(m).is_some_and(direct) {
        return Ok(false);
    }
    match std::fs::read_to_string(previous) {
        Ok(c) => m["statusLine"]["command"] = c.into(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            m.shift_remove("statusLine");
        }
        // A locked or unreadable backup is not the same as no prior status line.
        Err(e) => return Err(e.to_string()),
    }
    Ok(true)
}
fn restore_claude_hook() -> Result<bool, String> {
    let mut m = read_settings()?;
    let changed = restore_line(&mut m, &earlier_line())?;
    if changed {
        write_settings(m)?;
    }
    Ok(changed)
}
/// An explicit disconnect clears only Smooth's snapshots after restoring the status line.
pub fn claude_undo() -> Result<(), String> {
    restore_claude_hook()?;
    store::forget_claude(&util::data_dir());
    Ok(())
}

/// Windows would look in its own folder first and find the `bash` of its Linux subsystem there.
fn git_bash() -> Option<PathBuf> {
    let windows = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()).to_lowercase();
    let path = std::env::var_os("PATH")?;
    let told = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").map(PathBuf::from);
    let found = std::env::split_paths(&path).filter(|d| {
        let d = d.to_string_lossy().to_lowercase();
        !d.starts_with(&windows) && !d.contains("windowsapps")
    });
    told.into_iter().chain(found.map(|d| d.join("bash.exe"))).find(|p| p.is_file())
}

/// Do not replace an unreadable cache or use the default slot for an invalid account.
fn remember_claude(dir: &Path, account: &str, json: &str) {
    let Some(file) = store::claude_file(dir, account) else { return };
    let old = match store::read_claude(&file) {
        Some(old) if smooth_core::usage::claude(&old, 0).is_some() => old,
        Some(_) => return, // A pre-existing user file is not ours just because its name matches.
        None if file.try_exists().ok() == Some(false) => String::new(),
        None => return,
    };
    if let Some(note) = smooth_core::usage::claude_note(&old, json) {
        let _ = store::write_claude(dir, account, &note);
    }
}

/// Keep the limits, then print what the user's own line prints.
pub fn claude_line() {
    // Bound what we inspect. Forward a larger input unchanged to an existing user status line.
    const MAX_INPUT: usize = 1024 * 1024;
    let mut input = std::io::stdin().lock();
    let mut prefix = Vec::new();
    let ready = (&mut input).take((MAX_INPUT + 1) as u64).read_to_end(&mut prefix).is_ok();
    let json = if ready && prefix.len() <= MAX_INPUT { std::str::from_utf8(&prefix).unwrap_or("") } else { "" };
    let plan = smooth_core::usage::claude(json, util::now());
    if plan.is_some() {
        remember_claude(&util::data_dir(), &claude_account(), json);
    }
    if let Ok(line) = std::fs::read_to_string(earlier_line()) {
        let bash = (std::env::var_os("MSYSTEM").is_some() || std::env::var_os("SHELL").is_some()).then(git_bash).flatten();
        let args = if bash.is_some() { &["-c"][..] } else { &["-NoProfile", "-Command"][..] };
        let mut c = Command::new(bash.unwrap_or_else(|| util::system(r"WindowsPowerShell\v1.0\powershell.exe").into()));
        c.args(args).arg(line).stdin(Stdio::piped()).creation_flags(CREATE_NO_WINDOW.0);
        if let Ok(mut p) = c.spawn() {
            if let Some(mut i) = p.stdin.take() {
                if i.write_all(&prefix).is_ok() {
                    let _ = std::io::copy(&mut input, &mut i);
                }
            }
            let _ = p.wait();
            return;
        }
    }
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let cfg = smooth_core::config::Config::load(&crate::app::file("config.toml"));
    smooth_core::i18n::set_language(smooth_core::i18n::resolve(&cfg.general.language, util::display_language()));
    let ai = cfg.ai;
    let left = ai.count == smooth_core::config::Count::Left;
    let mut out = v.pointer("/model/display_name").and_then(|m| m.as_str()).unwrap_or("Claude").to_string();
    for w in plan.iter().flat_map(|p| &p.windows) {
        let unit = if w.length < 86400 { tr("5h") } else { tr("7d") };
        let percent = smooth_core::i18n::percent(format_args!("{:.0}", ai.shown(w.used / 100.0) * 100.0));
        let shown = if left { tr("{} left").replace("{}", &percent) } else { percent };
        out += &format!(" · {unit} {shown}");
    }
    println!("{out}");
}

#[cfg(test)]
mod tests {
    use super::{copy, remember_claude, restore_line, starts};
    use std::path::Path;

    #[test]
    fn status_line_uses_only_managed_accounts_and_keeps_a_user_quota_file() {
        let dir = std::env::temp_dir().join(format!("smooth-status-cache-install-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let own = dir.join("claude-budget.json");
        let budget = br#"{"name":"Budget","balance":12.40}"#;
        std::fs::write(&own, budget).unwrap();
        let report = r#"{"rate_limits":{"five_hour":{"used_percentage":12,"resets_at":2000000000}}}"#;
        for account in ["", "budget", "../outside"] {
            remember_claude(&dir, account, report);
        }
        for account in ["", "budget"] {
            let f = smooth_core::store::claude_file(&dir, account).unwrap();
            assert!(smooth_core::store::read_claude(&f).is_some_and(|s| smooth_core::usage::claude(&s, 0).is_some()));
        }
        assert_eq!(std::fs::read(&own).unwrap(), budget);
        smooth_core::store::forget_claude(&dir);
        assert_eq!(std::fs::read(&own).unwrap(), budget);
        assert!(smooth_core::store::claude_files(&dir).is_empty());
        let default = smooth_core::store::claude_file(&dir, "").unwrap();
        std::fs::write(&default, budget).unwrap();
        remember_claude(&dir, "", report);
        assert_eq!(std::fs::read(default).unwrap(), budget);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn restore_keeps_user_wrappers_and_unreadable_previous_lines() {
        let dir = std::env::temp_dir().join(format!("smooth-status-restore-install-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let before = dir.join("original");
        let settings = |cmd: &str| serde_json::json!({"other":42,"statusLine":{"command":cmd,"padding":3}}).as_object().unwrap().clone();
        for command in ["bash -c 'C:/Apps/smooth.exe --claude-statusline | head -1'", "C:/Tools/status.ps1 --claude-statusline", "C:/Tools/wrapper.exe C:/Apps/smooth.exe --claude-statusline"] {
            let mut user = settings(command);
            let old = user.clone();
            assert!(!restore_line(&mut user, &before).unwrap());
            assert_eq!(user, old);
        }

        let direct = "C:/Apps/smooth.exe --claude-statusline";
        let mut m = settings(direct);
        assert!(restore_line(&mut m, &dir).is_err());
        assert_eq!(m, settings(direct));
        std::fs::write(&before, "my original status").unwrap();
        assert!(restore_line(&mut m, &before).unwrap());
        assert_eq!(m, settings("my original status"));
        std::fs::remove_file(&before).unwrap();
        let mut empty = settings(direct);
        assert!(restore_line(&mut empty, &before).unwrap());
        assert!(!empty.contains_key("statusLine") && empty["other"] == 42);
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn notices_that_the_copy_to_start_is_gone() {
        let here = std::env::current_exe().unwrap().display().to_string();
        assert!(starts(&format!("\"{here}\"")) && starts(&here) && starts(&format!("\"{here}\" --later")));
        for gone in [format!("\"{here}.gone.exe\""), String::new(), r#""C:\Nowhere\smooth.exe"#.into()] {
            assert!(!starts(&gone), "{gone}");
        }
    }
    #[test]
    fn knows_which_copy_a_status_line_runs() {
        assert_eq!(copy("C:/Apps/smooth.exe --claude-statusline"), Some(Path::new("C:/Apps/smooth.exe")));
        assert_eq!(copy("\"C:/My Apps/smooth.exe\" --claude-statusline"), Some(Path::new("C:/My Apps/smooth.exe")));
        for own in [
            "bash -c 'C:/Apps/smooth.exe --claude-statusline | head -1'",
            "& \"C:/Apps/smooth.exe\" --claude-statusline",
            "C:/wrap.exe C:/Apps/smooth.exe --claude-statusline",
            "~/smooth.exe --claude-statusline",
            "ccusage statusline",
        ] {
            assert_eq!(copy(own), None, "{own}");
        }
    }
}
