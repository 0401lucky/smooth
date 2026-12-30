//! What was copied is sealed on the disk, with the key Windows keeps for this user.
use crate::util::data_dir;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

/// In front of everything sealed. Whatever comes without it is read as it is.
const MARK: &[u8] = b"Smooth sealed 1\n";

/// Not in a folder somebody chose: that may be on a stick, and another computer does not have the key.
pub fn seal(plain: Vec<u8>) -> Result<Vec<u8>> {
    seal_using(plain, std::env::var_os("SMOOTH_HOME").is_some(), |b| crypt(b, true))
}
fn seal_using(plain: Vec<u8>, portable: bool, protect: impl FnOnce(&[u8]) -> Option<Vec<u8>>) -> Result<Vec<u8>> {
    if portable {
        return Ok(plain);
    }
    // A DPAPI failure in the ordinary user data directory must not put private clipboard
    // contents on disk as plaintext, nor replace an already readable older snapshot.
    protect(&plain).map(|s| [MARK, &s].concat()).ok_or_else(|| Error::other("Could not protect clipboard data"))
}
/// An error if it was sealed by another user, or on another computer.
pub fn unseal(b: Vec<u8>) -> Result<Vec<u8>> {
    match b.strip_prefix(MARK) {
        Some(s) => crypt(s, false).ok_or(Error::from(ErrorKind::InvalidData)),
        None => Ok(b),
    }
}
fn crypt(b: &[u8], seal: bool) -> Option<Vec<u8>> {
    unsafe {
        let from = CRYPT_INTEGER_BLOB { cbData: b.len().try_into().ok()?, pbData: b.as_ptr() as _ };
        let mut to = CRYPT_INTEGER_BLOB::default();
        if seal { CryptProtectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to) } else { CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to) }
            .ok()?;
        let out = if to.cbData == 0 { vec![] } else { std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec() };
        LocalFree(Some(HLOCAL(to.pbData as _)));
        Some(out)
    }
}

pub fn read(path: impl AsRef<Path>) -> Result<Vec<u8>> {
    unseal(std::fs::read(path)?)
}
/// Is this one of the pictures that were copied?
pub fn ours(path: &str) -> bool {
    owned_picture(Path::new(path), &data_dir().join("stash")).is_some()
}
fn owned_picture(path: &Path, stash: &Path) -> Option<PathBuf> {
    if !path.starts_with(stash) || path.extension().is_none_or(|ext| !ext.eq_ignore_ascii_case("png")) {
        return None;
    }
    let actual = path.canonicalize().ok()?;
    let stash = stash.canonicalize().ok()?;
    // A clipboard file may contain '..' or be inside a directory junction. It must not be
    // mistaken for one of our pictures and cause another local file to be unsealed.
    (actual.starts_with(stash) && actual.is_file()).then_some(actual)
}
/// Before another program gets to see a file. One of ours becomes an ordinary picture then, and stays one:
/// nobody knows how long the other program comes back to it.
pub fn lend(path: &str) {
    if let Some(path) = owned_picture(Path::new(path), &data_dir().join("stash")) {
        open_up(&path);
    }
}
fn open_up(path: &Path) {
    if let Some(plain) = std::fs::read(path).ok().filter(|b| b.starts_with(MARK)).and_then(|b| unseal(b).ok()) {
        let _ = smooth_core::store::write_atomic(path, &plain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protection_failure_is_not_plaintext_and_portable_is_explicit() {
        let plain = b"synthetic data".to_vec();
        assert!(seal_using(plain.clone(), false, |_| None).is_err());
        assert_eq!(seal_using(plain.clone(), true, |_| panic!("portable does not need DPAPI")).unwrap(), plain);
        let sealed = seal_using(plain.clone(), false, |b| Some([b"sealed:", b].concat())).unwrap();
        assert!(sealed.starts_with(MARK));
        assert_eq!(unseal(plain.clone()).unwrap(), plain, "old unwrapped data is still readable");
    }
    #[test]
    fn only_pictures_actually_under_the_stash_are_ours() {
        let dir = std::env::temp_dir().join(format!("smooth-vault-path-{}", std::process::id()));
        let stash = dir.join("stash");
        std::fs::create_dir_all(&stash).unwrap();
        let png = stash.join("picture.png");
        let outside = dir.join("other.png");
        let not_image = stash.join("not-an-image.json");
        for p in [&png, &outside, &not_image] {
            std::fs::write(p, b"synthetic data").unwrap();
        }
        assert!(owned_picture(&png, &stash).is_some());
        assert!(owned_picture(&stash.join("..").join("other.png"), &stash).is_none());
        assert!(owned_picture(&not_image, &stash).is_none());
        assert!(owned_picture(&stash.join("nonexistent.png"), &stash).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn only_what_is_sealed_is_opened() {
        let sealed = seal_using(b"synthetic secret".to_vec(), false, |b| crypt(b, true)).unwrap();
        assert!(sealed.starts_with(MARK) && !sealed.windows(6).any(|w| w == b"secret"));
        assert_eq!(unseal(sealed.clone()).unwrap(), b"synthetic secret");
        assert_eq!(unseal(b"[]".to_vec()).unwrap(), b"[]");
        assert!(unseal(sealed[..sealed.len() - 4].to_vec()).is_err());
        let file = std::env::temp_dir().join(format!("smooth-vault-{}", std::process::id()));
        std::fs::write(&file, &sealed).unwrap();
        assert_eq!(read(&file).unwrap(), b"synthetic secret");
        open_up(&file);
        assert_eq!(std::fs::read(&file).unwrap(), b"synthetic secret");
        let _ = std::fs::remove_file(file);
    }
}
