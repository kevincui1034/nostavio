//! Boards the feed reads (round 3, §3, §6.5): `boards.list`, `boards.resolve`, `boards.add`,
//! `boards.remove`, and the one-time seeding of the `boards` table.
//!
//! `boards.add` with a `domain` from a paired device never reaches here: the authorization table
//! refuses it (`rpc::Access::PairedNoDomain`).
//!
//! - At first start the table is seeded once (kv [`SEEDED_KEY`]): from `Settings::boards` when
//!   the user has set any, else from the starter list (`desktop/fixtures/boards.json`). Removing
//!   every board later never brings the starter list back.
//! - `boards.resolve` is pure: `nv_core::portal::board_from_url` (through [`board_of`]), no
//!   network.
//! - `boards.add` makes ONE listing GET through the feed (the fixed API host of Greenhouse,
//!   Lever or Ashby, a slug of `[a-z0-9._-]` only) to check the board exists, stores it (source
//!   `User`) with its company, publishes `boards.updated`, and asks the catalog for a sweep
//!   through the existing refresh path (`roles.refresh`).
//! - `boards.remove` removes the row and closes the board's open jobs; the catalog prunes them
//!   on its normal schedule (never one with an application or a saved mark).
//!
//! Owner: B (boards, icons, tracking).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nv_core::{BoardCandidate, BoardRef, BoardSource, BoardStatus, DomainSource, Portal};
use nv_proto::{BoardAddParams, BoardKeyParams, BoardUrlParams, Empty, Event, ProtoError};

use crate::ctx::{HostCtx, store_err};
use crate::run::util::publish;

/// The starter boards (public companies only), seeded when `Settings::boards` is empty.
pub const STARTER_BOARDS: &str = include_str!("../../../../fixtures/boards.json");

/// kv: the `boards` table was seeded once.
pub const SEEDED_KEY: &str = "boards.seeded";

#[derive(Default)]
pub struct BoardsService {
    seeded: AtomicBool,
}

/// A careers page link as a board, through area C's `portal::board_from_url` (kept behind this
/// one function).
pub fn board_of(url: &str) -> Option<BoardRef> {
    nv_core::portal::board_from_url(url)
}

/// The systems the feed reads.
pub fn feed_reads(portal: Portal) -> bool {
    matches!(portal, Portal::Greenhouse | Portal::Lever | Portal::Ashby)
}

/// A board slug as the feed takes it: `[a-z0-9._-]`, 1 to 100 characters.
pub fn clean_slug(slug: &str) -> Option<String> {
    let s = slug.trim().to_ascii_lowercase();
    let ok = nv_feed::is_slug(&s)
        && s.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        });
    ok.then_some(s)
}

/// A company domain as typed on the host PC: a bare public DNS name (a pasted `https://www.x/`
/// is reduced to its host). `Ok(None)` for an empty value.
pub fn clean_domain(d: Option<&str>) -> Result<Option<String>, ProtoError> {
    let Some(raw) = d.map(str::trim).filter(|d| !d.is_empty()) else {
        return Ok(None);
    };
    let lower = raw.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // A pasted link may carry a port; credentials are never a domain.
    let host = if rest.contains('@') {
        rest
    } else {
        rest.split(':').next().unwrap_or_default()
    };
    let host = host.trim_end_matches('.');
    let host = host.strip_prefix("www.").unwrap_or(host).to_string();
    if nv_feed::icon::is_public_domain(&host) {
        Ok(Some(host))
    } else {
        Err(ProtoError::bad_request(
            "not a public domain name (for example `fernway.com`)",
        ))
    }
}

fn not_read_reason(portal: Portal) -> String {
    format!("{portal} careers sites are not read by the jobs feed")
}

impl BoardsService {
    /// At start: seed the table once.
    pub fn start(&self, ctx: &Arc<HostCtx>) {
        if let Err(e) = self.ensure_seeded(ctx) {
            tracing::warn!("seeding the boards: {}", e.message);
        }
    }

    /// Seed the `boards` table once per database (`Settings::boards`, else the starter list).
    /// The demo workspace comes with its own boards. Returns how many were added.
    pub fn ensure_seeded(&self, ctx: &Arc<HostCtx>) -> Result<u32, ProtoError> {
        if self.seeded.load(Ordering::SeqCst) {
            return Ok(0);
        }
        let added = {
            let store = ctx.store()?;
            if store.kv_get(SEEDED_KEY).map_err(store_err)?.is_some() {
                self.seeded.store(true, Ordering::SeqCst);
                return Ok(0);
            }
            let added = if ctx.demo {
                0
            } else {
                let settings = store.get_settings().map_err(store_err)?;
                let (boards, source) = if settings.boards.is_empty() {
                    let starter = nv_feed::load_boards(STARTER_BOARDS).map_err(|e| {
                        ProtoError::internal(format!("the starter boards do not parse: {e}"))
                    })?;
                    (starter, BoardSource::Starter)
                } else {
                    (settings.boards, BoardSource::Settings)
                };
                store
                    .seed_boards(&boards, source, ctx.now())
                    .map_err(store_err)?
            };
            store.kv_set(SEEDED_KEY, "1").map_err(store_err)?;
            added
        };
        self.seeded.store(true, Ordering::SeqCst);
        if added > 0 {
            tracing::info!(added, "boards seeded");
            self.publish_all(ctx);
        }
        Ok(added)
    }

    fn publish_all(&self, ctx: &Arc<HostCtx>) {
        let boards = ctx.store().and_then(|s| s.boards().map_err(store_err));
        match boards {
            Ok(b) => publish(ctx, Event::BoardsUpdated(b)),
            Err(e) => tracing::warn!("boards for boards.updated: {}", e.message),
        }
    }

    /// `boards.list`: every board with its sweep health.
    pub async fn list(&self, ctx: &Arc<HostCtx>) -> Result<Vec<BoardStatus>, ProtoError> {
        self.ensure_seeded(ctx)?;
        ctx.reader()?.boards().map_err(store_err)
    }

    /// `boards.resolve`: what a careers page link is (`portal::board_from_url`), never fetched.
    /// Owner: B.
    pub async fn resolve(
        &self,
        ctx: &Arc<HostCtx>,
        p: BoardUrlParams,
    ) -> Result<BoardCandidate, ProtoError> {
        let url = p.url.trim();
        if url.is_empty() || url.len() > 2048 {
            return Ok(BoardCandidate {
                board: None,
                already_added: false,
                reason: "Paste a careers page link".into(),
            });
        }
        let Some(mut b) = board_of(url) else {
            return Ok(BoardCandidate {
                board: None,
                already_added: false,
                reason: "Not a careers page the app reads".into(),
            });
        };
        if !feed_reads(b.portal) {
            return Ok(BoardCandidate {
                board: None,
                already_added: false,
                reason: not_read_reason(b.portal),
            });
        }
        let Some(slug) = clean_slug(&b.board) else {
            return Ok(BoardCandidate {
                board: None,
                already_added: false,
                reason: "The board name in this link is not one the app can read".into(),
            });
        };
        b.board = slug;
        b.domain = None;
        let existing = ctx.reader()?.board(b.portal, &b.board).map_err(store_err)?;
        if let Some(e) = &existing
            && b.company.trim().is_empty()
        {
            b.company = e.company.clone();
        }
        Ok(BoardCandidate {
            already_added: existing.is_some(),
            board: Some(b),
            reason: String::new(),
        })
    }

    /// `boards.add`: store the board (and its company, with the domain when given on the host
    /// PC), sweep it once, publish `boards.updated`. Owner: B.
    pub async fn add(
        &self,
        ctx: &Arc<HostCtx>,
        p: BoardAddParams,
    ) -> Result<BoardStatus, ProtoError> {
        let c = self
            .resolve(ctx, BoardUrlParams { url: p.url.clone() })
            .await?;
        let Some(b) = c.board else {
            return Err(ProtoError::bad_request(c.reason));
        };
        self.add_board(ctx, b, p.company, p.domain).await
    }

    /// The add after the link is resolved: validate, one listing GET, store, publish, sweep.
    pub async fn add_board(
        &self,
        ctx: &Arc<HostCtx>,
        board: BoardRef,
        company: Option<String>,
        domain: Option<String>,
    ) -> Result<BoardStatus, ProtoError> {
        self.ensure_seeded(ctx)?;
        if !feed_reads(board.portal) {
            return Err(ProtoError::bad_request(not_read_reason(board.portal)));
        }
        let slug = clean_slug(&board.board)
            .ok_or_else(|| ProtoError::bad_request("not a board name the app can read"))?;
        let domain = clean_domain(domain.as_deref())?;
        let company = company
            .map(|c| c.trim().chars().take(120).collect::<String>())
            .filter(|c| !c.is_empty())
            .or_else(|| Some(board.company.trim().to_string()).filter(|c| !c.is_empty()))
            .unwrap_or_else(|| slug.clone());
        let board = BoardRef {
            portal: board.portal,
            board: slug,
            company,
            domain: domain.clone(),
        };
        if ctx
            .store()?
            .board(board.portal, &board.board)
            .map_err(store_err)?
            .is_some()
        {
            return Err(ProtoError::conflict(format!(
                "{}:{} is already in the list",
                board.portal, board.board
            )));
        }

        // One listing GET to the board's fixed API host: the board must exist.
        let listing = ctx
            .deps
            .feed
            .list_board_counted(&board)
            .await
            .map_err(|e| match e {
                nv_feed::FeedError::Status { status: 404, .. } => ProtoError::bad_request(format!(
                    "{} has no board named `{}`",
                    board.portal, board.board
                )),
                nv_feed::FeedError::Unsupported(_) => {
                    ProtoError::bad_request("not a board the app can read")
                }
                other => ProtoError::bad_request(format!("the board could not be read: {other}")),
            })?;

        let now = ctx.now();
        let status = {
            let store = ctx.store()?;
            store
                .seed_boards(std::slice::from_ref(&board), BoardSource::User, now)
                .map_err(store_err)?;
            let status = store
                .board(board.portal, &board.board)
                .map_err(store_err)?
                .ok_or_else(|| ProtoError::internal("the board was not stored"))?;
            if let Some(d) = &domain {
                store
                    .set_company_domain(&status.company_id, Some(d), DomainSource::User)
                    .map_err(store_err)?;
            }
            store
                .record_sweep(
                    board.portal,
                    &board.board,
                    &nv_store::SweepOutcome::Ok {
                        open: listing.postings.len() as u32,
                    },
                    now,
                )
                .map_err(store_err)?;
            store
                .board(board.portal, &board.board)
                .map_err(store_err)?
                .ok_or_else(|| ProtoError::internal("the board was not stored"))?
        };
        self.publish_all(ctx);
        // The catalog sweeps through its own refresh path (one sweep at a time).
        if let Err(e) = ctx.services.feed.refresh(ctx).await {
            tracing::warn!("sweep after adding a board: {}", e.message);
        }
        Ok(status)
    }

    /// `boards.remove`. Owner: B.
    pub async fn remove(&self, ctx: &Arc<HostCtx>, p: BoardKeyParams) -> Result<Empty, ProtoError> {
        let closed = {
            let store = ctx.store()?;
            store.remove_board(p.portal, &p.board).map_err(store_err)?;
            store
                .close_board_jobs(p.portal, &p.board, ctx.now())
                .map_err(store_err)?
        };
        self.publish_all(ctx);
        if closed > 0 {
            let rev = ctx.services.jobs.bump_rev();
            let total = ctx
                .reader()
                .ok()
                .and_then(|s| s.jobs_count().ok())
                .unwrap_or_default();
            publish(
                ctx,
                Event::JobsUpdated {
                    total,
                    new: 0,
                    rev,
                    updated_at: ctx.now(),
                },
            );
        }
        Ok(Empty {})
    }
}
