//! Device private keys in the system's own store for the signed-in user. A key is never written
//! to a file or a log.
//!
//! - Windows: the Credential Manager (generic credentials, protected by Windows for that user).
//!   Target name: `Nostavio/device-key/<device id>`.
//! - macOS (port phase A2): generic passwords in the login keychain, through the
//!   `security-framework` crate: service [`SERVICE`] (`Nostavio`), account the same target name.
//!   Type-checked for macOS, the result mapping tested on Windows; unverified on a Mac (an
//!   unsigned or ad-hoc signed build may be asked for the keychain password on every rebuild).
//! - Elsewhere: no store; pairing fails with [`KeyError::Unsupported`].
//!
//! The secret is the 32-byte Ed25519 seed.

use std::fmt;

/// The key store could not do what was asked. Never carries key material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    /// The Credential Manager refused (Win32 error code).
    #[cfg_attr(not(windows), allow(dead_code))]
    Os(u32),
    /// The keychain refused (`OSStatus`). Built everywhere so the mapping is tested on Windows.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Keychain(i32),
    /// The stored secret is not a 32-byte key.
    Malformed,
    /// No secure store on this platform.
    #[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
    Unsupported,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyError::Os(code) => write!(f, "the Windows credential store refused (error {code})"),
            KeyError::Keychain(code) => write!(f, "the macOS keychain refused (error {code})"),
            KeyError::Malformed => f.write_str("the stored device key is malformed"),
            KeyError::Unsupported => f.write_str("no secure key store on this platform"),
        }
    }
}

impl std::error::Error for KeyError {}

/// The keychain item's service (macOS).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SERVICE: &str = "Nostavio";

fn target_name(device_id: &str) -> String {
    let safe: String = device_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .take(200)
        .collect();
    format!("Nostavio/device-key/{safe}")
}

#[cfg(windows)]
#[allow(unsafe_code)] // Win32 Credential Manager FFI; every pointer is checked and freed here.
mod imp {
    use super::KeyError;
    use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn store(target: &str, secret: &[u8; 32]) -> Result<(), KeyError> {
        let mut name = wide(target);
        let mut user = wide("nostavio");
        let mut blob = *secret;
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: name.as_mut_ptr(),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: user.as_mut_ptr(),
            ..Default::default()
        };
        // SAFETY: `cred` points at buffers that outlive the call; CredWriteW copies them.
        let ok = unsafe { CredWriteW(&cred, 0) };
        blob.fill(0);
        if ok == 0 {
            // SAFETY: plain FFI read of the thread's last error.
            return Err(KeyError::Os(unsafe { GetLastError() }));
        }
        Ok(())
    }

    pub fn load(target: &str) -> Result<Option<[u8; 32]>, KeyError> {
        let name = wide(target);
        let mut out: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `name` is NUL-terminated; on success `out` is a CredFree-owned allocation.
        let ok = unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut out) };
        if ok == 0 {
            // SAFETY: plain FFI read of the thread's last error.
            let err = unsafe { GetLastError() };
            return if err == ERROR_NOT_FOUND {
                Ok(None)
            } else {
                Err(KeyError::Os(err))
            };
        }
        if out.is_null() {
            return Err(KeyError::Malformed);
        }
        // SAFETY: `out` is non-null and valid until CredFree; the blob pointer and size come
        // from the same structure.
        let result = unsafe {
            let cred = &*out;
            if cred.CredentialBlobSize as usize == 32 && !cred.CredentialBlob.is_null() {
                let bytes = std::slice::from_raw_parts(cred.CredentialBlob, 32);
                let mut key = [0u8; 32];
                key.copy_from_slice(bytes);
                Ok(Some(key))
            } else {
                Err(KeyError::Malformed)
            }
        };
        // SAFETY: `out` came from CredReadW and is freed once.
        unsafe { CredFree(out.cast()) };
        result
    }

    pub fn delete(target: &str) -> Result<(), KeyError> {
        let name = wide(target);
        // SAFETY: `name` is NUL-terminated.
        let ok = unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            // SAFETY: plain FFI read of the thread's last error.
            let err = unsafe { GetLastError() };
            if err != ERROR_NOT_FOUND {
                return Err(KeyError::Os(err));
            }
        }
        Ok(())
    }
}

/// What the keychain answers, mapped as the Credential Manager's answers are: not found is
/// `Ok(None)` on read and fine on delete; any other status is [`KeyError::Keychain`]. Pure
/// (`OSStatus` values in, no system call): tested on every platform.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod keychain_map {
    use super::KeyError;

    /// `errSecItemNotFound`.
    pub const NOT_FOUND: i32 = -25300;

    pub fn stored(r: Result<(), i32>) -> Result<(), KeyError> {
        r.map_err(KeyError::Keychain)
    }

    /// The secret read back; the caller's copy is wiped whatever the outcome.
    pub fn loaded(r: Result<Vec<u8>, i32>) -> Result<Option<[u8; 32]>, KeyError> {
        match r {
            Ok(mut bytes) => {
                let out = <[u8; 32]>::try_from(bytes.as_slice())
                    .map(Some)
                    .map_err(|_| KeyError::Malformed);
                bytes.fill(0);
                out
            }
            Err(NOT_FOUND) => Ok(None),
            Err(code) => Err(KeyError::Keychain(code)),
        }
    }

    pub fn deleted(r: Result<(), i32>) -> Result<(), KeyError> {
        match r {
            Ok(()) | Err(NOT_FOUND) => Ok(()),
            Err(code) => Err(KeyError::Keychain(code)),
        }
    }
}

/// The login keychain (the `security-framework` crate's generic-password calls, which use the
/// default keychain search list: the login keychain for a signed-in user).
#[cfg(target_os = "macos")]
mod imp {
    use super::{KeyError, SERVICE, keychain_map as map};
    use security_framework::passwords;

    pub fn store(target: &str, secret: &[u8; 32]) -> Result<(), KeyError> {
        map::stored(passwords::set_generic_password(SERVICE, target, secret).map_err(|e| e.code()))
    }

    pub fn load(target: &str) -> Result<Option<[u8; 32]>, KeyError> {
        map::loaded(passwords::get_generic_password(SERVICE, target).map_err(|e| e.code()))
    }

    pub fn delete(target: &str) -> Result<(), KeyError> {
        map::deleted(passwords::delete_generic_password(SERVICE, target).map_err(|e| e.code()))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::KeyError;
    pub fn store(_: &str, _: &[u8; 32]) -> Result<(), KeyError> {
        Err(KeyError::Unsupported)
    }
    pub fn load(_: &str) -> Result<Option<[u8; 32]>, KeyError> {
        Err(KeyError::Unsupported)
    }
    pub fn delete(_: &str) -> Result<(), KeyError> {
        Err(KeyError::Unsupported)
    }
}

/// Save the device key paired with `device_id`.
pub fn store(device_id: &str, secret: &[u8; 32]) -> Result<(), KeyError> {
    imp::store(&target_name(device_id), secret)
}

/// The device key for `device_id`, if one is stored.
pub fn load(device_id: &str) -> Result<Option<[u8; 32]>, KeyError> {
    imp::load(&target_name(device_id))
}

/// Remove the key (missing is fine).
pub fn delete(device_id: &str) -> Result<(), KeyError> {
    imp::delete(&target_name(device_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_names_are_sanitized() {
        assert_eq!(target_name("dev-1"), "Nostavio/device-key/dev-1");
        assert_eq!(target_name("a/b c"), "Nostavio/device-key/a_b_c");
    }

    #[test]
    fn keychain_answers_map_like_the_credential_managers() {
        use keychain_map::{NOT_FOUND, deleted, loaded, stored};
        assert_eq!(stored(Ok(())), Ok(()));
        // errSecAuthFailed, errSecInteractionNotAllowed: refusals, never "not found".
        assert_eq!(stored(Err(-25293)), Err(KeyError::Keychain(-25293)));
        assert_eq!(loaded(Ok(vec![7u8; 32])), Ok(Some([7u8; 32])));
        assert_eq!(loaded(Err(NOT_FOUND)), Ok(None));
        assert_eq!(loaded(Err(-25308)), Err(KeyError::Keychain(-25308)));
        assert_eq!(loaded(Ok(vec![7u8; 31])), Err(KeyError::Malformed));
        assert_eq!(loaded(Ok(vec![7u8; 33])), Err(KeyError::Malformed));
        assert_eq!(loaded(Ok(Vec::new())), Err(KeyError::Malformed));
        assert_eq!(deleted(Ok(())), Ok(()));
        assert_eq!(deleted(Err(NOT_FOUND)), Ok(()));
        assert_eq!(deleted(Err(-25293)), Err(KeyError::Keychain(-25293)));
        // The message names the store and the code, never the key.
        let msg = KeyError::Keychain(-25293).to_string();
        assert!(msg.contains("keychain") && msg.contains("-25293"), "{msg}");
        assert_eq!(SERVICE, "Nostavio");
    }

    #[cfg(windows)]
    #[test]
    fn round_trip_in_the_credential_manager() {
        let id = format!("test-{}", std::process::id());
        let secret = [7u8; 32];
        if store(&id, &secret).is_err() {
            return; // no credential store in this session (service account); nothing to test
        }
        assert_eq!(load(&id), Ok(Some(secret)));
        assert_eq!(delete(&id), Ok(()));
        assert_eq!(load(&id), Ok(None));
        assert_eq!(delete(&id), Ok(()));
    }
}
