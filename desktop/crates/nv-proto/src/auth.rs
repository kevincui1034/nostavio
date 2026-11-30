//! Authentication: the local token file for the window on the same PC, and the Ed25519 device
//! flow for paired clients (`hello { device_id }` -> `Challenge { nonce }` -> `prove { signature }`).

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::bytes::Bytes;

/// File in the data folder (`%LOCALAPPDATA%\Nostavio\host.json`) where the host writes its
/// loopback port and the local token. Readable only by the user.
pub const LOCAL_ENDPOINT_FILE: &str = "host.json";

/// Contents of [`LOCAL_ENDPOINT_FILE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalEndpoint {
    /// `127.0.0.1:<port>`.
    pub addr: String,
    /// 32 random bytes, hex.
    pub token: String,
    pub pid: u32,
    pub host_version: String,
    pub proto: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum EndpointError {
    #[error("cannot read the host endpoint file: {0}")]
    Io(#[from] std::io::Error),
    #[error("the host endpoint file is malformed: {0}")]
    Json(#[from] serde_json::Error),
}

impl LocalEndpoint {
    pub fn read(path: &Path) -> Result<LocalEndpoint, EndpointError> {
        let text = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&text)?)
    }

    /// Write atomically (temp file then rename). On Unix the file is the user's only (`0600`)
    /// whatever the umask (security round, H9j); on Windows it inherits the data folder's
    /// access list (the user's own: see nv-host `server::private`).
    pub fn write(&self, path: &Path) -> Result<(), EndpointError> {
        let tmp = path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(self)?;
        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?;
            // An older file of the same name keeps its mode on open: set it again.
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            f.write_all(&bytes)?;
        }
        #[cfg(not(unix))]
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// How a client authenticates.
#[derive(Clone)]
pub enum Auth {
    /// The window on the host PC, with the token from [`LocalEndpoint`].
    LocalToken(String),
    /// A paired device.
    Device { device_id: String, key: SigningKey },
    /// A device pairing for the first time with the code shown on the host. After the host
    /// confirms, the client switches to `Device` for reconnects.
    Pair {
        code: String,
        device_name: String,
        kind: nv_core::DeviceKind,
        key: SigningKey,
    },
}

impl std::fmt::Debug for Auth {
    // Never print secrets.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Auth::LocalToken(_) => f.write_str("Auth::LocalToken(..)"),
            Auth::Device { device_id, .. } => write!(f, "Auth::Device({device_id})"),
            Auth::Pair { device_name, .. } => write!(f, "Auth::Pair({device_name})"),
        }
    }
}

const CHALLENGE_DOMAIN: &[u8] = b"nostavio-auth-v1\0";

/// Bytes a device signs: a domain separator and the host's nonce.
pub fn challenge_payload(nonce: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(CHALLENGE_DOMAIN.len() + nonce.len());
    v.extend_from_slice(CHALLENGE_DOMAIN);
    v.extend_from_slice(nonce);
    v
}

/// A fresh 32-byte nonce for a challenge.
pub fn new_nonce() -> Bytes {
    Bytes(rand::random::<[u8; 32]>().to_vec())
}

/// A fresh local token (32 random bytes, hex).
pub fn new_local_token() -> String {
    rand::random::<[u8; 32]>()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A new device key. Store its 32 secret bytes in the device's secure storage.
pub fn generate_device_key() -> SigningKey {
    SigningKey::from_bytes(&rand::random::<[u8; 32]>())
}

/// Public key as stored in `Device::public_key` (base64).
pub fn public_key_b64(key: &SigningKey) -> String {
    STANDARD.encode(key.verifying_key().to_bytes())
}

/// Sign a host challenge.
pub fn sign_challenge(key: &SigningKey, nonce: &[u8]) -> Bytes {
    Bytes(key.sign(&challenge_payload(nonce)).to_bytes().to_vec())
}

/// Verify a device's signature over a challenge. `false` for any malformed input.
pub fn verify_challenge(public_key_b64: &str, nonce: &[u8], signature: &[u8]) -> bool {
    let Ok(pk) = STANDARD.decode(public_key_b64) else {
        return false;
    };
    let Ok(pk) = <[u8; 32]>::try_from(pk.as_slice()) else {
        return false;
    };
    let Ok(vk) = VerifyingKey::from_bytes(&pk) else {
        return false;
    };
    let Ok(sig) = Signature::from_slice(signature) else {
        return false;
    };
    vk.verify_strict(&challenge_payload(nonce), &sig).is_ok()
}

/// Compare tokens without an early exit on the first differing byte.
pub fn tokens_match(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_challenge_round_trip() {
        let key = generate_device_key();
        let pk = public_key_b64(&key);
        let nonce = new_nonce();
        let sig = sign_challenge(&key, nonce.as_slice());
        assert!(verify_challenge(&pk, nonce.as_slice(), sig.as_slice()));
        let other = new_nonce();
        assert!(!verify_challenge(&pk, other.as_slice(), sig.as_slice()));
        assert!(!verify_challenge(
            "not base64!",
            nonce.as_slice(),
            sig.as_slice()
        ));
        assert!(!verify_challenge(&pk, nonce.as_slice(), b"short"));
    }

    #[test]
    fn tokens() {
        let t = new_local_token();
        assert_eq!(t.len(), 64);
        assert!(tokens_match(&t, &t.clone()));
        assert!(!tokens_match(&t, &new_local_token()));
        assert!(!tokens_match(&t, "abc"));
    }

    #[test]
    fn endpoint_file_round_trip() {
        let dir = std::env::temp_dir().join(format!("nv-proto-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(LOCAL_ENDPOINT_FILE);
        let ep = LocalEndpoint {
            addr: "127.0.0.1:51234".into(),
            token: new_local_token(),
            pid: 42,
            host_version: "0.1.0".into(),
            proto: crate::PROTO_VERSION,
        };
        ep.write(&path).unwrap();
        assert_eq!(LocalEndpoint::read(&path).unwrap(), ep);
        // H9j (Unix): the user's only, also over an older, wider file.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, b"{}").unwrap();
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).unwrap();
            ep.write(&path).unwrap();
            assert_eq!(mode(&path), 0o600);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
