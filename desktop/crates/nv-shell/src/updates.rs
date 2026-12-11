//! In-app updates of the installed window (Windows, NSIS), through `tauri-plugin-updater`.
//!
//! The page never reaches the plugin: no `updater:*` permission is granted, and the shell's own
//! five commands (main window only, `capabilities/main.json`) drive it, with one event:
//!
//! | Command | Arguments | Resolves to |
//! |---|---|---|
//! | `update_state` | | [`UpdateView`] |
//! | `update_check` | | [`UpdateView`] once the check is over |
//! | `update_download` | `install`, `acknowledged_waiting?` | [`UpdateView`] at once; the download runs on, and with `install` the update is installed when it is through (the window closes) |
//! | `update_cancel` | | [`UpdateView`]; a download that is running stops, and the update is offered again |
//! | `update_install` | `acknowledged_waiting?` | refused (`conflict`, one sentence) while an application runs on this PC's host, or while applications wait on the user there and `acknowledged_waiting` is not `true`; otherwise the window closes and the installer runs |
//!
//! Event `update://state` (to the main window): an [`UpdateView`] on every change (download
//! progress at most every 200 ms).
//!
//! - **Only an installed copy updates.** The bundler marks the window's binary with its bundle
//!   type when it builds an installer (`tauri::utils::platform::bundle_type`, the plugin's own
//!   test); a binary built by `cargo` is not marked, but the copy left in `target\release` after
//!   packaging is. So the shell also requires that its own folder is the one Windows' uninstall
//!   entry names (`HKCU\...\Uninstall\Nostavio` `InstallLocation`) and holds `uninstall.exe`.
//!   Anything else answers [`Phase::NotInstalled`] and never reaches the network.
//! - **Release builds use the release settings only**: the endpoint and the public key below
//!   are compiled in and replace whatever the configuration says; a configuration that switches
//!   any of the plugin's `dangerous*` options or `allowDowngrades` on, or adds installer
//!   arguments, is refused. Debug builds take the configuration as it is (the update test's
//!   overlay, `tauri.update-test.json`, points them at a loopback server and a throwaway key).
//! - **Never mid-application.** Installing closes the window and this PC's host (the installer's
//!   hooks), so it is refused while an application is working or submitting there (the host's
//!   own `in_flight` statuses), asked of this PC's host just before the installer starts.
//! - **Warned before the tabs close.** Applications waiting on the user there (the deck's
//!   `NEEDS YOU` without the not confirmed, whose tab is already closed: needs you, ready to
//!   send, or sending with "submit it yourself")
//!   keep a browser tab with their form that the install closes. They do not block; the page
//!   warns and names them, and passes `acknowledged_waiting: true` once the user pressed
//!   `Update anyway`. Without it the install is refused (`conflict`, the warning's sentence,
//!   `data.waiting` naming them) whenever one waits, so no call skips the warning by accident.
//!   An acknowledgement given with a download covers only the applications waiting when the
//!   download started: one that started waiting since is refused at the end, and the page
//!   warns again at `Restart to update`.
//! - **The relaunch** carries the window's own arguments exactly, or does not happen
//!   ([`crate::relaunch`]).
//! - **A download has no time limit, only a stall limit.** The check may take 30 seconds. The
//!   plugin would hold the installer download to the same limit, which counts the whole
//!   response, so a slow connection could never finish it; the download instead runs as long as
//!   bytes keep arriving, and stops when none arrive for a minute ([`STALL_AFTER`]) or the user
//!   cancels it.
//! - Versions only go up (the plugin's default comparison); the signature is checked on download
//!   and again before installing, and must name the version the manifest announces
//!   (`requireSignedVersion`, in `tauri.conf.json`).

use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nv_proto::ErrorCode;
use serde::Serialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::{Error as UpdaterError, Update, UpdaterExt};
use tokio::sync::Notify;

use crate::hosts::ActiveHost;
use crate::state::{BridgeError, Shell};
use crate::{MAIN, bridge, relaunch};

/// The page's event.
pub const EVT_UPDATE: &str = "update://state";

/// Where release builds look for updates (GitHub's latest published release).
pub const RELEASE_ENDPOINT: &str =
    "https://github.com/kevincui1034/nostavio/releases/latest/download/latest.json";

/// The public half of the release signing key (minisign, base64 as Tauri writes it).
pub const RELEASE_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDQyNTU5MTFFMzNGMkIzMDQKUldRRXMvSXpIcEZWUW10ZCtabGlISUFOcFdYOGI1Z0pxQW1ZTlBtL0lFRkxaN0twT25HcmJlTTAK";

/// Release notes reach the page as plain text, at most this many characters.
pub const NOTES_MAX: usize = 2000;

const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const PROGRESS_EVERY: Duration = Duration::from_millis(200);
/// A download that receives nothing for this long is stopped.
const STALL_AFTER: Duration = Duration::from_secs(60);

/// A version offered by the manifest.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub version: String,
    /// The release notes as plain text (control characters removed, capped at [`NOTES_MAX`]).
    pub notes: String,
    /// RFC 3339, when the manifest says.
    pub date: Option<String>,
}

/// What a `Try again` re-runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Retry {
    Check,
    Download,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Phase {
    /// A development run, or a copy the installer did not put where it runs.
    NotInstalled,
    /// Not checked yet this session.
    Idle,
    Checking,
    UpToDate,
    /// No manifest (404 until a release is published), offline, or refused: said quietly.
    NoInfo,
    Available {
        offer: Offer,
    },
    Downloading {
        offer: Offer,
        received: u64,
        total: Option<u64>,
    },
    /// Downloaded and verified; waits for the user.
    Ready {
        offer: Offer,
    },
    /// The installer is starting; the window is about to close.
    Installing {
        offer: Offer,
    },
    Failed {
        sentence: String,
        retry: Retry,
        offer: Option<Offer>,
    },
}

/// `update_state`, every command's answer and `update://state`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateView {
    /// This window's version.
    pub current: String,
    /// The last check that reached the manifest (ms since the epoch).
    pub checked_at: Option<u64>,
    #[serde(flatten)]
    pub phase: Phase,
}

struct Inner {
    phase: Phase,
    checked_at: Option<u64>,
    update: Option<Update>,
    bytes: Option<Arc<Vec<u8>>>,
    busy: bool,
    /// Stops the download that is running (`update_cancel`); one per download.
    cancel: Option<Arc<Notify>>,
}

/// Managed state: one per app.
pub struct Updates {
    current: String,
    installed: bool,
    /// The window's arguments, for the relaunch.
    args: Vec<OsString>,
    inner: Mutex<Inner>,
}

impl Updates {
    pub fn new(app: &AppHandle) -> Updates {
        let installed = installed_copy(&app.package_info().name);
        if !installed {
            tracing::info!("updates: not an installed copy; updates are off");
        }
        Updates {
            current: app.package_info().version.to_string(),
            installed,
            args: std::env::args_os().skip(1).collect(),
            inner: Mutex::new(Inner {
                phase: if installed {
                    Phase::Idle
                } else {
                    Phase::NotInstalled
                },
                checked_at: None,
                update: None,
                bytes: None,
                busy: false,
                cancel: None,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn view(&self) -> UpdateView {
        let i = self.lock();
        UpdateView {
            current: self.current.clone(),
            checked_at: i.checked_at,
            phase: i.phase.clone(),
        }
    }

    fn set(&self, app: &AppHandle, phase: Phase) -> UpdateView {
        self.lock().phase = phase;
        let view = self.view();
        let _ = app.emit_to(MAIN, EVT_UPDATE, &view);
        view
    }

    /// `update_check`.
    pub async fn check(self: &Arc<Self>, app: &AppHandle) -> UpdateView {
        if !self.installed {
            return self.view();
        }
        {
            let mut i = self.lock();
            let busy = i.busy || matches!(i.phase, Phase::Installing { .. });
            if !busy {
                i.busy = true;
            }
            drop(i);
            if busy {
                return self.view();
            }
        }
        let before = self.lock().phase.clone();
        self.set(app, Phase::Checking);
        let result = match self.updater(app) {
            Ok(updater) => updater.check().await.map_err(Failure::Check),
            Err(f) => Err(f),
        };
        let mut i = self.lock();
        i.busy = false;
        i.phase = match result {
            Ok(Some(update)) => {
                i.checked_at = Some(now_ms());
                let offer = offer_of(&update);
                // Already downloaded and verified: keep it ready.
                let ready = matches!(&before, Phase::Ready { offer: o } if o.version == offer.version)
                    && i.bytes.is_some();
                i.update = Some(update);
                if ready {
                    Phase::Ready { offer }
                } else {
                    i.bytes = None;
                    Phase::Available { offer }
                }
            }
            Ok(None) => {
                i.checked_at = Some(now_ms());
                i.update = None;
                i.bytes = None;
                Phase::UpToDate
            }
            Err(f) => {
                tracing::info!("updates: check: {}", f.detail());
                match f.sentence() {
                    None => Phase::NoInfo,
                    Some(sentence) => Phase::Failed {
                        sentence,
                        retry: Retry::Check,
                        offer: None,
                    },
                }
            }
        };
        drop(i);
        let view = self.view();
        let _ = app.emit_to(MAIN, EVT_UPDATE, &view);
        view
    }

    /// `update_download`: from `Available` (or a failed download). With `install`, the update
    /// is installed as soon as it is through (the user pressed `Download and install`).
    /// `acknowledged`: the user pressed `Update anyway` for the applications waiting on them;
    /// it covers those waiting now (see [`Acknowledged::These`]).
    pub fn download(
        self: &Arc<Self>,
        app: &AppHandle,
        shell: &Arc<Shell>,
        install: bool,
        acknowledged: bool,
    ) -> UpdateView {
        enum Next {
            Start(Box<Update>, Offer, Arc<Notify>),
            Install,
            Nothing,
        }
        let next = {
            let mut i = self.lock();
            let offer = match &i.phase {
                Phase::Available { offer }
                | Phase::Failed {
                    retry: Retry::Download,
                    offer: Some(offer),
                    ..
                } => Some(offer.clone()),
                _ => None,
            };
            let ready = matches!(i.phase, Phase::Ready { .. });
            match (offer, i.update.clone()) {
                _ if ready && install => Next::Install,
                (Some(offer), Some(update)) if !i.busy => {
                    i.busy = true;
                    let cancel = Arc::new(Notify::new());
                    i.cancel = Some(cancel.clone());
                    Next::Start(Box::new(update), offer, cancel)
                }
                _ => Next::Nothing,
            }
        };
        let (mut update, offer, cancel) = match next {
            Next::Start(update, offer, cancel) => (update, offer, cancel),
            Next::Install => {
                let (me, app, shell) = (self.clone(), app.clone(), shell.clone());
                let ack = Acknowledged::from_flag(acknowledged);
                tauri::async_runtime::spawn(async move {
                    let _ = me.install(&app, &shell, ack).await;
                });
                return self.view();
            }
            Next::Nothing => return self.view(),
        };
        let view = self.set(
            app,
            Phase::Downloading {
                offer: offer.clone(),
                received: 0,
                total: None,
            },
        );
        let (me, app, shell) = (self.clone(), app.clone(), shell.clone());
        tauri::async_runtime::spawn(async move {
            // What `Update anyway` covered: the applications waiting as the download starts. If
            // they cannot be read, nothing is covered (the install then asks again).
            let ack = if install && acknowledged {
                let ids = match applications_here(&shell).await {
                    Ok(items) => waiting_in(&items).into_iter().map(|w| w.id).collect(),
                    Err(e) => {
                        tracing::info!("updates: cannot list waiting applications: {e}");
                        Vec::new()
                    }
                };
                Acknowledged::These(ids)
            } else {
                Acknowledged::No
            };
            let mut received: u64 = 0;
            let mut last = Instant::now();
            let progress_app = app.clone();
            let progress_me = me.clone();
            let progress_offer = offer.clone();
            // The check's 30 seconds would also cap the whole download (see the module comment).
            update.timeout = None;
            let beat = Beat::new();
            let progress_beat = beat.clone();
            let work = update.download(
                move |chunk, total| {
                    progress_beat.mark();
                    received += chunk as u64;
                    if last.elapsed() >= PROGRESS_EVERY {
                        last = Instant::now();
                        progress_me.set(
                            &progress_app,
                            Phase::Downloading {
                                offer: progress_offer.clone(),
                                received,
                                total,
                            },
                        );
                    }
                },
                || {},
            );
            let ended = guarded(work, &beat, STALL_AFTER, &cancel).await;
            {
                let mut i = me.lock();
                i.busy = false;
                i.cancel = None;
                match ended {
                    Guarded::Done(Ok(bytes)) => {
                        i.bytes = Some(Arc::new(bytes));
                        i.phase = Phase::Ready {
                            offer: offer.clone(),
                        };
                    }
                    Guarded::Done(Err(e)) => {
                        let f = Failure::Download(e);
                        tracing::info!("updates: download: {}", f.detail());
                        i.bytes = None;
                        i.phase = Phase::Failed {
                            sentence: f.sentence().unwrap_or_else(|| DOWNLOAD_STOPPED.into()),
                            retry: Retry::Download,
                            offer: Some(offer.clone()),
                        };
                    }
                    Guarded::Stalled => {
                        tracing::info!(
                            "updates: download: nothing received for {} s",
                            STALL_AFTER.as_secs()
                        );
                        i.bytes = None;
                        i.phase = Phase::Failed {
                            sentence: DOWNLOAD_STOPPED.into(),
                            retry: Retry::Download,
                            offer: Some(offer.clone()),
                        };
                    }
                    Guarded::Cancelled => {
                        tracing::info!("updates: download: cancelled");
                        i.bytes = None;
                        i.phase = Phase::Available {
                            offer: offer.clone(),
                        };
                    }
                }
            }
            let ready = matches!(me.view().phase, Phase::Ready { .. });
            let _ = app.emit_to(MAIN, EVT_UPDATE, &me.view());
            if ready && install {
                // Refused while an application runs, or while one waits that `Update anyway`
                // did not cover: it stays ready, and the page says why at `Restart to update`.
                let _ = me.install(&app, &shell, ack).await;
            }
        });
        view
    }

    /// `update_cancel`: stop the download that is running; the update is offered again
    /// (`Available`) once it has stopped, and nothing is installed. Anything else: no change.
    pub fn cancel(&self) -> UpdateView {
        let cancel = {
            let mut i = self.lock();
            if matches!(i.phase, Phase::Downloading { .. }) {
                i.cancel.take()
            } else {
                None
            }
        };
        if let Some(cancel) = cancel {
            // A stored permit: the download stops even if it is not waiting on this yet.
            cancel.notify_one();
        }
        self.view()
    }

    /// `update_install`: run the downloaded installer (the window closes) unless an
    /// application is running on this PC's host, or one waits on the user there that `ack`
    /// does not cover.
    pub async fn install(
        self: &Arc<Self>,
        app: &AppHandle,
        shell: &Arc<Shell>,
        ack: Acknowledged,
    ) -> Result<UpdateView, BridgeError> {
        let (update, bytes, offer) = {
            let i = self.lock();
            match (&i.phase, &i.update, &i.bytes) {
                (Phase::Ready { offer }, Some(u), Some(b)) => (u.clone(), b.clone(), offer.clone()),
                _ => {
                    return Err(BridgeError::new(
                        ErrorCode::Conflict,
                        "The update is not downloaded yet.",
                    ));
                }
            }
        };
        let items = applications_here(shell).await.map_err(|e| {
            tracing::info!("updates: cannot count running applications: {e}");
            BridgeError::new(
                ErrorCode::Unavailable,
                "Nostavio could not check for running applications. Try again.",
            )
        })?;
        if let Some(refusal) = install_refusal(&items, &ack) {
            return Err(refusal);
        }
        self.set(
            app,
            Phase::Installing {
                offer: offer.clone(),
            },
        );
        // On success this does not return: the installer starts and the window exits.
        let installed =
            tauri::async_runtime::spawn_blocking(move || update.install(bytes.as_slice())).await;
        let detail = match installed {
            Ok(Ok(())) => "the installer returned".to_string(),
            Ok(Err(e)) => e.to_string(),
            Err(e) => e.to_string(),
        };
        tracing::warn!("updates: install: {detail}");
        let view = self.set(
            app,
            Phase::Failed {
                sentence: "The installer could not be started. Nothing was changed.".into(),
                retry: Retry::Download,
                offer: Some(offer),
            },
        );
        self.lock().bytes = None;
        Ok(view)
    }

    /// The updater, set up for this build (see the module comment).
    fn updater(&self, app: &AppHandle) -> Result<tauri_plugin_updater::Updater, Failure> {
        let mut builder = app
            .updater_builder()
            .timeout(CHECK_TIMEOUT)
            .clear_installer_args();
        if !cfg!(debug_assertions) {
            if let Some(problem) = release_config_problem(app.config().plugins.0.get("updater")) {
                return Err(Failure::Settings(problem));
            }
            let endpoint = RELEASE_ENDPOINT
                .parse()
                .map_err(|e: url::ParseError| Failure::Settings(e.to_string()))?;
            builder = builder
                .endpoints(vec![endpoint])
                .map_err(|e| Failure::Settings(e.to_string()))?
                .pubkey(RELEASE_PUBKEY);
        }
        builder = match relaunch::installer_args(&self.args) {
            Some(args) => builder.restart_after_install(false).installer_args(args),
            None => {
                tracing::warn!("updates: the window's arguments cannot be carried; no relaunch");
                builder.restart_after_install(false)
            }
        };
        builder.build().map_err(Failure::Check)
    }
}

/// When a download last received bytes.
#[derive(Clone)]
struct Beat(Arc<Mutex<Instant>>);

impl Beat {
    fn new() -> Beat {
        Beat(Arc::new(Mutex::new(Instant::now())))
    }

    fn mark(&self) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = Instant::now();
    }

    fn last(&self) -> Instant {
        *self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// How a guarded piece of work ended.
#[derive(Debug, PartialEq)]
enum Guarded<T> {
    Done(T),
    /// Nothing was received for the stall limit; the work was dropped.
    Stalled,
    /// The user stopped it; the work was dropped.
    Cancelled,
}

/// Run `work` until it ends, `cancel` is notified, or `beat` has not been marked for `stall`.
async fn guarded<T>(
    work: impl Future<Output = T>,
    beat: &Beat,
    stall: Duration,
    cancel: &Notify,
) -> Guarded<T> {
    tokio::pin!(work);
    loop {
        let quiet = beat.last().elapsed();
        if quiet >= stall {
            return Guarded::Stalled;
        }
        tokio::select! {
            biased;
            _ = cancel.notified() => return Guarded::Cancelled,
            out = &mut work => return Guarded::Done(out),
            _ = tokio::time::sleep(stall - quiet) => {}
        }
    }
}

const DOWNLOAD_STOPPED: &str = "The download did not finish. Check the connection and try again.";

/// Why a check or a download did not end well, and what the page says.
enum Failure {
    Check(UpdaterError),
    Download(UpdaterError),
    Settings(String),
}

impl Failure {
    fn detail(&self) -> String {
        match self {
            Failure::Check(e) | Failure::Download(e) => e.to_string(),
            Failure::Settings(s) => s.clone(),
        }
    }

    /// The page's sentence; `None` for the quiet `No update information yet`.
    fn sentence(&self) -> Option<String> {
        match self {
            Failure::Settings(_) => Some("This copy cannot check for updates.".into()),
            Failure::Check(e) => check_sentence(e).map(str::to_string),
            Failure::Download(e) => Some(download_sentence(e).to_string()),
        }
    }
}

/// A check that found nothing to read is quiet (no release yet: GitHub answers 404; offline;
/// a refused connection; no Windows build in the release); a manifest that cannot be read is not.
fn check_sentence(e: &UpdaterError) -> Option<&'static str> {
    match e {
        UpdaterError::ReleaseNotFound
        | UpdaterError::TargetNotFound(_)
        | UpdaterError::TargetsNotFound(_)
        | UpdaterError::Network(_)
        | UpdaterError::Io(_) => None,
        UpdaterError::Reqwest(r) if !r.is_decode() => None,
        UpdaterError::Reqwest(_) | UpdaterError::Serialization(_) | UpdaterError::Semver(_) => {
            Some("The update information could not be read.")
        }
        _ => Some("Nostavio could not check for updates."),
    }
}

fn download_sentence(e: &UpdaterError) -> &'static str {
    match e {
        UpdaterError::Minisign(_)
        | UpdaterError::Base64(_)
        | UpdaterError::SignatureUtf8(_)
        | UpdaterError::SignedVersionMismatch { .. }
        | UpdaterError::MissingSignedVersion => {
            "The download did not pass the signature check, so nothing was installed."
        }
        UpdaterError::Network(_) | UpdaterError::Reqwest(_) | UpdaterError::Io(_) => {
            DOWNLOAD_STOPPED
        }
        _ => "The update could not be downloaded.",
    }
}

/// `2 applications are running. Install when they finish.`
pub fn running_sentence(n: u32) -> String {
    if n == 1 {
        "1 application is running. Install when it finishes.".into()
    } else {
        format!("{n} applications are running. Install when they finish.")
    }
}

/// A release build's configuration may not loosen the updater (`plugins.updater` of the Tauri
/// config).
pub fn release_config_problem(updater: Option<&Value>) -> Option<String> {
    let Some(updater) = updater.and_then(Value::as_object) else {
        return Some("no updater configuration".into());
    };
    for (key, value) in updater {
        let loosens = (key.starts_with("dangerous") || key == "allowDowngrades")
            && value != &Value::Bool(false);
        if loosens {
            return Some(format!("`{key}` is set"));
        }
    }
    let extra_args = updater
        .get("windows")
        .and_then(|w| w.get("installerArgs"))
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());
    if extra_args {
        return Some("installer arguments are set".into());
    }
    None
}

fn offer_of(update: &Update) -> Offer {
    Offer {
        version: update.version.clone(),
        notes: plain_notes(update.body.as_deref().unwrap_or_default()),
        // The manifest's own `pub_date` (the plugin checked it is RFC 3339).
        date: update
            .raw_json
            .get("pub_date")
            .and_then(Value::as_str)
            .filter(|_| update.date.is_some())
            .map(str::to_string),
    }
}

/// Release notes as plain text: control characters (but new lines and tabs) removed, line ends
/// made `\n`, trimmed, at most [`NOTES_MAX`] characters (cut at a character, `…` added).
pub fn plain_notes(raw: &str) -> String {
    let text: String = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect();
    let text = text.trim();
    if text.chars().count() <= NOTES_MAX {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(NOTES_MAX - 1).collect();
    cut.push('…');
    cut
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/* ------------------------------------------------------------------ */
/* Installed or not                                                    */
/* ------------------------------------------------------------------ */

/// The bundler marked this binary as an NSIS install, and it runs from the folder Windows'
/// uninstall entry for `product` names, beside `uninstall.exe`.
fn installed_copy(product: &str) -> bool {
    use tauri::utils::config::BundleType;
    if tauri::utils::platform::bundle_type() != Some(BundleType::Nsis) {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    let Some(location) = registry::install_location(product) else {
        return false;
    };
    same_folder(dir, Path::new(&location)) && dir.join("uninstall.exe").is_file()
}

/// The installer writes `InstallLocation` in quotes; compared without them, without case and
/// without a trailing separator.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        p.to_string_lossy()
            .trim_matches('"')
            .trim_end_matches(['\\', '/'])
            .to_lowercase()
    };
    norm(a) == norm(b)
}

#[cfg(windows)]
#[allow(unsafe_code)] // One registry read (RegGetValueW) into a buffer of ours.
mod registry {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\<product>` `InstallLocation`,
    /// without its quotes.
    pub fn install_location(product: &str) -> Option<String> {
        let key = wide(&format!(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{product}"
        ));
        let value = wide("InstallLocation");
        let mut buf = vec![0u16; 1024];
        let mut size = (buf.len() * 2) as u32;
        // SAFETY: both names are NUL-terminated; `buf` holds `size` bytes, and the call writes
        // at most that many (it fails with ERROR_MORE_DATA otherwise).
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let len = (size as usize / 2).min(buf.len());
        let text = String::from_utf16_lossy(&buf[..len]);
        let text = text
            .trim_end_matches('\0')
            .trim()
            .trim_matches('"')
            .to_string();
        (!text.is_empty()).then_some(text)
    }
}

#[cfg(not(windows))]
mod registry {
    pub fn install_location(_product: &str) -> Option<String> {
        None
    }
}

/* ------------------------------------------------------------------ */
/* Running applications on this PC's host                              */
/* ------------------------------------------------------------------ */

/// The statuses the host counts as running (`nv-store` `in_flight`).
const RUNNING: &[&str] = &["working", "submitting"];

/// The applications on this PC's host (wire `Application`s): through the window's connection
/// when it is attached to this PC, else by looking for this PC's host (`host.json`, never
/// starting one) in the window's data folder and in the default one. No host found: none.
pub async fn applications_here(shell: &Arc<Shell>) -> Result<Vec<Value>, String> {
    let local = matches!(shell.active_host(), ActiveHost::ThisPc);
    if local && let Some(client) = shell.client() {
        return list_all(&client).await;
    }
    let mut folders = vec![shell.data_dir.clone()];
    if shell.data_dir.is_some() {
        folders.push(None);
    }
    let mut all = Vec::new();
    for folder in folders {
        match bridge::find_local(folder).await {
            Some(Ok((client, _events))) => {
                let items = list_all(&client).await;
                client.close();
                all.extend(items?);
            }
            Some(Err(e)) => return Err(e),
            None => {}
        }
    }
    Ok(all)
}

async fn list_all(client: &nv_proto::Client) -> Result<Vec<Value>, String> {
    const SIZE: u32 = 500;
    let mut out = Vec::new();
    for page in 0..20u32 {
        let value = client
            .call_value(
                "apps.list",
                json!({ "filter": "all", "page": page, "size": SIZE }),
            )
            .await
            .map_err(|e| e.to_string())?;
        let items = value
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let len = items.len();
        out.extend(items);
        let all = value.get("total").and_then(Value::as_u64).unwrap_or(0);
        if len < SIZE as usize || u64::from((page + 1) * SIZE) >= all {
            break;
        }
    }
    Ok(out)
}

/// Applications in `items` (wire `Application`s) whose status is running.
pub fn running_in(items: &[Value]) -> u32 {
    items
        .iter()
        .filter(|a| {
            a.get("status")
                .and_then(Value::as_str)
                .is_some_and(|s| RUNNING.contains(&s))
        })
        .count() as u32
}

/* ------------------------------------------------------------------ */
/* Applications waiting on the user                                    */
/* ------------------------------------------------------------------ */

/// The deck's `NEEDS YOU` statuses (ui `host/adapter.ts` `deckStatus`) but `uncertain`: a not
/// confirmed application's tab was already closed when it became not confirmed, so an install
/// closes nothing of it (ui `settings/interrupted.logic.ts` `isWaiting`, the same rule).
const WAITING: &[&str] = &["needsYou", "readyToSubmit"];

/// An application waiting on the user, as the page names it in the warning.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    pub id: String,
    pub company: String,
    pub role: String,
    pub status: String,
    /// The kinds of its open needs (`question`, `approveSubmit`, ...).
    pub needs: Vec<String>,
}

/// Applications in `items` (wire `Application`s) waiting on the user: the deck's `NEEDS YOU`
/// (needs you, ready to send, or sending with a "submit it yourself" need), without the not
/// confirmed ones (their tab is already closed).
pub fn waiting_in(items: &[Value]) -> Vec<Waiting> {
    let text = |a: &Value, k: &str| a.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    items
        .iter()
        .filter_map(|a| {
            let status = a.get("status").and_then(Value::as_str)?;
            let needs: Vec<String> = a
                .get("needs")
                .and_then(Value::as_array)
                .map(|n| {
                    n.iter()
                        .filter_map(|n| n.get("kind").and_then(Value::as_str))
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let yourself = status == "submitting" && needs.iter().any(|k| k == "submitYourself");
            (WAITING.contains(&status) || yourself).then(|| Waiting {
                id: text(a, "id"),
                company: text(a, "company"),
                role: text(a, "role"),
                status: status.to_string(),
                needs,
            })
        })
        .collect()
}

/// `3 applications are waiting on you. Updating closes their browser tabs. Nostavio fills each
/// form again when you continue with it.` (the page says the same, `interrupted.logic.ts`).
pub fn waiting_sentence(n: usize) -> String {
    if n == 1 {
        "1 application is waiting on you. Updating closes its browser tab. Nostavio fills its form again when you continue with it.".into()
    } else {
        format!(
            "{n} applications are waiting on you. Updating closes their browser tabs. Nostavio fills each form again when you continue with it."
        )
    }
}

/// What the user's `Update anyway` covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Acknowledged {
    /// Not pressed: any application waiting refuses the install.
    No,
    /// Pressed just now (`update_install`): whatever waits.
    All,
    /// Pressed before a download: the applications waiting when it started (by id).
    These(Vec<String>),
}

impl Acknowledged {
    /// The page's `acknowledged_waiting` (absent or `false`: not pressed).
    pub fn from_flag(flag: bool) -> Acknowledged {
        if flag {
            Acknowledged::All
        } else {
            Acknowledged::No
        }
    }

    pub fn covers(&self, id: &str) -> bool {
        match self {
            Acknowledged::No => false,
            Acknowledged::All => true,
            Acknowledged::These(ids) => ids.iter().any(|i| i == id),
        }
    }
}

/// Why the install may not start now, from this PC's applications: running ones first (the
/// refusal as before), then any waiting one the acknowledgement does not cover. The waiting
/// refusal names every application waiting (`data.waiting`), so the page can warn about them all.
pub fn install_refusal(items: &[Value], ack: &Acknowledged) -> Option<BridgeError> {
    let running = running_in(items);
    if running > 0 {
        return Some(BridgeError::new(
            ErrorCode::Conflict,
            running_sentence(running),
        ));
    }
    let waiting = waiting_in(items);
    if waiting.iter().all(|w| ack.covers(&w.id)) {
        return None;
    }
    Some(BridgeError {
        code: ErrorCode::Conflict,
        message: waiting_sentence(waiting.len()),
        data: Some(json!({ "waiting": waiting })),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Duration = Duration::from_millis(80);

    #[tokio::test]
    async fn a_download_that_keeps_receiving_outlives_the_stall_limit() {
        let beat = Beat::new();
        let marks = beat.clone();
        // Four times the stall limit in all, but never quiet for as long as the limit.
        let work = async move {
            for _ in 0..16 {
                tokio::time::sleep(SHORT / 4).await;
                marks.mark();
            }
            "through"
        };
        let ended = guarded(work, &beat, SHORT, &Notify::new()).await;
        assert_eq!(ended, Guarded::Done("through"));
    }

    #[tokio::test]
    async fn a_download_that_receives_nothing_is_stopped() {
        let beat = Beat::new();
        let marks = beat.clone();
        let work = async move {
            marks.mark();
            std::future::pending::<()>().await;
        };
        let started = Instant::now();
        assert_eq!(
            guarded(work, &beat, SHORT, &Notify::new()).await,
            Guarded::Stalled
        );
        assert!(started.elapsed() >= SHORT);
    }

    #[tokio::test]
    async fn a_cancel_stops_the_download_even_when_it_came_first() {
        // Pressed before the download waits on it: the permit is kept.
        let cancel = Notify::new();
        cancel.notify_one();
        let ended = guarded(
            std::future::pending::<()>(),
            &Beat::new(),
            Duration::from_secs(30),
            &cancel,
        )
        .await;
        assert_eq!(ended, Guarded::Cancelled);

        // Pressed while it runs.
        let cancel = Arc::new(Notify::new());
        let later = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(SHORT / 4).await;
            later.notify_one();
        });
        let ended = guarded(
            std::future::pending::<()>(),
            &Beat::new(),
            Duration::from_secs(30),
            &cancel,
        )
        .await;
        assert_eq!(ended, Guarded::Cancelled);
    }

    #[test]
    fn the_release_configuration_may_not_loosen_the_updater() {
        let shipped: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let u = &shipped["plugins"]["updater"];
        assert_eq!(release_config_problem(Some(u)), None);
        assert_eq!(u["endpoints"], json!([RELEASE_ENDPOINT]));
        assert_eq!(u["pubkey"], json!(RELEASE_PUBKEY));
        assert_eq!(u["requireSignedVersion"], json!(true));
        // The version comes from Cargo.toml only (one source).
        assert!(shipped.get("version").is_none());

        for bad in [
            json!({ "pubkey": "k", "dangerousInsecureTransportProtocol": true }),
            json!({ "pubkey": "k", "dangerousAcceptInvalidCerts": true }),
            json!({ "pubkey": "k", "dangerousAcceptInvalidHostnames": true }),
            json!({ "pubkey": "k", "dangerousSomethingNew": "yes" }),
            json!({ "pubkey": "k", "allowDowngrades": true }),
            json!({ "pubkey": "k", "windows": { "installerArgs": ["/D=C:\\x"] } }),
        ] {
            assert!(release_config_problem(Some(&bad)).is_some(), "{bad}");
        }
        assert!(release_config_problem(None).is_some());
        assert_eq!(
            release_config_problem(Some(&json!({ "pubkey": "k", "allowDowngrades": false }))),
            None
        );
    }

    #[test]
    fn the_test_overlay_is_refused_by_a_release_build() {
        let overlay: Value =
            serde_json::from_str(include_str!("../tauri.update-test.json")).unwrap();
        assert!(release_config_problem(Some(&overlay["plugins"]["updater"])).is_some());
    }

    #[test]
    fn the_public_key_is_the_release_key() {
        // `untrusted comment: minisign public key: 4255911E33F2B304` in base64.
        assert!(RELEASE_PUBKEY.starts_with(
            "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDQyNTU5MTFFMzNGMkIzMDQK"
        ));
        assert!(RELEASE_PUBKEY.ends_with(
            "UldRRXMvSXpIcEZWUW10ZCtabGlISUFOcFdYOGI1Z0pxQW1ZTlBtL0lFRkxaN0twT25HcmJlTTAK"
        ));
        assert_eq!(RELEASE_PUBKEY.len(), 152);
    }

    #[test]
    fn running_means_working_or_submitting() {
        let items = vec![
            json!({ "id": "a", "status": "working" }),
            json!({ "id": "b", "status": "submitting" }),
            json!({ "id": "c", "status": "needsYou" }),
            json!({ "id": "d", "status": "readyToSubmit" }),
            json!({ "id": "e", "status": "queued" }),
            json!({ "id": "f" }),
        ];
        assert_eq!(running_in(&items), 2);
        assert_eq!(
            running_sentence(2),
            "2 applications are running. Install when they finish."
        );
        assert_eq!(
            running_sentence(1),
            "1 application is running. Install when it finishes."
        );
    }

    fn app(id: &str, status: &str, needs: &[&str]) -> Value {
        let needs: Vec<Value> = needs.iter().map(|k| json!({ "kind": k })).collect();
        json!({ "id": id, "company": format!("Co {id}"), "role": "Engineer", "status": status, "needs": needs })
    }

    #[test]
    fn waiting_is_the_decks_needs_you_but_not_confirmed() {
        let items = vec![
            app("a", "needsYou", &["question"]),
            app("b", "readyToSubmit", &["approveSubmit"]),
            app("c", "uncertain", &[]),
            app("d", "submitting", &["submitYourself"]),
            app("e", "submitting", &[]),
            app("f", "working", &[]),
            app("g", "queued", &[]),
            app("h", "submitted", &[]),
            app("i", "stopped", &[]),
            json!({ "id": "j" }),
        ];
        let ids: Vec<String> = waiting_in(&items).into_iter().map(|w| w.id).collect();
        // Not confirmed (`c`): its tab closed when it became not confirmed.
        assert_eq!(ids, ["a", "b", "d"]);
        let first = &waiting_in(&items)[0];
        assert_eq!(first.company, "Co a");
        assert_eq!(first.needs, ["question"]);
        assert_eq!(
            serde_json::to_value(first).unwrap(),
            json!({ "id": "a", "company": "Co a", "role": "Engineer", "status": "needsYou", "needs": ["question"] })
        );
    }

    /// The page's rule (`ui/src/settings/interrupted.logic.ts` `isWaiting`) on the same demo
    /// data names exactly these, in this order (`interrupted.logic.test.ts` asserts the same list).
    const DEMO_WAITING: [&str; 4] = [
        "app-fernway",
        "app-tallowind",
        "app-glasswing",
        "app-kestrel",
    ];

    #[test]
    fn the_shell_and_the_page_agree_on_the_demo_data() {
        let demo: Value =
            serde_json::from_str(include_str!("../../../ui/src/host/fixtures/demo.json")).unwrap();
        let apps = demo["apps"].as_array().cloned().unwrap_or_default();
        assert!(apps.len() > 10, "the demo fixture's applications");
        let ids: Vec<String> = waiting_in(&apps).into_iter().map(|w| w.id).collect();
        assert_eq!(ids, DEMO_WAITING);
        // The not confirmed one (Pinecrest) is the deck's NEEDS YOU but not the update's.
        assert!(
            apps.iter()
                .any(|a| a["id"] == "app-pinecrest" && a["status"] == "uncertain")
        );
    }

    #[test]
    fn running_still_refuses_first_and_as_before() {
        let items = vec![
            app("a", "working", &[]),
            app("b", "needsYou", &["question"]),
        ];
        for ack in [
            Acknowledged::No,
            Acknowledged::All,
            Acknowledged::These(vec!["b".into()]),
        ] {
            let e = install_refusal(&items, &ack).expect("refused");
            assert_eq!(e.code, ErrorCode::Conflict);
            assert_eq!(
                e.message,
                "1 application is running. Install when it finishes."
            );
            assert_eq!(e.data, None);
        }
    }

    #[test]
    fn waiting_refuses_without_the_acknowledgement() {
        let items = vec![
            app("a", "needsYou", &["question"]),
            app("b", "readyToSubmit", &["approveSubmit"]),
            app("c", "submitted", &[]),
        ];
        let e = install_refusal(&items, &Acknowledged::No).expect("refused");
        assert_eq!(e.code, ErrorCode::Conflict);
        assert_eq!(
            e.message,
            "2 applications are waiting on you. Updating closes their browser tabs. Nostavio fills each form again when you continue with it."
        );
        let named = e.data.unwrap()["waiting"].clone();
        assert_eq!(named.as_array().map(Vec::len), Some(2));
        assert_eq!(named[1]["id"], json!("b"));

        // `Update anyway`: whatever waits now.
        assert!(install_refusal(&items, &Acknowledged::All).is_none());
        assert!(install_refusal(&items, &Acknowledged::from_flag(true)).is_none());
        assert!(install_refusal(&items, &Acknowledged::from_flag(false)).is_some());
        // Given with a download: one that started waiting since is not covered.
        assert!(
            install_refusal(&items, &Acknowledged::These(vec!["a".into(), "b".into()])).is_none()
        );
        let since =
            install_refusal(&items, &Acknowledged::These(vec!["a".into()])).expect("refused");
        assert_eq!(
            since.data.unwrap()["waiting"].as_array().map(Vec::len),
            Some(2)
        );
        // Nothing waiting, nothing running: no extra step.
        assert!(install_refusal(&[app("c", "submitted", &[])], &Acknowledged::No).is_none());
        assert!(install_refusal(&[], &Acknowledged::These(Vec::new())).is_none());
    }

    #[test]
    fn the_waiting_sentence_counts() {
        assert_eq!(
            waiting_sentence(1),
            "1 application is waiting on you. Updating closes its browser tab. Nostavio fills its form again when you continue with it."
        );
        assert_eq!(
            waiting_sentence(3),
            "3 applications are waiting on you. Updating closes their browser tabs. Nostavio fills each form again when you continue with it."
        );
        assert!(!waiting_sentence(2).contains('\u{2014}'));
    }

    #[test]
    fn notes_are_plain_and_capped() {
        assert_eq!(
            plain_notes("  Fixes.\r\nFaster.\u{7}\u{1b}[31m  "),
            "Fixes.\nFaster.[31m"
        );
        let long = "é".repeat(NOTES_MAX + 50);
        let cut = plain_notes(&long);
        assert_eq!(cut.chars().count(), NOTES_MAX);
        assert!(cut.ends_with('…'));
        assert_eq!(
            plain_notes("<b>bold</b>"),
            "<b>bold</b>",
            "left as text; the page never renders HTML"
        );
    }

    #[test]
    fn quiet_and_loud_check_failures() {
        assert_eq!(check_sentence(&UpdaterError::ReleaseNotFound), None);
        assert_eq!(check_sentence(&UpdaterError::TargetsNotFound(vec![])), None);
        assert_eq!(
            check_sentence(&UpdaterError::Network("refused".into())),
            None
        );
        let bad_json = serde_json::from_str::<Value>("{").unwrap_err();
        assert!(check_sentence(&UpdaterError::Serialization(bad_json)).is_some());
        assert_eq!(
            download_sentence(&UpdaterError::MissingSignedVersion),
            "The download did not pass the signature check, so nothing was installed."
        );
        assert_eq!(
            download_sentence(&UpdaterError::SignedVersionMismatch {
                signed: "0.1.0".into(),
                announced: "0.2.0".into()
            }),
            "The download did not pass the signature check, so nothing was installed."
        );
        assert_eq!(
            download_sentence(&UpdaterError::Network("x".into())),
            DOWNLOAD_STOPPED
        );
    }

    #[test]
    fn the_view_is_flat_for_the_page() {
        let v = UpdateView {
            current: "0.1.0".into(),
            checked_at: Some(5),
            phase: Phase::Downloading {
                offer: Offer {
                    version: "0.2.0".into(),
                    notes: "n".into(),
                    date: None,
                },
                received: 10,
                total: Some(40),
            },
        };
        assert_eq!(
            serde_json::to_value(&v).unwrap(),
            json!({ "current": "0.1.0", "checkedAt": 5, "state": "downloading", "offer": { "version": "0.2.0", "notes": "n", "date": null }, "received": 10, "total": 40 })
        );
        let n = UpdateView {
            current: "0.1.0".into(),
            checked_at: None,
            phase: Phase::NotInstalled,
        };
        assert_eq!(
            serde_json::to_value(&n).unwrap(),
            json!({ "current": "0.1.0", "checkedAt": null, "state": "notInstalled" })
        );
    }

    #[test]
    fn folders_compare_without_quotes_case_or_a_trailing_separator() {
        assert!(same_folder(
            Path::new("C:\\tmp\\Nv-Test-Not-Here"),
            Path::new("\"c:\\tmp\\nv-test-not-here\\\"")
        ));
        assert!(!same_folder(
            Path::new("C:\\tmp\\a"),
            Path::new("C:\\tmp\\b")
        ));
    }

    #[test]
    fn a_development_build_is_not_an_installed_copy() {
        // `cargo test` binaries are not marked by the bundler.
        assert!(!installed_copy("Nostavio"));
    }
}
