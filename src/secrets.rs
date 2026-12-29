//! Optional OS keyring integration for server and repository passwords.
//!
//! - On Windows, uses Win32 Credential Manager (`CredWriteW` / `CredReadW` /
//!   `CredDeleteW`) via `advapi32.dll` with zero extra crate dependencies.
//! - On Linux, uses `secret-tool` (libsecret / GNOME Keyring / KWallet) when
//!   available and responsive.
//! - Automatically falls back to plaintext storage when no keyring is
//!   available or when disabled by the user / `STEPOFF_NO_KEYRING`.

use std::sync::OnceLock;

pub const SENTINEL_PREFIX: &str = "keyring:";

pub fn is_sentinel(value: &str) -> bool {
    value.starts_with(SENTINEL_PREFIX)
}

pub fn server_key(server_id: &str) -> String {
    format!("server:{server_id}")
}

pub fn repo_key(repo_id: &str) -> String {
    format!("repo:{repo_id}")
}

pub fn encode_sentinel(key: &str) -> String {
    format!("{SENTINEL_PREFIX}{key}")
}

pub fn decode_sentinel(value: &str) -> Option<&str> {
    value.strip_prefix(SENTINEL_PREFIX)
}

/// Returns `true` when an OS credential store is usable in this environment.
/// Disabled in tests and when `STEPOFF_NO_KEYRING` is set so automated tests
/// never mutate the host user's real keyring.
pub fn available() -> bool {
    if cfg!(test) || std::env::var_os("STEPOFF_NO_KEYRING").is_some() {
        return false;
    }
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(probe_backend)
}

pub fn store(key: &str, secret: &str) -> Result<(), String> {
    if !available() {
        return Err("OS keyring is unavailable".into());
    }
    store_backend(key, secret)
}

pub fn load(key: &str) -> Result<Option<String>, String> {
    if !available() {
        return Ok(None);
    }
    load_backend(key)
}

pub fn delete(key: &str) -> Result<(), String> {
    if !available() {
        return Ok(());
    }
    delete_backend(key)
}

/// Resolves a stored password value (either plaintext or `keyring:<key>`).
pub fn resolve_password(stored: &str) -> Option<String> {
    if let Some(key) = decode_sentinel(stored) {
        load(key).ok().flatten()
    } else if stored.is_empty() {
        None
    } else {
        Some(stored.to_owned())
    }
}

/// Encodes a password for persistence: stores it in the OS keyring when
/// `use_keyring` is enabled and available, returning `keyring:<key>`; otherwise
/// falls back to the plaintext value.
pub fn protect_password(key: &str, plain: &str, use_keyring: bool) -> String {
    if use_keyring && available() && store(key, plain).is_ok() {
        encode_sentinel(key)
    } else {
        plain.to_owned()
    }
}

#[cfg(target_os = "linux")]
fn probe_backend() -> bool {
    let on_path = std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join("secret-tool").is_file()))
        .unwrap_or(false);
    if !on_path {
        return false;
    }
    // Check that a Secret Service daemon actually responds cleanly.
    std::process::Command::new("secret-tool")
        .args(["lookup", "application", "stepoff", "key", "__probe__"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| matches!(status.code(), Some(0 | 1)))
}

#[cfg(target_os = "linux")]
fn store_backend(key: &str, secret: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new("secret-tool")
        .args([
            "store",
            &format!("--label=Stepoff ({key})"),
            "application",
            "stepoff",
            "key",
            key,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(secret.as_bytes())
            .map_err(|error| error.to_string())?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

#[cfg(target_os = "linux")]
fn load_backend(key: &str) -> Result<Option<String>, String> {
    use std::process::{Command, Stdio};

    let output = Command::new("secret-tool")
        .args(["lookup", "application", "stepoff", "key", key])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        let value = String::from_utf8_lossy(&output.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_owned();
        Ok((!value.is_empty()).then_some(value))
    } else {
        Ok(None)
    }
}

#[cfg(target_os = "linux")]
fn delete_backend(key: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};

    let _ = Command::new("secret-tool")
        .args(["clear", "application", "stepoff", "key", key])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}

#[cfg(windows)]
fn probe_backend() -> bool {
    true
}

#[cfg(windows)]
mod win_cred {
    use std::ffi::c_void;

    const CRED_TYPE_GENERIC: u32 = 1;
    const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;

    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    #[repr(C)]
    struct CredentialW {
        flags: u32,
        cred_type: u32,
        target_name: *mut u16,
        comment: *mut u16,
        last_written: FileTime,
        credential_blob_size: u32,
        credential_blob: *mut u8,
        persist: u32,
        attribute_count: u32,
        attributes: *mut c_void,
        target_alias: *mut u16,
        user_name: *mut u16,
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn CredWriteW(credential: *const CredentialW, flags: u32) -> i32;
        fn CredReadW(
            target_name: *const u16,
            cred_type: u32,
            flags: u32,
            credential: *mut *mut CredentialW,
        ) -> i32;
        fn CredDeleteW(target_name: *const u16, cred_type: u32, flags: u32) -> i32;
        fn CredFree(buffer: *mut c_void);
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain([0]).collect()
    }

    fn target(key: &str) -> Vec<u16> {
        wide(&format!("Stepoff:{key}"))
    }

    pub fn store(key: &str, secret: &str) -> Result<(), String> {
        let mut target_name = target(key);
        let mut user_name = wide("Stepoff");
        let mut blob = secret.as_bytes().to_vec();
        let cred = CredentialW {
            flags: 0,
            cred_type: CRED_TYPE_GENERIC,
            target_name: target_name.as_mut_ptr(),
            comment: std::ptr::null_mut(),
            last_written: FileTime { low: 0, high: 0 },
            credential_blob_size: u32::try_from(blob.len()).map_err(|_| "secret too long")?,
            credential_blob: blob.as_mut_ptr(),
            persist: CRED_PERSIST_LOCAL_MACHINE,
            attribute_count: 0,
            attributes: std::ptr::null_mut(),
            target_alias: std::ptr::null_mut(),
            user_name: user_name.as_mut_ptr(),
        };
        // SAFETY: All pointers remain valid for the duration of `CredWriteW`.
        let ok = unsafe { CredWriteW(&cred, 0) != 0 };
        if ok {
            Ok(())
        } else {
            Err("Windows Credential Manager rejected the secret".into())
        }
    }

    pub fn load(key: &str) -> Result<Option<String>, String> {
        let target_name = target(key);
        let mut ptr: *mut CredentialW = std::ptr::null_mut();
        // SAFETY: `target_name` is NUL-terminated; `ptr` is freed via `CredFree` on success.
        let ok = unsafe { CredReadW(target_name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) != 0 };
        if !ok || ptr.is_null() {
            return Ok(None);
        }
        // SAFETY: `CredReadW` succeeded and returned a valid `CredentialW` pointer.
        let result = unsafe {
            let cred = &*ptr;
            let bytes = if cred.credential_blob.is_null() || cred.credential_blob_size == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(cred.credential_blob, cred.credential_blob_size as usize)
                    .to_vec()
            };
            CredFree(ptr.cast());
            String::from_utf8(bytes).ok().filter(|s| !s.is_empty())
        };
        Ok(result)
    }

    pub fn delete(key: &str) -> Result<(), String> {
        let target_name = target(key);
        // SAFETY: `target_name` is NUL-terminated.
        unsafe {
            let _ = CredDeleteW(target_name.as_ptr(), CRED_TYPE_GENERIC, 0);
        }
        Ok(())
    }
}

#[cfg(windows)]
fn store_backend(key: &str, secret: &str) -> Result<(), String> {
    win_cred::store(key, secret)
}

#[cfg(windows)]
fn load_backend(key: &str) -> Result<Option<String>, String> {
    win_cred::load(key)
}

#[cfg(windows)]
fn delete_backend(key: &str) -> Result<(), String> {
    win_cred::delete(key)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn probe_backend() -> bool {
    false
}

#[cfg(not(any(target_os = "linux", windows)))]
fn store_backend(_key: &str, _secret: &str) -> Result<(), String> {
    Err("OS keyring is not supported on this platform".into())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn load_backend(_key: &str) -> Result<Option<String>, String> {
    Ok(None)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn delete_backend(_key: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentinel_roundtrip_and_fallback() {
        let encoded = encode_sentinel(&server_key("s1"));
        assert!(is_sentinel(&encoded));
        assert_eq!(decode_sentinel(&encoded), Some("server:s1"));
        // Under cfg(test), available() is false so protect_password falls back to plaintext.
        assert!(!available());
        assert_eq!(protect_password("server:s1", "pw", true), "pw");
        assert_eq!(resolve_password("pw").as_deref(), Some("pw"));
        assert_eq!(resolve_password(""), None);
    }
}
