//! Native icon controls. Synthetic fixtures never register or install packages.
//! Ignored probes use pre-existing registrations or hash-pinned public package samples.
use super::from_package;
use crate::image::{save_png, Pixels};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::{
    Storage::Packaging::Appx::{AppxFactory, IAppxFactory},
    System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
    UI::Shell::SHCreateMemStream,
};

const MANIFEST: &str = r##"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" IgnorableNamespaces="uap">
  <Identity Name="Smooth.Fixture" Publisher="CN=Smooth Fixture" Version="1.0.0.0" ProcessorArchitecture="x64"/>
  <Properties><DisplayName>Fixture</DisplayName><PublisherDisplayName>Fixture</PublisherDisplayName><Logo>Art\Store.png</Logo></Properties>
  <Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.19041.0" MaxVersionTested="10.0.19045.0"/></Dependencies>
  <Resources><Resource Language="en-us"/></Resources>
  <Applications>
    <Application Id="First" Executable="One.exe" EntryPoint="Example.AppOne"><uap:VisualElements DisplayName="Fixture" Description="One" BackgroundColor="#0099ff" Square44x44Logo="Art\First.png" Square150x150Logo="Art\Wide.png"/></Application>
    <Application Id="Second" Executable="Two.exe" EntryPoint="Example.AppTwo"><uap:VisualElements DisplayName="Fixture" Description="Two" BackgroundColor="#0099ff" Square44x44Logo="Art\Second.png" Square150x150Logo="Art\Wide.png"/></Application>
  </Applications>
</Package>"##;

struct FixtureDir(PathBuf);
impl FixtureDir {
    fn at(timestamp: u128) -> Self {
        // Windows may return the same wall-clock timestamp to concurrent test
        // threads. The counter also makes directories unique within a process.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("smooth-package-review-{}-{timestamp}-{serial}", std::process::id()));
        // No guard exists until create_dir succeeds. Never clean up an existing
        // directory (e.g. a stale fixture with a reused PID).
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn native_fixture_directories_are_unique_even_with_one_clock_tick() {
    const COUNT: usize = 8;
    let workers = std::sync::Barrier::new(COUNT);
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    // With every directory kept alive until all workers join, the old
    // PID+timestamp name deterministically fails with ERROR_ALREADY_EXISTS.
    let roots = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..COUNT)
            .map(|_| {
                scope.spawn(|| {
                    workers.wait();
                    FixtureDir::at(timestamp)
                })
            })
            .collect();
        handles.into_iter().map(|worker| worker.join().unwrap()).collect::<Vec<_>>()
    });
    let paths: std::collections::HashSet<_> = roots.iter().map(|root| root.0.clone()).collect();
    assert_eq!(paths.len(), COUNT);
    assert!(paths.iter().all(|path| path.is_dir()));
    drop(roots);
    assert!(paths.iter().all(|path| !path.exists()));
}

struct Cleanup {
    root: FixtureDir,
    // COM initialization and uninitialization must be on the same test thread.
    _thread: std::marker::PhantomData<*mut ()>,
}
impl Drop for Cleanup {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn native_fixture() -> (Cleanup, String) {
    let root = FixtureDir::at(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos());
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
    let clean = Cleanup { root, _thread: std::marker::PhantomData };
    let root = &clean.root.0;
    fs::write(root.join("AppxManifest.xml"), MANIFEST).unwrap();
    let family = unsafe {
        let f: IAppxFactory = CoCreateInstance(&AppxFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let s = SHCreateMemStream(Some(MANIFEST.as_bytes())).unwrap();
        crate::util::take(f.CreateManifestReader(&s).unwrap().GetPackageId().unwrap().GetPackageFamilyName().unwrap())
    };
    fs::create_dir(root.join("Art")).unwrap();
    (clean, family)
}

#[test]
fn package_identity_theme_and_publisher_art_survive_native_roundtrip() {
    let (clean, family) = native_fixture();
    let root = &clean.root.0;
    let art = root.join("Art");
    let square = |pixel: [u8; 4]| Pixels { w: 32, h: 32, bgra: pixel.repeat(32 * 32) };
    let mut cross = square([0, 0, 0, 0]);
    for i in 0..32 {
        for p in [16 * 32 + i, i * 32 + 16] {
            cross.bgra[4 * p..4 * p + 4].copy_from_slice(&[10, 80, 180, 255]);
        }
    }
    let light = square([100, 25, 175, 255]);
    let second = square([8, 26, 43, 255]);
    for (name, pic) in [
        ("First.targetsize-32_altform-unplated.png", &cross),
        ("First.altform-lightunplated_targetsize-32.png", &light),
        ("Second.targetsize-32_altform-unplated.png", &second),
        ("First.targetsize-32.png", &second),                 // Not an unplated variant.
        ("Wide.targetsize-32_altform-unplated.png", &second), // Not the declared app-list logo.
    ] {
        save_png(&art.join(name), pic).unwrap();
    }
    let first = format!("{family}!First");
    let other = format!("{family}!Second");
    assert_eq!(from_package(root, &first, 32, true), Some(cross));
    assert_eq!(from_package(root, &first, 32, false), Some(light)); // Opaque on purpose.
    assert_eq!(from_package(root, &other, 32, true), Some(second)); // Same display name, different app.
    assert!(from_package(root, &format!("{family}!Absent"), 32, true).is_none());
    assert!(from_package(root, &format!("{family}!first"), 32, true).is_none()); // Do not fold the application ID.
    assert!(from_package(root, "Unrelated.Family_0000000000000!First", 32, true).is_none());
    fs::remove_file(art.join("First.targetsize-32_altform-unplated.png")).unwrap();
    fs::remove_file(art.join("First.altform-lightunplated_targetsize-32.png")).unwrap();
    assert!(from_package(root, &first, 32, true).is_none(), "no sibling app, wrong logo or plated file may stand in");
}

// A publisher may supply only ordinary unplated artwork (as Terminal does), not
// a separate light copy. Check the result, not a guessed colour to remove.
#[test]
fn normal_light_uses_visible_unplated_ink_without_repainting_or_trimming() {
    let (clean, family) = native_fixture();
    let root = &clean.root.0;
    let first = format!("{family}!First");
    let art = root.join("Art");
    let generic = art.join("First.targetsize-32_altform-unplated.png");
    let glyph = |bgra: [u8; 4]| {
        let mut p = Pixels { w: 32, h: 32, bgra: vec![0; 32 * 32 * 4] };
        for y in 6..25 {
            for x in 2..29 {
                let i = 4 * (y * 32 + x);
                p.bgra[i..i + 4].copy_from_slice(&bgra);
            }
        }
        p
    };
    let ink = glyph([78, 47, 13, 255]);
    save_png(&generic, &ink).unwrap();
    assert_eq!(from_package(root, &first, 32, false), Some(ink.clone()));
    assert_eq!(from_package(root, &first, 32, true), Some(ink.clone()));

    // Authored light wins even when a generic exact-size candidate exists; the
    // publisher's explicitly light asset isn't subject to the fallback ink gate.
    let explicit = art.join("First.altform-lightunplated_targetsize-48.png");
    save_png(&explicit, &Pixels { w: 48, h: 48, bgra: [255u8; 4].repeat(48 * 48) }).unwrap();
    assert_eq!(from_package(root, &first, 32, false), Some(Pixels { w: 32, h: 32, bgra: vec![255; 32 * 32 * 4] }));
    assert_eq!(from_package(root, &first, 32, true), Some(ink));
    fs::remove_file(explicit).unwrap();

    // No alternate-contrast, plain tile or sibling application's file may be
    // substituted, even if it would be perfectly visible against a light bar.
    for decoy in ["First.targetsize-32_altform-unplated_contrast-black.png", "First.targetsize-32.png", "Second.targetsize-32_altform-lightunplated.png"] {
        save_png(&art.join(decoy), &glyph([0, 0, 0, 255])).unwrap();
    }
    for weak in [glyph([255; 4]), glyph([0, 0, 0, 3])] {
        fs::remove_file(&generic).unwrap();
        save_png(&generic, &weak).unwrap();
        assert!(from_package(root, &first, 32, false).is_none(), "invisible generic ink must defer to the shell");
        assert_eq!(from_package(root, &first, 32, true), Some(weak), "the light-only fallback must not change dark selection");
    }
    fs::remove_file(generic).unwrap();
    assert!(from_package(root, &first, 32, false).is_none());
}

// Reading cmd.exe's icon never launches a process. It is a Win32/Explorer
// control, not a substitute for a positive test of registered Windows Terminal.
#[test]
fn ordinary_command_prompt_file_keeps_its_shell_pixels_in_both_themes() {
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0; 32768];
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    assert!((1..buf.len()).contains(&n));
    let exe = PathBuf::from(String::from_utf16(&buf[..n]).unwrap()).join("cmd.exe");
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    crate::util::thread("pictures", move || {
        let id = exe.to_str().unwrap();
        let icon = |theme| crate::apps::icon_with_theme(id, 32, theme);
        tx.send((icon(None), icon(Some(false)), icon(Some(true)))).unwrap();
    });
    let (shell, light, dark) = rx.recv_timeout(std::time::Duration::from_secs(20)).expect("cmd.exe icon worker failed to return");
    assert!(shell.is_some(), "the unlaunched Windows command prompt control must have shell pixels");
    assert_eq!(light, shell);
    assert_eq!(dark, shell);
}

// The oracle is selected by a read-only probe of known Microsoft packages on a disposable
// runner. Go through the same worker thread and registered-AUMID API the dock uses; the
// synthetic fixture above deliberately exercises only the manifest-to-pixels portion.
#[test]
#[ignore = "requires an OS-registered Microsoft app and its known exact-size unplated artwork"]
fn hosted_registered_package_matches_its_publisher_art() {
    let var = |name| std::env::var(name).unwrap();
    let id = var("SMOOTH_PROBE_APP");
    let png = var("SMOOTH_PROBE_ART");
    let px = var("SMOOTH_PROBE_SIZE").parse::<u32>().unwrap();
    let dark = var("SMOOTH_PROBE_DARK").parse::<bool>().unwrap();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    crate::util::thread("pictures", move || {
        let expected = crate::image::load(&png, px).expect("WIC cannot read the independently selected package asset");
        let registered = super::load(&id, px, dark);
        let dock = crate::apps::icon_with_theme(&id, px as i32, Some(dark));
        tx.send((registered, dock, expected)).unwrap();
    });
    let (registered, dock, expected) = rx.recv_timeout(std::time::Duration::from_secs(20)).expect("package worker failed to return");
    assert_eq!(registered.as_ref(), Some(&expected), "the OS registration must resolve the exact publisher artwork, not fall through to the Shell");
    assert_eq!(dock.as_ref(), Some(&expected), "the path used by the dock must retain all of its pixels");
}

// Opt-in: see .github/tests/terminal_release_art.py. These are *unregistered*
// publisher packages; this probes the native manifest-to-pixels part, not WinRT registration.
#[test]
#[ignore = "requires the audited public Terminal manifest and app-list assets in an isolated temp directory"]
fn pinned_terminal_release_matches_its_publisher_art_in_both_themes() {
    let root = PathBuf::from(std::env::var_os("SMOOTH_TERMINAL_SAMPLE").expect("use terminal_release_art.py"));
    let _runtime = super::Runtime::for_thread().expect("cannot initialize native image/manifest readers");
    let id = "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App";
    for (requested, source) in [(32, 32), (44, 48), (64, 64)] {
        let png = root.join(format!("Images/Square44x44Logo.targetsize-{source}_altform-unplated.png"));
        let expected = crate::image::load(png.to_str().unwrap(), requested).expect("independent publisher PNG");
        for dark in [true, false] {
            assert_eq!(from_package(&root, id, requested, dark).as_ref(), Some(&expected), "native publisher pixels: request={requested}, source={source}, dark={dark}");
        }
    }
}
