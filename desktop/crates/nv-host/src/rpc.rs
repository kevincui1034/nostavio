//! The router: one line per wire method, each to a typed handler, behind one authorization
//! table ([`ACCESS`]) that says who may call every method. Auth-phase methods (`hello`, `prove`,
//! `pair.begin`) and `subscribe` are handled by the connection in `server.rs`.
//!
//! To implement a method, fill its service function; do not change this table unless a method
//! is added to nv-proto. A new method must also get a line in [`ACCESS`] (a test walks
//! `nv_proto::METHOD_NAMES`), so nothing becomes callable without a decision.

use std::future::Future;
use std::sync::Arc;

use nv_core::{ImportSource, RepoKind, RuleSet, RuleTable};
use nv_proto::{ErrorCode, Method, ProtoError, methods, parse_params};
use serde_json::Value;

use crate::ctx::{HostCtx, Principal};
use crate::reads;
use crate::server::FrameSlot;

/// Who may call a method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Only before authentication: `hello`, `prove`, `pair.begin`.
    PreAuth,
    /// The local window and every paired device.
    Paired,
    /// The window on the host PC only (pairing control, revocation, anything that opens a
    /// window on the host or reads a file named by the caller).
    LocalOnly,
    /// The local window; paired devices too, but never with a path on the host's disk
    /// (`repos.connect` with a local folder). A remote client must not make the host read an
    /// arbitrary file.
    PairedNoHostPath,
    /// The local window; paired devices too, but never naming a company's domain (`boards.add`
    /// with `domain`): the domain decides which site the host fetches an icon from, so only the
    /// host PC sets it. Params a device sends that cannot be read are refused too.
    PairedNoDomain,
    /// Round 5 (`nostavio-round5-build.md` §2.5): the local window; paired devices too, but
    /// only with a file they upload (`upload`), never a host path or folder (`path`, a notes
    /// folder). Unreadable params from a device are refused.
    PairedUploadOnly,
    /// Round 5 (§2.5): the local window; paired devices too, but never changing the project
    /// finder's scan rules (`rules.set` / `rules.import` carrying `scan`, `rules.reset` of
    /// every table or of `scan`). Unreadable params from a device are refused.
    PairedNoScan,
}

/// Round 5 (`nostavio-chat-permissions.md` §5, `nostavio-round5-build.md` §2.6): the methods a
/// connection that holds only the local token and did not come through the shell's bridge
/// ([`Principal::BareLocal`]) may not call; it is read-only for them, and as `Local` for
/// everything else. Who is the bridge is decided once, at `hello` (`server::peer`).
pub const BRIDGE_ONLY: &[&str] = &[
    "apps.approve_submit",
    "sessions.set_trust",
    "agent_perms.set",
    "chat.decide",
];

/// Round 5, area D: methods refused to a bare local-token connection on top of
/// [`BRIDGE_ONLY`], because each would launder it into an approval: `batch.approve` lets a
/// batch of submissions go without asking (an `apps.approve_submit` for many), and
/// `pair.start` / `pair.confirm` would let it pair a device of its own, which may then call
/// everything a paired device may (including `chat.decide`). Round 6:
/// `automation.check_confinement`, whose recorded pass is what lets an agent other than Claude
/// Code fill form fields (an approval of that agent). Web view (`nostavio-web-view-link.md`
/// §4): `website.link_start` and `website.link_view` (the only ways to the pending code),
/// `website.link_cancel`, `website.unlink` and `website.set_token`: a connection that read the
/// local token could otherwise link this PC to an account of its own choosing, point the status
/// upload at a token of its own, or turn the link off. Where status is sent is the host PC's
/// decision alone (`settings.set` also refuses `siteUrl` and the status address from anyone
/// but the real window: `reads::settings_set`). Security round (H7): `website.github_offer`,
/// the answer to a GitHub name a re-check showed (looking it up is the user's choice).
/// `setup.install_claude`: it installs a program on this PC, so it takes the user's own click
/// in the real window.
pub const BRIDGE_ONLY_EXTRA: &[&str] = &[
    "batch.approve",
    "pair.start",
    "pair.confirm",
    "automation.check_confinement",
    "website.link_start",
    "website.link_view",
    "website.link_cancel",
    "website.unlink",
    "website.set_token",
    "website.github_offer",
    "setup.install_claude",
];

/// Every wire method and who may call it.
pub const ACCESS: &[(&str, Access)] = &[
    // auth and stream
    ("hello", Access::PreAuth),
    ("prove", Access::PreAuth),
    ("pair.begin", Access::PreAuth),
    ("subscribe", Access::Paired),
    // sys and settings
    ("sys.status", Access::Paired),
    ("settings.get", Access::Paired),
    ("settings.set", Access::Paired),
    ("setup.chrome_profile", Access::LocalOnly),
    // Installing Claude Code and opening its sign-in start a program on this PC: the host PC's
    // window only (the install never from a bare local-token connection: `BRIDGE_ONLY_EXTRA`).
    ("setup.install_claude", Access::LocalOnly),
    ("setup.sign_in_claude", Access::LocalOnly),
    // applications
    ("apps.list", Access::Paired),
    ("apps.add_links", Access::Paired),
    ("apps.add_posting", Access::Paired),
    ("apps.answer", Access::Paired),
    ("apps.edit_answer", Access::Paired),
    ("apps.approve_version", Access::Paired),
    ("apps.approve_submit", Access::Paired),
    ("apps.stop", Access::Paired),
    ("apps.retry", Access::Paired),
    ("apps.reconcile", Access::Paired),
    ("apps.resume_pdf", Access::Paired),
    // batch grants
    ("batch.create", Access::Paired),
    ("batch.approve", Access::Paired),
    ("batch.revoke", Access::Paired),
    ("grants.list", Access::Paired),
    // roles
    ("roles.list", Access::Paired),
    ("roles.refresh", Access::Paired),
    // bank
    ("bank.get", Access::Paired),
    ("bank.import_resume", Access::LocalOnly),
    ("bank.update", Access::Paired),
    ("bank.rebuild_template", Access::LocalOnly),
    ("bank.approve_template", Access::Paired),
    ("skills.add", Access::Paired),
    ("skills.remove", Access::Paired),
    ("skills.confirm", Access::Paired),
    ("skills.dismiss", Access::Paired),
    ("repos.connect", Access::PairedNoHostPath),
    ("repos.sync", Access::Paired),
    ("repos.remove", Access::Paired),
    ("answers.set", Access::Paired),
    ("versions.pdf", Access::Paired),
    // usage
    ("usage.get", Access::Paired),
    // website: the status upload's token (never readable back by anyone)
    ("website.set_token", Access::LocalOnly),
    // Web view: the link to the user's account on the website is made and undone on the host
    // PC only (and never by a bare local-token connection: `BRIDGE_ONLY_EXTRA`).
    ("website.link_start", Access::LocalOnly),
    ("website.link_view", Access::LocalOnly),
    ("website.link_cancel", Access::LocalOnly),
    ("website.unlink", Access::LocalOnly),
    ("website.github_offer", Access::LocalOnly),
    // terminals: pairing grants every terminal (the plan's "full control of the PC")
    ("term.list", Access::Paired),
    ("term.open", Access::Paired),
    ("term.attach", Access::Paired),
    ("term.input", Access::Paired),
    ("term.resize", Access::Paired),
    ("term.close", Access::Paired),
    // takeover
    ("tab.takeover_start", Access::Paired),
    ("tab.input", Access::Paired),
    ("tab.takeover_end", Access::Paired),
    // pairing and devices
    ("pair.start", Access::LocalOnly),
    ("pair.confirm", Access::LocalOnly),
    ("devices.list", Access::Paired),
    ("devices.revoke", Access::LocalOnly),
    // round 3: the jobs catalog
    ("jobs.search", Access::Paired),
    ("jobs.points", Access::Paired),
    ("jobs.get", Access::Paired),
    ("jobs.mark", Access::Paired),
    ("jobs.seen", Access::Paired),
    // round 3: boards and companies (a domain is the host PC's to set)
    ("boards.list", Access::Paired),
    ("boards.resolve", Access::Paired),
    ("boards.add", Access::PairedNoDomain),
    ("boards.remove", Access::Paired),
    ("companies.icons", Access::Paired),
    ("companies.set_domain", Access::LocalOnly),
    // round 3: tracking
    ("tracking.list", Access::Paired),
    ("tracking.set", Access::Paired),
    ("apps.snapshot", Access::Paired),
    ("apps.export", Access::Paired),
    // round 3: portals (switching a site to automatic happens on the host PC only)
    ("portal_notes.list", Access::Paired),
    ("portal_notes.decide", Access::Paired),
    ("portal_notes.add", Access::Paired),
    ("portal_notes.remove", Access::Paired),
    ("sessions.list", Access::Paired),
    ("sessions.set_trust", Access::LocalOnly),
    // round 4: the bank (bulk confirm and dismiss, bullet edits)
    ("bank.confirm_skills", Access::Paired),
    ("bank.dismiss_skills", Access::Paired),
    ("bank.confirm_bullets", Access::Paired),
    ("bank.remove_bullet", Access::Paired),
    // round 5: bring your work in (a device uploads its files; it never scans this PC)
    ("import.read", Access::PairedUploadOnly),
    ("import.read_with_ai", Access::PairedUploadOnly),
    ("import.review", Access::Paired),
    ("import.apply", Access::Paired),
    ("import.find_projects", Access::LocalOnly),
    // Stopping the scan of this PC is the host PC's too.
    ("import.stop_find", Access::LocalOnly),
    ("import.github", Access::Paired),
    ("import.draft_bullets", Access::Paired),
    ("history.list", Access::Paired),
    ("history.remove", Access::Paired),
    // round 5: rules (the scan rules are the host PC's) and the AI switches (preferences)
    ("rules.get", Access::Paired),
    ("rules.set", Access::PairedNoScan),
    ("rules.reset", Access::PairedNoScan),
    ("rules.export", Access::Paired),
    ("rules.import", Access::PairedNoScan),
    ("ai_use.get", Access::Paired),
    ("ai_use.set", Access::Paired),
    // round 5: chat (a device reads, sends and answers cards; the preset and lists are the
    // host PC's, like the portal trust switches)
    ("chat.list", Access::Paired),
    ("chat.get", Access::Paired),
    ("chat.new", Access::Paired),
    ("chat.send", Access::Paired),
    ("chat.stop", Access::Paired),
    ("chat.decide", Access::Paired),
    ("chat.rename", Access::Paired),
    ("chat.remove", Access::Paired),
    ("chat.open_terminal", Access::Paired),
    ("chat.release", Access::Paired),
    ("agent_perms.get", Access::Paired),
    ("agent_perms.set", Access::LocalOnly),
    // round 5 addendum: any detected agent (listing is open to every client; refreshing and
    // changing a chat's model or agent are as `chat.send`)
    ("agents.list", Access::Paired),
    ("agents.refresh", Access::Paired),
    ("chat.set_model", Access::Paired),
    ("chat.set_agent", Access::Paired),
    // round 6: which agent runs each use (a preference, like `ai_use.set`)
    ("automation.set", Access::Paired),
    // round 6: the confinement check runs agents on this PC and its pass lets one fill forms,
    // so it is the host PC's (and never a bare local-token connection's: `BRIDGE_ONLY_EXTRA`)
    ("automation.check_confinement", Access::LocalOnly),
    ("automation.cancel_check", Access::LocalOnly),
    // Web view: the GitHub projects found on connect go to the import review, like
    // `import.github`'s.
    ("import.take_found", Access::Paired),
];

/// The access rule for a method; `None` for an unknown method.
pub fn access(method: &str) -> Option<Access> {
    ACCESS.iter().find(|(m, _)| *m == method).map(|(_, a)| *a)
}

/// Whether `who` (`None`: not authenticated yet) may call `method` with `params`.
pub fn authorize(who: Option<&Principal>, method: &str, params: &Value) -> Result<(), ProtoError> {
    let Some(rule) = access(method) else {
        return Err(ProtoError::new(
            ErrorCode::UnknownMethod,
            format!("unknown method {method}"),
        ));
    };
    let Some(who) = who else {
        return match rule {
            Access::PreAuth => Ok(()),
            _ => Err(ProtoError::unauthorized("send hello first")),
        };
    };
    match (rule, who) {
        (Access::PreAuth, _) => Err(ProtoError::bad_request("already authenticated")),
        // Round 5: the local token alone, without the window, approves nothing.
        (_, Principal::BareLocal)
            if BRIDGE_ONLY.contains(&method) || BRIDGE_ONLY_EXTRA.contains(&method) =>
        {
            tracing::info!("{method} from a local-token connection that is not the window");
            Err(ProtoError::new(
                ErrorCode::Forbidden,
                format!("{method} is answered in the Nostavio window or on a paired device only"),
            ))
        }
        (_, Principal::Local | Principal::BareLocal) | (Access::Paired, Principal::Device(_)) => {
            Ok(())
        }
        (Access::LocalOnly, Principal::Device(_)) => Err(local_only_error(method)),
        (Access::PairedNoHostPath, Principal::Device(_)) => {
            if names_host_path(method, params) {
                // A sentence, like every other `repos.*` failure (round 4, D8).
                tracing::info!("{method} with a folder on the host, from a paired device");
                Err(ProtoError::new(
                    ErrorCode::Forbidden,
                    "A folder can be connected only on the PC it is on.",
                ))
            } else {
                Ok(())
            }
        }
        (Access::PairedNoDomain, Principal::Device(_)) => {
            if names_domain(method, params) {
                Err(ProtoError::new(
                    ErrorCode::Forbidden,
                    format!("{method} with a company domain is only available on the host PC"),
                ))
            } else {
                Ok(())
            }
        }
        (Access::PairedUploadOnly, Principal::Device(_)) => {
            if import_names_host(method, params) {
                Err(ProtoError::new(
                    ErrorCode::Forbidden,
                    "From another device, upload the file. Folders are read on their own PC.",
                ))
            } else {
                Ok(())
            }
        }
        (Access::PairedNoScan, Principal::Device(_)) => {
            if touches_scan(method, params) {
                Err(ProtoError::new(
                    ErrorCode::Forbidden,
                    "Where projects are looked for is set on that PC only.",
                ))
            } else {
                Ok(())
            }
        }
    }
}

/// Round 5: `import.read` / `import.read_with_ai` from a device are allowed only with an
/// uploaded file and no host path, and (`import.read`) only for a file source (a résumé, a
/// LinkedIn export, a tracker): never a notes folder, the PC's projects or GitHub. Unreadable
/// params are refused.
fn import_names_host(method: &str, params: &Value) -> bool {
    match method {
        "import.read" => match parse_params::<methods::ImportRead>(params.clone()) {
            Ok(p) => {
                let file_source = matches!(
                    p.source,
                    ImportSource::Resume { .. }
                        | ImportSource::LinkedIn { .. }
                        | ImportSource::Applications { .. }
                );
                p.path.is_some() || p.upload.is_none() || !file_source
            }
            Err(_) => true,
        },
        "import.read_with_ai" => match parse_params::<methods::ImportReadWithAi>(params.clone()) {
            Ok(p) => p.path.is_some() || p.upload.is_none(),
            Err(_) => true,
        },
        _ => false,
    }
}

/// Round 5: whether a rules change from a device would change the scan rules (or cannot be
/// read).
fn touches_scan(method: &str, params: &Value) -> bool {
    match method {
        "rules.set" => parse_params::<methods::RulesSet>(params.clone())
            .map_or(true, |p| p.rules.touches_scan()),
        "rules.reset" => parse_params::<methods::RulesReset>(params.clone()).map_or(true, |p| {
            p.tables.is_empty() || p.tables.contains(&RuleTable::Scan)
        }),
        "rules.import" => parse_params::<methods::RulesImport>(params.clone()).map_or(true, |p| {
            serde_json::from_slice::<RuleSet>(p.data.as_slice()).map_or(true, |r| r.touches_scan())
        }),
        _ => false,
    }
}

/// `boards.add` from a device: refused when it names a domain (any non-empty value), or when
/// its params cannot be read.
fn names_domain(method: &str, params: &Value) -> bool {
    if method != methods::BoardsAdd::NAME {
        return false;
    }
    match parse_params::<methods::BoardsAdd>(params.clone()) {
        Ok(p) => p.domain.is_some_and(|d| !d.trim().is_empty()),
        Err(_) => true,
    }
}

fn local_only_error(method: &str) -> ProtoError {
    ProtoError::new(
        ErrorCode::Forbidden,
        format!("{method} is only available on the host PC"),
    )
}

/// `repos.connect` from a device: only an `https://` clone URL, never a local folder (or a
/// `file:` URL, or anything the parser cannot read).
fn names_host_path(method: &str, params: &Value) -> bool {
    if method != methods::ReposConnect::NAME {
        return false;
    }
    match parse_params::<methods::ReposConnect>(params.clone()) {
        Ok(p) => {
            let source = p.source.trim().to_ascii_lowercase();
            p.kind != RepoKind::Github || !source.starts_with("https://")
        }
        Err(_) => true,
    }
}

/// The live connection a request came in on (takeover needs it to send frames back).
#[derive(Clone)]
pub struct ConnInfo {
    pub id: u64,
    /// Where `tab.frame` for this connection goes (latest frame only).
    pub frames: Arc<FrameSlot>,
}

/// Who is calling, and over which connection.
#[derive(Clone)]
pub struct Caller {
    pub principal: Principal,
    /// `None` for in-process calls (tests, the tray).
    pub conn: Option<ConnInfo>,
}

impl Caller {
    pub fn local() -> Caller {
        Caller {
            principal: Principal::Local,
            conn: None,
        }
    }
}

/// Parse params for `M`, run `f`, serialize its result.
async fn call<M, F, Fut>(params: Value, f: F) -> Result<Value, ProtoError>
where
    M: Method,
    F: FnOnce(M::Params) -> Fut,
    Fut: Future<Output = Result<M::Result, ProtoError>>,
{
    let p = parse_params::<M>(params)?;
    let r = f(p).await?;
    serde_json::to_value(&r).map_err(|e| ProtoError::internal(format!("{}: {e}", M::NAME)))
}

/// Handle one authenticated request from an in-process caller (no connection).
pub async fn dispatch(
    ctx: &Arc<HostCtx>,
    who: &Principal,
    method: &str,
    params: Value,
) -> Result<Value, ProtoError> {
    let caller = Caller {
        principal: who.clone(),
        conn: None,
    };
    dispatch_as(ctx, &caller, method, params).await
}

/// Handle one authenticated request. Checks [`ACCESS`] first.
pub async fn dispatch_as(
    ctx: &Arc<HostCtx>,
    caller: &Caller,
    method: &str,
    params: Value,
) -> Result<Value, ProtoError> {
    use methods as m;
    let who = &caller.principal;
    match access(method) {
        // Connection-level methods never reach the router.
        Some(Access::PreAuth) => {
            return Err(ProtoError::bad_request(format!(
                "{method} is handled by the connection"
            )));
        }
        _ if method == m::Subscribe::NAME => {
            return Err(ProtoError::bad_request(format!(
                "{method} is handled by the connection"
            )));
        }
        _ => authorize(Some(who), method, &params)?,
    }
    let s = &ctx.services;
    match method {
        // ---- sys and settings (implemented)
        "sys.status" => {
            call::<m::SysStatus, _, _>(params, |_| async move { reads::sys_status(ctx) }).await
        }
        "settings.get" => {
            call::<m::SettingsGet, _, _>(params, |_| async move { reads::settings_get(ctx) }).await
        }
        "settings.set" => {
            call::<m::SettingsSet, _, _>(
                params,
                |p| async move { reads::settings_set(ctx, who, p) },
            )
            .await
        }
        "setup.chrome_profile" => {
            call::<m::SetupChromeProfile, _, _>(params, |_| s.setup.chrome_profile(ctx)).await
        }
        "setup.install_claude" => {
            call::<m::SetupInstallClaude, _, _>(params, |_| s.setup.install_claude(ctx)).await
        }
        "setup.sign_in_claude" => {
            call::<m::SetupSignInClaude, _, _>(params, |_| s.setup.sign_in_claude(ctx)).await
        }

        // ---- applications
        "apps.list" => {
            call::<m::AppsList, _, _>(params, |p| async move { reads::apps_list(ctx, p) }).await
        }
        "apps.add_links" => {
            call::<m::AppsAddLinks, _, _>(params, |p| s.queue.add_links(ctx, p)).await
        }
        "apps.add_posting" => {
            call::<m::AppsAddPosting, _, _>(params, |p| s.queue.add_postings(ctx, p)).await
        }
        "apps.answer" => call::<m::AppsAnswer, _, _>(params, |p| s.queue.answer(ctx, p)).await,
        "apps.edit_answer" => {
            call::<m::AppsEditAnswer, _, _>(params, |p| s.queue.edit_answer(ctx, p)).await
        }
        "apps.approve_version" => {
            call::<m::AppsApproveVersion, _, _>(params, |p| s.queue.approve_version(ctx, p)).await
        }
        "apps.approve_submit" => {
            call::<m::AppsApproveSubmit, _, _>(params, |p| s.queue.approve_submit(ctx, p)).await
        }
        "apps.stop" => call::<m::AppsStop, _, _>(params, |p| s.queue.stop(ctx, p)).await,
        "apps.retry" => call::<m::AppsRetry, _, _>(params, |p| s.queue.retry(ctx, p)).await,
        "apps.reconcile" => {
            call::<m::AppsReconcile, _, _>(params, |p| s.queue.reconcile(ctx, p)).await
        }
        "apps.resume_pdf" => {
            call::<m::AppsResumePdf, _, _>(
                params,
                |p| async move { reads::apps_resume_pdf(ctx, p) },
            )
            .await
        }

        // ---- batch grants
        "batch.create" => {
            call::<m::BatchCreate, _, _>(params, |p| s.queue.batch_create(ctx, p)).await
        }
        "batch.approve" => {
            call::<m::BatchApprove, _, _>(params, |p| s.queue.batch_approve(ctx, p)).await
        }
        "batch.revoke" => {
            call::<m::BatchRevoke, _, _>(params, |p| s.queue.batch_revoke(ctx, p)).await
        }
        "grants.list" => {
            call::<m::GrantsList, _, _>(params, |_| async move { reads::grants_list(ctx) }).await
        }

        // ---- roles
        "roles.list" => {
            call::<m::RolesList, _, _>(params, |p| async move { reads::roles_list(ctx, p) }).await
        }
        "roles.refresh" => call::<m::RolesRefresh, _, _>(params, |_| s.feed.refresh(ctx)).await,

        // ---- bank
        "bank.get" => {
            call::<m::BankGet, _, _>(params, |_| async move { reads::bank_get(ctx) }).await
        }
        "bank.import_resume" => {
            call::<m::BankImportResume, _, _>(params, |p| s.bank.import_resume(ctx, p)).await
        }
        "bank.update" => call::<m::BankUpdate, _, _>(params, |p| s.bank.update(ctx, p)).await,
        "bank.rebuild_template" => {
            call::<m::BankRebuildTemplate, _, _>(params, |p| s.bank.rebuild_template(ctx, p)).await
        }
        "bank.approve_template" => {
            call::<m::BankApproveTemplate, _, _>(params, |p| s.bank.approve_template(ctx, p)).await
        }
        "skills.add" => call::<m::SkillsAdd, _, _>(params, |p| s.bank.skill_add(ctx, p)).await,
        "skills.remove" => {
            call::<m::SkillsRemove, _, _>(params, |p| s.bank.skill_remove(ctx, p)).await
        }
        "skills.confirm" => {
            call::<m::SkillsConfirm, _, _>(params, |p| s.bank.skill_confirm(ctx, p)).await
        }
        "skills.dismiss" => {
            call::<m::SkillsDismiss, _, _>(params, |p| s.bank.skill_dismiss(ctx, p)).await
        }
        "repos.connect" => {
            call::<m::ReposConnect, _, _>(params, |p| s.bank.repo_connect(ctx, p)).await
        }
        "repos.sync" => call::<m::ReposSync, _, _>(params, |p| s.bank.repo_sync(ctx, p)).await,
        "repos.remove" => {
            call::<m::ReposRemove, _, _>(params, |p| s.bank.repo_remove(ctx, p)).await
        }
        "answers.set" => call::<m::AnswersSet, _, _>(params, |p| s.bank.answer_set(ctx, p)).await,
        "versions.pdf" => {
            call::<m::VersionsPdf, _, _>(params, |p| async move { reads::versions_pdf(ctx, p) })
                .await
        }

        // ---- usage
        "usage.get" => {
            call::<m::UsageGet, _, _>(params, |_| async move { reads::usage_get(ctx) }).await
        }

        // ---- website
        "website.set_token" => {
            call::<m::WebsiteSetToken, _, _>(params, |p| s.status_upload.set_token_rpc(ctx, p))
                .await
        }

        "website.link_start" => {
            call::<m::WebsiteLinkStart, _, _>(params, |_| s.web_view.link_start(ctx)).await
        }
        "website.link_view" => {
            call::<m::WebsiteLinkView, _, _>(
                params,
                |_| async move { Ok(s.web_view.link_view(ctx)) },
            )
            .await
        }
        "website.link_cancel" => {
            call::<m::WebsiteLinkCancel, _, _>(params, |_| s.web_view.link_cancel(ctx)).await
        }
        "website.unlink" => {
            call::<m::WebsiteUnlink, _, _>(params, |_| s.web_view.unlink(ctx)).await
        }
        "website.github_offer" => {
            call::<m::WebsiteGithubOffer, _, _>(params, |p| s.web_view.github_offer(ctx, p)).await
        }
        "import.take_found" => {
            call::<m::ImportTakeFound, _, _>(params, |_| async move { s.web_view.take_found(ctx) })
                .await
        }

        // ---- terminals
        "term.list" => call::<m::TermList, _, _>(params, |_| s.terminals.list(ctx)).await,
        "term.open" => call::<m::TermOpen, _, _>(params, |p| s.terminals.open(ctx, p)).await,
        "term.attach" => call::<m::TermAttach, _, _>(params, |p| s.terminals.attach(ctx, p)).await,
        "term.input" => call::<m::TermInput, _, _>(params, |p| s.terminals.input(ctx, p)).await,
        "term.resize" => call::<m::TermResize, _, _>(params, |p| s.terminals.resize(ctx, p)).await,
        "term.close" => call::<m::TermClose, _, _>(params, |p| s.terminals.close(ctx, p)).await,

        // ---- takeover
        "tab.takeover_start" => {
            call::<m::TabTakeoverStart, _, _>(params, |p| s.takeover.start(ctx, caller, p)).await
        }
        "tab.input" => {
            call::<m::TabInput, _, _>(params, |p| s.takeover.input(ctx, caller, p)).await
        }
        "tab.takeover_end" => {
            call::<m::TabTakeoverEnd, _, _>(params, |p| s.takeover.end(ctx, caller, p)).await
        }

        // ---- pairing and devices
        "pair.start" => call::<m::PairStart, _, _>(params, |_| s.pairing.start(ctx)).await,
        "pair.confirm" => call::<m::PairConfirm, _, _>(params, |p| s.pairing.confirm(ctx, p)).await,
        "devices.list" => {
            call::<m::DevicesList, _, _>(params, |_| async move { reads::devices_list(ctx) }).await
        }
        "devices.revoke" => {
            call::<m::DevicesRevoke, _, _>(params, |p| s.pairing.revoke(ctx, p)).await
        }

        // ---- round 3: the jobs catalog (services/jobs.rs, owner A)
        "jobs.search" => call::<m::JobsSearch, _, _>(params, |p| s.jobs.search(ctx, p)).await,
        "jobs.points" => call::<m::JobsPoints, _, _>(params, |p| s.jobs.points(ctx, p)).await,
        "jobs.get" => call::<m::JobsGet, _, _>(params, |p| s.jobs.get(ctx, p)).await,
        "jobs.mark" => call::<m::JobsMark, _, _>(params, |p| s.jobs.mark(ctx, p)).await,
        "jobs.seen" => call::<m::JobsSeen, _, _>(params, |_| s.jobs.seen(ctx)).await,

        // ---- round 3: boards and companies (services/{boards,companies}.rs, owner B)
        "boards.list" => call::<m::BoardsList, _, _>(params, |_| s.boards.list(ctx)).await,
        "boards.resolve" => {
            call::<m::BoardsResolve, _, _>(params, |p| s.boards.resolve(ctx, p)).await
        }
        "boards.add" => call::<m::BoardsAdd, _, _>(params, |p| s.boards.add(ctx, p)).await,
        "boards.remove" => call::<m::BoardsRemove, _, _>(params, |p| s.boards.remove(ctx, p)).await,
        "companies.icons" => {
            call::<m::CompaniesIcons, _, _>(params, |p| s.companies.icons(ctx, p)).await
        }
        "companies.set_domain" => {
            call::<m::CompaniesSetDomain, _, _>(params, |p| s.companies.set_domain(ctx, p)).await
        }

        // ---- round 3: tracking (services/tracking.rs, owner B)
        "tracking.list" => call::<m::TrackingList, _, _>(params, |_| s.tracking.list(ctx)).await,
        "tracking.set" => call::<m::TrackingSet, _, _>(params, |p| s.tracking.set(ctx, p)).await,
        "apps.snapshot" => {
            call::<m::AppsSnapshot, _, _>(params, |p| s.tracking.snapshot(ctx, p)).await
        }
        "apps.export" => call::<m::AppsExport, _, _>(params, |p| s.tracking.export(ctx, p)).await,

        // ---- round 3: portals (services/{portal_notes,sessions}.rs, owner E)
        "portal_notes.list" => {
            call::<m::PortalNotesList, _, _>(params, |_| s.portal_notes.list(ctx)).await
        }
        "portal_notes.decide" => {
            call::<m::PortalNotesDecide, _, _>(params, |p| s.portal_notes.decide(ctx, p)).await
        }
        "portal_notes.add" => {
            call::<m::PortalNotesAdd, _, _>(params, |p| s.portal_notes.add(ctx, p)).await
        }
        "portal_notes.remove" => {
            call::<m::PortalNotesRemove, _, _>(params, |p| s.portal_notes.remove(ctx, p)).await
        }
        "sessions.list" => call::<m::SessionsList, _, _>(params, |_| s.sessions.list(ctx)).await,
        "sessions.set_trust" => {
            call::<m::SessionsSetTrust, _, _>(params, |p| s.sessions.set_trust(ctx, p)).await
        }

        // ---- round 4: the bank (services/bank.rs; round 4: host implementer)
        "bank.confirm_skills" => {
            call::<m::BankConfirmSkills, _, _>(params, |p| s.bank.confirm_skills(ctx, p)).await
        }
        "bank.dismiss_skills" => {
            call::<m::BankDismissSkills, _, _>(params, |p| s.bank.dismiss_skills(ctx, p)).await
        }
        "bank.confirm_bullets" => {
            call::<m::BankConfirmBullets, _, _>(params, |p| s.bank.confirm_bullets(ctx, p)).await
        }
        "bank.remove_bullet" => {
            call::<m::BankRemoveBullet, _, _>(params, |p| s.bank.remove_bullet(ctx, p)).await
        }

        // ---- round 5: bring your work in (services/import.rs; round 5: area C)
        "import.read" => call::<m::ImportRead, _, _>(params, |p| s.import.read(ctx, p)).await,
        "import.read_with_ai" => {
            call::<m::ImportReadWithAi, _, _>(params, |p| s.import.read_with_ai(ctx, p)).await
        }
        "import.review" => {
            call::<m::ImportReviewBatches, _, _>(params, |p| s.import.review(ctx, p)).await
        }
        "import.apply" => call::<m::ImportApply, _, _>(params, |p| s.import.apply(ctx, p)).await,
        "import.find_projects" => {
            call::<m::ImportFindProjects, _, _>(params, |_| s.import.find_projects(ctx)).await
        }
        "import.stop_find" => {
            call::<m::ImportStopFind, _, _>(params, |_| s.import.stop_find(ctx)).await
        }
        "import.github" => call::<m::ImportGithub, _, _>(params, |p| s.import.github(ctx, p)).await,
        "import.draft_bullets" => {
            call::<m::ImportDraftBullets, _, _>(params, |p| s.import.draft_bullets(ctx, p)).await
        }
        "history.list" => {
            call::<m::HistoryList, _, _>(params, |_| s.import.history_list(ctx)).await
        }
        "history.remove" => {
            call::<m::HistoryRemove, _, _>(params, |p| s.import.history_remove(ctx, p)).await
        }

        // ---- round 5: rules and AI use (services/{rules,ai_use}.rs; round 5: area C)
        "rules.get" => call::<m::RulesGet, _, _>(params, |_| s.rules.get(ctx)).await,
        "rules.set" => call::<m::RulesSet, _, _>(params, |p| s.rules.set(ctx, p)).await,
        "rules.reset" => call::<m::RulesReset, _, _>(params, |p| s.rules.reset(ctx, p)).await,
        "rules.export" => call::<m::RulesExport, _, _>(params, |_| s.rules.export(ctx)).await,
        "rules.import" => call::<m::RulesImport, _, _>(params, |p| s.rules.import(ctx, p)).await,
        "ai_use.get" => call::<m::AiUseGet, _, _>(params, |_| s.ai_use.get(ctx)).await,
        "ai_use.set" => call::<m::AiUseSet, _, _>(params, |p| s.ai_use.set(ctx, p)).await,

        // ---- round 5: chat and what Claude may do (services/{chat,agent_perms}.rs; area D)
        "chat.list" => call::<m::ChatList, _, _>(params, |_| s.chat.list(ctx)).await,
        "chat.get" => call::<m::ChatGet, _, _>(params, |p| s.chat.get(ctx, p)).await,
        // A paired device picks among the host's recent chat folders (it gets the caller).
        "chat.new" => call::<m::ChatNew, _, _>(params, |p| s.chat.new_chat(ctx, caller, p)).await,
        "chat.send" => call::<m::ChatSend, _, _>(params, |p| s.chat.send(ctx, p)).await,
        "chat.stop" => call::<m::ChatStop, _, _>(params, |p| s.chat.stop(ctx, p)).await,
        "chat.decide" => {
            call::<m::ChatDecide, _, _>(params, |p| s.chat.decide(ctx, caller, p)).await
        }
        "chat.rename" => call::<m::ChatRename, _, _>(params, |p| s.chat.rename(ctx, p)).await,
        "chat.remove" => call::<m::ChatRemove, _, _>(params, |p| s.chat.remove(ctx, p)).await,
        "chat.open_terminal" => {
            call::<m::ChatOpenTerminal, _, _>(params, |p| s.chat.open_terminal(ctx, p)).await
        }
        "chat.release" => call::<m::ChatRelease, _, _>(params, |p| s.chat.release(ctx, p)).await,
        "agent_perms.get" => {
            call::<m::AgentPermsGet, _, _>(params, |_| s.agent_perms.get(ctx)).await
        }
        "agent_perms.set" => {
            call::<m::AgentPermsSet, _, _>(params, |p| s.agent_perms.set(ctx, caller, p)).await
        }

        // ---- round 5 addendum: any detected agent (services/{agents,chat}.rs)
        "agents.list" => call::<m::AgentsList, _, _>(params, |_| s.agents.list(ctx)).await,
        "agents.refresh" => call::<m::AgentsRefresh, _, _>(params, |_| s.agents.refresh(ctx)).await,
        "chat.set_model" => {
            call::<m::ChatSetModel, _, _>(params, |p| s.chat.set_model(ctx, p)).await
        }
        "chat.set_agent" => {
            call::<m::ChatSetAgent, _, _>(params, |p| s.chat.set_agent(ctx, p)).await
        }

        // ---- round 6: automation on any agent (services/automation.rs)
        "automation.set" => {
            call::<m::AutomationSet, _, _>(params, |p| s.automation.set(ctx, p)).await
        }
        "automation.check_confinement" => {
            call::<m::AutomationCheckConfinement, _, _>(params, |p| {
                s.automation.check_confinement(ctx, p)
            })
            .await
        }
        "automation.cancel_check" => {
            call::<m::AutomationCancelCheck, _, _>(params, |_| s.automation.cancel_check(ctx)).await
        }

        other => Err(ProtoError::new(
            ErrorCode::UnknownMethod,
            format!("unknown method {other}"),
        )),
    }
}
