//! The threads of T3 Code, from the database it keeps on this computer, and the limits it knows. Nothing is written there.
use crate::sqlite::Db;
use crate::util::{read as text, reg_text, system, utf16};
use smooth_core::agents::Row;
use std::ffi::CStr;
use std::fs::File;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

/// The folder of T3 Code.
pub fn root() -> Option<PathBuf> {
    std::env::var_os("T3CODE_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".t3")))
}
fn database(root: &Path) -> PathBuf {
    root.join(r"userdata\statev2.sqlite")
}

/// Changes whenever something was written, and costs next to nothing to ask for. `None` when T3 Code has
/// not been used on this computer.
pub fn stamp(root: &Path) -> Option<(u64, SystemTime)> {
    let db = database(root);
    // New entries go to a second file first, which is not there while the program is closed. The time
    // in the folder lags behind, only an open file tells the real one.
    let m = File::open(db.with_extension("sqlite-wal")).or_else(|_| File::open(&db)).ok()?.metadata().ok()?;
    Some((m.len(), m.modified().ok()?))
}

/// Only what has moved in the last days, and of a conversation nothing but its title.
const THREADS: &CStr = c"
SELECT t.thread_id, t.title,
  (SELECT p.title FROM projection_projects p WHERE p.project_id = t.project_id),
  CASE json_extract(t.payload_json, '$.lineage.relationshipToParent')
    WHEN 'subagent' THEN json_extract(t.payload_json, '$.lineage.parentThreadId') END,
  r.run_id, r.status,
  EXISTS (SELECT 1 FROM orchestration_v2_projection_runs q WHERE q.thread_id = t.thread_id AND q.status = 'queued'),
  (SELECT q.kind FROM orchestration_v2_projection_runtime_requests q
    WHERE q.thread_id = t.thread_id AND q.status = 'pending' ORDER BY q.created_at DESC LIMIT 1),
  (SELECT json_extract(p.payload_json, '$.pendingBackgroundTasks') FROM orchestration_v2_projection_provider_threads p
    WHERE p.provider_thread_id = t.active_provider_thread_id)
FROM orchestration_v2_projection_threads t
LEFT JOIN orchestration_v2_projection_runs r ON r.run_id = (
  SELECT l.run_id FROM orchestration_v2_projection_runs l
  WHERE l.thread_id = t.thread_id AND l.status <> 'queued' ORDER BY l.ordinal DESC LIMIT 1)
WHERE t.updated_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-' || ?1 || ' days')
  AND t.archived_at IS NULL AND t.deleted_at IS NULL";

/// `None` when there is no such database, or one of a version this does not understand.
pub fn read(root: &Path) -> Option<Vec<Row>> {
    let rows = Db::open(&database(root))?.rows(THREADS, 2)?;
    let row = |v: Vec<String>| {
        let [id, title, project, parent, run, status, queued, request, background] = <[String; 9]>::try_from(v).ok()?;
        Some(Row { id, title, project, parent, run, status, queued: queued == "1", request, background })
    };
    rows.into_iter().map(row).collect()
}

/// The address that shows a thread in T3 Code.
pub fn link(root: &Path, thread: &str) -> Option<String> {
    let env = text(root.join(r"userdata\environment-id"))?;
    let e = smooth_core::search::encode;
    Some(format!("t3code://threads/{}/{}", e(env.trim()), e(thread)))
}

/// The existing Windows T3 source and the separately permitted WSL source. In particular,
/// merely checking which Windows sources exist must not start wsl.exe or read a Linux directory.
pub fn limits(wanted: bool, allow_wsl: bool) -> Option<Vec<String>> {
    let root = root()?;
    // A Linux share in T3CODE_HOME is not the local Windows source, regardless of its spelling.
    if !root.is_absolute() || !matches!(root.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))) {
        return None;
    }
    let present = || root.join("caches").is_dir() || root.join(r"userdata\desktop-settings.json").is_file() || database(&root).is_file();
    limits_from(wanted, allow_wsl, present, || files(&root.join("caches")), || text(root.join(r"userdata\desktop-settings.json")).and_then(|t| smooth_core::agents::wsl(&t)), in_wsl)
}

fn limits_from(
    wanted: bool,
    allow_wsl: bool,
    present: impl FnOnce() -> bool,
    windows: impl FnOnce() -> Option<Vec<String>>,
    settings: impl FnOnce() -> Option<smooth_core::agents::Wsl>,
    linux: impl FnOnce(Option<String>) -> Vec<String>,
) -> Option<Vec<String>> {
    if !wanted {
        return present().then(Vec::new);
    }
    if !allow_wsl {
        return windows().or_else(|| present().then(Vec::new));
    }
    let Some(wsl) = settings() else { return windows() };
    let mut result = if wsl.only { vec![] } else { windows().unwrap_or_default() };
    result.extend(linux(wsl.distro));
    Some(result)
}

const FILES: usize = 64;
const ONE: usize = 1 << 20;
const TOTAL: usize = 8 << 20;
fn files(dir: &Path) -> Option<Vec<String>> {
    let mut paths = Vec::new();
    for e in std::fs::read_dir(dir).ok()?.take(256).flatten() {
        if e.file_type().is_ok_and(|t| t.is_file() && !t.is_symlink()) && e.path().extension().is_some_and(|e| e == "json") {
            paths.push(e.path());
        }
    }
    paths.sort();
    let (mut left, mut out) = (TOTAL, Vec::new());
    for p in paths.into_iter().take(FILES) {
        if left == 0 {
            break;
        }
        if let Some(s) = crate::util::read_up_to(&p, left.min(ONE) as u64) {
            if s.len() <= left {
                left -= s.len();
                out.push(s);
            }
        }
    }
    Some(out)
}

/// Fixed command, never composed from the cache path, distribution name or file contents.
/// Ordinary files only: a pipe or link must not hang the reader or lead it outside the cache.
const CACHES: &str =
    r#"i=0; for f in "${T3CODE_HOME:-$HOME/.t3}"/caches/*.json; do [ "$i" -lt 64 ] || break; i=$((i+1)); [ -f "$f" ] && [ ! -L "$f" ] || continue; head -c 1048577 -- "$f"; printf '\0'; done"#;
fn separated(bytes: &[u8]) -> Vec<String> {
    if bytes.len() > TOTAL {
        return vec![];
    }
    bytes.split(|b| *b == 0).take(FILES).filter(|part| !part.is_empty() && part.len() <= ONE).filter_map(|part| std::str::from_utf8(part).ok().map(str::to_string)).collect()
}

/// What was read there, and when it was last tried.
struct Kept {
    distro: String,
    files: Vec<String>,
    at: Instant,
}
/// Asked at most every five minutes, as it starts two programs.
fn in_wsl(distro: Option<String>) -> Vec<String> {
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    let Some(distro) = distro.or_else(usual) else { return vec![] };
    let Ok(mut kept) = KEPT.try_lock() else { return vec![] };
    let mut files = match kept.take().filter(|k| k.distro == distro) {
        Some(k) if k.at.elapsed() < Duration::from_secs(290) => return kept.insert(k).files.clone(),
        Some(k) => k.files,
        None => vec![],
    };
    // To look into a distribution starts it. While it is off nothing changes there either.
    let runs = ask(&["--list", "--running", "--quiet"]).is_some_and(|b| utf16(&b).lines().any(|l| l.trim().eq_ignore_ascii_case(&distro)));
    if let Some(b) = runs.then(|| ask(&["-d", &distro, "--exec", "sh", "-c", CACHES])).flatten() {
        files = separated(&b);
    }
    kept.insert(Kept { distro, files, at: Instant::now() }).files.clone()
}
/// The distribution Windows takes when nobody says which.
fn usual() -> Option<String> {
    const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    let id = reg_text(HKEY_CURRENT_USER, LXSS, "DefaultDistribution")?;
    reg_text(HKEY_CURRENT_USER, &format!(r"{LXSS}\{id}"), "DistributionName")
}
/// What `wsl.exe` answers, if it does so in time, not at too great length, and all went well.
fn ask(args: &[&str]) -> Option<Vec<u8>> {
    // A helper process or an inherited stdout handle which never goes away cannot accumulate
    // blocked reader threads. The lone outstanding reader owns the slot until it exits.
    static READING: AtomicBool = AtomicBool::new(false);
    struct Slot;
    impl Drop for Slot {
        fn drop(&mut self) {
            READING.store(false, Ordering::Release);
        }
    }
    READING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed).ok()?;
    let slot = Slot;
    let deadline = Instant::now() + Duration::from_secs(10);
    // With that variable its own words would not be UTF-16.
    let mut c = Command::new(system("wsl.exe"));
    c.args(args).env_remove("WSL_UTF8").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut p = c.creation_flags(CREATE_NO_WINDOW.0).spawn().ok()?;
    let out = p.stdout.take()?;
    let (tx, rx) = channel();
    if std::thread::Builder::new()
        .name("wsl-quota-read".into())
        .spawn(move || {
            let _slot = slot;
            let mut b = vec![];
            let whole = out.take(TOTAL as u64 + 1).read_to_end(&mut b).is_ok_and(|n| n <= TOTAL);
            let _ = tx.send(whole.then_some(b));
        })
        .is_err()
    {
        let _ = p.kill();
        return None;
    }
    if let Ok(Some(b)) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        while Instant::now() < deadline {
            match p.try_wait() {
                Ok(Some(status)) => return status.success().then_some(b),
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(_) => break,
            }
        }
    }
    let _ = p.kill();
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_and_disabled_wsl_read_only_windows_quotas() {
        let local = || Some(vec!["Windows quota fixture".into()]);
        for remembered_wsl in [false, true] {
            assert_eq!(limits_from(false, remembered_wsl, || true, || panic!("read a disabled Windows cache"), || panic!("read disabled WSL settings"), |_| panic!("started WSL")), Some(vec![]));
        }
        assert_eq!(limits_from(true, false, || true, local, || panic!("read WSL settings while disabled"), |_| panic!("started WSL")), local());
        assert_eq!(limits_from(true, true, || true, local, || None, |_| panic!("no WSL backend configured")), local());
        let wsl = |only| smooth_core::agents::Wsl { distro: Some("fixture".into()), only };
        let linux = |d| {
            assert_eq!(d, Some("fixture".into()));
            vec!["Linux quota".into()]
        };
        assert_eq!(limits_from(true, true, || true, local, || Some(wsl(false)), linux).unwrap(), ["Windows quota fixture", "Linux quota"]);
        assert_eq!(limits_from(true, true, || true, || panic!("WSL-only source"), || Some(wsl(true)), linux).unwrap(), ["Linux quota"]);
    }
    #[test]
    fn quota_input_is_bounded_by_count_and_size() {
        assert_eq!(separated(b"a\0b\0"), ["a", "b"]);
        assert_eq!(separated(&b"x\0".repeat(FILES + 1)).len(), FILES);
        assert!(separated(&vec![b'x'; ONE + 1]).is_empty());
    }
    #[test]
    #[ignore = "needs T3 Code in WSL, and that it runs"]
    fn limits_come_out_of_wsl() {
        for v in [in_wsl(None), limits(true, true).unwrap()] {
            assert!(v.iter().any(|t| smooth_core::usage::t3(t).is_some()), "{} files", v.len());
        }
    }
}
