//! Portal notes (round 3, §3, §5.5): `portal_notes.list`, `.decide`, `.add`, `.remove`, and the
//! host's own observations.
//!
//! - Host-observed facts ([`observe_endpoint`]: a step save the gate let through, method and path
//!   shape only, never a body, a query or a host) and agent proposals ([`propose`]) are stored
//!   `Proposed`. The same fact seen again only counts up (`seen`).
//! - Only accepted notes are replayed to the agent ([`replay`]), and only on the same portal and
//!   company site (plus the portal-wide ones), at most 12, each at most 160 characters with web
//!   addresses removed (the prompt builder enforces both again).
//! - A user's own note (`portal_notes.add`) is stored `Accepted`, source `User`.
//! - Accepting a note never changes the gate: the tab's gate policy comes from the portal's
//!   static profile only (`run::wizard`), never from a note.
//! - Accepted `OptionName` notes feed option matching for their own company site only
//!   ([`option_synonyms`], used by `run::wizard`'s step plan): a note "X sits under Y" maps a
//!   standing answer X to the site's option Y, only when Y is one of the field's options and X
//!   fits none of them by itself.
//!
//! Every change publishes `portal_notes.updated` (the whole list).
//!
//! Owner: E (host driver). (The store side, `nv-store/src/portal_notes.rs`, is B's.)

use std::sync::Arc;

use nv_agent::{MAX_NOTE_CHARS, MAX_NOTES, ProposedNote, SiteNote, strip_urls};
use nv_core::{Portal, PortalNote, PortalNoteKind, PortalNoteSource, PortalNoteState};
use nv_proto::{Empty, Event, NoteAddParams, NoteDecideParams, NoteIdParams, ProtoError};

use crate::ctx::{HostCtx, store_err};
use crate::run::util::{new_id, publish};

#[derive(Default)]
pub struct PortalNotesService {}

impl PortalNotesService {
    /// `portal_notes.list`: every note, newest first.
    pub async fn list(&self, ctx: &Arc<HostCtx>) -> Result<Vec<PortalNote>, ProtoError> {
        ctx.reader()?.portal_notes().map_err(store_err)
    }

    /// `portal_notes.decide`: accept or reject. Accepting never changes the gate.
    pub async fn decide(
        &self,
        ctx: &Arc<HostCtx>,
        p: NoteDecideParams,
    ) -> Result<PortalNote, ProtoError> {
        let n = ctx
            .store()?
            .decide_portal_note(&p.id, p.accept, ctx.now())
            .map_err(store_err)?;
        publish_notes(ctx);
        Ok(n)
    }

    /// `portal_notes.add`: a user note, stored `Accepted`. Web addresses are removed and the text
    /// cut to 160 characters; an `Endpoint` note is the host's own and is refused.
    pub async fn add(
        &self,
        ctx: &Arc<HostCtx>,
        p: NoteAddParams,
    ) -> Result<PortalNote, ProtoError> {
        if p.kind == PortalNoteKind::Endpoint {
            return Err(ProtoError::bad_request(
                "endpoint notes are recorded by the host only",
            ));
        }
        let text = clean(&p.text, MAX_NOTE_CHARS);
        if text.is_empty() {
            return Err(ProtoError::bad_request("a note needs some text"));
        }
        let now = ctx.now();
        let n = PortalNote {
            id: new_id("note"),
            portal: p.portal,
            tenant: p.tenant.trim().to_lowercase(),
            kind: p.kind,
            state: PortalNoteState::Accepted,
            source: PortalNoteSource::User,
            application_id: None,
            field: clean(&p.field, 200),
            text,
            seen: 0,
            created: now,
            decided: Some(now),
        };
        ctx.store()?.upsert_portal_note(&n).map_err(store_err)?;
        publish_notes(ctx);
        Ok(n)
    }

    /// `portal_notes.remove`.
    pub async fn remove(&self, ctx: &Arc<HostCtx>, p: NoteIdParams) -> Result<Empty, ProtoError> {
        ctx.store()?.remove_portal_note(&p.id).map_err(store_err)?;
        publish_notes(ctx);
        Ok(Empty {})
    }
}

fn clean(s: &str, max: usize) -> String {
    strip_urls(s)
        .chars()
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Publish `portal_notes.updated` with every note.
pub fn publish_notes(ctx: &Arc<HostCtx>) {
    match ctx
        .store()
        .and_then(|s| s.portal_notes().map_err(store_err))
    {
        Ok(all) => publish(ctx, Event::PortalNotesUpdated(all)),
        Err(e) => tracing::warn!("notes for portal_notes.updated: {}", e.message),
    }
}

/// Store one observation (`observe_note`: a new fact is `Proposed`, a known one counts up).
/// Returns whether it was new.
fn observe(ctx: &Arc<HostCtx>, n: PortalNote) -> bool {
    let Ok(store) = ctx.store() else { return false };
    match store.observe_note(&n) {
        Ok(saved) => saved.seen == 0,
        Err(e) => {
            tracing::warn!("storing a portal note: {e}");
            false
        }
    }
}

/// What a request the gate let through was, by its path shape only: a sign-in (or
/// registration), a résumé parse, an upload, or a step save. `None` when the shape does not say
/// (the note then names the method and the shape and nothing more). Judged on the last segment
/// that is not an id, plus `.../step/{id}`.
pub fn request_kind(path_shape: &str) -> Option<&'static str> {
    let segs: Vec<String> = path_shape
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase().replace(['-', '_', '.'], ""))
        .collect();
    let last = segs.iter().rev().find(|s| *s != "{id}")?;
    let step_with_id = segs.len() >= 2
        && segs[segs.len() - 1] == "{id}"
        && matches!(
            segs[segs.len() - 2].as_str(),
            "step" | "steps" | "page" | "section"
        );
    if step_with_id {
        return Some("Step save");
    }
    match last.as_str() {
        "login" | "logon" | "signin" | "signon" | "register" | "registration" | "signup"
        | "createaccount" | "authenticate" | "auth" | "session" | "sessions" | "password"
        | "verify" | "otp" | "mfa" => Some("Sign-in"),
        "parse" | "parser" | "parseresume" | "resumeparse" => Some("Parse"),
        "upload" | "uploads" | "attachment" | "attachments" | "file" | "files" | "resume"
        | "resumes" | "cv" | "document" | "documents" => Some("Upload"),
        "step" | "steps" | "page" | "section" | "save" | "savedraft" | "draft" | "continue"
        | "next" => Some("Step save"),
        _ => None,
    }
}

/// An endpoint note's text: `Sign-in · POST /wd/acme/careers/login`, or `PUT /x/{id}` alone
/// when the shape does not say what it was.
pub fn endpoint_text(method: &str, path_shape: &str) -> String {
    match request_kind(path_shape) {
        Some(kind) => format!("{kind} · {method} {path_shape}"),
        None => format!("{method} {path_shape}"),
    }
}

/// A request the gate let through on a wizard's tab (`StepPassed`: a step save, and also the
/// user's own sign-in, an upload or a parse while an allowance was live): method and path shape
/// only, as a host-sourced `Endpoint` note, worded by what the shape shows ([`endpoint_text`]).
/// Shown to the user as `REQUESTS SEEN` under the site, never as a note to judge.
pub fn observe_endpoint(
    ctx: &Arc<HostCtx>,
    portal: Portal,
    tenant: &str,
    application_id: &str,
    method: &str,
    path_shape: &str,
) {
    let method = method.trim().to_ascii_uppercase();
    let shape: String = path_shape.chars().take(150).collect();
    if shape.is_empty() {
        return;
    }
    let n = PortalNote {
        id: String::new(),
        portal,
        tenant: tenant.to_string(),
        kind: PortalNoteKind::Endpoint,
        state: PortalNoteState::Proposed,
        source: PortalNoteSource::Host,
        application_id: Some(application_id.to_string()),
        text: endpoint_text(&method, &shape),
        field: method,
        seen: 0,
        created: ctx.now(),
        decided: None,
    };
    if observe(ctx, n) {
        publish_notes(ctx);
    }
}

/// The path shapes (with their method) this company site's requests were seen on (every
/// `Endpoint` note, whatever it was worded as; older notes read `Step saves go to PUT /x`).
pub fn step_save_shapes(ctx: &Arc<HostCtx>, portal: Portal, tenant: &str) -> Vec<(String, String)> {
    let Ok(store) = ctx.store() else {
        return Vec::new();
    };
    store
        .portal_notes()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| {
            n.kind == PortalNoteKind::Endpoint
                && n.source == PortalNoteSource::Host
                && n.portal == portal
                && n.tenant == tenant
        })
        .filter_map(|n| endpoint_of(&n))
        .collect()
}

/// `(method, path shape)` of an `Endpoint` note: the shape follows the method (the note's
/// `field`) in the text.
fn endpoint_of(n: &PortalNote) -> Option<(String, String)> {
    let method = n.field.trim();
    if method.is_empty() {
        let rest = n.text.strip_prefix("Step saves go to ")?;
        let (m, shape) = rest.split_once(' ')?;
        return Some((m.to_string(), shape.to_string()));
    }
    let at = n.text.find(&format!("{method} /"))?;
    let shape = n.text[at + method.len() + 1..].trim();
    (!shape.is_empty()).then(|| (method.to_string(), shape.to_string()))
}

/// The agent's proposals for this company site, stored `Proposed` (never replayed until the
/// user accepts one). `check_fill` has already capped and cleaned them.
pub fn propose(
    ctx: &Arc<HostCtx>,
    portal: Portal,
    tenant: &str,
    application_id: &str,
    notes: &[ProposedNote],
) {
    let mut any = false;
    for p in notes.iter().take(MAX_NOTES) {
        if p.kind == PortalNoteKind::Endpoint {
            continue;
        }
        let text = clean(&p.text, MAX_NOTE_CHARS);
        if text.is_empty() {
            continue;
        }
        any |= observe(
            ctx,
            PortalNote {
                id: String::new(),
                portal,
                tenant: tenant.to_string(),
                kind: p.kind,
                state: PortalNoteState::Proposed,
                source: PortalNoteSource::Agent,
                application_id: Some(application_id.to_string()),
                field: clean(&p.field, 200),
                text,
                seen: 0,
                created: ctx.now(),
                decided: None,
            },
        );
    }
    if any {
        publish_notes(ctx);
    }
}

/// The accepted notes replayed to the agent for this company site: at most 12, each at most
/// 160 characters. Host `Endpoint` notes are never replayed (they are for the user).
pub fn replay(ctx: &Arc<HostCtx>, portal: Portal, tenant: &str) -> Vec<SiteNote> {
    let Ok(store) = ctx.store() else {
        return Vec::new();
    };
    store
        .accepted_notes(portal, tenant, (MAX_NOTES * 2) as u32)
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.state == PortalNoteState::Accepted && n.kind != PortalNoteKind::Endpoint)
        .map(|n| SiteNote {
            kind: n.kind,
            field: clean(&n.field, 200),
            text: clean(&n.text, MAX_NOTE_CHARS),
        })
        .filter(|n| !n.text.is_empty())
        .take(MAX_NOTES)
        .collect()
}

/// The option synonyms for this company site, from its accepted `OptionName` notes
/// (`nv_core::answers::option_synonyms`: this tenant's own notes only, never a portal-wide or
/// another site's one; a note whose text states no `X sits under Y` pair adds nothing).
pub fn option_synonyms(
    ctx: &Arc<HostCtx>,
    portal: Portal,
    tenant: &str,
) -> Vec<nv_core::answers::OptionSynonym> {
    if tenant.trim().is_empty() {
        return Vec::new();
    }
    let notes = match ctx.reader() {
        Ok(r) => r.accepted_notes(portal, tenant, 200).unwrap_or_default(),
        Err(_) => return Vec::new(),
    };
    nv_core::answers::option_synonyms(&notes, portal, tenant)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_worded_by_what_their_shape_shows() {
        // The four replica families' requests (live walkthrough): only a step save is a step save.
        let cases = [
            (
                "PUT",
                "/wd/pinecrest/careers/apply/{id}/step/{id}",
                "Step save · PUT /wd/pinecrest/careers/apply/{id}/step/{id}",
            ),
            (
                "POST",
                "/wd/pinecrest/careers/login",
                "Sign-in · POST /wd/pinecrest/careers/login",
            ),
            (
                "POST",
                "/wd/pinecrest/careers/register",
                "Sign-in · POST /wd/pinecrest/careers/register",
            ),
            (
                "POST",
                "/wd/pinecrest/careers/apply/{id}/resume",
                "Upload · POST /wd/pinecrest/careers/apply/{id}/resume",
            ),
            (
                "POST",
                "/wd/pinecrest/careers/apply/{id}/resume/parse",
                "Parse · POST /wd/pinecrest/careers/apply/{id}/resume/parse",
            ),
            (
                "POST",
                "/av/saltmarsh/careers/Sign-In",
                "Sign-in · POST /av/saltmarsh/careers/Sign-In",
            ),
            // The shape does not say: the method and the shape, nothing more.
            (
                "POST",
                "/av/saltmarsh/careers/ApplicationForm",
                "POST /av/saltmarsh/careers/ApplicationForm",
            ),
            (
                "POST",
                "/ic/glasswing/jobs/{id}/candidate",
                "POST /ic/glasswing/jobs/{id}/candidate",
            ),
            ("POST", "/{id}", "POST /{id}"),
        ];
        for (m, shape, want) in cases {
            assert_eq!(endpoint_text(m, shape), want, "{shape}");
        }
    }

    #[test]
    fn the_shape_is_read_back_from_old_and_new_wording() {
        let note = |field: &str, text: &str| PortalNote {
            kind: PortalNoteKind::Endpoint,
            source: PortalNoteSource::Host,
            field: field.into(),
            text: text.into(),
            ..PortalNote::default()
        };
        assert_eq!(
            endpoint_of(&note("PUT", "Step save · PUT /wd/a/step/{id}")),
            Some(("PUT".into(), "/wd/a/step/{id}".into()))
        );
        assert_eq!(
            endpoint_of(&note("POST", "POST /shared/kestrelpay/apply")),
            Some(("POST".into(), "/shared/kestrelpay/apply".into()))
        );
        assert_eq!(
            endpoint_of(&note("PUT", "Step saves go to PUT /x/{id}")),
            Some(("PUT".into(), "/x/{id}".into()))
        );
        assert_eq!(
            endpoint_of(&note("", "Step saves go to POST /y")),
            Some(("POST".into(), "/y".into()))
        );
    }
}
