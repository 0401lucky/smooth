//! End-to-end manifest-to-pixels controls. No package is registered; all artwork is synthetic.
use super::from_package;
use crate::image::{save_png, Pixels};
use std::{
    fs,
    path::PathBuf,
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

struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0); // Only our own newly created fixture.
        unsafe { CoUninitialize() };
    }
}

#[test]
fn package_identity_theme_and_publisher_art_survive_native_roundtrip() {
    let root = std::env::temp_dir().join(format!("smooth-package-review-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir(&root).unwrap();
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
    let clean = Cleanup(root);
    let root = &clean.0;
    fs::write(root.join("AppxManifest.xml"), MANIFEST).unwrap();
    let family = unsafe {
        let f: IAppxFactory = CoCreateInstance(&AppxFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let s = SHCreateMemStream(Some(MANIFEST.as_bytes())).unwrap();
        crate::util::take(f.CreateManifestReader(&s).unwrap().GetPackageId().unwrap().GetPackageFamilyName().unwrap())
    };
    let art = root.join("Art");
    fs::create_dir(&art).unwrap();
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
