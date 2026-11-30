//! Small shared pieces: ids, the key-value table as JSON, publishing.
//!
//! Privacy: nothing here logs a value. Errors name tables and ids only.

use std::collections::BTreeMap;
use std::sync::Arc;

use nv_core::{AppStatus, Application};
use nv_proto::{Event, ProtoError};
use nv_store::Store;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::ctx::{HostCtx, store_err};

/// A fresh id, e.g. `need-3f2a9c1b0d4e`.
pub fn new_id(prefix: &str) -> String {
    let u = uuid::Uuid::new_v4().simple().to_string();
    format!("{prefix}-{}", &u[..12])
}

/// A fresh UUID (session ids, run folders).
pub fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// A JSON value from the key-value table, or the default when absent or unreadable.
pub fn kv_json<T: DeserializeOwned + Default>(store: &Store, key: &str) -> T {
    match store.kv_get(key) {
        Ok(Some(s)) => serde_json::from_str(&s).unwrap_or_else(|e| {
            tracing::warn!(
                key,
                "unreadable kv value ({:?}); using the default",
                e.classify()
            );
            T::default()
        }),
        Ok(None) => T::default(),
        Err(e) => {
            tracing::warn!(key, "kv read failed: {e}");
            T::default()
        }
    }
}

pub fn kv_put<T: Serialize>(store: &Store, key: &str, value: &T) -> Result<(), ProtoError> {
    let s = serde_json::to_string(value).map_err(|_| ProtoError::internal("kv encode"))?;
    store.kv_set(key, &s).map_err(store_err)
}

/// Publish one event; a journal failure is logged, never fatal to the caller.
pub fn publish(ctx: &Arc<HostCtx>, event: Event) {
    let name = event.name();
    if let Err(e) = ctx.bus.publish(event, ctx.now()) {
        tracing::error!(event = name, "publish failed: {e}");
    }
}

/// The listing fields every published application carries (`reads::fill_listing`).
pub fn with_listing(ctx: &Arc<HostCtx>, mut app: Application) -> Application {
    if let Ok(store) = ctx.store() {
        let queue: BTreeMap<String, u32> = store
            .queued_ids()
            .unwrap_or_default()
            .into_iter()
            .zip(1u32..)
            .collect();
        let grants: BTreeMap<String, String> = store
            .grants()
            .unwrap_or_default()
            .into_iter()
            .map(|g| (g.id, g.name))
            .collect();
        drop(store);
        crate::reads::fill_listing(&mut app, &queue, &grants);
    }
    app
}

/// Publish `app.updated` for the stored application (listing fields filled).
pub fn publish_app(ctx: &Arc<HostCtx>, app: &Application) {
    let app = with_listing(ctx, app.clone());
    publish(ctx, Event::AppUpdated(app));
}

/// Publish `bank.updated` with the current snapshot.
pub fn publish_bank(ctx: &Arc<HostCtx>) {
    match crate::reads::bank_get(ctx) {
        Ok(snapshot) => publish(ctx, Event::BankUpdated(snapshot)),
        Err(e) => tracing::warn!("bank snapshot for bank.updated: {}", e.message),
    }
}

/// Publish `usage.updated` with the current 30-day summary.
pub fn publish_usage(ctx: &Arc<HostCtx>) {
    match crate::reads::usage_get(ctx) {
        Ok(summary) => publish(ctx, Event::UsageUpdated(summary)),
        Err(e) => tracing::warn!("usage summary for usage.updated: {}", e.message),
    }
}

/// Every application in the given statuses (all pages).
pub fn apps_in(store: &Store, statuses: &[AppStatus]) -> Result<Vec<Application>, ProtoError> {
    let mut out = Vec::new();
    let mut page = 0;
    loop {
        let (items, total) = store
            .applications_page(statuses, page, 500)
            .map_err(store_err)?;
        let n = items.len();
        out.extend(items);
        if n == 0 || out.len() as u32 >= total {
            break;
        }
        page += 1;
    }
    Ok(out)
}

/// The site key used for backoff: `portal:board` of the posting.
pub fn site_of(app: &Application) -> String {
    format!("{}:{}", app.posting.portal, app.posting.board)
}

/// SHA-256 hex of bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}
