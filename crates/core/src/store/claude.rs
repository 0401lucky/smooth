use super::{bounded_text, write_atomic};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The legacy default cache is a single known file. Named accounts never share the
/// root namespace with the user's own configured sources, even if their names look alike.
const ACCOUNT_DIR: &str = "claude-accounts";
const ACCOUNT_LIMIT: usize = 32;
const ACCOUNT_SCAN: usize = 128;
const ACCOUNT_BYTES: usize = 64 * 1024;
const ACCOUNT_LOCK: &str = ".smooth-write.lock";
const MARKER: &str = ".smooth-status-v1";
const OWN: &str = "Smooth: named status snapshots v1\n";

fn named_account(n: &str) -> bool {
    (1..=40).contains(&n.chars().count()) && !n.starts_with('-') && !n.ends_with('-') && n.chars().all(|c| c.is_alphanumeric() || c == '-')
}
fn account_stem(name: &str) -> Option<&str> {
    name.strip_prefix("account-")?.strip_suffix(".json").filter(|n| named_account(n))
}
pub fn claude_file(dir: &Path, account: &str) -> Option<PathBuf> {
    if account.is_empty() {
        return Some(dir.join("claude.json"));
    }
    // The fixed prefix also prevents account names such as CON becoming Windows device files.
    named_account(account).then(|| dir.join(ACCOUNT_DIR).join(format!("account-{account}.json")))
}

/// Treat Windows junctions and other reparse points like symbolic links. Do not enumerate
/// or clean an unrelated folder that happens to appear under the reserved name.
fn ordinary(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    !meta.file_type().is_symlink()
}
fn real_dir(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| ordinary(&m) && m.is_dir())
}
fn real_file(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| ordinary(&m) && m.is_file())
}
fn managed(dir: &Path) -> bool {
    let marker = dir.join(MARKER);
    real_dir(dir) && real_file(&marker) && bounded_text(&marker, OWN.len() as u64).ok().as_deref() == Some(OWN)
}
pub fn read_claude(path: &Path) -> Option<String> {
    let (parent, name) = (path.parent()?, path.file_name()?.to_str()?);
    if !real_file(path) || !real_dir(parent) || (name != "claude.json" && !(account_stem(name).is_some() && managed(parent))) {
        return None;
    }
    let note = bounded_text(path, ACCOUNT_BYTES as u64).ok()?;
    crate::usage::claude(&note, 0)?;
    Some(note)
}

pub fn claude_files(dir: &Path) -> Vec<(String, PathBuf)> {
    if !real_dir(dir) {
        return vec![];
    }
    let default = dir.join("claude.json");
    let mut out = if read_claude(&default).is_some() { vec![(String::new(), default)] } else { vec![] };
    let named = dir.join(ACCOUNT_DIR);
    if managed(&named) {
        let entries = std::fs::read_dir(named).into_iter().flatten().take(ACCOUNT_SCAN).flatten();
        let mut files: Vec<_> = entries
            .filter_map(|e| {
                let path = e.path();
                let n = account_stem(e.file_name().to_str()?)?.to_owned();
                real_file(&path).then_some((n, path))
            })
            .collect();
        files.sort();
        out.extend(files.into_iter().take(ACCOUNT_LIMIT));
    }
    out
}
fn invalid_cache(reason: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, reason)
}
fn absent_or_file(path: &Path) -> bool {
    match path.symlink_metadata() {
        Ok(m) => ordinary(&m) && m.is_file(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}
fn named_lock(dir: &Path) -> std::io::Result<std::fs::File> {
    let lock = dir.join(ACCOUNT_LOCK);
    if !managed(dir) || !absent_or_file(&lock) {
        return Err(invalid_cache("Not the managed account directory"));
    }
    // Concurrent status lines run in separate processes. A count-before-write without a
    // process lock would let the cap overflow. File locks are released even on abrupt exit.
    let file = std::fs::File::options().read(true).write(true).create(true).truncate(false).open(lock)?;
    let deadline = std::time::Instant::now() + Duration::from_millis(500);
    loop {
        match file.try_lock() {
            Ok(()) if managed(dir) => return Ok(file),
            Ok(()) => return Err(invalid_cache("Cache was removed")),
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(3)),
            Err(e) => return Err(e.into()),
        }
    }
}
pub fn write_claude(dir: &Path, account: &str, note: &str) -> std::io::Result<()> {
    let path = claude_file(dir, account).ok_or_else(|| invalid_cache("Not an account label"))?;
    if note.len() > ACCOUNT_BYTES {
        return Err(invalid_cache("Account snapshot too large"));
    }
    if crate::usage::claude(note, 0).is_none() {
        return Err(invalid_cache("Not a status snapshot"));
    }
    std::fs::create_dir_all(dir)?;
    if !real_dir(dir) {
        return Err(invalid_cache("Not the data directory"));
    }
    if account.is_empty() {
        return if absent_or_file(&path) && (!real_file(&path) || read_claude(&path).is_some()) { write_atomic(&path, note.as_bytes()) } else { Err(invalid_cache("Not a managed status snapshot")) };
    }
    let named = dir.join(ACCOUNT_DIR);
    match std::fs::create_dir(&named) {
        Ok(()) => {
            // Never claim a shared folder already present at this name, even if its contents look familiar.
            use std::io::Write;
            std::fs::File::create_new(named.join(MARKER))?.write_all(OWN.as_bytes())?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let _guard = named_lock(&named)?;
    if !absent_or_file(&path) || real_file(&path) && read_claude(&path).is_none() {
        return Err(invalid_cache("Not a managed status snapshot"));
    }
    if !real_file(&path) {
        let mut n = 0;
        for (i, entry) in std::fs::read_dir(&named)?.enumerate() {
            if i >= ACCOUNT_SCAN {
                return Err(invalid_cache("Account directory too large"));
            }
            let entry = entry?;
            if entry.file_name().to_str().and_then(account_stem).is_some() {
                n += 1;
            }
            if n >= ACCOUNT_LIMIT {
                return Err(invalid_cache("Account limit reached"));
            }
        }
    }
    write_atomic(&path, note.as_bytes())
}
/// Remove just our legacy default and recognized named snapshots, not every JSON file, not
/// the entire directory. Unknown files and non-regular files are never followed or removed.
pub fn forget_claude(dir: &Path) {
    if !real_dir(dir) {
        return;
    }
    let default = dir.join("claude.json");
    if read_claude(&default).is_some() {
        let _ = std::fs::remove_file(default);
    }
    let named = dir.join(ACCOUNT_DIR);
    if !managed(&named) {
        return;
    }
    if let Ok(guard) = named_lock(&named) {
        for entry in std::fs::read_dir(&named).into_iter().flatten().take(ACCOUNT_SCAN).flatten() {
            let p = entry.path();
            if entry.file_name().to_str().and_then(account_stem).is_some() && read_claude(&p).is_some() {
                let _ = std::fs::remove_file(p);
            }
        }
        let empty = std::fs::read_dir(&named).is_ok_and(|mut entries| entries.all(|entry| entry.is_ok_and(|e| matches!(e.file_name().to_str(), Some(MARKER | ACCOUNT_LOCK)))));
        if empty && std::fs::remove_file(named.join(MARKER)).is_ok() {
            drop(guard);
            let _ = std::fs::remove_file(named.join(ACCOUNT_LOCK));
            let _ = std::fs::remove_dir(named);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = r#"{"rate_limits":{"five_hour":{"used_percentage":12,"resets_at":5000}}}"#;
    const B: &str = r#"{"rate_limits":{"seven_day":{"used_percentage":17,"resets_at":9000}}}"#;
    fn testdir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("smooth-065-accounts-{tag}-{}", std::process::id()))
    }
    #[test]
    fn a_shared_data_folder_is_not_an_account_namespace_and_unknown_files_survive_cleanup() {
        let dir = testdir("owned");
        std::fs::create_dir_all(&dir).unwrap();
        let personal = dir.join("claude-budget.json");
        std::fs::write(&personal, b"separate source data").unwrap();
        write_claude(&dir, "", A).unwrap();
        write_claude(&dir, "工作", B).unwrap();
        let unknown = dir.join(ACCOUNT_DIR).join("budget.json");
        std::fs::write(&unknown, b"not owned").unwrap();
        assert_eq!(claude_files(&dir).into_iter().map(|(n, p)| (n, read_claude(&p).unwrap())).collect::<Vec<_>>(), [("".into(), A.into()), ("工作".into(), B.into())]);
        assert_eq!(claude_file(&dir, "CON").unwrap().file_name().unwrap(), "account-CON.json");
        for invalid in ["../else", "other/folder", "x.y", "-empty", &"x".repeat(41)] {
            assert!(claude_file(&dir, invalid).is_none());
        }
        forget_claude(&dir);
        assert_eq!(std::fs::read(personal).unwrap(), b"separate source data");
        assert_eq!(std::fs::read(unknown).unwrap(), b"not owned");
        assert!(claude_files(&dir).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn independent_status_lines_cannot_exceed_the_account_or_file_budget() {
        let dir = testdir("bound");
        for i in 0..ACCOUNT_LIMIT - 1 {
            write_claude(&dir, &format!("old{i}"), A).unwrap();
        }
        std::thread::scope(|s| {
            for i in 0..12 {
                let dir = &dir;
                s.spawn(move || {
                    let _ = write_claude(dir, &format!("new{i}"), B);
                });
            }
        });
        assert_eq!(claude_files(&dir).len(), ACCOUNT_LIMIT);
        assert_eq!(std::fs::read_dir(dir.join(ACCOUNT_DIR)).unwrap().count(), ACCOUNT_LIMIT + 2); // includes marker and lock
        assert!(write_claude(&dir, "oneMore", A).is_err());
        write_claude(&dir, "old0", B).unwrap(); // an existing slot stays useful at capacity
        let p = claude_file(&dir, "old0").unwrap();
        let big = "a".repeat(ACCOUNT_BYTES + 1);
        assert!(write_claude(&dir, "old0", &big).is_err());
        assert_eq!(read_claude(&p).as_deref(), Some(B));
        std::fs::write(&p, &big).unwrap();
        assert!(read_claude(&p).is_none());
        forget_claude(&dir);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), big, "do not delete unrecognized replacement data");
        std::fs::remove_file(p).unwrap();
        forget_claude(&dir);
        assert!(!dir.join(ACCOUNT_DIR).exists());
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn a_preexisting_folder_or_unrelated_default_file_cannot_be_claimed_by_name() {
        let dir = testdir("unmarked");
        let named = dir.join(ACCOUNT_DIR);
        std::fs::create_dir_all(&named).unwrap();
        let unrelated = dir.join("claude.json");
        let looks_owned = named.join("account-work.json");
        std::fs::write(&unrelated, r#"{"project":"personal budget"}"#).unwrap();
        std::fs::write(&looks_owned, A).unwrap();
        assert!(claude_files(&dir).is_empty());
        assert!(write_claude(&dir, "", B).is_err());
        assert!(write_claude(&dir, "work", B).is_err());
        forget_claude(&dir);
        assert_eq!(std::fs::read_to_string(unrelated).unwrap(), r#"{"project":"personal budget"}"#);
        assert_eq!(std::fs::read_to_string(looks_owned).unwrap(), A);
        assert_eq!(std::fs::read_dir(&named).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_the_managed_directory_is_not_a_source_or_cleanup_target() {
        let dir = testdir("link");
        let other = testdir("external");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let outside = other.join("account-work.json");
        std::fs::write(&outside, "not ours").unwrap();
        std::os::unix::fs::symlink(&other, dir.join(ACCOUNT_DIR)).unwrap();
        assert!(claude_files(&dir).is_empty());
        assert!(write_claude(&dir, "work", B).is_err());
        assert!(read_claude(&claude_file(&dir, "work").unwrap()).is_none());
        forget_claude(&dir);
        assert_eq!(std::fs::read(&outside).unwrap(), b"not ours");
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(other).unwrap();
    }
}
