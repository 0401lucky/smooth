//! Notification-area icons. Programs send them to whatever window is called `Shell_TrayWnd`;
//! this one stands in front of Explorer's, keeps a copy, and passes every message on.
use crate::image::{self, Pixels};
use crate::util::{hwnd, id, text};
use crate::Post;
use smooth_core::config::tray_key;
use smooth_core::tray_replay::{Discovery, Request as ReplayRequest, TrayReplay, MESSAGE_WINDOWS};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::Controls::{WM_MOUSEHOVER, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Icon {
    pub hwnd: isize,
    registered_pid: u32,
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

    /// Runtime identity for opt-in icon animation; not a persisted preference. GUID clients
    /// may change callback windows. Numeric clients sharing the same handle and number with a
    /// GUID sibling remain separate. A new owner process never inherits an old animation.
    /// An unknown registration PID (last field is zero) is not evidence of a blinking owner.
    pub fn blink_key(&self) -> (u128, isize, u32, u32) {
        if self.guid != 0 {
            (self.guid, 0, 0, self.registered_pid)
        } else {
            (0, self.hwnd, self.uid, self.registered_pid)
        }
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
        return tray_key(&format!("app:{}", crate::util::file_stem(&path).to_lowercase()), r.uid);
    }
    // A higher-integrity process may not allow a query for its executable.
    let mut name = [0u16; 256];
    let len = unsafe { GetClassNameW(h, &mut name) };
    tray_key(&format!("class:{}", String::from_utf16_lossy(&name[..len as usize])), r.uid)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Icons(Vec<Icon>),
    /// The small pictures programs put on their taskbar buttons, most often a number.
    Badges(Badges),
    /// How far they are with something, by window.
    Progress(HashMap<isize, Progress>),
    /// An old-style balloon: icon owner, title, text.
    Balloon {
        hwnd: isize,
        title: String,
        body: String,
        /// Unknown when it was there before us.
        icon: Option<Icon>,
    },
}

/// By window.
pub type Badges = HashMap<isize, Arc<Pixels>>;

/// How far a program is, such as with copying files, as it tells its taskbar button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub percent: u8,
    pub pace: Pace,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pace {
    Going,
    Paused,
    Failed,
}

/// One request to add, change or remove an icon, as it travels between processes.
#[derive(Clone, Debug, PartialEq)]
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
impl Request {
    /// The GUID, if it says that it names its icon by one.
    fn named(&self) -> u128 {
        if self.flags & NIF_GUID.0 != 0 {
            self.guid
        } else {
            0
        }
    }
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

/// An icon and its place on screen.
struct Located {
    hwnd: isize,
    pid: u32,
    uid: u32,
    guid: u128,
    place: RECT,
}
impl Located {
    fn new(i: &Icon, place: RECT) -> Self {
        Self { hwnd: i.hwnd, pid: i.registered_pid, uid: i.uid, guid: i.guid, place }
    }
}
/// The one under the pointer, and the one clicked last: its menu stays after the pointer has gone.
static HOVERED: Mutex<Option<Located>> = Mutex::new(None);
static CLICKED: Mutex<Option<Located>> = Mutex::new(None);

/// A program asks where its icon is (`Shell_NotifyIconGetRect`), often to put a menu there. It asks
/// twice, for the corner and for the size. Explorer would name a place on its hidden taskbar.
/// Questions about icons that nobody touches still go to Explorer.
fn whereabouts(b: &[u8], icon: &Located) -> Option<isize> {
    let u = |at: usize| b.get(at..at + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    if u(0)? != 0x3475_3423 {
        return None;
    }
    let guid = u128::from_le_bytes(b.get(24..40)?.try_into().unwrap());
    let same = if guid != 0 { guid == icon.guid } else { icon.guid == 0 && (u(16)? as i32 as isize, u(20)?) == (icon.hwnd, icon.uid) };
    let (x, y) = match u(4)? {
        1 => (icon.place.left, icon.place.top),
        2 => (icon.place.right - icon.place.left, icon.place.bottom - icon.place.top),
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
    let guid = r.named();
    if r.flags & NIF_GUID.0 != 0 && guid == 0 {
        return None;
    }
    // Explorer can own a numeric sibling we have not seen yet. Never guess a GUID from a
    // numeric request, even when just one local icon currently shares its window and number.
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
                list.push(Icon { hwnd: r.hwnd, uid: r.uid, guid, pin_key: pin_key(r, guid != 0), ..Default::default() });
                list.len() - 1
            });
            let before = list[i].clone();
            let o = &mut list[i];
            if r.what == ADD && r.hwnd != 0 {
                let pid = window_pid(r.hwnd);
                // A real registration on a recycled HWND must not inherit another app's callback,
                // pixels, label or v4 protocol. An exact replay by the same app stays idempotent.
                if o.registered_pid != 0 && o.registered_pid != pid {
                    *o = Icon { guid, pin_key: pin_key(r, guid != 0), ..Default::default() };
                }
                o.registered_pid = pid;
            }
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
                // No picture is one half of blinking. The icon keeps its place until the other half comes.
                if let (MODIFY, 0, Some(p)) = (r.what, r.hicon, &mut o.image) {
                    std::sync::Arc::make_mut(p).bgra.fill(0);
                } else if let Some(p) = image(r.hicon) {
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

/// Filter candidates through a live owner identity, not just a PID from an unrelated icon.
fn message_candidates(discovery: &mut Discovery, windows: Vec<Owner>, icons: &[Icon], explorer_pid: u32) -> Vec<Owner> {
    let candidates = windows.into_iter().filter(|o| client_pid(o.pid, explorer_pid)).map(|o| (o.hwnd, o.pid));
    // Remember the recorded PID, not a newly reused HWND's *current* PID. A hidden or blinking
    // icon still represents a registration. Neither a stale identity nor a different callback does.
    let known = icons.iter().map(|i| (i.hwnd, i.registered_pid));
    discovery.missing(candidates, known).into_iter().map(|(hwnd, pid)| Owner { hwnd, pid }).collect()
}

/// Keep the badge of a window, or take it away. Says whether anything changed.
fn put_badge(all: &mut Badges, window: isize, image: Option<Pixels>) -> bool {
    match image {
        Some(p) if all.get(&window).is_some_and(|old| **old == p) => false,
        Some(p) => {
            all.insert(window, p.into());
            true
        }
        None => all.remove(&window).is_some(),
    }
}

/// Keep what a window says about its progress. Says whether anything changed that can be seen.
fn put_progress(all: &mut HashMap<isize, Progress>, window: isize, m: u32, l: isize) -> bool {
    let was = all.get(&window).copied();
    let now = match (m, TBPFLAG(l as i32)) {
        // A number alone starts it, too.
        (DONE, _) => Some(Progress { percent: (l.clamp(0, WHOLE) * 100 / WHOLE) as u8, pace: was.map_or(Pace::Going, |p| p.pace) }),
        (_, TBPF_NORMAL) => Some(Progress { percent: was.map_or(0, |p| p.percent), pace: Pace::Going }),
        (_, TBPF_PAUSED) => Some(Progress { percent: was.map_or(100, |p| p.percent), pace: Pace::Paused }),
        (_, TBPF_ERROR) => Some(Progress { percent: was.map_or(100, |p| p.percent), pace: Pace::Failed }),
        // Finished, or at work without knowing for how long.
        _ => None,
    };
    match now {
        Some(p) => all.insert(window, p),
        None => all.remove(&window),
    };
    was != now
}

/// The taskbar sends badge/progress updates by HWND. Do not carry a badge into a reused window
/// or retain a completed progress bar in the UI after its owner goes away.
#[derive(Default)]
struct TaskMarks {
    owners: HashMap<isize, smooth_core::attention::Window>,
    badges: Badges,
    progress: HashMap<isize, Progress>,
}
impl TaskMarks {
    const LIMIT: usize = 2048;

    fn update(&mut self, h: isize, owner: Option<smooth_core::attention::Window>, change: impl FnOnce(&mut Badges, &mut HashMap<isize, Progress>) -> (bool, bool)) -> (bool, bool) {
        let (mut b, mut p) = (false, false);
        if self.owners.get(&h) != owner.as_ref() {
            self.owners.remove(&h);
            b = self.badges.remove(&h).is_some();
            p = self.progress.remove(&h).is_some();
        }
        if let Some(owner) = owner.filter(|_| self.owners.len() < Self::LIMIT || self.owners.contains_key(&h)) {
            let (new_b, new_p) = change(&mut self.badges, &mut self.progress);
            b |= new_b;
            p |= new_p;
            if self.badges.contains_key(&h) || self.progress.contains_key(&h) {
                self.owners.insert(h, owner);
            } else {
                self.owners.remove(&h);
            }
        }
        (b, p)
    }

    fn prune(&mut self, identify: impl Fn(isize) -> Option<smooth_core::attention::Window>) -> (bool, bool) {
        let (mut b, mut p) = (false, false);
        self.owners.retain(|h, owner| {
            if identify(*h) == Some(*owner) {
                return true;
            }
            b |= self.badges.remove(h).is_some();
            p |= self.progress.remove(h).is_some();
            false
        });
        (b, p)
    }
}

/// Opening the tray may discover a late client. Coalesce openings on the host timer instead
/// of queueing Windows messages; never spend the timed recovery reserved for a route change.
/// A brief loss of the primary bar, a DPI change or further openings do not refill this budget.
#[derive(Default)]
struct PanelLook {
    shell: Option<(isize, u32)>,
    used: bool,
    pending: bool,
    last: Option<Instant>,
}
impl PanelLook {
    fn allow(&mut self, now: Instant, shell: Option<(isize, u32)>, ours: bool, opening: bool, timed: Option<ReplayRequest>) -> bool {
        let Some(generation) = shell else { return false };
        if self.shell != Some(generation) {
            self.shell = Some(generation);
            self.used = false;
            self.pending = false;
        }
        self.pending |= opening && !self.used;
        if let Some(timed) = timed {
            self.last = Some(now);
            // A full ordinary sweep already fulfils an open panel's request.
            if timed == ReplayRequest::Recovery {
                self.pending = false;
            }
            return false;
        }
        if !ours || !self.pending || self.used || !self.last.is_some_and(|last| now.saturating_duration_since(last) >= Duration::from_secs(8)) {
            return false;
        }
        self.pending = false;
        self.used = true;
        self.last = Some(now);
        true
    }
}

struct Host {
    icons: Vec<Icon>,
    marks: TaskMarks,
    post: Post<Event>,
    restart: Restart,
    replay: TrayReplay,
    panel: PanelLook,
    missed: MissedOwners,
    discovery: Discovery,
    discovery_shell: Option<(isize, u32)>,
}

impl Host {
    fn new(post: Post<Event>) -> Self {
        Self {
            icons: vec![],
            marks: TaskMarks::default(),
            post,
            restart: Restart::default(),
            replay: TrayReplay::default(),
            panel: PanelLook::default(),
            missed: MissedOwners::default(),
            discovery: Discovery::default(),
            discovery_shell: None,
        }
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
static LOOK_PENDING: AtomicBool = AtomicBool::new(false);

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
    pass(h, m, w, l)
}
fn pass(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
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

/// Explorer's taskbar is set to hide itself while ours is there, but it never comes back at the edge. Told that it waits
/// there, Windows Terminal leaves a gap for it when maximised. Bars of other programs that hide are a different matter.
unsafe fn answer_appbar(w: WPARAM, c: &COPYDATASTRUCT) -> LRESULT {
    let answer = unsafe { forward_appbar(w, c) };
    let about_hiding = !c.lpData.is_null() && c.cbData as usize == size_of::<AppBarMsg>() && {
        let msg = unsafe { std::ptr::read_unaligned(c.lpData as *const AppBarMsg) };
        matches!(msg.message, ABM_GETAUTOHIDEBAR | ABM_GETAUTOHIDEBAREX)
    };
    if about_hiding && answer.0 != 0 && crate::taskbar::hidden() && names(answer, &crate::taskbar::explorer_bars()) {
        return LRESULT(0);
    }
    answer
}
/// Is a window among these? Only the lower half of a handle counts, and an answer may bring no more along.
fn names(answer: LRESULT, bars: &[HWND]) -> bool {
    bars.iter().any(|b| id(*b) as u32 == answer.0 as u32)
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
/// work at all, which some programs do not survive.
const TASKS: PCWSTR = w!("TaskbandHWND");
/// Where the one of Explorer is noted on its taskbar while ours takes its place.
const REAL: PCWSTR = w!("Smooth.Tasks");
/// The class of ours, and the window itself.
const OURS: &str = "SmoothTasks";
static LIST: AtomicIsize = AtomicIsize::new(0);
/// `ITaskbarList3::SetOverlayIcon`: a window and its icon. Like the icons themselves, not documented.
const OVERLAY: u32 = WM_USER + 79;
/// How far it is, out of `WHOLE`, and how it is going (`SetProgressValue`, `SetProgressState`).
const DONE: u32 = WM_USER + 64;
const PACE: u32 = WM_USER + 65;
const WHOLE: isize = 65534;

/// A list of tasks that is there and not ours, nor that of a copy before.
unsafe fn foreign(h: HANDLE) -> Option<HWND> {
    let h = HWND(h.0);
    (unsafe { IsWindow(Some(h)) }.as_bool() && crate::wins::class(h) != OURS).then_some(h)
}
unsafe fn noted(bar: HWND) -> Option<HWND> {
    unsafe { foreign(GetPropW(bar, REAL)) }
}
/// Explorer's own list of tasks. It has a new one whenever it starts again.
fn real_tasks() -> Option<HWND> {
    use smooth_core::attention::Window;
    thread_local!(static KNOWN: Cell<Option<(Window, Window)>> = const { Cell::new(None) });
    unsafe {
        let from = |bar| noted(bar).or_else(|| foreign(GetPropW(bar, TASKS)));
        if let Some((bar, real)) = KNOWN.get() {
            if crate::wins::identity(bar.hwnd) == Some(bar) && crate::wins::identity(real.hwnd) == Some(real) && from(hwnd(bar.hwnd)) == Some(hwnd(real.hwnd)) {
                return Some(hwnd(real.hwnd));
            }
        }
        let bar = explorer()?;
        let real = from(bar)?;
        KNOWN.set(crate::wins::identity(id(bar)).zip(crate::wins::identity(id(real))));
        Some(real)
    }
}
/// Explorer can lift its taskbar to where no other program may follow, and then it is the first one that programs find.
/// So it names our list of tasks as well. What it had is noted beside it, for whoever has to put it back.
unsafe fn stand_in(ours: isize) {
    unsafe {
        let Some(bar) = explorer().filter(|_| ours != 0) else { return };
        let now = GetPropW(bar, TASKS);
        if now.0 as isize == ours {
            return;
        }
        if let Some(real) = foreign(now) {
            let _ = SetPropW(bar, REAL, Some(HANDLE(real.0)));
        }
        if noted(bar).is_some() {
            let _ = SetPropW(bar, TASKS, Some(HANDLE(ours as _)));
        }
    }
}
/// Give Explorer its own list of tasks back. Safe to call at any time, from any process.
pub fn return_tasks() {
    unsafe {
        let Some(bar) = explorer() else { return };
        if let Some(real) = noted(bar).filter(|_| foreign(GetPropW(bar, TASKS)).is_none()) {
            let _ = SetPropW(bar, TASKS, Some(HANDLE(real.0)));
        }
        let _ = RemovePropW(bar, REAL);
    }
}

/// Stands in for Explorer's list of tasks: looks at the badges and passes everything on, so Explorer has them too.
unsafe extern "system" fn tasks_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m < WM_USER {
        return unsafe { DefWindowProcW(h, m, w, l) };
    }
    let window = w.0 as isize;
    if let DONE | PACE = m {
        update_marks(|marks| marks.update(window, crate::wins::identity(window), |_, progress| (false, put_progress(progress, window, m, l.0))));
    }
    if m == OVERLAY {
        // The icon belongs to the program and may be gone once it has its answer.
        let image = if l.0 != 0 && badges_wanted() { image::from_hicon(HICON(l.0 as _)) } else { None };
        update_marks(|marks| marks.update(window, crate::wins::identity(window), |badges, _| (put_badge(badges, window, image), false)));
    }
    real_tasks().map_or(LRESULT(0), |real| pass(real, m, w, l))
}
fn update_marks(change: impl FnOnce(&mut TaskMarks) -> (bool, bool)) {
    let news = HOST.with_borrow_mut(|host| {
        let host = host.as_mut()?;
        let (b, p) = change(&mut host.marks);
        (b || p).then(|| (host.post.clone(), b.then(|| host.marks.badges.clone()), p.then(|| host.marks.progress.clone())))
    });
    if let Some((post, badges, progress)) = news {
        if let Some(all) = badges {
            post(Event::Badges(all));
        }
        if let Some(all) = progress {
            post(Event::Progress(all));
        }
    }
}
/// "Show badges on taskbar apps" in the settings of Windows.
pub(crate) fn badges_wanted() -> bool {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    crate::util::reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "TaskbarBadges") != Some(0)
}

/// A reused numeric window handle must not inherit the previous shell's replay budget.
fn explorer_identity() -> Option<(isize, u32)> {
    let handle = id(explorer()?);
    let pid = window_pid(handle);
    (pid != 0).then_some((handle, pid))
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

/// A panel only asks callbacks that are not represented, never siblings by PID alone. Build
/// the temporary identity set from the bounded enumeration, not all icons in the session.
fn panel_candidates(mut windows: Vec<Owner>, icons: &[Icon]) -> Vec<Owner> {
    windows.truncate(MAX_WINDOWS_PER_PASS);
    let mut keys: HashSet<_> = windows.iter().map(|w| (w.hwnd, w.pid)).collect();
    for icon in icons {
        keys.remove(&(icon.hwnd, icon.registered_pid));
    }
    windows.retain(|w| keys.remove(&(w.hwnd, w.pid)));
    windows
}

fn request_icons(request: Option<ReplayRequest>, panel: bool, shell: Option<(isize, u32)>, ask: &[isize]) {
    let Some((_, explorer_pid)) = shell else { return };
    if request.is_none() && !panel && ask.is_empty() {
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
    match (request, panel) {
        (Some(ReplayRequest::Initial), _) => unsafe {
            let _ = SendNotifyMessageW(HWND_BROADCAST, message, WPARAM(0), LPARAM(0));
        },
        (Some(ReplayRequest::Recovery), _) | (None, true) => {
            struct Batch<'a> {
                pass: Pass<'a>,
                top: Vec<Owner>,
            }
            unsafe extern "system" fn visit(h: HWND, l: LPARAM) -> BOOL {
                let b = unsafe { &mut *(l.0 as *mut Batch<'_>) };
                let (h, pid) = (id(h), window_pid(id(h)));
                b.pass.visit(h, pid, |hwnd, _| b.top.push(Owner { hwnd, pid })).into()
            }
            let pass = Pass { remaining: MAX_WINDOWS_PER_PASS - MESSAGE_WINDOWS, message, explorer_pid, already_asked: ask };
            let mut batch = Batch { pass, top: vec![] };
            unsafe {
                let _ = EnumWindows(Some(visit), LPARAM(&mut batch as *mut Batch<'_> as isize));
            }
            // A broadcast cannot reach HWND_MESSAGE. Walk a separate, fixed part of the same budget.
            let mut last = None;
            let mut windows = Vec::new();
            for _ in 0..MESSAGE_WINDOWS {
                let Ok(h) = (unsafe { FindWindowExW(Some(HWND_MESSAGE), last, None, None) }) else { break };
                if Some(h) == last {
                    break;
                }
                last = Some(h);
                let w = id(h);
                let pid = window_pid(w);
                if client_pid(pid, explorer_pid) && !ask.contains(&w) {
                    windows.push(Owner { hwnd: w, pid });
                }
            }
            let mut top = batch.top;
            let missing = if panel {
                top.extend(windows);
                HOST.with_borrow(|host| host.as_ref().map(|h| panel_candidates(top, &h.icons))).unwrap_or_default()
            } else {
                top.extend(HOST.with_borrow_mut(|host| host.as_mut().map(|h| message_candidates(&mut h.discovery, windows, &h.icons, explorer_pid))).unwrap_or_default());
                top
            };
            for owner in missing {
                if owner.current(window_pid) && client_pid(owner.pid, explorer_pid) {
                    post(owner.hwnd, message);
                }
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
                    let look = |i: &Mutex<Option<Located>>| i.lock().unwrap().as_ref().filter(|i| i.pid != 0 && window_pid(i.hwnd) == i.pid).and_then(|i| whereabouts(bytes, i));
                    if let Some(at) = look(&HOVERED).or_else(|| look(&CLICKED)) {
                        return LRESULT(at);
                    }
                }
                if c.dwData == 0 {
                    return answer_appbar(w, c);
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
                    if ok.0 != 0 && r.what <= MODIFY && r.flags & NIF_INFO.0 != 0 && !r.info.is_empty() {
                        let icon = host.icons.iter().find(|i| i.matches(r.named(), r.hwnd, r.uid)).cloned();
                        // Without a window, it is the one that came with the icon.
                        let hwnd = if r.hwnd != 0 { r.hwnd } else { icon.as_ref().map_or(0, |i| i.hwnd) };
                        events.push((host.post.clone(), Event::Balloon { hwnd, title: r.title.clone(), body: r.info.clone(), icon }));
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
                let bar = explorer_identity();
                // A new Explorer has a new list.
                stand_in(LIST.load(Relaxed));
                update_marks(|marks| marks.prune(crate::wins::identity));
                // Explorer raises its own window now and then; whoever is in front gets the icons.
                let mut first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
                let was_other = first.is_some_and(|f| f != h);
                if was_other {
                    let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
                }
                let mut ask = vec![];
                let mut replay = None;
                let mut look = false;
                let opening = LOOK_PENDING.swap(false, Relaxed);
                let now = Instant::now();
                let dead = HOST.with_borrow_mut(|host| {
                    let host = host.as_mut()?;
                    let n = host.icons.len();
                    host.icons.retain(|i| owner_pid(i) != 0);
                    if bar.is_some() && host.discovery_shell != bar {
                        host.discovery = Discovery::default();
                        host.discovery_shell = bar;
                    }
                    ask = host.restart.tick(bar.map_or(0, |(h, _)| h), first == Some(h), &host.icons, window_pid);
                    replay = host.replay.observe(now, bar, first == Some(h), was_other);
                    look = host.panel.allow(now, bar, first == Some(h), opening, replay);
                    (n != host.icons.len()).then(|| (host.post.clone(), host.icons.clone()))
                });
                if let Some((p, i)) = dead {
                    p(Event::Icons(i));
                }
                request_icons(replay, look, bar, &ask);
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                return_tasks();
                let _ = RemovePropW(h, TASKS);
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
        // Programs running as administrator are allowed to talk to us, and so are the ones below. If it is us who run as
        // administrator, the one below is Explorer, with what it tells its own taskbar.
        let open = |h| {
            for m in [WM_COPYDATA].into_iter().chain(WM_USER..WM_USER + 1024) {
                let _ = ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, None);
            }
        };
        open(h);
        let class = HSTRING::from(OURS);
        let wc = WNDCLASSW { lpfnWndProc: Some(tasks_proc), hInstance: hi.into(), lpszClassName: PCWSTR(class.as_ptr()), ..Default::default() };
        RegisterClassW(&wc);
        let tasks = CreateWindowExW(Default::default(), &class, None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(hi.into()), None).ok();
        if let Some(t) = tasks {
            open(t);
            LIST.store(id(t), Relaxed);
            stand_in(id(t));
        }
        if let Some(t) = tasks.or_else(real_tasks) {
            let _ = SetPropW(h, TASKS, Some(HANDLE(t.0)));
        }
        let bar = explorer_identity();
        HOST.with_borrow_mut(|host| {
            if let Some(host) = host {
                host.restart.bar = bar.map_or(0, |(h, _)| h);
            }
        });
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        LOOK_PENDING.store(false, Relaxed);
        WINDOW.store(id(h), Relaxed);
        SetTimer(Some(h), RAISE, 2000, None);
        let first = FindWindowW(w!("Shell_TrayWnd"), None).ok();
        let replay = HOST.with_borrow_mut(|host| {
            let host = host.as_mut()?;
            let now = Instant::now();
            let timed = host.replay.observe(now, bar, first == Some(h), false);
            host.panel.allow(now, bar, first == Some(h), false, timed);
            timed
        });
        request_icons(replay, false, bar, &[]);
        // And for their badges. Some set them again when they hear of a new button, others wait until theirs changes.
        let _ = SendNotifyMessageW(HWND_BROADCAST, RegisterWindowMessageW(w!("TaskbarButtonCreated")), WPARAM(0), LPARAM(0));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        if let Some(t) = tasks {
            LIST.store(0, Relaxed);
            let _ = DestroyWindow(t);
        }
        let _ = UnregisterClassW(&class, Some(hi.into()));
        WINDOW.store(0, Relaxed);
        let _ = UnregisterClassW(w!("Shell_TrayWnd"), Some(hi.into()));
    });
}
/// A person opened the tray. No new timer, thread, synchronous query or unbounded message queue.
pub fn ask_again() {
    if WINDOW.load(Relaxed) != 0 {
        LOOK_PENDING.store(true, Relaxed);
    }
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

/// How the icon's owner is told what happened to it, which depends on the version it asked for.
fn wording(i: &Icon, msg: u32, x: i32, y: i32) -> (WPARAM, LPARAM) {
    if i.version >= 4 {
        (WPARAM(((y as u16 as usize) << 16) | x as u16 as usize), LPARAM(((i.uid << 16) | msg) as isize))
    } else {
        (WPARAM(i.uid as usize), LPARAM(msg as isize))
    }
}
fn tell(i: &Icon, msg: u32, x: i32, y: i32) {
    if !reachable(i) {
        return;
    }
    let (w, l) = wording(i, msg, x, y);
    let _ = unsafe { SendNotifyMessageW(hwnd(i.hwnd), i.callback, w, l) };
}
fn reachable(i: &Icon) -> bool {
    i.callback != 0 && owner_pid(i) != 0
}
/// Tell the icon's owner that its message was clicked. False if there is nobody to tell.
pub fn balloon_clicked(i: &Icon) -> bool {
    let there = reachable(i);
    if there {
        let (x, y) = crate::util::cursor();
        let _ = unsafe { AllowSetForegroundWindow(owner_pid(i)) };
        tell(i, NIN_BALLOONUSERCLICK, x, y);
    }
    there
}

/// The icon under the pointer. Some programs show more than a tooltip then, and look only at that moment how things are.
#[derive(Default)]
pub struct Hover {
    /// With the place of the pointer, and whether it has rested there.
    over: Option<(Icon, (i32, i32), bool)>,
}
impl Hover {
    pub fn to(&mut self, i: &Icon, x: i32, y: i32, place: RECT) {
        // The picture, the text and the place in the list may change meanwhile.
        let same = |o: &Icon| (o.hwnd, o.registered_pid, o.uid, o.guid, o.callback, o.version) == (i.hwnd, i.registered_pid, i.uid, i.guid, i.callback, i.version);
        if !self.over.as_ref().is_some_and(|o| same(&o.0)) {
            self.end();
            if !reachable(i) {
                return;
            }
            self.over = Some((i.clone(), (i32::MIN, 0), false));
        }
        let Some((_, at, _)) = &mut self.over else { return };
        // Known before the owner hears of the pointer, since it may ask at once.
        *HOVERED.lock().unwrap() = Some(Located::new(i, place));
        if std::mem::replace(at, (x, y)) != (x, y) {
            tell(i, WM_MOUSEMOVE, x, y);
        }
    }
    /// The pointer has rested there for as long as it takes to show a tooltip.
    pub fn rest(&mut self) {
        if let Some((i, (x, y), rested @ false)) = &mut self.over {
            *rested = true;
            tell(i, WM_MOUSEHOVER, *x, *y);
            if i.version >= 4 {
                tell(i, NIN_POPUPOPEN, *x, *y);
            }
        }
    }
    pub fn end(&mut self) {
        let Some((i, (x, y), rested)) = self.over.take() else { return };
        *HOVERED.lock().unwrap() = None;
        tell(&i, WM_MOUSELEAVE, x, y);
        if rested && i.version >= 4 {
            tell(&i, NIN_POPUPCLOSE, x, y);
        }
    }
}

/// Tell the icon's owner it was clicked at a point on screen. `place`: where the icon itself is.
pub fn click(i: &Icon, c: Click, x: i32, y: i32, place: RECT) {
    unsafe {
        if !reachable(i) {
            return;
        }
        *CLICKED.lock().unwrap() = Some(Located::new(i, place));
        let _ = AllowSetForegroundWindow(owner_pid(i));
        let send = |msg| tell(i, msg, x, y);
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
pub fn window_pid(w: isize) -> u32 {
    crate::wins::pid(hwnd(w))
}
pub fn owner_pid(i: &Icon) -> u32 {
    let pid = window_pid(i.hwnd);
    if pid == i.registered_pid {
        pid
    } else {
        0
    }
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
        let mut version = wire(SETVERSION, 7, 0, "");
        version[8 + 800] = 4;
        assert_eq!(go(&mut l, version.clone()), Some(true), "clicks are sent differently now");
        assert_eq!((l[0].version, go(&mut l, version)), (4, Some(false)));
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
    fn blink_identity_never_combines_numeric_and_guid_siblings_or_a_reused_owner() {
        let icon = |guid, hwnd, uid, registered_pid| Icon { guid, hwnd, uid, registered_pid, ..Default::default() };
        let (a, b, number) = (icon(0xaaa, 11, 7, 100), icon(0xbbb, 11, 7, 100), icon(0, 11, 7, 100));
        assert_eq!(HashSet::from([a.blink_key(), b.blink_key(), number.blink_key()]).len(), 3);
        assert_eq!(a.blink_key(), icon(0xaaa, 12, 9, 100).blink_key(), "a GUID registration may change its callback and number");
        for sibling in [icon(0, 12, 7, 100), icon(0, 11, 8, 100), icon(0, 11, 7, 101)] {
            assert_ne!(number.blink_key(), sibling.blink_key());
        }
        assert_ne!(a.blink_key(), icon(0xaaa, 11, 7, 101).blink_key(), "a new process must not inherit the old pulse");
        assert_eq!(icon(0, 11, 7, 0).blink_key().3, 0, "unknown ownership is not evidence");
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

    /// A change from an app that predates Smooth may carry pixels and a callback, but it
    /// never tells us its original hidden flag or callback version. Ask for a real ADD.
    #[test]
    fn a_full_looking_change_recovers_only_via_registration() {
        let mut host = Host::new(std::sync::Arc::new(|_| {}));
        let now = Instant::now();
        let pid = |w| if w == SHELL { u32::MAX - 1 } else { u32::MAX };
        for flags in [NIF_TIP.0 | NIF_MESSAGE.0, NIF_TIP.0 | NIF_ICON.0, 7] {
            let change = parse(&wire(MODIFY, 7, flags, "x")).unwrap();
            assert_eq!(host.receive(&change, (SHELL, LRESULT(1)), || now, |_| panic!("not an ADD"), pid).0, LRESULT(1));
            assert!(host.icons.is_empty());
        }
        let add = parse(&wire(ADD, 7, 7, "x")).unwrap();
        assert!(host.receive(&add, (SHELL, LRESULT(1)), || now, |_| None, pid).1);
        assert_eq!((host.icons[0].uid, host.icons[0].callback, host.icons[0].tip.as_str()), (7, 1234, "x"));
    }
    #[test]
    fn a_click_is_told_in_the_way_that_was_asked_for() {
        let icon = |version| Icon { uid: 7, version, ..Default::default() };
        assert_eq!(wording(&icon(3), NIN_BALLOONUSERCLICK, 5, 6), (WPARAM(7), LPARAM(0x405)));
        assert_eq!(wording(&icon(4), NIN_BALLOONUSERCLICK, 5, -1), (WPARAM(0xFFFF_0005), LPARAM(0x7_0405)));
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
    fn an_icon_by_number_leaves_the_one_by_guid_alone() {
        let mut l = vec![];
        let go = |l: &mut Vec<Icon>, what: u32, guid: u128, tip: &str| {
            let flags = NIF_TIP.0 | if guid != 0 { NIF_GUID.0 } else { 0 };
            apply(l, &Request { guid, ..parse(&wire(what, 7, flags, tip)).unwrap() }, |_| None, drop)
        };
        go(&mut l, ADD, 5, "Named");
        assert_eq!(go(&mut l, MODIFY, 0, "Numeric sibling's tip"), None);
        assert_eq!((l.len(), l[0].tip.as_str()), (1, "Named"), "an unseen numeric sibling cannot rename the GUID icon");
        go(&mut l, MODIFY, 5, "Renamed");
        go(&mut l, ADD, 0, "Numbered");
        assert_eq!(l.len(), 2);
        go(&mut l, DELETE, 0, "");
        assert_eq!((l.len(), l[0].tip.as_str()), (1, "Renamed"));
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
    fn ask_again_only_the_independent_callback_without_an_icon() {
        let a = Owner { hwnd: 1, pid: 7 };
        let b = Owner { hwnd: 2, pid: 7 };
        let other = Owner { hwnd: 3, pid: 8 };
        let windows = vec![a, b, other];
        let explorer = Owner { hwnd: 4, pid: 100 };
        let ours = Owner { hwnd: 5, pid: std::process::id() };
        let dead = Owner { hwnd: 6, pid: 0 };
        let all = vec![a, b, explorer, ours, dead, other];
        let mut discovery = Discovery::default();
        let icon = Icon { hwnd: 1, registered_pid: 7, hidden: true, ..Default::default() };
        assert_eq!(message_candidates(&mut discovery, all.clone(), std::slice::from_ref(&icon), 100), windows, "first sweep visits every eligible message-only window");
        assert_eq!(message_candidates(&mut discovery, all.clone(), std::slice::from_ref(&icon), 100), [b, other], "including the missing independent callback of the same process");
        assert!(message_candidates(&mut discovery, all, &[icon], 100).is_empty());
    }

    #[test]
    fn nobody_is_asked_for_an_icon_forever() {
        let mut discovery = Discovery::default();
        let a = Owner { hwnd: 1, pid: 7 };
        let b = Owner { hwnd: 2, pid: 7 };
        let c = Owner { hwnd: 3, pid: 8 };
        let reused = Owner { hwnd: 2, pid: 9 };
        assert_eq!(message_candidates(&mut discovery, vec![a, b], &[], 100), [a, b]);
        assert_eq!(message_candidates(&mut discovery, vec![a, b], &[], 100), [a, b]);
        assert!(message_candidates(&mut discovery, vec![a, b], &[], 100).is_empty());
        assert_eq!(
            message_candidates(&mut discovery, vec![reused, c], &[Icon { hwnd: 2, registered_pid: 7, ..Default::default() }], 100),
            [reused, c],
            "no stale suppression by a recycled callback handle"
        );
        assert_eq!(message_candidates(&mut discovery, vec![a, reused], &[], 100), [a, reused], "a newly enumerated client and a bounded retry");
        assert_eq!(message_candidates(&mut discovery, vec![a, reused], &[], 100), [a]);
        assert!(message_candidates(&mut discovery, vec![a, reused], &[], 100).is_empty());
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
        let mut i = Located { hwnd: -256, pid: 7, uid: 7, guid: 0, place: RECT { left: -300, top: 1030, right: -268, bottom: 1062 } };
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
    fn a_blinking_icon_keeps_its_place() {
        let mut l = vec![];
        let mut go = |what, hicon| {
            let r = Request { hicon, ..parse(&wire(what, 7, NIF_ICON.0, "")).unwrap() };
            apply(&mut l, &r, |i| (i != 0).then(|| Pixels { w: 1, h: 1, bgra: vec![255; 4] }), drop);
            (l[0].available(), l[0].image.as_ref().map(|p| p.bgra[0]))
        };
        assert_eq!(go(ADD, 0), (false, None));
        assert_eq!(go(MODIFY, 1), (true, Some(255)));
        assert_eq!(go(MODIFY, 0), (true, Some(0)));
        assert_eq!(go(MODIFY, 1), (true, Some(255)));
    }
    #[test]
    fn an_icon_hears_of_the_pointer() {
        const CALLBACK: u32 = WM_APP + 8;
        thread_local!(static GOT: RefCell<Vec<(usize, isize)>> = const { RefCell::new(vec![]) });
        unsafe extern "system" fn hear(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if m == CALLBACK {
                GOT.with_borrow_mut(|v| v.push((w.0, l.0 & 0xFFFF)));
            }
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let h = unsafe {
            let wc = WNDCLASSW { lpfnWndProc: Some(hear), lpszClassName: w!("SmoothTrayTest"), ..Default::default() };
            RegisterClassW(&wc);
            CreateWindowExW(Default::default(), wc.lpszClassName, None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap()
        };
        let mut i = Icon { hwnd: id(h), registered_pid: std::process::id(), callback: CALLBACK, uid: 3, version: 4, ..Default::default() };
        let stale = Icon { registered_pid: std::process::id().wrapping_add(1), ..i.clone() };
        assert!(!balloon_clicked(&stale), "do not deliver a retained balloon to a different owner of a recycled HWND");
        tell(&stale, WM_MOUSEHOVER, 0, 0);
        assert!(GOT.take().is_empty());
        let mut hover = Hover::default();
        let place = RECT { left: -40, ..Default::default() };
        hover.to(&i, -30, 20, place);
        assert_eq!(HOVERED.lock().unwrap().as_ref().map(|l| l.place), Some(place));
        i.tip = "new".into();
        hover.to(&i, -30, 20, place);
        hover.rest();
        hover.rest();
        hover.end();
        hover.end();
        assert!(HOVERED.lock().unwrap().is_none());
        i.version = 0;
        hover.to(&i, 5, 6, place);
        hover.rest();
        hover.end();
        let _ = unsafe { DestroyWindow(h) };
        let got = GOT.take();
        assert_eq!(got[0], (0x0014_FFE2, WM_MOUSEMOVE as isize));
        let said: Vec<u32> = got.iter().map(|g| g.1 as u32).collect();
        assert_eq!(said, [WM_MOUSEMOVE, WM_MOUSEHOVER, NIN_POPUPOPEN, WM_MOUSELEAVE, NIN_POPUPCLOSE, WM_MOUSEMOVE, WM_MOUSEHOVER, WM_MOUSELEAVE]);
        assert_eq!(got[5].0, 3);
    }
    #[test]
    fn badges_come_change_and_go() {
        let mut all = Badges::new();
        let number = |n: u8| Some(Pixels { w: 1, h: 1, bgra: vec![n; 4] });
        assert!(!put_badge(&mut all, 7, None), "there was none");
        assert!(put_badge(&mut all, 7, number(1)));
        assert!(!put_badge(&mut all, 7, number(1)), "the same one again, nothing to draw");
        assert!(put_badge(&mut all, 7, number(2)) && all[&7].bgra[0] == 2);
        assert!(put_badge(&mut all, 7, None) && all.is_empty());
    }
    #[test]
    fn a_closed_or_reused_window_clears_both_ui_snapshots_and_the_budget_is_reusable() {
        use smooth_core::attention::Window;
        let mut marks = TaskMarks::default();
        let owner = |h, pid| Some(Window { hwnd: h, pid, tid: 1 });
        let add = |marks: &mut TaskMarks, h, pid| marks.update(h, owner(h, pid), |b, p| (put_badge(b, h, Some(Pixels { w: 1, h: 1, bgra: vec![0; 4] })), put_progress(p, h, DONE, 300)));
        assert_eq!(add(&mut marks, 1, 1), (true, true));
        assert_eq!(marks.prune(|h| owner(h, 2)), (true, true));
        assert!(marks.badges.is_empty() && marks.progress.is_empty());
        for h in 1..=TaskMarks::LIMIT as isize {
            assert_eq!(add(&mut marks, h, 2), (true, true));
        }
        assert_eq!(add(&mut marks, 8000, 2), (false, false));
        assert_eq!(marks.prune(|_| None), (true, true));
        assert_eq!(add(&mut marks, 8000, 2), (true, true));
    }
    #[test]
    fn progress_grows_pauses_and_ends() {
        let mut all = HashMap::new();
        let mut go = |m, l| (put_progress(&mut all, 7, m, l), all.get(&7).map(|p| (p.percent, p.pace)));
        assert_eq!(go(PACE, TBPF_INDETERMINATE.0 as isize), (false, None), "no number to show");
        assert_eq!(go(DONE, WHOLE / 2), (true, Some((50, Pace::Going))));
        assert_eq!(go(DONE, WHOLE / 2 + 1), (false, Some((50, Pace::Going))), "less than one per cent more");
        assert_eq!(go(PACE, TBPF_PAUSED.0 as isize), (true, Some((50, Pace::Paused))));
        assert_eq!(go(DONE, WHOLE * 9), (true, Some((100, Pace::Paused))));
        assert_eq!(go(PACE, 0), (true, None));
    }
    #[test]
    fn rubbish_is_refused() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[1; 40]), None);
        assert!(parse(&wire(ADD, 1, 0, "a")[..40]).is_some_and(|r| r.tip.is_empty()));
    }
    #[test]
    fn a_panel_cannot_spend_startup_or_route_loss_recovery_or_replenish_its_own_budget() {
        let now = Instant::now();
        let at = |s| now + Duration::from_secs(s);
        let s = Some((20, 101));
        let mut look = PanelLook::default();
        let mut replay = TrayReplay::default();
        let first = replay.observe(now, s, true, false);
        assert_eq!(first, Some(ReplayRequest::Initial));
        assert!(!look.allow(now, s, true, true, first));
        assert!(!look.allow(at(2), s, true, true, None));
        let ordinary = replay.observe(at(8), s, true, false);
        assert_eq!(ordinary, Some(ReplayRequest::Recovery));
        assert!(!look.allow(at(8), s, true, true, ordinary));
        // An open shortly *after* a sweep may have missed a late client. Defer on the
        // same timer; the person doesn't have to close and reopen the panel to try again.
        assert!(!look.allow(at(10), s, true, true, None));
        assert!(!look.allow(at(16), s, false, false, None));
        assert!(look.allow(at(17), s, true, false, None));
        for n in 18..1_000 {
            assert!(!look.allow(at(n), None, true, true, None));
            assert!(!look.allow(at(n), s, true, true, None));
        }
        // An actual route loss still gets its ordinary final sweep.
        assert_eq!(replay.observe(at(1_000), s, true, true), Some(ReplayRequest::Recovery));
        // Reusing the shell HWND for a new PID does get a fresh budget, but not a burst.
        let next = Some((20, 202));
        assert!(!look.allow(at(1_001), next, true, true, Some(ReplayRequest::Recovery)));
        assert!(!look.allow(at(1_002), next, true, true, None));
        assert!(look.allow(at(1_009), next, true, true, None));
    }

    #[test]
    fn panel_uses_exact_callback_owners_even_for_hidden_blinking_and_recycled_windows() {
        let icon = |hwnd, registered_pid, hidden| Icon { hwnd, registered_pid, hidden, ..Default::default() };
        let owner = |hwnd, pid| Owner { hwnd, pid };
        let known = [icon(10, 500, true), icon(12, 500, false), icon(13, 501, false)];
        let seen = vec![owner(10, 500), owner(11, 500), owner(12, 501), owner(13, 501), owner(11, 500)];
        assert_eq!(panel_candidates(seen, &known), [owner(11, 500), owner(12, 501)]);
        let flood = (0..5_000).map(|n| owner(n, 500)).collect();
        assert_eq!(panel_candidates(flood, &[]).len(), MAX_WINDOWS_PER_PASS);
    }

    #[test]
    fn only_the_hidden_taskbar_is_no_bar_that_waits() {
        let bars = [hwnd(0x1_04D2), hwnd(-0x7FFF_FF00)];
        assert!(names(LRESULT(0x1_04D2), &bars));
        assert!(names(LRESULT(0x8000_0100), &bars), "without the sign");
        assert!(!names(LRESULT(0x1_04D3), &bars), "the bar of another program");
        assert!(!names(LRESULT(0x1_04D2), &[]));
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
