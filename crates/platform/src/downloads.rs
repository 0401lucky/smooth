//! Tells when a download is complete, from what happens to the names in the folder for them.
use crate::Post;
use smooth_core::downloads::complete;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use windows::core::*;
use windows::Win32::Foundation::{ERROR_IO_PENDING, HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::UI::Shell::FOLDERID_Downloads;

#[derive(Clone, Debug, PartialEq)]
pub struct Download {
    pub path: String,
    pub bytes: u64,
    generation: u64,
}
impl Download {
    /// The UI may receive a queued result after the feature was turned off and back on.
    pub fn current(&self) -> bool {
        WATCH.current(self.generation)
    }
}

/// Names that changed: what happened, and to which.
fn changes(b: &[u8]) -> Vec<(FILE_ACTION, String)> {
    let word = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let (mut at, mut out) = (0, vec![]);
    while let (Some(next), Some(action), Some(len)) = (word(at), word(at + 4), word(at + 8)) {
        let Some(name) = b.get(at + 12..at + 12 + len as usize) else { break };
        out.push((FILE_ACTION(action), String::from_utf16_lossy(&name.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())));
        if next == 0 {
            break;
        }
        at += next as usize;
    }
    out
}

type Folder = Box<dyn FnOnce() -> Option<PathBuf> + Send>;
struct Request {
    folder: Folder,
    post: Post<Download>,
    #[cfg(test)]
    armed: Option<std::sync::mpsc::Sender<()>>,
}
#[derive(Default)]
struct Slot {
    generation: u64,
    /// A single replaceable request, even if a redirected folder takes time to open.
    next: Option<Request>,
    /// Nonempty until the sole worker finishes or takes over the next request.
    wake: Option<Arc<OwnedHandle>>,
}
#[derive(Default)]
struct Monitor(Mutex<Slot>);
static WATCH: LazyLock<Arc<Monitor>> = LazyLock::new(Default::default);
fn raw(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}
fn event() -> Option<OwnedHandle> {
    // A private manual-reset event; OwnedHandle closes it on every path.
    unsafe { CreateEventW(None, true, false, None).ok().map(|h| OwnedHandle::from_raw_handle(h.0)) }
}
impl Monitor {
    fn current(&self, generation: u64) -> bool {
        self.0.lock().unwrap().generation == generation
    }
    fn set(self: &Arc<Self>, req: Option<Request>) {
        let mut s = self.0.lock().unwrap();
        s.generation = s.generation.wrapping_add(1);
        s.next = req;
        if let Some(wake) = &s.wake {
            // Do not wait for file metadata, the folder provider or native IO on the UI thread.
            unsafe {
                let _ = SetEvent(raw(wake));
            }
            return;
        }
        if s.next.is_none() {
            return;
        }
        let Some(wake) = event().map(Arc::new) else {
            s.next = None;
            return;
        };
        s.wake = Some(wake.clone());
        let me = self.clone();
        if std::thread::Builder::new().name("downloads".into()).stack_size(512 * 1024).spawn(move || me.run(&wake)).is_err() {
            s.wake = None;
            s.next = None;
        }
    }
    fn run(&self, wake: &OwnedHandle) {
        loop {
            let (req, generation) = {
                let mut s = self.0.lock().unwrap();
                // Clearing the event and taking the newest request under the same lock
                // means a concurrent stop cannot be cleared by an older request.
                let Some(req) = s.next.take() else {
                    s.wake = None;
                    break;
                };
                if unsafe { ResetEvent(raw(wake)) }.is_err() {
                    s.wake = None;
                    break;
                }
                (req, s.generation)
            };
            if !self.current(generation) {
                continue;
            }
            if let Some(dir) = (req.folder)().filter(|_| self.current(generation)) {
                #[cfg(test)]
                let mut armed = req.armed;
                read(
                    &dir,
                    wake,
                    |path, bytes| {
                        if self.current(generation) {
                            (req.post)(Download { path: path.to_string_lossy().into_owned(), bytes, generation });
                        }
                    },
                    || {
                        #[cfg(test)]
                        if let Some(tx) = armed.take() {
                            let _ = tx.send(());
                        }
                    },
                );
            }
        }
    }
}
pub fn stop() {
    WATCH.set(None);
}
pub fn watch(post: Post<Download>) {
    fn folder() -> Option<PathBuf> {
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let path = crate::apps::known_dir(&FOLDERID_Downloads);
        if com {
            unsafe {
                CoUninitialize();
            }
        }
        path
    }
    WATCH.set(Some(Request {
        folder: Box::new(folder),
        post,
        #[cfg(test)]
        armed: None,
    }));
}
fn read(dir: &Path, stop: &OwnedHandle, mut post: impl FnMut(PathBuf, u64), mut armed: impl FnMut()) {
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED;
    let Ok(h) = (unsafe { CreateFileW(&HSTRING::from(dir.as_os_str()), FILE_LIST_DIRECTORY.0, share, None, OPEN_EXISTING, flags, None) }) else { return };
    let folder = unsafe { OwnedHandle::from_raw_handle(h.0) };
    let Some(done) = event() else { return };
    let (folder, done, stop) = (raw(&folder), raw(&done), raw(stop));
    let mut buffer = vec![0u32; 4096]; // aligned; lives until the operation completes, including on cancellation
    let mut from = String::new();
    loop {
        if unsafe { WaitForSingleObject(stop, 0) } == WAIT_OBJECT_0 || unsafe { ResetEvent(done) }.is_err() {
            return;
        }
        let mut io = OVERLAPPED { hEvent: done, ..Default::default() };
        let read = unsafe { ReadDirectoryChangesW(folder, buffer.as_mut_ptr().cast(), size_of_val(&buffer[..]) as u32, false, FILE_NOTIFY_CHANGE_FILE_NAME, None, Some(&mut io), None) };
        if read.is_err_and(|e| e.code() != HRESULT::from_win32(ERROR_IO_PENDING.0)) {
            return;
        }
        armed();
        let mut n = 0;
        // If both wake together stop wins. CancelIoEx *requests* cancellation; the kernel
        // must acknowledge completion before reusing/dropping its buffer, event or OVERLAPPED.
        if unsafe { WaitForMultipleObjects(&[stop, done], false, INFINITE) } != WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
            unsafe {
                let _ = CancelIoEx(folder, Some(&io));
                let _ = GetOverlappedResult(folder, &io, &mut n, true);
            }
            return;
        }
        if unsafe { GetOverlappedResult(folder, &io, &mut n, false) }.is_err() {
            return;
        }
        if n == 0 {
            // Windows discarded an overflowing batch. A rename pair cannot span that gap.
            from.clear();
            continue;
        }
        let bytes: Vec<u8> = buffer.iter().flat_map(|w| w.to_le_bytes()).take(n as usize).collect();
        for (action, name) in changes(&bytes) {
            if unsafe { WaitForSingleObject(stop, 0) } == WAIT_OBJECT_0 {
                return;
            }
            match action {
                FILE_ACTION_RENAMED_OLD_NAME => from = name,
                FILE_ACTION_RENAMED_NEW_NAME if complete(&std::mem::take(&mut from), &name) => {
                    let path = dir.join(name);
                    if let Ok(m) = path.symlink_metadata() {
                        if m.is_file() {
                            post(path, m.len());
                        }
                    }
                }
                _ => from.clear(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{self, Receiver};
    use std::time::{Duration, Instant};

    const LIMIT: Duration = Duration::from_secs(8);
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            // create_dir must succeed for this fresh root, never reuse a pre-existing folder.
            let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap();
            let path = std::env::temp_dir().join(format!("smooth-download-test-{id:?}"));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn request(folder: Folder) -> (Request, Receiver<()>, Receiver<Download>) {
        let (ready, armed) = mpsc::channel();
        let (send, posts) = mpsc::channel();
        (
            Request {
                folder,
                armed: Some(ready),
                post: Arc::new(move |download| {
                    let _ = send.send(download);
                }),
            },
            armed,
            posts,
        )
    }
    fn idle(mon: &Monitor) {
        let start = Instant::now();
        while mon.0.lock().unwrap().wake.is_some() {
            assert!(start.elapsed() < LIMIT, "the worker did not release an idle or unavailable folder");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    #[test]
    fn idle_folder_cancels_and_new_watch_rejects_old_messages() {
        let root = Temp::new();
        let mon = Arc::new(Monitor::default());
        // A missing synthetic folder must not wedge the next watch.
        let missing = root.0.join("not-there");
        let (req, failed, _) = request(Box::new(move || Some(missing)));
        mon.set(Some(req));
        assert_eq!(failed.recv_timeout(LIMIT), Err(mpsc::RecvTimeoutError::Disconnected));
        idle(&mon);
        let mut earlier = None;
        for name in ["first", "second"] {
            let path = root.0.join(name);
            fs::create_dir(&path).unwrap();
            let watched = path.clone();
            let (req, armed, posts) = request(Box::new(move || Some(watched)));
            mon.set(Some(req));
            armed.recv_timeout(LIMIT).unwrap(); // actual ReadDirectoryChangesW has been armed
            if let Some(old) = earlier {
                assert!(!mon.current(old));
            }
            let part = path.join("example.part");
            let done = path.join("example.txt");
            fs::write(&part, b"synthetic-123").unwrap();
            fs::rename(&part, &done).unwrap();
            let d = posts.recv_timeout(LIMIT).unwrap();
            assert_eq!((Path::new(&d.path), d.bytes), (done.as_path(), 13));
            assert!(mon.current(d.generation));
            mon.set(None);
            assert!(!mon.current(d.generation));
            // No more changes in the folder are needed to release the native IO and callback.
            assert_eq!(posts.recv_timeout(LIMIT), Err(mpsc::RecvTimeoutError::Disconnected));
            idle(&mon);
            earlier = Some(d.generation);
        }
    }
    #[test]
    fn concurrent_changes_coalesce_behind_a_slow_folder_provider() {
        let root = Temp::new();
        let mon = Arc::new(Monitor::default());
        let (entered, start) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let path = root.0.clone();
        let (req, abandoned, _) = request(Box::new(move || {
            entered.send(()).unwrap();
            wait.recv_timeout(LIMIT).ok().map(|_| path)
        }));
        mon.set(Some(req));
        start.recv_timeout(LIMIT).unwrap();
        let opened = Arc::new(AtomicUsize::new(0));
        std::thread::scope(|scope| {
            // Disabling remains responsive while a redirected location is being resolved.
            // No intermediate selection may open a folder or start another worker.
            for _ in 0..4 {
                let (mon, opened) = (&mon, &opened);
                scope.spawn(move || {
                    for _ in 0..64 {
                        let visits = opened.clone();
                        let (req, _, _) = request(Box::new(move || {
                            visits.fetch_add(1, Ordering::Relaxed);
                            None
                        }));
                        mon.set(Some(req));
                        mon.set(None);
                    }
                });
            }
        });
        let path = root.0.clone();
        let (req, armed, _) = request(Box::new(move || Some(path)));
        mon.set(Some(req));
        resume.send(()).unwrap();
        assert_eq!(abandoned.recv_timeout(LIMIT), Err(mpsc::RecvTimeoutError::Disconnected));
        armed.recv_timeout(LIMIT).unwrap();
        assert_eq!(opened.load(Ordering::Relaxed), 0, "superseded selections opened their folders");
        mon.set(None);
        idle(&mon);
    }
    #[test]
    fn reads_what_windows_writes_down() {
        let entry = |next: u32, action: u32, name: &str| {
            let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            [&next.to_le_bytes()[..], &action.to_le_bytes(), &(name.len() as u32).to_le_bytes(), &name].concat()
        };
        let two = [entry(16, 4, "ab"), entry(0, 5, "ż.pdf")].concat();
        assert_eq!(changes(&two), [(FILE_ACTION_RENAMED_OLD_NAME, "ab".into()), (FILE_ACTION_RENAMED_NEW_NAME, "ż.pdf".into())]);
        assert!(changes(&[]).is_empty() && changes(&two[..9]).is_empty());
        assert_eq!(changes(&two[..20]).len(), 1, "cut off in the middle");
    }
}
