//! Things the user keeps: to-dos, own events, screen time. Plain JSON files, written atomically.
use crate::date::Date;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

/// Files that were there but could be neither read nor moved out of the way.
static UNREAD: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);

/// Read a settings file without changing, repairing or backing it up. A concurrent editor can
/// leave a partial code unit or resize the file after metadata was read. Neither case should
/// replace live settings, nor keep us allocating until the editor stops.
pub fn settings_text(path: &Path) -> std::io::Result<String> {
    bounded_text(path, 4 * 1024 * 1024)
}
fn bounded_text(path: &Path, limit: u64) -> std::io::Result<String> {
    let file = std::fs::File::open(path)?;
    let invalid = || std::io::Error::new(std::io::ErrorKind::InvalidData, "Invalid or oversized settings");
    if file.metadata()?.len() > limit {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid());
    }
    if let Some(le) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let (words, tail) = le.as_chunks::<2>();
        if !tail.is_empty() {
            return Err(invalid());
        }
        return char::decode_utf16(words.iter().map(|word| u16::from_le_bytes(*word))).collect::<Result<String, _>>().map_err(|_| invalid());
    }
    let utf8 = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    std::str::from_utf8(utf8).map(str::to_owned).map_err(|_| invalid())
}

/// A bounded, self-contained derived record. Unlike a list of user documents, a broken ranking
/// must not be partially interpreted. Preserve the original before a later save can replace it.
pub(crate) fn load_limited<T: DeserializeOwned + Default>(path: &Path, limit: u64) -> T {
    let can_move = match bounded_text(path, limit) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(value) => return value,
            Err(_) => true,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(e) => e.kind() == std::io::ErrorKind::InvalidData,
    };
    if !can_move || keep_bad(path, false).is_err() {
        keep_before_save(path);
    }
    T::default()
}
fn keep_before_save(path: &Path) {
    let mut held = UNREAD.lock().unwrap();
    if !held.iter().any(|p| p == path) {
        held.push(path.into());
    }
}

/// Converts a file to its on-disk representation and back. Failure to seal never writes plain data.
pub type Open = fn(Vec<u8>) -> std::io::Result<Vec<u8>>;
pub type Seal = fn(Vec<u8>) -> std::io::Result<Vec<u8>>;

/// The text of a file, or `None` if there is no such file. Recovery for stored data, not for live settings.
pub fn read(path: &Path) -> Option<String> {
    read_with(path, Ok)
}
fn read_with(path: &Path, open: Open) -> Option<String> {
    for wait in [0, 50, 150, 400, 900] {
        std::thread::sleep(Duration::from_millis(wait));
        match std::fs::read(path).and_then(open) {
            Ok(b) => {
                if let Some(b) = b.strip_prefix(&[0xff, 0xfe]) {
                    // What Notepad calls Unicode. Keep the original before any lossy recovery, as for UTF-8.
                    let (pairs, tail) = b.as_chunks::<2>();
                    let units: Vec<_> = pairs.iter().map(|c| u16::from_le_bytes(*c)).collect();
                    let text = String::from_utf16(&units);
                    if !tail.is_empty() || text.is_err() {
                        let _ = keep_bad(path, true);
                    }
                    return Some(text.unwrap_or_else(|_| String::from_utf16_lossy(&units)));
                }
                let b = b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&b);
                if std::str::from_utf8(b).is_err() {
                    let _ = keep_bad(path, true);
                }
                return Some(String::from_utf8_lossy(b).into_owned());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(_) => {}
        }
    }
    // Whoever holds it from being read mostly holds it from being moved as well. Then that is left for the next save.
    if keep_bad(path, false).is_err() {
        keep_before_save(path);
    }
    None
}

/// Puts a file aside as `.bad`, with the time of now: it would keep its old one, and how long ago this happened matters.
fn keep_bad(path: &Path, copy: bool) -> std::io::Result<()> {
    let bad = path.with_extension("bad");
    if bad.exists() {
        // A second unreadable file must not destroy the first backup, particularly if the
        // encrypted clipboard was opened under a different Windows account. Preserve the
        // current one under a unique name instead.
        static BACKUP: AtomicU64 = AtomicU64::new(0);
        for _ in 0..1024 {
            let backup = path.with_extension(format!("bad.{}.{}", std::process::id(), BACKUP.fetch_add(1, Relaxed)));
            if !backup.exists() {
                if copy {
                    std::fs::copy(path, &backup)?;
                } else {
                    std::fs::rename(path, &backup)?;
                }
                let _ = std::fs::File::options().write(true).open(&backup).and_then(|f| f.set_modified(std::time::SystemTime::now()));
                return Ok(());
            }
        }
        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "Could not preserve unreadable file"));
    }
    if copy {
        std::fs::copy(path, &bad)?;
    } else {
        std::fs::rename(path, &bad)?;
    }
    let _ = std::fs::File::options().write(true).open(&bad).and_then(|f| f.set_modified(std::time::SystemTime::now()));
    Ok(())
}

/// Reads a file, or gives the default. A file that makes no sense is kept as `.bad`, also when most of it does:
/// of a list only the entries are left out that nobody can read.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    load_with(path, Ok)
}
pub fn load_with<T: DeserializeOwned + Default>(path: &Path, open: Open) -> T {
    let Some(text) = read_with(path, open) else { return T::default() };
    if let Ok(all) = serde_json::from_str(&text) {
        return all;
    }
    let rest = serde_json::from_str(&text).ok().and_then(sound);
    let _ = keep_bad(path, rest.is_some());
    rest.unwrap_or_default()
}
/// What there is without the entries that do not fit, in the list itself or in the lists of an object.
fn sound<T: DeserializeOwned>(mut all: Value) -> Option<T> {
    let fits = |v: Value| serde_json::from_value::<T>(v).is_ok();
    match &mut all {
        Value::Array(list) => list.retain(|x| fits(Value::Array(vec![x.clone()]))),
        Value::Object(o) => {
            // Each entry is tried alone, next to what is no list.
            let mut rest = o.clone();
            rest.values_mut().filter_map(Value::as_array_mut).for_each(Vec::clear);
            for (key, list) in o.iter_mut().filter_map(|(k, v)| Some((k, v.as_array_mut()?))) {
                list.retain(|x| {
                    let mut one = rest.clone();
                    one.insert(key.clone(), Value::Array(vec![x.clone()]));
                    fits(Value::Object(one))
                });
            }
        }
        _ => {}
    }
    serde_json::from_value(all).ok()
}

pub fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    write_atomic(path, serde_json::to_string_pretty(value)?.as_bytes())
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Every writer has a file of its own: several status lines may run at once.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.{}.tmp", std::process::id(), NEXT.fetch_add(1, Relaxed)));
    let tmp = path.with_file_name(name);
    let done = write_beside(path, &tmp, bytes);
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}
fn write_beside(path: &Path, tmp: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::File::create(tmp)?;
    f.write_all(bytes)?;
    // Or a power cut could leave the new name with nothing behind it.
    f.sync_all()?;
    drop(f);
    let mut unread = UNREAD.lock().unwrap();
    if unread.iter().any(|p| p == path) {
        match keep_bad(path, false) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => unread.retain(|p| p != path),
        }
    }
    drop(unread);
    std::fs::rename(tmp, path)
}
/// What is left in our folder of writing that was cut short. Nobody writes for an hour.
pub fn tidy(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = || e.metadata().ok()?.modified().ok()?.elapsed().ok();
        if e.path().extension().is_some_and(|x| x == "tmp") && old().is_some_and(|d| d.as_secs() > 3600) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Weak so the emergency path cannot keep an obsolete writer alive. The shell owns one writer.
static WRITER: Mutex<Weak<Mailbox>> = Mutex::new(Weak::new());

/// Saves are whole snapshots of app-owned files. Retain only the latest pending snapshot per file:
/// editing a slider while the disk is slow must not create a queue of obsolete copies.
pub struct Writer {
    queue: Arc<Mailbox>,
    worker: Option<std::thread::JoinHandle<()>>,
}
const SAVE_SLOTS: usize = 8; // six normal shell files, plus headroom
const SAVE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct Mailbox {
    state: Mutex<Saves>,
    changed: Condvar,
}
#[derive(Default)]
struct Saves {
    todo: VecDeque<(PathBuf, Box<[u8]>, Seal)>,
    /// Queued plus in flight; excludes the producer's still-owned incoming value.
    bytes: usize,
    active: bool,
    flushes: usize,
    stop: bool,
}
impl Writer {
    /// `failed` hears, on that thread, which file could not be written.
    pub fn new(failed: impl Fn(&Path) + Send + 'static) -> Writer {
        let queue = Arc::<Mailbox>::default();
        let bg = queue.clone();
        let worker = std::thread::Builder::new()
            .name("writer".into())
            .spawn(move || {
                let mut state = bg.state.lock().unwrap();
                loop {
                    let Some((path, bytes, seal)) = state.todo.pop_front() else {
                        if state.stop {
                            break;
                        }
                        state = bg.changed.wait(state).unwrap();
                        continue;
                    };
                    state.active = true;
                    drop(state);
                    let len = bytes.len();
                    if seal(bytes.into_vec()).and_then(|sealed| write_atomic(&path, &sealed)).is_err() {
                        // A failing notification mustn't strand the remaining files or a flush waiter.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| failed(&path)));
                    }
                    state = bg.state.lock().unwrap();
                    state.active = false;
                    state.bytes -= len;
                    bg.changed.notify_all();
                }
            })
            .ok();
        *WRITER.lock().unwrap() = Arc::downgrade(&queue);
        Writer { queue, worker }
    }
    pub fn write(&self, path: PathBuf, bytes: Vec<u8>, seal: Seal) -> std::io::Result<()> {
        let mut state = self.queue.state.lock().unwrap();
        if self.worker.is_none() {
            return seal(bytes).and_then(|sealed| write_atomic(&path, &sealed)); // no background thread available
        }
        let bytes = bytes.into_boxed_slice();
        loop {
            let old = state.todo.iter().position(|(p, _, _)| *p == path);
            let retained = state.bytes - old.map_or(0, |i| state.todo[i].1.len());
            // Never discard a user's large but valid file: one oversize snapshot can run alone.
            let alone = !state.active && state.todo.len() == usize::from(old.is_some());
            let fits = retained.saturating_add(bytes.len()) <= SAVE_BYTES || alone;
            if state.flushes == 0 && (old.is_some() || state.todo.len() < SAVE_SLOTS) && fits {
                if let Some(i) = old {
                    state.todo.remove(i);
                }
                state.bytes = retained + bytes.len();
                state.todo.push_back((path, bytes, seal));
                self.queue.changed.notify_all();
                return Ok(());
            }
            // Backpressure only at the explicit limit, not for ordinary repeated changes.
            state = self.queue.changed.wait(state).unwrap();
        }
    }
    pub fn save<T: Serialize>(&self, path: PathBuf, value: &T) -> std::io::Result<()> {
        self.write(path, serde_json::to_vec_pretty(value)?, Ok)
    }
    /// Flush before exit, a live external edit or replacement of the executable. Later producers
    /// cannot supersede the snapshots protected by this barrier until all of them reach the disk.
    pub fn finish(&self) {
        let mut state = self.queue.state.lock().unwrap();
        state.flushes += 1;
        state = self.queue.changed.wait_while(state, |s| s.active || !s.todo.is_empty()).unwrap();
        state.flushes -= 1;
        self.queue.changed.notify_all();
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        self.finish();
        self.queue.state.lock().unwrap().stop = true;
        self.queue.changed.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
/// Best effort on a fatal exit. Do not deadlock on a lock held by the panicking
/// thread, and do not leave Explorer waiting if the disk is gone. Normal finish()
/// is a stronger, lossless barrier used before an orderly restart, update or exit.
pub fn finish_writing() {
    let writer = WRITER.try_lock().ok().and_then(|slot| slot.upgrade());
    if let Some(queue) = writer {
        finish_within(&queue, Duration::from_secs(10));
    }
}
fn finish_within(queue: &Mailbox, timeout: Duration) {
    let Ok(mut state) = queue.state.try_lock() else { return };
    state.flushes += 1;
    let (mut state, _) = queue.changed.wait_timeout_while(state, timeout, |s| s.active || !s.todo.is_empty()).unwrap_or_else(|p| p.into_inner());
    state.flushes -= 1;
    queue.changed.notify_all();
}

/// A timer that outlives a restart of the program.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptTimer {
    pub total: i64,
    /// Milliseconds that were left when it was written down.
    pub left: i64,
    /// That moment, in seconds since 1970.
    pub at: i64,
    pub paused: bool,
    pub focus: bool,
}
impl KeptTimer {
    /// Milliseconds left now, if it still runs, or passed for one that counts up.
    pub fn now(&self, utc: i64) -> Option<i64> {
        let gone = if self.paused { 0 } else { (utc - self.at).max(0) * 1000 };
        if self.total == 0 && self.at > 0 {
            return Some(self.left + gone);
        }
        Some(self.left - gone).filter(|l| self.total > 0 && *l > 0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Todo {
    pub text: String,
    #[serde(default)]
    pub done: bool,
    pub day: Date,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnEvent {
    pub title: String,
    pub start: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScreenTime {
    /// Day → app → seconds.
    pub days: BTreeMap<String, BTreeMap<String, i64>>,
}

impl ScreenTime {
    pub fn add(&mut self, day: Date, app: &str, secs: i64) {
        *self.days.entry(day.key()).or_default().entry(app.to_string()).or_default() += secs;
        let oldest = day.add(-60).key();
        self.days.retain(|k, _| *k >= oldest);
    }
    pub fn total(&self, day: Date) -> i64 {
        self.days.get(&day.key()).map_or(0, |d| d.values().sum())
    }
    /// All apps, those of the last day first, and of each day the most used.
    pub fn lately(&self) -> impl Iterator<Item = &str> {
        self.days.values().rev().flat_map(|day| {
            let mut v: Vec<_> = day.iter().collect();
            v.sort_by_key(|a| std::cmp::Reverse(a.1));
            v.into_iter().map(|a| a.0.as_str())
        })
    }
    pub fn top(&self, day: Date, n: usize) -> Vec<(String, i64)> {
        let mut v: Vec<_> = self.days.get(&day.key()).into_iter().flatten().map(|(a, s)| (a.clone(), *s)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(n);
        v
    }
}

mod claude;
pub use claude::{claude_file, claude_files, forget_claude, read_claude, write_claude};

/// Smooth is removed and the settings stay: what nobody would miss goes, copies of what is elsewhere and notes of the program to itself.
pub fn forget(dir: &Path) {
    forget_claude(dir);
    for f in ["crash.txt", "timer.json"].map(|f| dir.join(f)) {
        let _ = std::fs::remove_file(f);
    }
    // Only this fork's update history belongs to the installed copy.
    let _ = std::fs::remove_file(dir.join(crate::release::memory_name()));
    let _ = std::fs::remove_dir_all(dir.join("calendars"));
    // Only goes if nothing is left in it.
    let _ = std::fs::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    #[test]
    fn the_last_of_many_writes_stays() {
        let dir = std::env::temp_dir().join(format!("smooth-writer-{}", std::process::id()));
        let (to, failed) = channel();
        let w = Writer::new(move |p| to.send(p.to_path_buf()).unwrap());
        for n in 0..20 {
            w.save(dir.join("a.json"), &n).unwrap();
        }
        w.write(dir.join("b.txt"), b"b".to_vec(), |b| Ok([&b[..], b"!"].concat())).unwrap();
        w.finish();
        assert_eq!(load::<i32>(&dir.join("a.json")), 19);
        assert_eq!(read(&dir.join("b.txt")).as_deref(), Some("b!"));
        assert!(failed.try_recv().is_err());
        // A file cannot be the folder of another.
        let bad = dir.join("b.txt").join("c.json");
        w.save(bad.clone(), &1).unwrap();
        w.finish();
        assert_eq!(failed.try_recv(), Ok(bad));
        // Going away waits too.
        w.save(dir.join("a.json"), &7).unwrap();
        drop(w);
        assert_eq!(load::<i32>(&dir.join("a.json")), 7);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_stalled_writer_only_retains_the_latest_snapshot_and_finite_work() {
        let dir = std::env::temp_dir().join(format!("smooth-bounded-saves-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("block");
        std::fs::write(&file, b"not a directory").unwrap();
        let (stalled, seen) = channel();
        let (resume, paused) = channel();
        let w = Writer::new(move |_| {
            stalled.send(()).unwrap();
            paused.recv_timeout(std::time::Duration::from_secs(15)).unwrap();
        });
        w.write(file.join("child"), vec![42], Ok).unwrap();
        seen.recv_timeout(std::time::Duration::from_secs(5)).unwrap(); // a real write has failed, the worker is busy
        let data = dir.join("value");
        for n in 0..10000_u32 {
            w.write(data.clone(), n.to_le_bytes().to_vec(), Ok).unwrap();
        }
        let mut files = vec![data.clone()];
        for i in 1..SAVE_SLOTS {
            let path = dir.join(i.to_string());
            w.write(path.clone(), vec![i as u8], Ok).unwrap();
            files.push(path);
        }
        {
            let q = w.queue.state.lock().unwrap();
            assert_eq!(q.todo.len(), SAVE_SLOTS);
            assert_eq!(q.bytes, 1 + 4 + SAVE_SLOTS - 1);
        }
        let overflow = dir.join("overflow");
        std::thread::scope(|scope| {
            let (attempt, trying) = channel();
            let (sent, done) = channel();
            let (w, overflow) = (&w, &overflow);
            scope.spawn(move || {
                attempt.send(()).unwrap();
                w.write(overflow.clone(), b"still saved".to_vec(), Ok).unwrap();
                sent.send(()).unwrap();
            });
            trying.recv().unwrap();
            assert!(done.recv_timeout(std::time::Duration::from_millis(25)).is_err());
            resume.send(()).unwrap();
            done.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        });
        w.finish();
        assert_eq!(std::fs::read(&data).unwrap(), 9999_u32.to_le_bytes());
        assert_eq!(std::fs::read(&overflow).unwrap(), b"still saved");
        // The byte budget isn't a cap on a user's file or the total number of saves.
        let big = dir.join("large");
        w.write(big.clone(), vec![7; SAVE_BYTES + 1], Ok).unwrap();
        drop(w);
        assert_eq!(std::fs::metadata(big).unwrap().len(), (SAVE_BYTES + 1) as u64);
        assert!(files.iter().all(|p| p.is_file()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn emergency_flush_is_bounded_without_discarding_or_wedging_the_normal_queue() {
        let mailbox = Mailbox::default();
        {
            let mut state = mailbox.state.lock().unwrap();
            state.active = true;
            finish_within(&mailbox, Duration::from_millis(20)); // held by this very thread
            assert_eq!(state.flushes, 0);
        }
        let now = std::time::Instant::now();
        finish_within(&mailbox, Duration::from_millis(20)); // a stalled worker
        assert!(now.elapsed() < Duration::from_secs(5));
        let mut state = mailbox.state.lock().unwrap();
        assert_eq!(state.flushes, 0);
        state.active = false;
        drop(state);
        let dir = std::env::temp_dir().join(format!("smooth-panic-barrier-{}", std::process::id()));
        let target = dir.join("settings");
        let w = Writer::new(|_| {});
        w.write(target.clone(), b"synthetic last snapshot".to_vec(), Ok).unwrap();
        // If the worker happens to be taking the lock on this tick, retry like a later normal flush.
        for _ in 0..100 {
            finish_within(&w.queue, Duration::from_millis(200));
            if target.exists() {
                break;
            }
            std::thread::yield_now();
        }
        assert_eq!(std::fs::read(&target).unwrap(), b"synthetic last snapshot");
        drop(w);
        std::fs::remove_file(target).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn a_failed_seal_preserves_the_previous_snapshot() {
        let dir = std::env::temp_dir().join(format!("smooth-failed-seal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("stash");
        let (failed, seen) = channel();
        let w = Writer::new(move |path| failed.send(path.to_path_buf()).unwrap());
        w.write(file.clone(), b"synthetic old".to_vec(), |bytes| Ok([b"sealed:", &bytes[..]].concat())).unwrap();
        w.finish();
        assert_eq!(std::fs::read(&file).unwrap(), b"sealed:synthetic old");
        w.write(file.clone(), b"synthetic new".to_vec(), |_| Err(std::io::Error::other("synthetic seal failure"))).unwrap();
        w.finish();
        assert_eq!(seen.recv_timeout(Duration::from_secs(5)).unwrap(), file);
        assert_eq!(std::fs::read(&file).unwrap(), b"sealed:synthetic old");
        drop(w);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn what_nobody_can_open_is_put_aside() {
        let file = std::env::temp_dir().join(format!("smooth-sealed-{}.json", std::process::id()));
        std::fs::write(&file, "[1]").unwrap();
        assert_eq!(load_with::<Vec<i32>>(&file, |b| Ok([&b[..], b" "].concat())), [1]);
        assert_eq!(load_with::<Vec<i32>>(&file, |_| Err(std::io::ErrorKind::InvalidData.into())), Vec::<i32>::new());
        let bad = file.with_extension("bad");
        assert_eq!((std::fs::read(&bad).unwrap(), file.exists()), (b"[1]".to_vec(), false));
        let _ = std::fs::remove_file(bad);
    }
    #[test]
    fn repeated_unreadable_snapshots_preserve_previous_recovery_files() {
        let dir = std::env::temp_dir().join(format!("smooth-seal-backup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stash.json");
        for data in [b"synthetic first".as_slice(), b"synthetic second".as_slice()] {
            std::fs::write(&path, data).unwrap();
            assert!(load_with::<Vec<i32>>(&path, |_| Err(std::io::ErrorKind::InvalidData.into())).is_empty());
        }
        let mut recovered: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| std::fs::read(e.unwrap().path()).unwrap()).collect();
        recovered.sort();
        assert_eq!(recovered, [b"synthetic first".to_vec(), b"synthetic second".to_vec()]);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_timer_goes_on() {
        let t = KeptTimer { total: 600, left: 90_000, at: 1000, paused: false, focus: true };
        assert_eq!((t.now(1002), t.now(990), t.now(1090)), (Some(88_000), Some(90_000), None));
        assert_eq!(KeptTimer { paused: true, ..t }.now(5000), Some(90_000));
        assert_eq!(KeptTimer::default().now(0), None);
        assert_eq!(KeptTimer { total: 0, ..t }.now(1002), Some(92_000), "a stopwatch has gone on");
    }
    #[test]
    fn forgets_only_what_is_not_the_users() {
        let dir = std::env::temp_dir().join(format!("smooth-forget-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("calendars")).unwrap();
        for f in ["claude.json", "claude-work.json", "crash.txt", "timer.json", "calendars/a.ics", "config.toml", "todos.json"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        std::fs::write(dir.join("claude.json"), r#"{"rate_limits":{"five_hour":{"used_percentage":12,"resets_at":5000}}}"#).unwrap();
        let ours = dir.join(crate::release::memory_name());
        let upstream = dir.join("update.json");
        std::fs::write(&ours, b"{\"ran\":\"0.5.1\"}").unwrap();
        let upstream_bytes = b"{\"ran\":\"0.6.0\"}\n";
        std::fs::write(&upstream, upstream_bytes).unwrap();
        forget(&dir);
        assert_eq!(std::fs::read(&upstream).expect("upstream update history must survive"), upstream_bytes, "upstream update history is not the fork's");
        assert!(!ours.exists(), "the fork's update history must be removed");
        let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["claude-work.json", "config.toml", "todos.json", "update.json"]);
        left.iter().for_each(|f| std::fs::remove_file(dir.join(f)).unwrap());
        forget(&dir);
        assert!(!dir.exists(), "an empty folder is of no use to anyone");
    }
    #[test]
    fn finds_what_each_account_of_claude_told() {
        let dir = std::env::temp_dir().join(format!("smooth-claude-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["claude-work.json", "claude.json", "claude-2.json", "claude-line.txt", "claude-work.tmp", "claudette.json", "claude-.json"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        std::fs::write(dir.join("claude.json"), r#"{"rate_limits":{"five_hour":{"used_percentage":12,"resets_at":5000}}}"#).unwrap();
        assert_eq!(claude_files(&dir).into_iter().map(|f| f.0).collect::<Vec<_>>(), [""]);
        for account in ["work", "2"] {
            write_claude(&dir, account, r#"{"rate_limits":{"five_hour":{"used_percentage":12,"resets_at":5000}}}"#).unwrap();
        }
        assert_eq!(claude_files(&dir).into_iter().map(|f| f.0).collect::<Vec<_>>(), ["", "2", "work"]);
        forget_claude(&dir);
        assert!(claude_files(&dir).is_empty());
        assert_eq!(std::fs::read(dir.join("claude-work.json")).unwrap(), b"x", "a user-named source is never our cache");
        assert!(!dir.join("claude-accounts").exists());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(claude_files(&dir).is_empty());
    }
    #[test]
    fn broken_file_is_kept() {
        let p = std::env::temp_dir().join(format!("smooth-test-{}.json", std::process::id()));
        std::fs::write(&p, "{oops").unwrap();
        let v: Vec<Todo> = load(&p);
        assert!(v.is_empty() && p.with_extension("bad").exists());
        save(&p, &vec![Todo { text: "x".into(), done: true, day: Date::new(2026, 1, 2) }]).unwrap();
        assert_eq!(load::<Vec<Todo>>(&p).len(), 1);
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_file(p.with_extension("bad"));
    }
    #[test]
    #[cfg(windows)]
    fn a_busy_file_is_not_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let p = std::env::temp_dir().join(format!("smooth-busy-{}.json", std::process::id()));
        let bad = p.with_extension("bad");
        std::fs::write(&p, "[1,2,3]").unwrap();
        // As a backup or a virus scanner may hold it: nobody else can read it or move it.
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        assert!(load::<Vec<i32>>(&p).is_empty());
        assert!(save(&p, &vec![4]).is_err() && !bad.exists());
        drop(held);
        save(&p, &vec![4]).unwrap();
        assert_eq!((std::fs::read_to_string(&bad).unwrap().as_str(), load::<Vec<i32>>(&p)), ("[1,2,3]", vec![4]));
        // Only once: from here on it is our own.
        save(&p, &vec![5]).unwrap();
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), "[1,2,3]");
        let _ = (std::fs::remove_file(&p), std::fs::remove_file(&bad));
    }
    #[test]
    fn one_bad_entry_does_not_cost_the_list() {
        let p = std::env::temp_dir().join(format!("smooth-entry-{}.json", std::process::id()));
        let bad = p.with_extension("bad");
        let day = r#"{"y":2026,"m":12,"d":24}"#;
        std::fs::write(&p, format!(r#"[{{"text":"a","done":true,"day":{day}}},{{"text":"no day"}},{{"text":"b","day":{day}}},7]"#)).unwrap();
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(90 * 86400);
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(long_ago).unwrap();
        let v: Vec<Todo> = load(&p);
        assert_eq!(v.iter().map(|t| (t.text.as_str(), t.done)).collect::<Vec<_>>(), [("a", true), ("b", false)]);
        assert!(p.exists() && bad.exists(), "what was left out is still somewhere");
        assert!(bad.metadata().unwrap().modified().unwrap() > long_ago + std::time::Duration::from_secs(86400), "it was put there now");
        std::fs::write(&p, r##"{"items":[{"id":1,"at":5,"pinned":true,"kind":{"Text":"a"}},{"id":2,"at":6,"pinned":false},{"id":3,"kind":{"Text":"c"}}]}"##).unwrap();
        let s: crate::stash::Stash = load(&p);
        assert_eq!(s.items.iter().map(|i| (i.id, i.pinned)).collect::<Vec<_>>(), [(1, true), (3, false)]);
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_file(&bad);
    }
    #[test]
    fn many_may_write_the_same_file() {
        let dir = std::env::temp_dir().join(format!("smooth-atomic-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        let p = dir.join("claude.json");
        let all: Vec<Vec<u8>> = (0..8).map(|i| vec![b'a' + i; 1 << 20]).collect();
        let start = std::sync::Barrier::new(all.len());
        std::thread::scope(|s| {
            for bytes in &all {
                s.spawn(|| {
                    start.wait();
                    // Windows may refuse one that comes at the very same moment, but never mixes two.
                    let _ = write_atomic(&p, bytes);
                });
            }
        });
        assert!(all.contains(&std::fs::read(&p).unwrap()));
        // A folder is in the way of the last step.
        assert!(write_atomic(&dir.join("folder"), b"x").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "nothing is left behind");
        for (f, hours) in [("a.json.1.0.tmp", 2), ("b.json.2.0.tmp", 0)] {
            let f = std::fs::File::create(dir.join(f)).unwrap();
            f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(hours * 3600)).unwrap();
        }
        tidy(&dir);
        assert!(!dir.join("a.json.1.0.tmp").exists() && dir.join("b.json.2.0.tmp").exists() && p.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn reads_what_editors_write() {
        let p = std::env::temp_dir().join(format!("smooth-read-{}.txt", std::process::id()));
        let bad = p.with_extension("bad");
        assert_eq!(read(&p), None);
        for (bytes, text, kept) in [(&b"\xef\xbb\xbf\xc5\xbb"[..], "Ż", false), (b"\xff\xfe\x7b\x01a\0", "Ża", false), (b"a = \xaf", "a = \u{fffd}", true)] {
            std::fs::write(&p, bytes).unwrap();
            assert_eq!((read(&p).as_deref(), bad.exists()), (Some(text), kept));
        }
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_file(&bad);
    }
    fn utf16(units: &[u16]) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        bytes
    }
    #[test]
    fn odd_utf16_byte_is_kept_before_the_next_save() {
        let p = std::env::temp_dir().join(format!("smooth-odd-utf16-{}.json", std::process::id()));
        let bad = p.with_extension("bad");
        let mut bytes = utf16(&"[1,2]".encode_utf16().collect::<Vec<_>>());
        bytes.push(0xff);
        std::fs::write(&p, &bytes).unwrap();
        assert_eq!(load::<Vec<i32>>(&p), [1, 2]);
        save(&p, &vec![3]).unwrap();
        assert_eq!(std::fs::read(&bad).unwrap(), bytes);
        std::fs::remove_file(p).unwrap();
        std::fs::remove_file(bad).unwrap();
    }
    #[test]
    fn unpaired_utf16_surrogate_is_kept_before_the_next_save() {
        let p = std::env::temp_dir().join(format!("smooth-surrogate-utf16-{}.json", std::process::id()));
        let bad = p.with_extension("bad");
        let bytes = utf16(&[b'[' as u16, b'"' as u16, 0xd800, b'"' as u16, b']' as u16]);
        std::fs::write(&p, &bytes).unwrap();
        assert_eq!(load::<Vec<String>>(&p), ["\u{fffd}"]);
        save(&p, &vec!["kept"]).unwrap();
        assert_eq!(std::fs::read(&bad).unwrap(), bytes);
        std::fs::remove_file(p).unwrap();
        std::fs::remove_file(bad).unwrap();
    }
    #[test]
    fn screen_time() {
        let mut s = ScreenTime::default();
        let d = Date::new(2026, 12, 24);
        s.add(d.add(-100), "Old", 5);
        s.add(d, "Edge", 60);
        s.add(d, "Notepad", 90);
        s.add(d, "Edge", 60);
        assert_eq!((s.total(d), s.top(d, 1)), (210, vec![("Edge".into(), 120)]));
        assert_eq!(s.days.len(), 1);
    }
}
