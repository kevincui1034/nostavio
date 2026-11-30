//! First-run steps that change the PC (the first-run card's buttons that are not sign-ins).
//!
//! `chrome_profile` creates the dedicated profile folder (`DataDir::chrome_profile`) and opens
//! Chrome on it (a visible window), so the user can sign in to the job sites they use; it
//! answers the resulting `ChromeStatus`. Host PC only. Never the user's own Chrome profile.
//!
//! Owner: nv-host (core).

use std::sync::Arc;

use nv_proto::{ChromeStatus, ErrorCode, ProtoError};

use crate::ctx::HostCtx;

#[derive(Default)]
pub struct Setup {}

impl Setup {
    pub async fn chrome_profile(&self, ctx: &Arc<HostCtx>) -> Result<ChromeStatus, ProtoError> {
        let dir = ctx.data.chrome_profile();
        std::fs::create_dir_all(&dir).map_err(|e| {
            ProtoError::internal(format!(
                "cannot create the Chrome profile folder: {}",
                e.kind()
            ))
        })?;
        if let Some(chrome) = ctx.services.system.chrome()
            && let Err(e) = chrome.get().await
        {
            tracing::warn!("opening Chrome on the dedicated profile: {e}");
            return Err(ProtoError::new(
                ErrorCode::Unavailable,
                format!("Chrome did not open: {e}"),
            ));
        }
        ctx.services.system.invalidate_chrome();
        let mut status = ctx.services.system.chrome_status(ctx);
        status.profile_ready = true;
        Ok(status)
    }
}
