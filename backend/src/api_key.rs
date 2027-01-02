//! The user's own API keys, one for each service of `clockmanage_core::ai::PROVIDERS`
//! (`provider` is its id). They are kept in files of their own, never in config.json: encrypted
//! for this Windows user, on Linux readable by this user only.

use std::path::{Path, PathBuf};

use clockmanage_core::i18n::tr;

fn file(dir: &Path, provider: &str) -> PathBuf {
    dir.join(format!("{provider}.key"))
}

pub fn is_saved(dir: &Path, provider: &str) -> bool {
    file(dir, provider).is_file()
}

/// The saved key; without one, or when it can't be read (Windows was reset, say), what to do.
pub fn read(dir: &Path, provider: &str) -> Result<String, String> {
    if !is_saved(dir, provider) {
        return Err(tr("ai_enter_an_api_key_first").to_string());
    }
    let key = std::fs::read(file(dir, provider)).ok().and_then(|sealed| unseal(&sealed)).and_then(|key| String::from_utf8(key).ok());
    key.filter(|key| !key.is_empty()).ok_or_else(|| tr("ai_the_saved_api_key_cant_be_read").to_string())
}

/// An empty key removes the saved one.
pub fn save(dir: &Path, provider: &str, key: &str) -> Result<(), String> {
    let file = file(dir, provider);
    if key.is_empty() {
        return if file.is_file() { std::fs::remove_file(file).map_err(|e| e.to_string()) } else { Ok(()) };
    }
    let sealed = seal(key.as_bytes()).ok_or_else(|| std::io::Error::last_os_error().to_string())?;
    std::fs::create_dir_all(dir).and_then(|()| write_private(&file, &sealed)).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)
}

#[cfg(not(windows))]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?.write_all(bytes)
}

/// DPAPI: only this Windows user can open what it seals.
#[cfg(windows)]
fn dpapi(bytes: &[u8], sealing: bool) -> Option<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: `input` outlives the call and is only read; a call that worked leaves in `output` a
    // buffer of `cbData` bytes, copied here and then freed the way its documentation asks for.
    unsafe {
        let ok = if sealing {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        };
        if ok == 0 {
            return None;
        }
        let out = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Some(out)
    }
}

#[cfg(windows)]
fn seal(bytes: &[u8]) -> Option<Vec<u8>> {
    dpapi(bytes, true)
}

#[cfg(windows)]
fn unseal(bytes: &[u8]) -> Option<Vec<u8>> {
    dpapi(bytes, false)
}

#[cfg(not(windows))]
fn seal(bytes: &[u8]) -> Option<Vec<u8>> {
    Some(bytes.to_vec())
}

#[cfg(not(windows))]
fn unseal(bytes: &[u8]) -> Option<Vec<u8>> {
    Some(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_kept_sealed_until_it_is_removed() {
        let dir = std::env::temp_dir().join(format!("cm-key-{}", std::process::id()));
        // The language the apps of the other tests start in: none of them switches it in between.
        clockmanage_core::i18n::set(crate::system::ui_lang());
        let none = || Err(tr("ai_enter_an_api_key_first").to_string());
        assert_eq!(read(&dir, "openai"), none());
        save(&dir, "openai", "sk-made-up").unwrap();
        assert!(is_saved(&dir, "openai") && !is_saved(&dir, "gemini"));
        assert_eq!(read(&dir, "openai"), Ok("sk-made-up".into()));
        assert_eq!(read(&dir, "gemini"), none(), "a key is for its own service only");
        #[cfg(windows)]
        {
            let raw = std::fs::read(file(&dir, "openai")).unwrap();
            assert!(!raw.windows(7).any(|w| w == b"sk-made"), "the file shows the key");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(file(&dir, "openai")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // Not sealed by this user, or cut short by a full disk.
        std::fs::write(file(&dir, "openai"), b"").unwrap();
        assert_eq!(read(&dir, "openai"), Err(tr("ai_the_saved_api_key_cant_be_read").to_string()));
        save(&dir, "openai", "").unwrap();
        save(&dir, "openai", "").unwrap();
        assert_eq!(read(&dir, "openai"), none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
