//! Which host the window is attached to, and the saved remote PCs (ported from the GPUI
//! window's `hosts` module).
//!
//! The saved list (names, addresses, device ids; no secrets) is `hosts.json` in the app's
//! config folder (`%APPDATA%\Nostavio\hosts.json`). Each remote PC's device key lives in the
//! system's key store ([`crate::keyring`]: the Credential Manager on Windows, the login
//! keychain on macOS), never in a file, and never reaches the page.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The host the window is attached to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ActiveHost {
    /// The host on this PC (local token from `host.json`).
    #[default]
    ThisPc,
    /// A paired PC.
    Remote {
        device_id: String,
        name: String,
        addr: String,
    },
}

impl ActiveHost {
    pub fn is_remote(&self) -> bool {
        matches!(self, ActiveHost::Remote { .. })
    }

    pub fn device_id(&self) -> Option<&str> {
        match self {
            ActiveHost::ThisPc => None,
            ActiveHost::Remote { device_id, .. } => Some(device_id),
        }
    }
}

/// A paired remote PC. No secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedHost {
    /// The id that PC gave this device; also names its key in the credential store.
    pub device_id: String,
    pub name: String,
    /// `100.x.y.z:port` or `name:port`.
    pub addr: String,
    /// That PC revoked this device.
    #[serde(default)]
    pub revoked: bool,
}

impl SavedHost {
    pub fn active(&self) -> ActiveHost {
        ActiveHost::Remote {
            device_id: self.device_id.clone(),
            name: self.name.clone(),
            addr: self.addr.clone(),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct HostsFile {
    #[serde(default)]
    hosts: Vec<SavedHost>,
}

const FILE: &str = "hosts.json";

/// `%APPDATA%\Nostavio`.
pub fn config_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|b| b.config_dir().join("Nostavio"))
}

/// The saved hosts (empty when there is no file or it cannot be read).
pub fn load() -> Vec<SavedHost> {
    let Some(path) = config_dir().map(|d| d.join(FILE)) else {
        return Vec::new();
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<HostsFile>(&text) {
            Ok(f) => f.hosts,
            Err(e) => {
                tracing::warn!("hosts.json is unreadable, ignoring it: {e}");
                Vec::new()
            }
        },
        Err(_) => Vec::new(),
    }
}

/// Write the saved hosts (temp file, then rename).
pub fn save(hosts: &[SavedHost]) -> Result<(), String> {
    let dir = config_dir().ok_or("No config folder for this user")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(FILE);
    let tmp = dir.join("hosts.json.tmp");
    let text = serde_json::to_vec_pretty(&HostsFile {
        hosts: hosts.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// Check a typed address: `host:port`, no scheme, no spaces.
pub fn check_addr(input: &str) -> Result<String, &'static str> {
    let s = input.trim();
    let s = s.strip_prefix("ws://").unwrap_or(s).trim_end_matches('/');
    if s.is_empty() {
        return Err("Type the address shown on that PC");
    }
    if s.contains(char::is_whitespace) {
        return Err("The address has a space in it");
    }
    let Some((host, port)) = s.rsplit_once(':') else {
        return Err("Add the port, as in 100.64.0.7:7420");
    };
    if host.is_empty() || port.parse::<u16>().map_or(true, |p| p == 0) {
        return Err("Add the port, as in 100.64.0.7:7420");
    }
    Ok(s.to_string())
}

/// The name this PC gives itself when pairing. Windows: `COMPUTERNAME`, else `Windows PC`.
/// macOS (port phase A2): the computer name (`scutil --get ComputerName`), else `Mac`.
pub fn this_device_name() -> String {
    #[cfg(target_os = "macos")]
    {
        mac_device_name(mac_computer_name().as_deref())
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::env::var("COMPUTERNAME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Windows PC".into())
    }
}

/// A Mac's pairing name from `scutil --get ComputerName`'s output (cleaned as the host cleans
/// its own name: `nv_core::names`), `Mac` when there is none. Pure: tested on every platform.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn mac_device_name(scutil_out: Option<&str>) -> String {
    scutil_out
        .and_then(nv_core::names::clean_computer_name)
        .unwrap_or_else(|| "Mac".into())
}

/// `scutil --get ComputerName`'s output, two seconds at most; `None` on any failure.
/// Type-checked for macOS; unverified on a Mac.
#[cfg(target_os = "macos")]
fn mac_computer_name() -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let mut child = Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) if st.success() => break,
            Ok(None) if start.elapsed() < Duration::from_secs(2) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child
        .stdout
        .take()?
        .take(4096)
        .read_to_string(&mut out)
        .ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(
            check_addr(" 100.64.0.7:7420 "),
            Ok("100.64.0.7:7420".into())
        );
        assert_eq!(check_addr("ws://studio:7420/"), Ok("studio:7420".into()));
        assert!(check_addr("100.64.0.7").is_err());
        assert!(check_addr("100.64.0.7:0").is_err());
        assert!(check_addr("").is_err());
        assert!(check_addr("a b:1").is_err());
    }

    #[test]
    fn a_mac_names_itself_by_its_computer_name_or_mac() {
        assert_eq!(
            mac_device_name(Some("Robin\u{2019}s MacBook Air\n")),
            "Robin\u{2019}s MacBook Air"
        );
        assert_eq!(mac_device_name(Some(" \u{7}\n")), "Mac");
        assert_eq!(mac_device_name(Some("")), "Mac");
        assert_eq!(mac_device_name(None), "Mac");
        assert_eq!(
            mac_device_name(Some(&"m".repeat(200))).chars().count(),
            nv_core::names::MAX_HOST_NAME
        );
    }

    #[test]
    fn saved_hosts_round_trip_as_json() {
        let f = HostsFile {
            hosts: vec![SavedHost {
                device_id: "dev-1".into(),
                name: "Studio PC".into(),
                addr: "100.64.0.7:7420".into(),
                revoked: false,
            }],
        };
        let text = serde_json::to_string(&f).unwrap_or_default();
        assert!(text.contains("deviceId"));
        let back: HostsFile = serde_json::from_str(&text).unwrap_or_default();
        assert_eq!(back.hosts, f.hosts);
    }
}
