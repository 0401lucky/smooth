//! Notification-area icons. Programs send them to whatever window is called `Shell_TrayWnd`;
//! this one stands in front of Explorer's, keeps a copy, and passes every message on.
use crate::image::{self, Pixels};
use crate::util::{hwnd, id, text};
use crate::Post;
use smooth_core::tray_replay::{Request as ReplayRequest, TrayReplay};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Icon {
    pub hwnd: isize,
    pub uid: u32,
    guid: u128,
    /// Window handles, list positions and tooltips can all change during a session.
    pub pin_key: String,
    pub tip: String,
    pub image: Option<std::sync::Arc<Pixels>>,
    pub hidden: bool,
    callback: u32,
    version: u32,
}

impl Icon {
    pub fn available(&self) -> bool {
        !self.hidden && !self.of_windows() && self.image.is_some()
    }

    /// Volume, network, battery and notifications, which Windows itself puts there.
    pub fn of_windows(&self) -> bool {
        (0x7820_AE73..=0x7820_AE76).contains(&(self.guid as u32))
    }

    fn matches(&self, guid: u128, hwnd: isize, uid: u32) -> bool {
        if guid != 0 {
            self.guid == guid
        } else {
            self.guid == 0 && self.hwnd == hwnd && self.uid == uid
        }
    }
}

fn pin_key(r: &Request, by_guid: bool) -> String {
    if by_guid {
        return format!("guid:{:032x}", r.guid);
    }
    let h = hwnd(r.hwnd);
    if let Some(path) = crate::util::process_path(crate::wins::pid(h)) {
        return format!("app:{}:{}", crate::util::file_stem(&path).to_lowercase(), r.uid);
    }
    // A higher-integrity process may not allow a query for its executable.
    let mut name = [0u16; 256];
    let len = unsafe { GetClassNameW(h, &mut name) };
    format!("class:{}:{}", String::from_utf16_lossy(&name[..len as usize]), r.uid)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Icons(Vec<Icon>),
    /// An old-style balloon: icon owner, title, text.
    Balloon {
        hwnd: isize,
        title: String,
        body: String,
    },
}

/// One request to add, change or remove an icon, as it travels between processes.
#[derive(Debug, PartialEq)]
struct Request {
    what: u32,
    hwnd: isize,
    uid: u32,
    flags: u32,
    callback: u32,
    hicon: isize,
    tip: String,
    state: u32,
    mask: u32,
    info: String,
    version: u32,
    title: String,
    guid: u128,
}
fn parse(b: &[u8]) -> Option<Request> {
    let u = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let s = |at: usize, n: usize| b.get(at..at + n * 2).map(|x| text(&x.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>())).unwrap_or_default();
    if u(0)? != 0x3475_3423 {
        return None;
    }
    const N: usize = 8;
    Some(Request {
        what: u(4)?,
        // Handles travel as 32 bits and are sign-extended.
        hwnd: u(N + 4)? as i32 as isize,
        uid: u(N + 8)?,
        flags: u(N + 12)?,
        callback: u(N + 16)?,
        hicon: u(N + 20)? as i32 as isize,
        tip: s(N + 24, 128),
        state: u(N + 280).unwrap_or(0),
        mask: u(N + 284).unwrap_or(0),
        info: s(N + 288, 256),
        version: u(N + 800).unwrap_or(0),
        title: s(N + 804, 64),
        guid: b.get(N + 936..N + 952).map_or(0, |x| u128::from_le_bytes(x.try_into().unwrap())),
    })
}

/// The icon clicked last and its place on screen.
struct Clicked {
    hwnd: isize,
    uid: u32,
    guid: u128,
    place: RECT,
}
static CLICKED: Mutex<Option<Clicked>> = Mutex::new(None);

/// A program asks where its icon is (`Shell_NotifyIconGetRect`), often to put a menu there. It asks
/// twice, for the corner and for the size. Explorer would name a place on its hidden taskbar.
/// Only the icon clicked last is known. Questions about others still go to Explorer.
fn whereabouts(b: &[u8], clicked: &Clicked) -> Option<isize> {
    let u = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    if u(0)? != 0x3475_3423 {
        return None;
    }
    let guid = u128::from_le_bytes(b.get(24..40)?.try_into().unwrap());
    let same = if guid != 0 { guid == clicked.guid } else { clicked.guid == 0 && (u(16)? as i32 as isize, u(20)?) == (clicked.hwnd, clicked.uid) };
    let (x, y) = match u(4)? {
        1 => (clicked.place.left, clicked.place.top),
        2 => (clicked.place.right - clicked.place.left, clicked.place.bottom - clicked.place.top),
        _ => return None,
    };
    same.then_some(((y as i16 as i32) << 16 | x as u16 as i32) as isize)
}

const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const SETVERSION: u32 = 4;

/// Returns whether the list changed, or `None` if this request is not handled by the local mirror.
fn apply(list: &mut Vec<Icon>, r: &Request, image: impl Fn(isize) -> Option<Pixels>, removed: impl FnOnce(Icon)) -> Option<bool> {
    let by_guid = r.flags & NIF_GUID.0 != 0 && r.guid != 0;
    let guid = if by_guid { r.guid } else { 0 };
    let at = list.iter().position(|i| i.matches(guid, r.hwnd, r.uid));
    match r.what {
        DELETE => at.map(|i| {
            removed(list.remove(i));
            true
        }),
        // The UI sends clicks from the last published copy, not this list.
        SETVERSION => at.map(|i| std::mem::replace(&mut list[i].version, r.version) != r.version),
        ADD | MODIFY => {
            if r.what == MODIFY && at.is_none() {
                return None;
            }
            let i = at.unwrap_or_else(|| {
                list.push(Icon { hwnd: r.hwnd, uid: r.uid, guid, pin_key: pin_key(r, by_guid), ..Default::default() });
                list.len() - 1
            });
            let before = list[i].clone();
            let o = &mut list[i];
            // A program that names its icon by GUID may leave its window out of later requests.
            // Keep the one we know, or the icon is taken for dead and removed.
            if r.hwnd != 0 {
                (o.hwnd, o.uid) = (r.hwnd, r.uid);
            }
            if r.flags & NIF_MESSAGE.0 != 0 {
                o.callback = r.callback;
            }
            if r.flags & NIF_TIP.0 != 0 {
                o.tip = r.tip.clone();
            }
            if r.flags & NIF_ICON.0 != 0 {
                if let Some(p) = image(r.hicon) {
                    if o.image.as_deref() != Some(&p) {
                        o.image = Some(p.into());
                    }
                }
            }
            if r.flags & NIF_STATE.0 != 0 && r.mask & NIS_HIDDEN.0 != 0 {
                o.hidden = r.state & NIS_HIDDEN.0 != 0;
            }
            Some(before != list[i] || at.is_none())
        }
        // No local semantics for another operation (e.g. NIM_SETFOCUS). Keep the shell's answer.
        _ => None,
    }
}

/// On TaskbarCreated some programs (e.g. Proton VPN) delete their icon before adding it
/// again. The delete can come to us and the add go to Explorer's new window.
#[derive(Default)]
struct Restart {
    bar: isize,
    wait: u8,
    removed: Vec<Removed>,
}
const MAX_REMOVED: usize = 256;

#[derive(PartialEq)]
struct Removed {
    guid: u128,
    hwnd: isize,
    uid: u32,
    pid: u32,
}
impl Restart {
    fn remember(&mut self, i: &Icon, owner: impl Fn(isize) -> u32) {
        // A delete can precede the first tick of a restart. Ignore ordinary deletes
        // while the taskbar from the last tick is still alive.
        if !i.available() || (self.wait == 0 && owner(self.bar) != 0) {
            return;
        }
        let pid = owner(i.hwnd);
        if pid != 0 && pid != std::process::id() {
            let removed = Removed { guid: i.guid, hwnd: i.hwnd, uid: i.uid, pid };
            if self.removed.len() < MAX_REMOVED && !self.removed.contains(&removed) {
                self.removed.push(removed);
            }
        }
    }

    /// Once the new taskbar has settled, ask only owners whose icons never came back.
    fn tick(&mut self, bar: isize, in_front: bool, icons: &[Icon], pid: impl Fn(isize) -> u32) -> Vec<isize> {
        if bar != self.bar {
            self.bar = bar;
            self.wait = 2;
            return vec![];
        }
        if self.wait == 0 {
            self.removed.clear();
            return vec![];
        }
        self.wait -= 1;
        if self.wait > 0 {
            return vec![];
        }
        let mut ask = vec![];
        for r in self.removed.drain(..) {
            if bar == 0 || !in_front || icons.iter().any(|i| i.matches(r.guid, r.hwnd, r.uid)) {
                continue;
            }
            if !ask.contains(&r.hwnd) && pid(r.hwnd) == r.pid {
                ask.push(r.hwnd);
            }
        }
        ask
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Owner {
    hwnd: isize,
    pid: u32,
}
impl Owner {
    fn current(self, pid: impl Fn(isize) -> u32) -> bool {
        pid(self.hwnd) == self.pid
    }
}

struct Asked {
    owner: Owner,
    last: Instant,
    attempts: u8,
}

/// Only an actual update accepted by Explorer can reveal a registration that went past us.
/// Ask that owner for its complete registration, never infer visibility, pixels or callback
/// version from a partial MODIFY. No enumeration, polling, per-owner timers or pending sends.
#[derive(Default)]
struct MissedOwners {
    recent: Vec<Asked>,
    sent: VecDeque<Instant>,
}
impl MissedOwners {
    const OWNERS: usize = 64;
    const BURST: usize = 8;
    const BURST_WINDOW: Duration = Duration::from_secs(2);
    const RETRY: Duration = Duration::from_secs(5);
    const COOLDOWN: Duration = Duration::from_secs(15 * 60);

    fn request(&mut self, hwnd: isize, now: Instant, bar: isize, pid: impl Fn(isize) -> u32) -> Option<Owner> {
        if hwnd == 0 || bar == 0 || bar == hwnd {
            return None;
        }
        while self.sent.front().is_some_and(|at| now.saturating_duration_since(*at) >= Self::BURST_WINDOW) {
            self.sent.pop_front();
        }
        if self.sent.len() == Self::BURST {
            return None;
        }
        let shell_pid = pid(bar);
        let owner = Owner { hwnd, pid: pid(hwnd) };
        if shell_pid == 0 || !client_pid(owner.pid, shell_pid) {
            return None;
        }
        self.recent.retain(|e| now.saturating_duration_since(e.last) < Self::COOLDOWN);
        if let Some(e) = self.recent.iter_mut().find(|e| e.owner == owner) {
            if e.attempts == 2 || now.saturating_duration_since(e.last) < Self::RETRY {
                return None;
            }
            e.attempts += 1;
            e.last = now;
        } else {
            if self.recent.len() == Self::OWNERS {
                return None;
            }
            self.recent.push(Asked { owner, last: now, attempts: 1 });
        }
        self.sent.push_back(now);
        Some(owner)
    }
}

struct Host {
    icons: Vec<Icon>,
    post: Post<Event>,
    restart: Restart,
    replay: TrayReplay,
    missed: MissedOwners,
}

impl Host {
    fn new(post: Post<Event>) -> Self {
        Self { icons: vec![], post, restart: Restart::default(), replay: TrayReplay::default(), missed: MissedOwners::default() }
    }

    fn receive(
        &mut self,
        r: &Request,
        shell: (isize, LRESULT),
        now: impl FnOnce() -> Instant,
        image: impl Fn(isize) -> Option<Pixels>,
        pid: impl Fn(isize) -> u32 + Copy,
    ) -> (LRESULT, bool, Option<Owner>) {
        if let Some(changed) = apply(&mut self.icons, r, image, |i| self.restart.remember(&i, pid)) {
            return (LRESULT(1), changed, None);
        }
        let (bar, through) = shell;
        // Explorer can know an icon we missed. A miss in our mirror doesn't undo
        // the real operation. Neither a failed UPDATE nor a DELETE asks for re-registration.
        let ask = if through.0 != 0 && matches!(r.what, MODIFY | SETVERSION) { self.missed.request(r.hwnd, now(), bar, pid) } else { None };
        (through, false, ask)
    }
}
thread_local!(static HOST: RefCell<Option<Host>> = const { RefCell::new(None) });
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn explorer() -> Option<HWND> {
    crate::taskbar::primary_explorer_bar()
}
/// Explorer sends this to whichever window is called `Shell_TrayWnd` while it starts its taskbar.
/// Forwarded with `SendMessage`, Explorer runs the startup inside our synchronous send and
/// aborts; posted, Explorer handles it in its own loop, as it expects.
const START_TASKBAR: u32 = 0x574;
fn forward(m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    forward_to(explorer(), m, w, l)
}
fn forward_to(bar: Option<HWND>, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(h) = bar else { return LRESULT(0) };
    if m == START_TASKBAR {
        let _ = unsafe { PostMessageW(Some(h), m, w, l) };
        return LRESULT(0);
    }
    let mut out = 0usize;
    unsafe {
        SendMessageTimeoutW(h, m, w, l, SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG, 1500, Some(&mut out));
    }
    LRESULT(out as isize)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AppBarDataV2 {
    size: u32,
    hwnd: u32,
    callback: u32,
    edge: u32,
    rect: RECT,
    param: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AppBarMsg {
    data: AppBarDataV2,
    message: u32,
    _pad0: u32,
    shared: i64,
    source_pid: u32,
    _pad1: u32,
}

type FarProc = unsafe extern "system" fn() -> isize;
type ShAllocSharedFn = unsafe extern "system" fn(*const c_void, u32, u32) -> *mut c_void;
type ShLockSharedFn = unsafe extern "system" fn(*mut c_void, u32) -> *mut c_void;
type ShUnlockSharedFn = unsafe extern "system" fn(*mut c_void) -> BOOL;
type ShFreeSharedFn = unsafe extern "system" fn(*mut c_void, u32) -> BOOL;

struct ShShared {
    alloc: ShAllocSharedFn,
    lock: ShLockSharedFn,
    unlock: ShUnlockSharedFn,
    free: ShFreeSharedFn,
}

fn sh_shared() -> Option<&'static ShShared> {
    static API: OnceLock<Option<ShShared>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let m = LoadLibraryExW(w!("shlwapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let alloc = std::mem::transmute::<FarProc, ShAllocSharedFn>(GetProcAddress(m, s!("SHAllocShared"))?);
        let lock = std::mem::transmute::<FarProc, ShLockSharedFn>(GetProcAddress(m, s!("SHLockShared"))?);
        let unlock = std::mem::transmute::<FarProc, ShUnlockSharedFn>(GetProcAddress(m, s!("SHUnlockShared"))?);
        let free = std::mem::transmute::<FarProc, ShFreeSharedFn>(GetProcAddress(m, s!("SHFreeShared"))?);
        Some(ShShared { alloc, lock, unlock, free })
    })
    .as_ref()
}

fn appbar_needs_remarshal(cb_data: u32, msg: &AppBarMsg) -> bool {
    cb_data as usize == size_of::<AppBarMsg>() && msg.data.size as usize == size_of::<AppBarDataV2>() && msg.shared != 0 && msg.source_pid != 0
}

/// `SHAppBarMessage` allocates its shared `APPBARDATA` block for whichever process owns the
/// topmost `Shell_TrayWnd` (us). Re-allocate it for Explorer's process before forwarding so
/// in-process, elevated, and third-party AppBar calls (`ABM_QUERYPOS`, `ABM_SETPOS`, etc.) all
/// succeed and receive Explorer's updated rectangle back.
unsafe fn forward_appbar(w: WPARAM, c: &COPYDATASTRUCT) -> LRESULT {
    let raw = || forward(WM_COPYDATA, w, LPARAM(c as *const _ as isize));
    if c.lpData.is_null() || c.cbData as usize != size_of::<AppBarMsg>() {
        return raw();
    }
    let mut msg = unsafe { std::ptr::read_unaligned(c.lpData as *const AppBarMsg) };
    if !appbar_needs_remarshal(c.cbData, &msg) {
        return raw();
    }
    let (Some(eh), Some(sh)) = (explorer(), sh_shared()) else {
        return raw();
    };
    let mut explorer_pid = 0u32;
    unsafe { GetWindowThreadProcessId(eh, Some(&mut explorer_pid)) };
    if explorer_pid == 0 {
        return raw();
    }
    let old = unsafe { (sh.lock)(msg.shared as *mut c_void, msg.source_pid) };
    if old.is_null() {
        return raw();
    }
    let new_h = unsafe { (sh.alloc)(old, size_of::<AppBarDataV2>() as u32, explorer_pid) };
    if new_h.is_null() {
        unsafe {
            let _ = (sh.unlock)(old);
        }
        return raw();
    }
    msg.shared = new_h as isize as i64;
    msg.source_pid = explorer_pid;
    let fwd = COPYDATASTRUCT { dwData: c.dwData, cbData: size_of::<AppBarMsg>() as u32, lpData: &mut msg as *mut _ as *mut c_void };
    let mut out = 0usize;
    let sent = unsafe { SendMessageTimeoutW(eh, WM_COPYDATA, w, LPARAM(&fwd as *const _ as isize), SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG, 1500, Some(&mut out)) };
    if sent.0 != 0 {
        let back = unsafe { (sh.lock)(new_h, explorer_pid) };
        if !back.is_null() {
            unsafe {
                std::ptr::copy_nonoverlapping(back as *const u8, old as *mut u8, size_of::<AppBarDataV2>());
                let _ = (sh.unlock)(back);
            }
        }
    }
    unsafe {
        let _ = (sh.free)(new_h, explorer_pid);
        let _ = (sh.unlock)(old);
    }
    LRESULT(out as isize)
}

/// Programs look on the first taskbar for the window that keeps the list of tasks. Without it `ITaskbarList` refuses to
/// work at all, which some programs do not survive. Explorer still has one, and a new one whenever it starts again.
unsafe fn lend_tasks(h: HWND) -> Option<(isize, u32)> {
    const NAME: PCWSTR = w!("TaskbandHWND");
    unsafe {
        let bar = explorer();
        let real = bar.map(|e| GetPropW(e, NAME)).unwrap_or_default();
        if real != GetPropW(h, NAME) {
            let _ = if real.is_invalid() { RemovePropW(h, NAME).map(|_| ()) } else { SetPropW(h, NAME, Some(real)) };
        }
        let handle = id(bar?);
        let pid = window_pid(handle);
        (pid != 0).then_some((handle, pid))
    }
}

fn taskbar_created() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

// A recovery pass doesn't enumerate processes or read application state. Only ask
// top-level receivers to send their own current icon(s). Exclude our own windows
// (including the shell UI, which would reset its appbars) and Explorer itself.
const MAX_WINDOWS_PER_PASS: usize = 2048;
struct Pass<'a> {
    remaining: usize,
    message: u32,
    explorer_pid: u32,
    already_asked: &'a [isize],
}

fn client_pid(pid: u32, explorer_pid: u32) -> bool {
    pid != 0 && pid != std::process::id() && pid != explorer_pid
}

impl Pass<'_> {
    fn visit(&mut self, h: isize, pid: u32, mut post: impl FnMut(isize, u32)) -> bool {
        if self.remaining == 0 {
            return false;
        }
        self.remaining -= 1;
        if client_pid(pid, self.explorer_pid) && !self.already_asked.contains(&h) {
            post(h, self.message);
        }
        self.remaining != 0
    }
}

fn request_icons(request: Option<ReplayRequest>, shell: Option<(isize, u32)>, ask: &[isize]) {
    let Some((_, explorer_pid)) = shell else { return };
    if request.is_none() && ask.is_empty() {
        return;
    }
    let message = taskbar_created();
    if message == 0 {
        return;
    }
    let post = |h, m| unsafe {
        let _ = PostMessageW(Some(hwnd(h)), m, WPARAM(0), LPARAM(0));
    };
    for &h in ask {
        if client_pid(window_pid(h), explorer_pid) {
            post(h, message);
        }
    }
    match request {
        Some(ReplayRequest::Initial) => unsafe {
            let _ = SendNotifyMessageW(HWND_BROADCAST, message, WPARAM(0), LPARAM(0));
        },
        Some(ReplayRequest::Recovery) => {
            unsafe extern "system" fn visit(h: HWND, l: LPARAM) -> BOOL {
                let pass = unsafe { &mut *(l.0 as *mut Pass<'_>) };
                pass.visit(id(h), window_pid(id(h)), |h, m| unsafe {
                    let _ = PostMessageW(Some(hwnd(h)), m, WPARAM(0), LPARAM(0));
                })
                .into()
            }
            let mut pass = Pass { remaining: MAX_WINDOWS_PER_PASS, message, explorer_pid, already_asked: ask };
            unsafe {
                let _ = EnumWindows(Some(visit), LPARAM(&mut pass as *mut Pass<'_> as isize));
            }
        }
        _ => (),
    }
}

const RAISE: usize = 1;

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                if c.dwData == 3 && !c.lpData.is_null() {
                    let bytes = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
                    if let Some(at) = CLICKED.lock().unwrap().as_ref().and_then(|i| whereabouts(bytes, i)) {
                        return LRESULT(at);
                    }
                }
                if c.dwData == 0 {
                    return forward_appbar(w, c);
                }
                // Reuse the same Explorer handle for forwarding and targeted owner filtering.
                let bar = explorer();
                let through = forward_to(bar, m, w, l);
                if c.dwData != 1 || c.lpData.is_null() {
                    return through;
                }
                let bytes = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
                let Some(r) = parse(bytes) else { return through };
                let mut ok = through;
                let mut ask = None;
                let mut events = vec![];
                HOST.with_borrow_mut(|host| {
                    let Some(host) = host else { return };
                    let changed;
                    (ok, changed, ask) = host.receive(&r, (bar.map_or(0, id), through), Instant::now, |i| image::from_hicon(HICON(i as _)), window_pid);
                    if changed {
                        events.push((host.post.clone(), Event::Icons(host.icons.clone())));
                    }
                    if r.what <= MODIFY && r.flags & NIF_INFO.0 != 0 && !r.info.is_empty() {
                        events.push((host.post.clone(), Event::Balloon { hwnd: r.hwnd, title: r.title.clone(), body: r.info.clone() }));
                    }
                });
                if let Some(owner) = ask.filter(|o| o.current(window_pid)) {
                    let msg = taskbar_created();
                    if msg != 0 {
                        let _ = PostMessageW(Some(hwnd(owner.hwnd)), msg, WPARAM(0), LPARAM(0));
                    }
                }
                for (p, e) in events {
                    p(e);
                }
                ok
            }
            WM_TIMER if w.0 == RAISE => {
                let bar = lend_tasks(h);
                // Explorer raises its own window now and then; whoever is in front gets the icons.
                let mut first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
                let was_other = first.is_some_and(|f| f != h);
                if was_other {
                    let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
                }
                let mut ask = vec![];
                let mut replay = None;
                let dead = HOST.with_borrow_mut(|host| {
                    let host = host.as_mut()?;
                    let n = host.icons.len();
                    host.icons.retain(|i| IsWindow(Some(hwnd(i.hwnd))).as_bool());
                    ask = host.restart.tick(bar.map_or(0, |(h, _)| h), first == Some(h), &host.icons, window_pid);
                    replay = host.replay.observe(Instant::now(), bar, first == Some(h), was_other);
                    (n != host.icons.len()).then(|| (host.post.clone(), host.icons.clone()))
                });
                if let Some((p, i)) = dead {
                    p(Event::Icons(i));
                }
                request_icons(replay, bar, &ask);
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = RemovePropW(h, w!("TaskbandHWND"));
                PostQuitMessage(0);
                LRESULT(0)
            }
            // A shell broadcast already reaches Explorer. Don't forward its second copy
            // back to Explorer (or let our own initial announcement re-enter the host).
            _ if m >= 0xC000 && m == taskbar_created() => LRESULT(0),
            // Everything else that programs ask of the taskbar goes to the real one.
            _ if m >= WM_USER => forward(m, w, l),
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

/// Start collecting icons. Programs are asked to send theirs again.
pub fn start(post: Post<Event>) {
    if WINDOW.load(Relaxed) != 0 {
        return;
    }
    crate::util::thread("tray", move || unsafe {
        let Ok(hi) = GetModuleHandleW(None) else { return };
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi.into(), lpszClassName: w!("Shell_TrayWnd"), ..Default::default() };
        RegisterClassW(&wc);
        HOST.set(Some(Host::new(post)));
        let Ok(h) = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("Shell_TrayWnd"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(hi.into()), None) else { return };
        // Programs look for the notification area inside.
        let _ = CreateWindowExW(Default::default(), w!("Static"), None, WS_CHILD, 0, 0, 0, 0, Some(h), None, Some(hi.into()), None);
        // Programs running as administrator are allowed to talk to us, and so are the ones below.
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
        let bar = lend_tasks(h);
        HOST.with_borrow_mut(|host| {
            if let Some(host) = host {
                host.restart.bar = bar.map_or(0, |(h, _)| h);
            }
        });
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        WINDOW.store(id(h), Relaxed);
        SetTimer(Some(h), RAISE, 2000, None);
        let first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
        let replay = HOST.with_borrow_mut(|host| host.as_mut()?.replay.observe(Instant::now(), bar, first == Some(h), false));
        request_icons(replay, bar, &[]);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        WINDOW.store(0, Relaxed);
        let _ = UnregisterClassW(w!("Shell_TrayWnd"), Some(hi.into()));
    });
}
pub fn stop() {
    let h = WINDOW.load(Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        for _ in 0..100 {
            if WINDOW.load(Relaxed) == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Left,
    /// The second click; the first was already sent.
    Double,
    Right,
    Middle,
}

/// Tell the icon's owner it was clicked at a point on screen. `place`: where the icon itself is.
pub fn click(i: &Icon, c: Click, x: i32, y: i32, place: RECT) {
    unsafe {
        if i.callback == 0 || !IsWindow(Some(hwnd(i.hwnd))).as_bool() {
            return;
        }
        *CLICKED.lock().unwrap() = Some(Clicked { hwnd: i.hwnd, uid: i.uid, guid: i.guid, place });
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd(i.hwnd), Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let modern = i.version >= 4;
        let send = |msg: u32| {
            let (w, l) = if modern { (((y as u16 as usize) << 16) | x as u16 as usize, ((i.uid << 16) | msg) as isize) } else { (i.uid as usize, msg as isize) };
            let _ = SendNotifyMessageW(hwnd(i.hwnd), i.callback, WPARAM(w), LPARAM(l));
        };
        send(WM_MOUSEMOVE);
        match c {
            Click::Left => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                if i.version >= 3 {
                    send(NIN_SELECT);
                }
            }
            Click::Double => {
                send(WM_LBUTTONDBLCLK);
                send(WM_LBUTTONUP);
            }
            Click::Right => {
                send(WM_RBUTTONDOWN);
                send(WM_RBUTTONUP);
                if i.version >= 3 {
                    send(WM_CONTEXTMENU);
                }
            }
            Click::Middle => {
                send(WM_MBUTTONDOWN);
                send(WM_MBUTTONUP);
            }
        }
    }
}
fn window_pid(w: isize) -> u32 {
    crate::wins::pid(hwnd(w))
}
pub fn owner_pid(i: &Icon) -> u32 {
    window_pid(i.hwnd)
}
pub fn double_click_time() -> std::time::Duration {
    std::time::Duration::from_millis(unsafe { GetDoubleClickTime() } as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wire(what: u32, uid: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b = vec![0u8; 8 + 956];
        let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, 0x3475_3423);
        put(4, what);
        put(8 + 4, 0xFFFF_FF00);
        put(8 + 8, uid);
        put(8 + 12, flags);
        put(8 + 16, 1234);
        for (i, u) in tip.encode_utf16().enumerate() {
            b[8 + 24 + i * 2..][..2].copy_from_slice(&u.to_le_bytes());
        }
        b
    }
    #[test]
    fn life_of_an_icon() {
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None, drop);
        assert_eq!(go(&mut l, wire(MODIFY, 7, 5, "x")), None, "changing an unknown icon fails");
        assert_eq!(go(&mut l, wire(ADD, 7, 5, "Zażółć")), Some(true));
        assert_eq!((l[0].tip.as_str(), l[0].hwnd, l[0].callback), ("Zażółć", -256, 1234));
        assert_eq!(go(&mut l, wire(MODIFY, 7, 4, "Zażółć")), Some(false), "same tip, nothing to redraw");
        assert_eq!(go(&mut l, wire(DELETE, 7, 0, "")), Some(true));
        assert!(l.is_empty());
    }
    #[test]
    fn distinct_identifiers_survive_replayed_registrations_in_both_orders() {
        // A GUID registration and a legacy registration may share their window and number.
        // A startup replay must neither overwrite its neighbour nor clear it on DELETE.
        for order in [[9u128, 0], [0, 9]] {
            let mut icons = Vec::new();
            let send = |what: u32, guid: u128, tip: &str, icons: &mut Vec<Icon>| {
                let mut r = parse(&wire(what, 7, NIF_ICON.0 | NIF_TIP.0, tip)).unwrap();
                if guid != 0 {
                    r.flags |= NIF_GUID.0;
                    r.guid = guid;
                }
                apply(icons, &r, |_| Some(Pixels { w: 1, h: 1, bgra: vec![1, 2, 3, 255] }), drop)
            };
            for ids in [order, order] {
                for g in ids {
                    send(ADD, g, if g == 0 { "legacy" } else { "named" }, &mut icons);
                }
            }
            assert_eq!(icons.iter().filter(|i| i.available()).count(), 2);
            assert_eq!(send(MODIFY, 0, "legacy update", &mut icons), Some(true));
            assert_eq!(send(DELETE, 0, "", &mut icons), Some(true));
            assert_eq!(send(DELETE, 0, "", &mut icons), None, "a repeated delete must not remove the GUID sibling");
            assert_eq!(icons.len(), 1);
            assert_eq!((icons[0].guid, icons[0].tip.as_str()), (9, "named"));
        }
    }

    #[test]
    fn a_recovered_icon_publishes_its_click_version_before_the_first_click() {
        // Owners call SETVERSION just after ADD. The UI uses the last published icon,
        // not Host's mutable copy, when sending the very first click to the owner.
        let mut icons = vec![];
        let mut view = vec![];
        let mut updates = 0;
        let mut send = |what, version| {
            let mut r = parse(&wire(what, 11, NIF_ICON.0 | NIF_MESSAGE.0, "")).unwrap();
            r.version = version;
            if apply(&mut icons, &r, |_| Some(Pixels { w: 1, h: 1, bgra: vec![1; 4] }), drop) == Some(true) {
                view.clone_from(&icons);
                updates += 1;
            }
        };
        send(ADD, 0);
        send(SETVERSION, 4);
        send(SETVERSION, 4);
        assert_eq!(view[0].version, 4, "the first click must use v4, not legacy parameters");
        assert_eq!(updates, 2, "no duplicate publication for an unchanged version");
    }

    const SHELL: isize = 90_000_000;

    #[test]
    fn mirror_misses_keep_the_shell_result_and_wait_for_the_actual_add() {
        let mut host = Host::new(std::sync::Arc::new(|_| {}));
        let now = Instant::now();
        let pid = |w| if w == SHELL { u32::MAX - 1 } else { u32::MAX };
        let mut r = parse(&wire(MODIFY, 17, NIF_GUID.0 | NIF_ICON.0 | NIF_MESSAGE.0 | NIF_STATE.0, "")).unwrap();
        // Explorer knows the GUID, but the ADD did not reach Smooth. Even if this change
        // looks complete, the original owner may be hidden and use a different callback version.
        r.guid = 37;
        r.mask = NIS_HIDDEN.0;
        let owner = Owner { hwnd: r.hwnd, pid: u32::MAX };
        let no_image = |_| panic!("partial updates to unknown icons must not borrow their HICON");
        assert_eq!(host.receive(&r, (SHELL, LRESULT(0)), || now, no_image, pid), (LRESULT(0), false, None));
        assert_eq!(host.receive(&r, (SHELL, LRESULT(1)), || now, no_image, |_| 77), (LRESULT(1), false, None), "another window of Explorer is never a recipient");
        assert_eq!(host.receive(&r, (SHELL, LRESULT(1)), || now, no_image, |w| if w == SHELL { 0 } else { 99 }), (LRESULT(1), false, None), "Explorer closed during the forward");
        assert_eq!(host.receive(&r, (SHELL, LRESULT(7)), || now, no_image, pid), (LRESULT(7), false, Some(owner)));
        for (op, flags) in [(MODIFY, NIF_TIP.0), (MODIFY, NIF_INFO.0), (MODIFY, NIF_STATE.0), (SETVERSION, 0), (DELETE, 0), (3, 0)] {
            r.what = op;
            r.flags = NIF_GUID.0 | flags;
            r.info = "synthetic".into();
            r.tip = "temporary".into();
            r.state = NIS_HIDDEN.0;
            assert_eq!(host.receive(&r, (SHELL, LRESULT(1)), || now, no_image, pid), (LRESULT(1), false, None));
            assert!(host.icons.is_empty());
        }

        // It is the real ADD, not a list of processes or the earlier partial data,
        // that supplies the clicking identity, pixels, hidden state and stable pin key.
        r.what = ADD;
        r.flags = NIF_GUID.0 | NIF_ICON.0 | NIF_MESSAGE.0 | NIF_STATE.0;
        r.state = NIS_HIDDEN.0;
        let image = |_| Some(Pixels { w: 1, h: 1, bgra: vec![4; 4] });
        assert_eq!(host.receive(&r, (SHELL, LRESULT(1)), || now, image, pid), (LRESULT(1), true, None));
        assert_eq!((host.icons.len(), host.icons[0].available()), (1, false));
        let pin = host.icons[0].pin_key.clone();
        assert_eq!(host.receive(&r, (SHELL, LRESULT(1)), || now, image, pid), (LRESULT(1), false, None));
        r.what = MODIFY;
        r.flags = NIF_GUID.0 | NIF_STATE.0;
        r.state = 0;
        assert_eq!(host.receive(&r, (SHELL, LRESULT(1)), || now, no_image, pid), (LRESULT(1), true, None));
        assert!(host.icons[0].available());
        assert_eq!((host.icons.len(), &host.icons[0].pin_key, host.icons[0].callback), (1, &pin, r.callback));

        // Neither a rejected duplicate DELETE nor an Explorer-only legacy sibling sharing
        // the number may alter the GUID icon. The other owner is not guessed from a GUID.
        r.flags = 0;
        r.what = DELETE;
        assert_eq!(host.receive(&r, (SHELL, LRESULT(0)), || now, no_image, pid), (LRESULT(0), false, None));
        assert_eq!(host.receive(&r, (SHELL, LRESULT(1)), || now, no_image, |_| 77), (LRESULT(1), false, None), "another window of Explorer is never a recipient");
        assert_eq!(host.receive(&r, (SHELL, LRESULT(1)), || now, no_image, |w| if w == SHELL { 0 } else { 99 }), (LRESULT(1), false, None), "Explorer closed during the forward");
        r.what = SETVERSION;
        r.hwnd = 0;
        assert_eq!(host.receive(&r, (SHELL, LRESULT(9)), || now, no_image, pid), (LRESULT(9), false, None));
        assert_eq!(host.icons[0].guid, 37);
        r.hwnd = owner.hwnd;
        assert_eq!(host.receive(&r, (SHELL, LRESULT(1)), || now + MissedOwners::RETRY, no_image, pid), (LRESULT(1), false, Some(owner)));
    }

    #[test]
    fn missing_owners_retry_only_on_evidence_and_within_a_reusable_budget() {
        let start = Instant::now();
        let pid = |w| if w == SHELL { u32::MAX - 1 } else { u32::MAX };
        let mut m = MissedOwners::default();
        assert!(m.request(0, start, SHELL, pid).is_none());
        assert!(m.request(SHELL, start, SHELL, pid).is_none());
        assert!(m.request(1, start, SHELL, |w| if w == SHELL { 777 } else { 0 }).is_none());
        assert!(m.request(1, start, SHELL, |w| if w == SHELL { u32::MAX } else { std::process::id() }).is_none());
        let first = m.request(1, start, SHELL, pid).unwrap();
        assert!(first.current(pid));
        assert!(!first.current(|_| 42), "do not send to the recycled handle of a different process");
        assert!(m.request(1, start + MissedOwners::RETRY / 2, SHELL, pid).is_none());
        assert_eq!(m.request(1, start + MissedOwners::RETRY, SHELL, pid), Some(first));
        for seconds in 6..905 {
            assert!(m.request(1, start + Duration::from_secs(seconds), SHELL, pid).is_none(), "an unresponsive owner gets no more posts");
        }
        assert_eq!(m.request(1, start + MissedOwners::RETRY + MissedOwners::COOLDOWN, SHELL, pid), Some(first));

        // A startup flood, including repeated reports, cannot exhaust resources or create
        // a lifetime limit. New identities can recover in later windows of this very host.
        let mut m = MissedOwners::default();
        let ask = |m: &mut MissedOwners, t, base: isize| (0..1024).filter(|i| m.request(base + i, t, SHELL, pid).is_some()).count();
        let mut count = 0;
        for i in 0..MissedOwners::OWNERS / MissedOwners::BURST {
            let t = start + MissedOwners::BURST_WINDOW * i as u32;
            count += ask(&mut m, t, 1 + (i * 1024) as isize);
            assert_eq!(ask(&mut m, t + MissedOwners::BURST_WINDOW / 2, 1_000_000), 0);
            assert!(m.sent.len() <= MissedOwners::BURST);
        }
        assert_eq!(count, MissedOwners::OWNERS);
        assert_eq!(ask(&mut m, start + Duration::from_secs(30), 1_000_000), 0, "unexpired owners keep their slot");
        assert_eq!(m.recent.len(), MissedOwners::OWNERS);
        assert_eq!(ask(&mut m, start + MissedOwners::COOLDOWN + Duration::from_secs(30), 1_000_000), MissedOwners::BURST);
        assert_eq!((m.recent.len(), m.sent.len()), (MissedOwners::BURST, MissedOwners::BURST));
    }

    /// As Proton VPN does it: the window comes with the icon and is left out afterwards.
    #[test]
    fn an_icon_named_by_guid_keeps_its_window() {
        let named = |what: u32, window: u32, state: u32| {
            let mut b = wire(what, 0, NIF_GUID.0 | NIF_STATE.0, "");
            let mut put = |at: usize, v: u32| b[8 + at..][..4].copy_from_slice(&v.to_le_bytes());
            put(4, window);
            put(280, state);
            put(284, NIS_HIDDEN.0);
            put(936, 0x5048_7227);
            b
        };
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, b: Vec<u8>| apply(l, &parse(&b).unwrap(), |_| None, drop);
        assert_eq!(go(&mut l, named(ADD, 67296, NIS_HIDDEN.0)), Some(true));
        let key = l[0].pin_key.clone();
        assert_eq!(go(&mut l, named(MODIFY, 0, 0)), Some(true), "it comes out of hiding");
        assert_eq!((l.len(), l[0].hwnd, l[0].hidden), (1, 67296, false));
        go(&mut l, named(DELETE, 67296, 0));
        go(&mut l, named(ADD, 72951, 0));
        assert_eq!(l[0].pin_key, key);
    }
    #[test]
    fn recovery_skips_shell_windows_and_never_exceeds_the_visit_budget() {
        let app = std::process::id().saturating_add(1);
        let shell = app + 1;
        let mut pass = Pass { message: 0xc001, explorer_pid: shell, remaining: 6, already_asked: &[30] };
        let mut seen = vec![];
        for (h, pid) in [(1, std::process::id()), (20, shell), (30, app), (40, 0), (50, app), (51, app), (52, app)] {
            if !pass.visit(h, pid, |w, msg| seen.push((w, msg))) {
                break;
            }
        }
        assert_eq!(seen, [(50, 0xc001), (51, 0xc001)], "one process can own more than one tray registration window");
        assert!(!pass.visit(60, app, |_, _| panic!("a pass cannot exceed its cap")));
    }

    #[test]
    fn removed_icon_tracking_is_bounded_even_if_apps_churn_during_restart() {
        let mut r = Restart { wait: 2, ..Default::default() };
        let mut icon = Icon { hwnd: 19, image: Some(Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into()), ..Default::default() };
        let app = std::process::id().saturating_add(1);
        for _ in 0..100 {
            r.remember(&icon, |_| app);
        }
        assert_eq!(r.removed.len(), 1);
        for uid in 1..=(MAX_REMOVED as u32 + 10) {
            icon.uid = uid;
            r.remember(&icon, |_| app);
        }
        assert_eq!(r.removed.len(), MAX_REMOVED);
    }

    #[test]
    fn ask_once_for_an_icon_that_went_to_explorer() {
        let mut restart = Restart { bar: 10, ..Default::default() };
        let owner = |h| if h == 42 { 7 } else { 0 };
        let icon = Icon { hwnd: 42, guid: 123, image: Some(Pixels { w: 1, h: 1, bgra: vec![0; 4] }.into()), ..Default::default() };
        let mut list = vec![icon.clone()];
        let mut delete = parse(&wire(DELETE, 0, NIF_GUID.0, "")).unwrap();
        delete.hwnd = 0;
        delete.guid = 123;
        // The old bar is gone, but we haven't had a timer tick yet.
        assert_eq!(apply(&mut list, &delete, |_| None, |i| restart.remember(&i, owner)), Some(true));
        assert!(list.is_empty());
        assert_eq!(restart.removed.len(), 1);
        assert!(restart.tick(0, true, &list, owner).is_empty());
        assert!(restart.tick(0, true, &list, owner).is_empty());
        assert!(restart.tick(11, false, &list, owner).is_empty());
        restart.remember(&Icon { guid: 456, ..icon }, owner);
        assert!(restart.tick(12, false, &list, owner).is_empty());
        assert!(restart.tick(12, true, &list, owner).is_empty());
        assert_eq!(restart.tick(12, true, &list, owner), [42], "one message even for two icons");
        assert!(restart.tick(12, true, &list, owner).is_empty());
    }
    #[test]
    fn skip_normal_deletes_returned_icons_and_reused_windows() {
        let mut restart = Restart { bar: 10, ..Default::default() };
        let icon = Icon { hwnd: 42, guid: 123, image: Some(Pixels { w: 1, h: 1, bgra: vec![0; 4] }.into()), ..Default::default() };
        restart.remember(&icon, |_| 7);
        assert!(restart.removed.is_empty(), "old taskbar still alive");
        let owner = |h| if h == 10 { 0 } else { 7 };
        restart.remember(&icon, owner);
        restart.remember(&Icon { hwnd: 43, guid: 0, ..icon.clone() }, owner);
        assert_eq!(restart.removed.len(), 2);
        let list = [Icon { hwnd: 44, ..icon }];
        for _ in 0..3 {
            assert!(restart.tick(11, true, &list, |h| if h == 43 { 8 } else { 7 }).is_empty());
        }
        assert!(restart.removed.is_empty());
    }
    #[test]
    fn a_program_learns_where_its_icon_was_clicked() {
        let ask = |what: u32, window: u32, uid: u32, guid: u128| {
            let mut b: Vec<u8> = [0x3475_3423, what, 40, 0, window, uid].iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
            b.extend(guid.to_le_bytes());
            b
        };
        // On a screen to the left of the main one.
        let mut i = Clicked { hwnd: -256, uid: 7, guid: 0, place: RECT { left: -300, top: 1030, right: -268, bottom: 1062 } };
        let pair = |v: Option<isize>| v.map(|v| (v as i16, (v >> 16) as i16));
        assert_eq!(pair(whereabouts(&ask(1, 0xFFFF_FF00, 7, 0), &i)), Some((-300, 1030)));
        assert_eq!(pair(whereabouts(&ask(2, 0xFFFF_FF00, 7, 0), &i)), Some((32, 32)), "the size and not the other corner");
        assert_eq!(whereabouts(&ask(1, 0xFFFF_FF00, 8, 0), &i), None, "another icon");
        assert_eq!(whereabouts(&ask(1, 0, 0, 5), &i), None);
        i.guid = 5;
        assert_eq!(whereabouts(&ask(1, 0xFFFF_FF00, 7, 0), &i), None, "different registration with the same window and number");
        assert_eq!(pair(whereabouts(&ask(1, 0, 0, 5), &i)), Some((-300, 1030)));
        assert_eq!(whereabouts(&ask(1, 0, 0, 5)[..30], &i), None);
        assert_eq!(whereabouts(&[], &i), None);
    }
    #[test]
    fn rubbish_is_refused() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[1; 40]), None);
        assert!(parse(&wire(ADD, 1, 0, "a")[..40]).is_some_and(|r| r.tip.is_empty()));
    }
    #[test]
    fn appbar_wire_layout_matches_windows() {
        assert_eq!(size_of::<AppBarDataV2>(), 40);
        assert_eq!(size_of::<AppBarMsg>(), 64);
        assert_eq!(std::mem::offset_of!(AppBarDataV2, rect), 16);
        assert_eq!(std::mem::offset_of!(AppBarMsg, message), 40);
        assert_eq!(std::mem::offset_of!(AppBarMsg, shared), 48);
        assert_eq!(std::mem::offset_of!(AppBarMsg, source_pid), 56);
        let mut msg =
            AppBarMsg { data: AppBarDataV2 { size: 40, hwnd: 1, callback: 0, edge: 3, rect: RECT::default(), param: 0 }, message: ABM_SETPOS, _pad0: 0, shared: 0x1234, source_pid: 42, _pad1: 0 };
        assert!(appbar_needs_remarshal(64, &msg));
        assert!(!appbar_needs_remarshal(32, &msg));
        msg.shared = 0;
        assert!(!appbar_needs_remarshal(64, &msg));
        msg.shared = 0x1234;
        msg.data.size = 48;
        assert!(!appbar_needs_remarshal(64, &msg));
    }
}
