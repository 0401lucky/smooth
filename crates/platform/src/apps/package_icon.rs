//! Prefer the exact packaged application's unplated taskbar artwork over an Explorer tile.
//! No package enumeration, external paths, colour-keying, or custom app-name rules.
use crate::image::{self, Pixels};
use crate::util::take;
use smooth_core::app_icon::{packaged_id, TaskbarArt};
use std::fs::File;
use std::io::Read;
use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use windows::core::*;
use windows::ApplicationModel::AppInfo;
use windows::Win32::Foundation::{CO_E_NOTINITIALIZED, HANDLE};
use windows::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, VOLUME_NAME_DOS};
use windows::Win32::Storage::Packaging::Appx::{AppxFactory, IAppxFactory};
use windows::Win32::System::Com::{CoCreateInstance, CoGetApartmentType, APTTYPEQUALIFIER_NONE, APTTYPE_CURRENT, APTTYPE_MAINSTA, APTTYPE_MTA, APTTYPE_STA, CLSCTX_INPROC_SERVER};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED, RO_INIT_SINGLETHREADED};
use windows::Win32::UI::Shell::SHCreateMemStream;

const MAX_BYTES: u64 = 1024 * 1024;

/// The pictures workers already use COM's MTA, while the renderer uses the STA. Match either
/// existing apartment and balance every successful initialization (including S_FALSE). Do not
/// change the apartment or initialize WinRT for ordinary Windows executables.
struct Runtime(std::marker::PhantomData<*mut ()>);
impl Runtime {
    fn for_thread() -> Option<Self> {
        let (mut apt, mut qualifier) = (APTTYPE_CURRENT, APTTYPEQUALIFIER_NONE);
        let mode = match unsafe { CoGetApartmentType(&mut apt, &mut qualifier) } {
            Ok(()) if apt == APTTYPE_STA || apt == APTTYPE_MAINSTA => RO_INIT_SINGLETHREADED,
            Ok(()) if apt == APTTYPE_MTA => RO_INIT_MULTITHREADED,
            Err(e) if e.code() == CO_E_NOTINITIALIZED => RO_INIT_MULTITHREADED,
            _ => return None,
        };
        unsafe { RoInitialize(mode) }.ok()?;
        Some(Self(std::marker::PhantomData))
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

pub(super) fn load(id: &str, px: u32, dark: bool) -> Option<Pixels> {
    if !packaged_id(id) {
        return None;
    }
    let _runtime = Runtime::for_thread()?;
    let info = AppInfo::GetFromAppUserModelId(&HSTRING::from(id)).ok()?;
    if info.AppUserModelId().ok()? != id {
        return None;
    }
    let installed = info.Package().ok()?.InstalledPath().ok()?.to_os_string();
    from_package(Path::new(&installed), id, px, dark)
}

fn disk_path(path: &Path) -> bool {
    matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))) && path.is_absolute()
}

/// Resolve inside an OS-registered package only. A malformed, inaccessible, large, or indirect
/// resource is not an error for the user: Explorer can still choose its normal icon.
fn read_bounded(root: &Path, file: &Path) -> Option<Vec<u8>> {
    // Check the actual opened file, not just a path resolved before it was opened.
    if file.symlink_metadata().ok()?.file_type().is_symlink() {
        return None;
    }
    let f = File::open(file).ok()?;
    let handle = HANDLE(f.as_raw_handle());
    let final_name = unsafe {
        let n = GetFinalPathNameByHandleW(handle, &mut [], VOLUME_NAME_DOS);
        if !(1..=32768).contains(&n) {
            return None;
        }
        let mut name = vec![0; n as usize];
        let used = GetFinalPathNameByHandleW(handle, &mut name, VOLUME_NAME_DOS) as usize;
        if used == 0 || used >= name.len() {
            return None;
        }
        PathBuf::from(std::ffi::OsString::from_wide(&name[..used]))
    };
    if !final_name.starts_with(root) {
        return None;
    }
    let m = f.metadata().ok()?;
    if !m.is_file() || m.len() == 0 || m.len() > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(m.len() as usize);
    f.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_BYTES).then_some(bytes)
}

fn logo_for_id(manifest: &[u8], id: &str) -> Option<String> {
    unsafe {
        let stream = SHCreateMemStream(Some(manifest))?;
        let factory: IAppxFactory = CoCreateInstance(&AppxFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let apps = factory.CreateManifestReader(&stream).ok()?.GetApplications().ok()?;
        for _ in 0..100 {
            if !apps.GetHasCurrent().ok()?.as_bool() {
                break;
            }
            let app = apps.GetCurrent().ok()?;
            if take(app.GetAppUserModelId().ok()?) == id {
                return Some(take(app.GetStringValue(w!("Square44x44Logo")).ok()?));
            }
            if !apps.MoveNext().ok()?.as_bool() {
                break;
            }
        }
        None
    }
}

fn asset_path(logo: &str) -> Option<&Path> {
    // Reject non-file resource references, device/drive/UNC paths, traversal and alternate streams.
    let path = Path::new(logo);
    if logo.len() > 1024
        || logo.chars().any(|c| c.is_control() || r#"<>:"|?*%"#.contains(c))
        || !logo.split(['/', '\\']).all(|p| !p.is_empty() && !p.ends_with([' ', '.']))
        || !path.components().all(|p| matches!(p, Component::Normal(_)))
        || !path.extension()?.eq_ignore_ascii_case("png")
    {
        return None;
    }
    Some(path)
}

fn from_package(root: &Path, id: &str, px: u32, dark: bool) -> Option<Pixels> {
    if !disk_path(root) || !packaged_id(id) || !(1..=256).contains(&px) {
        return None;
    }
    let root = root.canonicalize().ok()?;
    if !disk_path(&root) {
        return None;
    }
    let manifest = read_bounded(&root, &root.join("AppxManifest.xml"))?;
    let logo = logo_for_id(&manifest, id)?;
    let base = asset_path(&logo)?;
    let mut dir = root.clone();
    for part in base.parent()?.components() {
        dir.push(part);
        let kind = dir.symlink_metadata().ok()?.file_type();
        if !kind.is_dir() || kind.is_symlink() {
            return None;
        }
    }
    let stem = base.file_stem()?.to_str()?;
    // At most one existing file per form and two forms (light only), even for corrupt assets.
    // Try a readable standard if light art is missing or unusable; leave the rest to Explorer.
    // Some newer packages use only scale-qualified names. Inspect one bounded directory
    // inside this same registered app, only after its standard taskbar filenames did not match.
    let inventory = std::cell::OnceCell::<Option<Vec<String>>>::new();
    TaskbarArt::for_theme(dark).iter().find_map(|&form| {
        let file = form.names(stem, px).map(|name| dir.join(name)).find(|p| p.symlink_metadata().is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())).or_else(|| {
            let names = inventory
                .get_or_init(|| {
                    const MAX_ENTRIES: usize = 512;
                    let mut names = Vec::new();
                    for (n, e) in dir.read_dir().ok()?.enumerate() {
                        if n == MAX_ENTRIES {
                            return None;
                        }
                        let Ok(e) = e else { continue };
                        if e.file_type().is_ok_and(|t| t.is_file() && !t.is_symlink()) {
                            if let Ok(name) = e.file_name().into_string() {
                                names.push(name);
                            }
                        }
                    }
                    names.sort();
                    Some(names)
                })
                .as_ref()?;
            let candidates = names.iter().map(String::as_str).filter(|n| form != TaskbarArt::StandardOnLight || !n.to_ascii_lowercase().contains("theme-"));
            super::unplated(candidates, stem, px, form == TaskbarArt::Light).map(|name| dir.join(name))
        })?;
        let bytes = read_bounded(&root, &file)?;
        let p = decode_png(&bytes, px)?;
        form.accepts(p.bgra.as_chunks::<4>().0).then_some(p)
    })
}

fn decode_png(bytes: &[u8], px: u32) -> Option<Pixels> {
    // An icon needs very little. Reject oversized image dimensions before invoking a decoder.
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || ![16, 20].into_iter().all(|i| bytes.get(i..i + 4).and_then(|s| s.try_into().ok()).is_some_and(|n| (1..=1024).contains(&u32::from_be_bytes(n))))
    {
        return None;
    }
    image::decode(bytes, px).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_runtime_preserves_com_workers_and_the_renderer_apartment() {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED};
        for mode in [COINIT_MULTITHREADED, COINIT_APARTMENTTHREADED] {
            std::thread::spawn(move || {
                unsafe { CoInitializeEx(None, mode) }.ok().unwrap();
                let apartment = || {
                    let (mut apt, mut qualifier) = (APTTYPE_CURRENT, APTTYPEQUALIFIER_NONE);
                    unsafe { CoGetApartmentType(&mut apt, &mut qualifier) }.unwrap();
                    apt
                };
                let before = apartment();
                {
                    let _outer = Runtime::for_thread().unwrap();
                    let _inner = Runtime::for_thread().unwrap();
                    assert_eq!(apartment(), before);
                }
                assert_eq!(apartment(), before);
                unsafe { CoUninitialize() };
            })
            .join()
            .unwrap();
        }
    }

    #[test]
    fn only_a_relative_literal_png_from_the_package_may_select_assets() {
        assert!(asset_path(r"Images\Desktop.App.png").is_some());
        for bad in [r"..\Other.png", r"Assets\..\Other.png", r"\Root.png", r"\\server\x.png", r"C:drive.png", "file://a/b.png", "ms-resource:Assets", "alt:stream.png", "Assets/*.png", "Logo.ico"] {
            assert!(asset_path(bad).is_none(), "{bad}");
        }
    }
}

#[cfg(test)]
#[path = "package_icon_review_tests.rs"]
mod review_tests;
