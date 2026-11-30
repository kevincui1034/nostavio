//! Helpers for the round 5 import-host tests (`import_*.rs`, `rules_*.rs`, `ai_use_*.rs`): the
//! fictional fixtures under `desktop/fixtures/import/` (copied to temp folders before anything
//! scans them), a stored zip for the LinkedIn export, a loopback stand-in for GitHub's API
//! serving the recorded fictional answers, and calls as the window or as a paired device.
//!
//! Nothing here reaches outside 127.0.0.1, runs the real `claude`, or reads a real profile.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)] // test helpers

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use nv_host::ctx::Principal;
use nv_proto::{ClientError, ProtoError};
use serde_json::Value;

use crate::core_support::TestHost;

/// `desktop/fixtures/import`.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/import")
}

/// Copy a folder tree (files and folders only).
pub fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let ft = e.file_type().unwrap();
        let to = dst.join(e.file_name());
        if ft.is_dir() {
            copy_tree(&e.path(), &to);
        } else if ft.is_file() {
            std::fs::copy(e.path(), &to).unwrap();
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for b in data {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// A zip of `(name, bytes)` entries, stored (not compressed).
pub fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut z = Vec::new();
    let mut dir = Vec::new();
    for (name, data) in entries {
        let crc = crc32(data);
        let n = name.as_bytes();
        let at = z.len() as u32;
        z.extend_from_slice(b"PK\x03\x04");
        z.extend_from_slice(&20u16.to_le_bytes());
        z.extend_from_slice(&0x0800u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&[0, 0, 0, 0]);
        z.extend_from_slice(&crc.to_le_bytes());
        z.extend_from_slice(&(data.len() as u32).to_le_bytes());
        z.extend_from_slice(&(data.len() as u32).to_le_bytes());
        z.extend_from_slice(&(n.len() as u16).to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(n);
        z.extend_from_slice(data);
        dir.extend_from_slice(b"PK\x01\x02");
        dir.extend_from_slice(&20u16.to_le_bytes());
        dir.extend_from_slice(&20u16.to_le_bytes());
        dir.extend_from_slice(&0x0800u16.to_le_bytes());
        dir.extend_from_slice(&0u16.to_le_bytes());
        dir.extend_from_slice(&[0, 0, 0, 0]);
        dir.extend_from_slice(&crc.to_le_bytes());
        dir.extend_from_slice(&(data.len() as u32).to_le_bytes());
        dir.extend_from_slice(&(data.len() as u32).to_le_bytes());
        dir.extend_from_slice(&(n.len() as u16).to_le_bytes());
        dir.extend_from_slice(&[0; 6]); // extra, comment, disk
        dir.extend_from_slice(&[0; 2]); // internal attributes
        dir.extend_from_slice(&[0; 4]); // external attributes
        dir.extend_from_slice(&at.to_le_bytes());
        dir.extend_from_slice(n);
    }
    let dir_at = z.len() as u32;
    let count = entries.len() as u16;
    z.extend_from_slice(&dir);
    z.extend_from_slice(b"PK\x05\x06");
    z.extend_from_slice(&[0; 4]);
    z.extend_from_slice(&count.to_le_bytes());
    z.extend_from_slice(&count.to_le_bytes());
    z.extend_from_slice(&(dir.len() as u32).to_le_bytes());
    z.extend_from_slice(&dir_at.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z
}

/// The fictional LinkedIn export as LinkedIn zips it.
pub fn linkedin_zip() -> Vec<u8> {
    let dir = fixtures().join("linkedin");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let entries: Vec<(String, Vec<u8>)> = names
        .into_iter()
        .map(|n| {
            let data = std::fs::read(dir.join(&n)).unwrap();
            let path = if n == "messages.csv" {
                format!("messages/{n}")
            } else {
                n
            };
            (path, data)
        })
        .collect();
    zip(&entries)
}

/// The error's sentence.
pub fn message(e: &ClientError) -> String {
    match e {
        ClientError::Remote(p) => p.message.clone(),
        other => other.to_string(),
    }
}

/// The wire error.
pub fn remote(e: ClientError) -> ProtoError {
    match e {
        ClientError::Remote(p) => p,
        other => panic!("not a remote error: {other}"),
    }
}

/// Call a method as a paired device (through the router's authorization).
pub async fn as_device(t: &TestHost, method: &str, params: Value) -> Result<Value, ProtoError> {
    nv_host::rpc::dispatch(
        &t.host.ctx,
        &Principal::Device("dev-1".into()),
        method,
        params,
    )
    .await
}

/// One request the GitHub stand-in saw.
#[derive(Debug, Clone)]
pub struct Seen {
    pub path: String,
}

pub struct GithubStandIn {
    pub base: String,
    log: Arc<Mutex<Vec<Seen>>>,
}

impl GithubStandIn {
    pub fn seen(&self) -> Vec<Seen> {
        self.log.lock().unwrap().clone()
    }
}

/// A loopback stand-in for GitHub's API with the recorded fictional answers
/// (`projects/github/juno-marsh.json`); `limited`: every answer is the rate-limit refusal.
pub fn github_stand_in(limited: bool) -> GithubStandIn {
    let file = fixtures().join("projects/github/juno-marsh.json");
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let routes = doc["routes"].as_object().unwrap().clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let log: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let log2 = Arc::clone(&log);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
            }
            log2.lock().unwrap().push(Seen { path: path.clone() });
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let mut extra: Vec<(String, String)> = Vec::new();
            let (status, body) = if limited {
                extra.push(("x-ratelimit-remaining".into(), "0".into()));
                extra.push(("x-ratelimit-reset".into(), (now + 600).to_string()));
                (
                    403u16,
                    r#"{"message":"API rate limit exceeded"}"#.to_string(),
                )
            } else if let Some(route) = routes.get(&path) {
                let status = route.get("status").and_then(|s| s.as_u64()).unwrap_or(200);
                if let Some(hs) = route.get("headers").and_then(|h| h.as_object()) {
                    for (k, v) in hs {
                        extra.push((k.clone(), v.as_str().unwrap().to_string()));
                    }
                }
                let body = match (route.get("json"), route.get("text")) {
                    (Some(j), _) => j.to_string(),
                    (None, Some(t)) => t.as_str().unwrap().to_string(),
                    _ => String::new(),
                };
                extra.push(("x-ratelimit-remaining".into(), "50".into()));
                (status as u16, body)
            } else {
                extra.push(("x-ratelimit-remaining".into(), "50".into()));
                (404, r#"{"message":"Not Found"}"#.to_string())
            };
            let mut out = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len()
            );
            for (k, v) in &extra {
                out.push_str(&format!("{k}: {v}\r\n"));
            }
            out.push_str("\r\n");
            out.push_str(&body);
            let _ = stream.write_all(out.as_bytes());
            let _ = stream.flush();
        }
    });
    GithubStandIn { base, log }
}
