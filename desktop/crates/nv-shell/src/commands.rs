//! The bridge contract (design spec section 4). Every command takes its arguments in
//! snake_case, exactly as the spec names them (`invoke("term_attach", { session_id, on_data })`),
//! and rejects with `{ code, message, data? }` ([`BridgeError`]).
//!
//! | Command | Arguments | Resolves to |
//! |---|---|---|
//! | `host_call` | `method`, `params` | the method's JSON result |
//! | `host_state` | | [`HostState`] |
//! | `host_list` | | [`HostEntry`]`[]` |
//! | `host_switch` | `id` (`"local"` or a saved id) | [`HostEntry`]`[]` |
//! | `host_forget` | `id` | [`HostEntry`]`[]` |
//! | `host_pair` | `addr`, `code` | the saved [`HostEntry`], once that PC accepts |
//! | `host_pair_cancel` | | null; a waiting `host_pair` rejects and never switches |
//! | `pick_file` | `kind`: `resume`, `template`, `folder` | a path, or null |
//! | `open_pdf` | `application_id` (or `version_id`) | the written path |
//! | `open_path` | `path` (a PDF, Word or TeX file this window wrote, or this PC's host named) | null |
//! | `open_url` | `url` (`https:` and `http:` only, with a host and no user name or password) | null |
//! | `save_file` | `file_name`, `mime`, `data` (base64) | the path the user chose, or null; main window only, `.csv` only |
//! | `term_attach` | `session_id`, `on_data` (Channel) | `TermAttachResult` without the scrollback |
//! | `term_detach` | `session_id` | null |
//! | `takeover_open` | `application_id`, `company?` | null |
//! | `takeover_frames` | `application_id`, `on_frame` (Channel) | null |
//! | `update_state` | | `UpdateView` (main window only, as the four below) |
//! | `update_check` | | `UpdateView` once the check is over |
//! | `update_download` | `install`, `acknowledged_waiting?` | `UpdateView` at once (the download runs on) |
//! | `update_cancel` | | `UpdateView`; a running download stops and the update is offered again |
//! | `update_install` | `acknowledged_waiting?` | refused while an application runs here, or waits on the user without `acknowledged_waiting: true`; else the window closes |
//!
//! Events: `host://event` (an `EventEnvelope`, except `term.output` and `tab.frame`, which go
//! down their channels), `host://conn` (a `ConnView`), `host://refetch`, `update://state` (an
//! `UpdateView`, [`crate::updates`]).

use std::path::PathBuf;
use std::sync::Arc;

use nv_proto::{Bytes, TermAttachResult};
use serde_json::Value;
use tauri::State;
use tauri::ipc::{Channel, InvokeResponseBody};

use crate::files::{self, PickKind};
use crate::state::{BridgeError, HostEntry, HostState, Shell};
use crate::takeover;
use crate::updates::{Acknowledged, UpdateView, Updates};

type Shared<'a> = State<'a, Arc<Shell>>;
type Ups<'a> = State<'a, Arc<Updates>>;

#[tauri::command(rename_all = "snake_case")]
pub fn update_state(updates: Ups<'_>) -> UpdateView {
    updates.view()
}

#[tauri::command(rename_all = "snake_case")]
pub async fn update_check(
    app: tauri::AppHandle,
    updates: Ups<'_>,
) -> Result<UpdateView, BridgeError> {
    let updates = updates.inner().clone();
    Ok(updates.check(&app).await)
}

#[tauri::command(rename_all = "snake_case")]
pub fn update_download(
    app: tauri::AppHandle,
    updates: Ups<'_>,
    shell: Shared<'_>,
    install: bool,
    acknowledged_waiting: Option<bool>,
) -> UpdateView {
    updates.inner().clone().download(
        &app,
        shell.inner(),
        install,
        acknowledged_waiting == Some(true),
    )
}

#[tauri::command(rename_all = "snake_case")]
pub fn update_cancel(updates: Ups<'_>) -> UpdateView {
    updates.cancel()
}

/// `acknowledged_waiting: true` only after the user pressed `Update anyway`; absent, any
/// application waiting on the user refuses the install ([`crate::updates::install_refusal`]).
#[tauri::command(rename_all = "snake_case")]
pub async fn update_install(
    app: tauri::AppHandle,
    updates: Ups<'_>,
    shell: Shared<'_>,
    acknowledged_waiting: Option<bool>,
) -> Result<UpdateView, BridgeError> {
    let (updates, shell) = (updates.inner().clone(), shell.inner().clone());
    let ack = Acknowledged::from_flag(acknowledged_waiting == Some(true));
    updates.install(&app, &shell, ack).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn host_call(
    shell: Shared<'_>,
    method: String,
    params: Value,
) -> Result<Value, BridgeError> {
    shell.call(&method, params).await
}

#[tauri::command(rename_all = "snake_case")]
pub fn host_state(shell: Shared<'_>) -> HostState {
    shell.state()
}

#[tauri::command(rename_all = "snake_case")]
pub fn host_list(shell: Shared<'_>) -> Vec<HostEntry> {
    shell.list()
}

#[tauri::command(rename_all = "snake_case")]
pub fn host_switch(shell: Shared<'_>, id: String) -> Result<Vec<HostEntry>, BridgeError> {
    shell.switch_to(&id)?;
    Ok(shell.list())
}

#[tauri::command(rename_all = "snake_case")]
pub fn host_forget(shell: Shared<'_>, id: String) -> Result<Vec<HostEntry>, BridgeError> {
    shell.forget(&id)?;
    Ok(shell.list())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn host_pair(
    shell: Shared<'_>,
    addr: String,
    code: String,
) -> Result<HostEntry, BridgeError> {
    let shell = shell.inner().clone();
    shell.pair(&addr, &code).await
}

/// `Cancel` while `WAITING FOR THAT PC`: abandons the attempt. If that PC accepts later, the
/// window does not switch to it (the waiting `host_pair` rejects with `pair_rejected`).
#[tauri::command(rename_all = "snake_case")]
pub fn host_pair_cancel(shell: Shared<'_>) {
    shell.cancel_pair();
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pick_file(shell: Shared<'_>, kind: PickKind) -> Result<Option<String>, BridgeError> {
    files::pick(&shell, kind).await
}

/// Round 5: several files of the kinds named (`files::FileKind`), optionally starting in a
/// folder; `[]` when cancelled. A rules file comes back with its text.
#[tauri::command(rename_all = "snake_case")]
pub async fn pick_files(
    shell: Shared<'_>,
    kinds: Vec<files::FileKind>,
    multiple: bool,
    dir: Option<String>,
) -> Result<Vec<files::PickedFile>, BridgeError> {
    let args = files::pick_files_args(&kinds, multiple, dir.as_deref())?;
    files::pick_many(&shell, args).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn open_pdf(
    shell: Shared<'_>,
    application_id: Option<String>,
    version_id: Option<String>,
) -> Result<String, BridgeError> {
    files::open_pdf(&shell, application_id, version_id).await
}

#[tauri::command(rename_all = "snake_case")]
pub fn open_path(shell: Shared<'_>, path: String) -> Result<(), BridgeError> {
    files::open_path(&shell, &PathBuf::from(path))
}

#[tauri::command(rename_all = "snake_case")]
pub fn open_url(url: String) -> Result<(), BridgeError> {
    files::open_url(&url)
}

/// The export's Save dialog (`EXPORT` under the manifest's tally). `data` is the export's bytes
/// as `apps.export` returned them (base64); the path comes from the user, never the page.
#[tauri::command(rename_all = "snake_case")]
pub async fn save_file(
    shell: Shared<'_>,
    file_name: String,
    mime: String,
    data: Bytes,
) -> Result<Option<String>, BridgeError> {
    files::save(&shell, &file_name, &mime, data).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn term_attach(
    shell: Shared<'_>,
    session_id: String,
    on_data: Channel<InvokeResponseBody>,
) -> Result<TermAttachResult, BridgeError> {
    let shell = shell.inner().clone();
    shell.terms.attach(&shell, session_id, on_data).await
}

#[tauri::command(rename_all = "snake_case")]
pub fn term_detach(shell: Shared<'_>, session_id: String) {
    shell.terms.detach(&session_id);
}

/// Async: creating a window from a synchronous command deadlocks on Windows.
#[tauri::command(rename_all = "snake_case")]
pub async fn takeover_open(
    shell: Shared<'_>,
    application_id: String,
    company: Option<String>,
) -> Result<(), BridgeError> {
    takeover::open(shell.inner(), &application_id, company.as_deref())
}

#[tauri::command(rename_all = "snake_case")]
pub fn takeover_frames(
    shell: Shared<'_>,
    application_id: String,
    on_frame: Channel<InvokeResponseBody>,
) {
    shell.frames.register(&application_id, on_frame);
}
