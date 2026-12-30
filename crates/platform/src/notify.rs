//! Notifications that other apps show.
use crate::sqlite::Db;
use crate::Post;
use smooth_core::looks::{Asks, Granted, Looks, Observation};
use smooth_core::toast::{asks, click_named, face, lines, session, source, tag_words, Click, Face};
use std::collections::HashSet;
use std::ffi::CStr;
use std::fs::File;
use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};
use windows::core::*;
use windows::Win32::System::Com::{CoAllowSetForegroundWindow, CoCreateInstance, CLSCTX_LOCAL_SERVER};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Notifications::INotificationActivationCallback;
use windows::UI::Notifications::Management::*;
use windows::UI::Notifications::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: u32,
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
    /// Seconds since 1970, UTC.
    pub at: i64,
    pub face: Option<Face>,
    pub click: Option<Click>,
    /// The website, when a browser passes on what one of them says.
    pub source: Option<String>,
    /// The tray icon it came with, whose program wants to know about a click.
    pub tray: Option<crate::tray::Icon>,
    /// It waits for an answer, which only the banner of Windows can take.
    pub asks: bool,
}
impl Note {
    /// The program, and the website if there is one.
    pub fn whole_sender(&self) -> String {
        self.source.as_ref().map_or_else(|| self.app.clone(), |s| format!("{} · {s}", self.app))
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Windows does not let us read them.
    Denied,
    /// Everything there is, and which of it is new.
    All(Vec<Note>, Vec<u32>),
}
#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Look,
    Remove(u32),
    Clear,
    /// The end of it. Without this it goes on, even when nobody can ask for anything any more.
    Stop,
}

/// How long to wait before looking again. Windows could tell when something is written to that folder, but does so many
/// seconds late or not at all while it keeps the list open, so somebody has to go and see.
pub(crate) const TURN: Duration = Duration::from_millis(1500);

/// Windows counts tenths of a microsecond since 1601.
pub(crate) const SECOND: i64 = 10_000_000;
pub(crate) const EPOCH: i64 = 11_644_473_600;

/// The list that Windows itself keeps.
pub(crate) fn database() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\Notifications\wpndatabase.db"))
}
pub(crate) type Stamp = (u64, SystemTime);
/// Changes whenever a notification comes or goes, and costs next to nothing to ask for. The time in the
/// folder lags behind, only an open file tells the real one.
pub(crate) fn stamp() -> Option<(Stamp, Option<Stamp>)> {
    let of = |p: PathBuf| {
        let m = File::open(p).ok()?.metadata().ok()?;
        Some((m.len(), m.modified().ok()?))
    };
    let db = database()?;
    // New entries go to a second file first, which is not always there.
    Some((of(db.clone())?, of(db.with_extension("db-wal"))))
}

/// Read them from the list that Windows itself keeps. Asking for it makes Windows write that list anew, many megabytes
/// when it is long, and the official way to the words of a notification brings some builds of Windows 11 down, along with
/// whoever asked, as soon as there are three of them. It also leaves out the pictures. `None` when the list cannot be
/// read or looks different than expected. `known` are those from the last time.
fn read(known: &[Note]) -> Option<Vec<Note>> {
    notes(&Db::open(&database()?)?, crate::util::now(), crate::privacy::boot() as i64, known)
}
fn notes(db: &Db, now: i64, booted: i64, known: &[Note]) -> Option<Vec<Note>> {
    // One that has run out stays there for a while. Some are only good until Windows starts anew.
    const ALL: &CStr = c"SELECT n.Id, n.Payload, h.PrimaryId, n.ArrivalTime, CASE WHEN n.ExpiresOnReboot IN (1, 'TRUE') THEN n.BootId END, n.\"Group\", n.Tag FROM Notification n JOIN NotificationHandler h ON h.RecordId = n.HandlerId WHERE n.Type = 'toast' AND (coalesce(n.ExpiryTime, 0) = 0 OR n.ExpiryTime > ?1)";
    // What the sender gave apart from the text, which then only says `{name}` in that place.
    const VALUES: &CStr = c"SELECT Key, Value FROM NotificationData WHERE NotificationId = ?1";
    let mut out = vec![];
    for row in db.rows(ALL, (now + EPOCH) * SECOND)? {
        let [id, xml, sender, at, boot, group, tag] = <[String; 7]>::try_from(row).ok()?;
        // The clock may have been set a little since then.
        if boot.parse::<i64>().is_ok_and(|b| b != 0 && b.saturating_add(300 * SECOND) < booted) {
            continue;
        }
        let id: u32 = id.parse().ok()?;
        // Without that table there is still the text.
        let values = if xml.contains('{') { db.rows(VALUES, id as i64).unwrap_or_default() } else { vec![] };
        let values: Vec<(String, String)> = values.into_iter().filter_map(|r| <[String; 2]>::try_from(r).ok()).map(|[k, v]| (k, v)).collect();
        let mut lines = lines(&xml, &values);
        let title = if lines.is_empty() { String::new() } else { lines.remove(0) };
        out.push(Note {
            id,
            app: known.iter().find(|n| n.aumid == sender).map_or_else(|| crate::apps::sender_name(&sender), |n| n.app.clone()),
            click: session(&sender, &group).map(Click::Open).or_else(|| click_named(&xml, &tag)),
            aumid: sender,
            title,
            body: lines.join("\n"),
            at: at.parse::<i64>().unwrap_or(0) / SECOND - EPOCH,
            face: face(&xml),
            source: source(&xml, &values),
            asks: asks(&xml),
            tray: None,
        });
    }
    Some(out)
}
/// The official way, in case the other one stops working.
fn ask(n: &UserNotification) -> Result<Note> {
    // Windows does not say who sent it when the program was not installed as a package.
    let info = n.AppInfo().ok();
    let mut lines = vec![];
    for b in n.Notification()?.Visual()?.Bindings()? {
        for t in b.GetTextElements()? {
            let t = t.Text()?.to_string();
            if !t.trim().is_empty() {
                lines.push(t.trim().to_string());
            }
        }
    }
    let title = if lines.is_empty() { String::new() } else { lines.remove(0) };
    Ok(Note {
        id: n.Id()?,
        app: info.as_ref().and_then(|i| i.DisplayInfo().ok()?.DisplayName().ok()).map(|s| s.to_string()).unwrap_or_default(),
        aumid: info.and_then(|i| i.AppUserModelId().ok()).map(|s| s.to_string()).unwrap_or_default(),
        title,
        body: lines.join("\n"),
        at: n.CreationTime()?.UniversalTime / SECOND - EPOCH,
        face: None,
        click: None,
        source: None,
        // There is no telling, so Windows had better show it.
        asks: true,
        tray: None,
    })
}

/// Tell a program which of its notifications was clicked, so that it can go to the right place, as the banners of Windows
/// do. It is started if it does not run. `false` when it named nobody to tell, or would not know what is meant.
pub fn clicked(aumid: &str, click: &Click) -> bool {
    let Some(class) = crate::apps::listener(aumid) else { return false };
    activation_words(click, || by_name(&class)).is_some_and(|words| tell(&class, aumid, &words).is_ok())
}
fn activation_words(click: &Click, electron: impl FnOnce() -> bool) -> Option<String> {
    match click {
        Click::Tell(words) if !words.is_empty() => Some(words.clone()),
        Click::Named(tag) if electron() => tag_words(tag),
        _ => None,
    }
}
/// Whether this class goes by the names of notifications. Electron writes this about each that it registers.
fn by_name(class: &GUID) -> bool {
    crate::util::reg_text(HKEY_CURRENT_USER, &format!(r"Software\Classes\CLSID\{{{class:?}}}"), "").is_some_and(|name| name == "Electron Notification Activator")
}
fn tell(class: &GUID, aumid: &str, words: &str) -> Result<()> {
    unsafe {
        let who: INotificationActivationCallback = CoCreateInstance(class, None, CLSCTX_LOCAL_SERVER)?;
        // It may come to the front.
        let _ = CoAllowSetForegroundWindow(&who, None);
        who.Activate(&HSTRING::from(aumid), &HSTRING::from(words), &[])
    }
}

/// Removing or clearing a notification through the listener does not always take: Windows keeps handing
/// the same ones back, so they would reappear. We remember the ids the user got rid of and leave them out
/// until Windows drops them for good. `present` are the ids it lists now.
fn still_gone(gone: &mut HashSet<u32>, present: &[u32]) {
    // Once Windows forgets one, so do we, so a later notification may reuse its id.
    gone.retain(|id| present.contains(id));
}

/// A check, never a prompt. Missing, denied and unavailable are all a closed source.
pub fn permitted() -> bool {
    UserNotificationListener::Current().and_then(|l| l.GetAccessStatus()).is_ok_and(|s| s == UserNotificationListenerAccessStatus::Allowed)
}

#[derive(Default)]
struct Session {
    last: Vec<Note>,
    late: Option<Instant>,
    asks: Asks<(Stamp, Option<Stamp>)>,
    seen: Option<HashSet<u32>>,
    gone: HashSet<u32>,
    looks: Looks<(Stamp, Option<Stamp>)>,
}

impl Session {
    fn poll(&mut self, l: &UserNotificationListener, cmd: Option<Cmd>) -> Option<Event> {
        let Self { last, late, asks, seen, gone, looks } = self;
        match cmd {
            Some(Cmd::Remove(id)) => {
                let _ = l.RemoveNotification(id);
                gone.insert(id);
                looks.again();
            }
            Some(Cmd::Clear) => {
                for n in last.iter() {
                    let _ = l.RemoveNotification(n.id);
                    gone.insert(n.id);
                }
                looks.again();
            }
            Some(Cmd::Look) => looks.again(),
            None => {}
            Some(Cmd::Stop) => return None,
        }
        if !looks.due(stamp()) {
            return None;
        }
        let (ids, now): (Vec<u32>, Vec<Note>) = match read(last) {
            Some(v) => {
                *late = None;
                (v.iter().map(|n| n.id).collect(), v)
            }
            // Windows may be busy with it.
            None if late.get_or_insert_with(Instant::now).elapsed() < 5 * TURN => {
                looks.again();
                return None;
            }
            None => {
                let mark = stamp();
                if asks.due(mark, Instant::now()) {
                    let list = l.GetNotificationsAsync(NotificationKinds::Toast).and_then(|a| a.join());
                    asks.asked(Instant::now(), list.is_ok());
                    // To see how it was left.
                    looks.again();
                    let Ok(list) = list else { return None };
                    ((&list).into_iter().filter_map(|n| n.Id().ok()).collect(), list.into_iter().filter_map(|n| ask(&n).ok()).collect())
                } else if seen.is_some() {
                    if !asks.knows(&mark) {
                        looks.again();
                    }
                    // Still the same, except for what the user got rid of.
                    (last.iter().map(|n| n.id).chain(gone.iter().copied()).collect(), last.clone())
                } else {
                    looks.again();
                    return None;
                }
            }
        };
        self.reconcile(&ids, now)
    }

    fn reconcile(&mut self, present: &[u32], mut now: Vec<Note>) -> Option<Event> {
        let Self { last, seen, gone, .. } = self;
        still_gone(gone, present);
        now.retain(|n| !n.title.is_empty() || !n.body.is_empty());
        // Leave out the ones the user got rid of, so a closed panel stays cleared.
        now.retain(|n| !gone.contains(&n.id));
        now.sort_by_key(|n| std::cmp::Reverse((n.at, n.id)));
        let ids: HashSet<u32> = now.iter().map(|n| n.id).collect();
        // What was there before we started is not news.
        let new = seen.as_ref().map_or(vec![], |s| ids.difference(s).copied().collect());
        let first = seen.is_none();
        *seen = Some(ids);
        if first || now != *last {
            last.clone_from(&now);
            Some(Event::All(now, new))
        } else {
            None
        }
    }
}

pub fn start(post: Post<Event>) -> Sender<Cmd> {
    start_while(post, || true)
}

/// Owned by the UI. Simply starting/restarting a worker never prompts. Disabling the source cancels a pending request.
#[derive(Default)]
pub struct PermissionPrompt(Option<windows_future::IAsyncOperation<UserNotificationListenerAccessStatus>>);
impl PermissionPrompt {
    /// Only call as the result of the person turning on a notification feature. Must run on the UI thread.
    pub fn ask(&mut self) {
        if self.0.as_ref().is_some_and(|p| p.Status().ok() == Some(windows_future::AsyncStatus::Started)) {
            return;
        }
        self.0 = (|| {
            let l = UserNotificationListener::Current().ok()?;
            if l.GetAccessStatus().ok()? != UserNotificationListenerAccessStatus::Unspecified {
                return None;
            }
            l.RequestAccessAsync().ok()
        })();
    }
    pub fn cancel(&mut self) {
        if let Some(p) = self.0.take().filter(|p| p.Status().ok() == Some(windows_future::AsyncStatus::Started)) {
            let _ = p.Cancel();
        }
    }
}
impl Drop for PermissionPrompt {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub fn start_while(post: Post<Event>, wanted: impl Fn() -> bool + Send + 'static) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let _ = tx.send(Cmd::Look);
    crate::util::thread("notifications", move || {
        if !wanted() {
            return;
        }
        let Ok(l) = UserNotificationListener::Current() else { return post(Event::Denied) };
        let mut source = Granted::<Session>::default();
        loop {
            let cmd = match rx.recv_timeout(TURN) {
                Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => None,
                Ok(c) => Some(c),
            };
            if !wanted() {
                break;
            }
            let allowed = || wanted() && l.GetAccessStatus().is_ok_and(|s| s == UserNotificationListenerAccessStatus::Allowed);
            match source.observe(allowed, |state| state.poll(&l, cmd)) {
                Observation::New(event) => post(event),
                Observation::Denied => post(Event::Denied),
                Observation::Same => {}
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Notifications::*;

    /// Stands for a program that listens to clicks.
    #[implement(INotificationActivationCallback)]
    struct Ear(std::sync::mpsc::Sender<(String, String)>);
    impl INotificationActivationCallback_Impl for Ear_Impl {
        fn Activate(&self, app: &PCWSTR, words: &PCWSTR, _: *const NOTIFICATION_USER_INPUT_DATA, _: u32) -> Result<()> {
            let _ = unsafe { self.0.send((app.to_string()?, words.to_string()?)) };
            Ok(())
        }
    }
    #[implement(IClassFactory)]
    struct Door(INotificationActivationCallback);
    impl IClassFactory_Impl for Door_Impl {
        fn CreateInstance(&self, _: Ref<IUnknown>, iid: *const GUID, out: *mut *mut std::ffi::c_void) -> Result<()> {
            unsafe { self.0.query(iid, out).ok() }
        }
        fn LockServer(&self, _: BOOL) -> Result<()> {
            Ok(())
        }
    }
    #[test]
    fn native_snapshot_is_fresh_after_regrant_without_announcing_old_messages() {
        let note = |id: u32| Note {
            id,
            aumid: "Fixture.App".into(),
            title: format!("synthetic {id}"),
            app: "Fixture".into(),
            body: String::new(),
            at: 5,
            face: None,
            click: None,
            source: None,
            tray: None,
            asks: false,
        };
        let mut source = Granted::<Session>::default();
        let poll = |s: &mut Session, ids: &[u32]| s.reconcile(ids, ids.iter().copied().map(note).collect());
        let Observation::New(Event::All(_, news)) = source.observe(|| true, |s| poll(s, &[1])) else { panic!("first snapshot") };
        assert!(news.is_empty());
        let Observation::New(Event::All(_, news)) = source.observe(|| true, |s| poll(s, &[1, 2])) else { panic!("second snapshot") };
        assert_eq!(news, [2]);
        assert_eq!(source.observe(|| false, |_| -> Option<Event> { panic!("never inspect a denied source") }), Observation::Denied);
        let Observation::New(Event::All(now, news)) = source.observe(|| true, |s| poll(s, &[3, 4])) else { panic!("regranted snapshot") };
        assert_eq!(now.iter().map(|n| n.id).collect::<Vec<_>>(), [4, 3]);
        assert!(news.is_empty(), "notifications that arrived while switched off are not new");
    }

    #[test]
    fn the_program_hears_of_a_click() {
        let class = GUID::from_u128(0x3f0c1a52_7d6e_4b1c_9a57_52c1d90e6b11 ^ std::process::id() as u128);
        let (tx, rx) = channel();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            assert!(tell(&class, "Some.App", "a").is_err(), "nobody listens yet");
            let door: IClassFactory = Door(Ear(tx).into()).into();
            let open = CoRegisterClassObject(&class, &door, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE).unwrap();
            tell(&class, "Some.App", "action=open&chat=7").unwrap();
            // The same tagged toast goes only to an activator that identifies itself as Electron.
            let click = click_named("<toast><visual/></toast>", "fixture-42").unwrap();
            assert!(activation_words(&click, || false).is_none());
            let words = activation_words(&click, || true).unwrap();
            tell(&class, "Some.App", &words).unwrap();
            CoRevokeClassObject(open).unwrap();
        }
        assert_eq!(rx.try_recv().unwrap(), ("Some.App".to_string(), "action=open&chat=7".to_string()));
        assert_eq!(rx.try_recv().unwrap(), ("Some.App".to_string(), "type=click&tag=fixture-42".to_string()));
        assert!(rx.try_recv().is_err());
    }
    /// Never register even a synthetic sender on a developer's or user's normal test run.
    #[test]
    #[ignore = "explicit disposable GitHub-hosted Windows x64 fixture only"]
    fn owned_registered_electron_routes() {
        use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
        use windows::Win32::System::Registry::*;
        let is = |key: &str, expected: &str| std::env::var(key).as_deref() == Ok(expected);
        assert!(
            is("SMOOTH_OWNED_COM_FIXTURE", "1")
                && is("GITHUB_ACTIONS", "true")
                && is("RUNNER_ENVIRONMENT", "github-hosted")
                && is("GITHUB_SERVER_URL", "https://github.com")
                && is("GITHUB_REPOSITORY", "0401lucky/smooth")
                && is("RUNNER_OS", "Windows")
                && is("RUNNER_ARCH", "X64")
                && std::env::var_os("RUNNER_TEMP").is_some()
                && std::env::var_os("GH_TOKEN").is_none_or(|v| v.is_empty())
                && std::env::var_os("GITHUB_TOKEN").is_none_or(|v| v.is_empty()),
            "BLOCKED: this test must not register senders on an ordinary user's machine"
        );
        assert!(std::env::var("GITHUB_EVENT_NAME").is_ok_and(|s| matches!(s.as_str(), "pull_request" | "push" | "workflow_dispatch")));

        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        struct Key {
            parent: HKEY,
            key: HKEY,
            leaf: HSTRING,
        }
        impl Key {
            fn new(branch: &str, leaf: &str) -> Self {
                let leaf = HSTRING::from(leaf);
                let branch = HSTRING::from(branch);
                // A generated ID must have no entry in either root. Never change one that exists.
                let mut machine = HKEY::default();
                let path = HSTRING::from(format!(r"{branch}\{leaf}"));
                let status = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &path, None, KEY_READ, &mut machine) };
                if status.is_ok() {
                    let _ = unsafe { RegCloseKey(machine) };
                }
                assert_eq!(status, ERROR_FILE_NOT_FOUND, "unique machine registration not available");
                let mut parent = HKEY::default();
                unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &branch, None, KEY_READ | KEY_WRITE, &mut parent) }.ok().expect("existing registry parent");
                let (mut key, mut disposition) = (HKEY::default(), REG_CREATE_KEY_DISPOSITION::default());
                let created = unsafe { RegCreateKeyExW(parent, &leaf, None, PCWSTR::null(), REG_OPTION_VOLATILE, KEY_READ | KEY_SET_VALUE, None, &mut key, Some(&mut disposition)) };
                if !created.is_ok() || disposition != REG_CREATED_NEW_KEY {
                    if created.is_ok() {
                        let _ = unsafe { RegCloseKey(key) };
                    }
                    let _ = unsafe { RegCloseKey(parent) };
                    panic!("could not create a unique temporary fixture registration");
                }
                Self { parent, key, leaf }
            }
            fn text(&self, name: &str, value: &str) {
                let value: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
                unsafe { RegSetValueExW(self.key, &HSTRING::from(name), None, REG_SZ, Some(&value)) }.ok().unwrap();
            }
        }
        impl Drop for Key {
            fn drop(&mut self) {
                let closed = unsafe { RegCloseKey(self.key) };
                let gone = unsafe { RegDeleteKeyW(self.parent, &self.leaf) };
                let mut check = HKEY::default();
                let absent = unsafe { RegOpenKeyExW(self.parent, &self.leaf, None, KEY_READ, &mut check) };
                if absent.is_ok() {
                    let _ = unsafe { RegCloseKey(check) };
                }
                let done = unsafe { RegCloseKey(self.parent) };
                if !std::thread::panicking() {
                    assert!(closed.is_ok() && gone.is_ok() && absent == ERROR_FILE_NOT_FOUND && done.is_ok(), "owned registration cleanup failed");
                }
            }
        }
        struct Factory(u32);
        impl Drop for Factory {
            fn drop(&mut self) {
                let result = unsafe { CoRevokeClassObject(self.0) };
                if !std::thread::panicking() {
                    result.unwrap();
                }
            }
        }
        struct SenderFixture {
            id: String,
            class: GUID,
            registration: Option<Factory>,
            received: std::sync::mpsc::Receiver<(String, String)>,
            _class_key: Key,
            _app_key: Key,
        }
        impl SenderFixture {
            fn new(electron: bool, registered: bool) -> Self {
                let class = unsafe { CoCreateGuid() }.unwrap();
                let id = format!("SmoothFixture.{:032x}", unsafe { CoCreateGuid() }.unwrap().to_u128());
                let clsid = format!("{{{class:?}}}");
                let class_key = Key::new(r"Software\Classes\CLSID", &clsid);
                class_key.text("", if electron { "Electron Notification Activator" } else { "Synthetic Other Activator" });
                let app_key = Key::new(r"Software\Classes\AppUserModelId", &id);
                app_key.text("CustomActivator", &clsid);
                let (tx, received) = channel();
                let registration = registered.then(|| {
                    let door: IClassFactory = Door(Ear(tx).into()).into();
                    Factory(unsafe { CoRegisterClassObject(&class, &door, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE) }.unwrap())
                });
                Self { id, class, registration, received, _class_key: class_key, _app_key: app_key }
            }
            fn expect(&self, words: &str) {
                assert_eq!(self.received.recv_timeout(Duration::from_secs(2)).unwrap(), (self.id.clone(), words.into()));
            }
            fn none(&self) {
                assert!(self.received.try_recv().is_err(), "a sender received a duplicate or another sender's callback");
            }
        }

        // COM and two entirely synthetic registered senders. No toast, DB, listener, user data, or permission APIs.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        let _apartment = Apartment;
        let left = SenderFixture::new(true, true);
        let right = SenderFixture::new(true, true);
        let other = SenderFixture::new(false, true);
        // Unknown activation target: the fixture owns its registry entries but has no registered COM class.
        // We deliberately avoid an unknown real app / global shortcut scan.
        let unknown = SenderFixture::new(true, false);
        assert!(unknown.registration.is_none());
        for sender in [&left, &right, &other, &unknown] {
            assert_eq!(crate::apps::listener(&sender.id), Some(sender.class));
        }
        let named = |tag| click_named("<toast><visual/></toast>", tag).unwrap();
        for (sender, tag) in [(&left, "shared"), (&left, "second"), (&right, "shared"), (&right, "distinct")] {
            assert!(clicked(&sender.id, &named(tag)), "production routing failed");
            sender.expect(&format!("type=click&tag={tag}"));
            for room in [&left, &right, &other, &unknown] {
                room.none();
            }
        }
        assert!(!clicked(&other.id, &named("shared")), "an ordinary activator does not use the Electron tag protocol");
        assert!(!clicked(&unknown.id, &named("shared")), "a missing activator cannot receive a click");
        assert!(!clicked(&left.id, &Click::Named("invalid&tag".into())), "malformed tags cannot be sent to the activator");
        // Explicit (non-Electron) application-supplied arguments still work.
        assert!(clicked(&other.id, &Click::Tell("action=open&chat=fixture".into())));
        other.expect("action=open&chat=fixture");
        for room in [&left, &right, &other, &unknown] {
            room.none();
        }
        println!("PASS: production registered AUMID/CLSID lookup, Electron identification, four targeted synthetic callbacks for two senders (including same tag), missing/non-Electron rejection, explicit arguments. No notifications were read.");
    }

    #[test]
    fn only_current_toasts_are_read() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        assert!(notes(&db, 0, 0, &[]).is_none(), "a list that looks different is not an empty one");
        for sql in [
            c"CREATE TEMP TABLE NotificationHandler (RecordId, PrimaryId)",
            c"CREATE TEMP TABLE Notification (Id, HandlerId, Type, Payload, ExpiryTime, ArrivalTime, ExpiresOnReboot, BootId, \"Group\", Tag)",
            c"INSERT INTO NotificationHandler VALUES (1, 'Some.App')",
            c"INSERT INTO Notification SELECT column1, 1, column2, '<toast><visual><binding><text>Hi</text><text>there</text></binding></visual></toast>', (column3 + 11644473600) * 10000000, (900 + 11644473600) * 10000000, column4, column5 * 10000000, NULL, NULL
              FROM (VALUES (1, 'toast', 1001, 0, 100), (2, 'toast', 1000, 0, 500), (3, 'toast', -11644473600, 1, 500), (4, 'toast', NULL, 'TRUE', 0), (5, 'badge', 1001, 0, 500),
                            (6, 'toast', NULL, 1, 100), (7, 'toast', NULL, 'TRUE', 100), (8, 'toast', NULL, 1, 450))",
        ] {
            db.rows(sql, 0).unwrap();
        }
        let known = Note { id: 9, app: "Some app".into(), aumid: "Some.App".into(), title: String::new(), body: String::new(), at: 0, face: None, click: None, source: None, tray: None, asks: false };
        let all = notes(&db, 1000, 500 * SECOND, std::slice::from_ref(&known)).unwrap();
        assert_eq!(all.iter().map(|n| n.id).collect::<Vec<_>>(), [1, 3, 4, 8], "2 has run out, 5 is no toast, 6 and 7 are from before the restart");
        assert_eq!(all[0], Note { id: 1, title: "Hi".into(), body: "there".into(), at: 900, ..known });
        for sql in [
            c"CREATE TEMP TABLE NotificationData (NotificationId, Key, Value)",
            c"INSERT INTO NotificationData VALUES (1, 'who', 'Jan'), (3, 'who', 'Ola')",
            c"UPDATE Notification SET Payload = replace(Payload, 'Hi', '{who}')",
        ] {
            db.rows(sql, 0).unwrap();
        }
        let all = notes(&db, 1000, 500 * SECOND, &[]).unwrap();
        assert_eq!(all.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["Jan", "Ola", "{who}", "{who}"]);
    }

    #[test]
    fn cleared_notifications_stay_gone_until_windows_drops_them() {
        // The user cleared while 1, 2 and 3 were listed.
        let mut gone = HashSet::from([1, 2, 3]);
        // Windows keeps handing the same ones back: still left out, so the reopened panel is empty.
        still_gone(&mut gone, &[3, 2, 1]);
        assert_eq!(gone, HashSet::from([1, 2, 3]));
        // Windows finally drops 2: forgotten, the other two stay out.
        still_gone(&mut gone, &[1, 3]);
        assert_eq!(gone, HashSet::from([1, 3]));
        // A genuinely new notification is not held back.
        still_gone(&mut gone, &[1, 3, 4]);
        assert!(!gone.contains(&4));
        // Once they all leave, nothing is remembered and an id may be reused.
        still_gone(&mut gone, &[]);
        assert!(gone.is_empty());
    }

    #[test]
    fn one_removed_notification_does_not_come_back() {
        // The user dismissed 7 while 7 and 8 were listed.
        let mut gone = HashSet::from([7]);
        still_gone(&mut gone, &[7, 8]);
        assert!(gone.contains(&7), "held back while Windows still lists it");
        still_gone(&mut gone, &[8]);
        assert!(gone.is_empty(), "forgotten once Windows drops it");
    }
}
