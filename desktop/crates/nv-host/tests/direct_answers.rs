//! Round 7 (`nostavio-direct-answers.md` §5): the three measured replicas (Greenhouse classic,
//! Lever, Workday-like) walked in the headless sandbox with the scripted stand-in, in `Ask me`
//! and in `Automatic`: no agent run for a form field in either mode; `Ask me` asks the questions
//! the agent used to relay, directly, with the suggestion; `Automatic` answers the on-call
//! question `Yes`, takes the disability box's decline option and follows the start rule, each
//! marked `answeredForYou` with its rule, logged, and kept in the library at approval. A field
//! with no readable label still reaches the agent (narrowed) when AI use allows, and becomes a
//! takeover need when it does not. Everything fictional, on 127.0.0.1; skips without Chrome.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use nv_core::{
    AiPosition, AnswerMode, AnswerScope, AppStatus, Application, NeedKind, RowSource, TenantTrust,
};
use nv_host::sandbox::{Family, Replica, SandboxOptions, WizardPosting};
use nv_host::{HostConfig, RunningHost, start};
use nv_proto::*;

const LIMIT: Duration = Duration::from_secs(300);

/// At most two Chromes at once in this binary.
static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

fn chrome_available() -> bool {
    match nv_browser::find_chrome() {
        Ok(_) => true,
        Err(_) => {
            eprintln!("SKIPPED: Chrome was not found on this machine");
            false
        }
    }
}

struct EndChrome(std::path::PathBuf);

impl Drop for EndChrome {
    fn drop(&mut self) {
        let _ = nv_browser::kill_profile_processes(&self.0);
    }
}

fn log_of(a: &Application) -> String {
    a.log
        .iter()
        .map(|l| format!("  {}: {}", l.op, l.summary))
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Single(Replica),
    Workday,
}

/// One question the user was asked: its label, options and suggestion.
#[derive(Debug, Clone)]
struct Asked {
    label: String,
    options: Vec<String>,
    suggestion: Option<String>,
    remember: Option<AnswerScope>,
}

struct Walk {
    app: Application,
    asked: Vec<Asked>,
    /// Needs to fill a field in the takeover view.
    takeovers: Vec<String>,
    library: Vec<nv_core::LibraryAnswer>,
    submits: usize,
    /// What `apps.edit_answer` said (`Ok` or the refusal).
    edited: Option<Result<(), String>>,
    /// The submission's body as the site received it.
    submitted_body: String,
}

/// A careful person's answer: the suggestion when there is one, else a fictional one.
fn answer_for(n: &nv_core::Need) -> String {
    if let Some(s) = &n.suggestion {
        return s.clone();
    }
    if n.options
        .iter()
        .any(|o| o == nv_host::services::ai_use::ASK_YES)
    {
        return nv_host::services::ai_use::ASK_YES.into();
    }
    if !n.options.is_empty() {
        let decline = n.options.iter().find(|o| nv_core::direct::is_decline(o));
        return n
            .options
            .iter()
            .find(|o| o.eq_ignore_ascii_case("yes"))
            .or(decline)
            .unwrap_or(&n.options[0])
            .clone();
    }
    let l = n.prompt.to_lowercase();
    if l.contains("start") {
        "Two weeks after an offer".into()
    } else {
        "A fictional answer".into()
    }
}

struct Setup {
    mode: AnswerMode,
    unlabelled: bool,
    /// The unknown-fields AI switch.
    unknown_fields: AiPosition,
    /// Before approving: change this answer in the submit review (`apps.edit_answer`).
    edit: Option<(&'static str, &'static str)>,
    /// Before approving: the user changes this field on the site itself (its label, the value).
    change_on_site: Option<(&'static str, &'static str)>,
    /// The persona has no disability answer saved (so Automatic mode answers it).
    no_disability: bool,
}

async fn walk(target: Target, setup: Setup) -> Walk {
    let _slot = SLOTS.acquire().await.unwrap();
    let dir = tempfile::Builder::new()
        .prefix("nv-direct-")
        .tempdir()
        .unwrap();
    let _end = EndChrome(dir.path().join("chrome-profile"));
    let host = start(HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        sandbox: Some(SandboxOptions {
            headless: true,
            ..Default::default()
        }),
        ..HostConfig::default()
    })
    .await
    .unwrap();
    let site = host.sandbox_site.clone().unwrap();
    site.set_unlabelled_field(setup.unlabelled);
    {
        let store = host.ctx.store().unwrap();
        let mut s = store.get_settings().unwrap();
        s.answers = setup.mode;
        s.ai_use.unknown_fields = setup.unknown_fields;
        store.set_settings(&s, nv_core::Timestamp::now()).unwrap();
        if setup.no_disability {
            let mut p = store.profile().unwrap();
            p.disability = String::new();
            store.set_profile(&p, nv_core::Timestamp::now()).unwrap();
        }
        store.kv_set(nv_host::run::wizard::FAST_KV, "1").unwrap();
    }
    let ep = LocalEndpoint::read(&host.endpoint_path()).unwrap();
    let (client, _events) = Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap();
    let key = match target {
        Target::Single(r) => {
            let key = nv_core::demo::workspace()
                .postings
                .iter()
                .find(|p| p.key.board == r.board())
                .unwrap()
                .key
                .clone();
            let listed = Instant::now();
            loop {
                let roles = client
                    .call::<methods::RolesList>(RolesListParams { page: 0, size: 50 })
                    .await
                    .unwrap();
                if roles.items.iter().any(|x| x.posting.key == key) {
                    break;
                }
                assert!(listed.elapsed() < Duration::from_secs(60));
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            key
        }
        Target::Workday => {
            qualify(&host);
            let w = WizardPosting::of(Family::Workday);
            client
                .call::<methods::SessionsSetTrust>(SessionTrustParams {
                    portal: Family::Workday.portal(),
                    tenant: w.tenant.into(),
                    trust: TenantTrust {
                        auto_advance: true,
                        auto_submit: true,
                    },
                })
                .await
                .unwrap();
            w.key()
        }
    };
    let added = client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: vec![key],
            source: nv_core::AppSource::Pad,
        })
        .await
        .unwrap();
    let id = added.added[0].id.clone();
    let started = Instant::now();
    let mut seen: BTreeMap<String, ()> = BTreeMap::new();
    let mut asked = Vec::new();
    let mut takeovers = Vec::new();
    let mut approved = false;
    let mut edited: Option<Result<(), String>> = None;
    loop {
        let a = host.ctx.store().unwrap().application(&id).unwrap().unwrap();
        if matches!(
            a.status,
            AppStatus::Submitted | AppStatus::Stopped | AppStatus::Uncertain
        ) {
            break;
        }
        assert!(
            started.elapsed() < LIMIT,
            "timed out at {:?}\n{}",
            a.status,
            log_of(&a)
        );
        let mut done = false;
        for n in &a.needs {
            let first = seen.insert(n.id.clone(), ()).is_none();
            match n.kind {
                NeedKind::ApproveVersion if first => {
                    let _ = client
                        .call::<methods::AppsApproveVersion>(ApproveVersionParams {
                            application_id: a.id.clone(),
                            version_id: n.version_id.clone().or(a.version_id.clone()).unwrap(),
                        })
                        .await;
                }
                NeedKind::ApproveSubmit if a.status == AppStatus::ReadyToSubmit && !approved => {
                    if let Some((label, value)) = setup.change_on_site
                        && !approved
                    {
                        let tab = host.ctx.services.runloop.tab_for(&a.id).unwrap();
                        let form = host.ctx.deps.browser.read_form(&tab).await.unwrap();
                        let f = form
                            .fields
                            .iter()
                            .find(|f| f.label.trim().trim_end_matches('*').trim() == label)
                            .unwrap_or_else(|| panic!("no field {label}"));
                        host.ctx
                            .deps
                            .browser
                            .set_field(&tab, &f.field_ref, value)
                            .await
                            .unwrap();
                    }
                    if let (Some((question, value)), None) = (setup.edit, &edited) {
                        let r = client
                            .call::<methods::AppsEditAnswer>(EditAnswerParams {
                                application_id: a.id.clone(),
                                question: question.into(),
                                value: value.into(),
                            })
                            .await;
                        edited = Some(r.map(|_| ()).map_err(|e| e.to_string()));
                    }
                    approved = true;
                    client
                        .call::<methods::AppsApproveSubmit>(AppIdParams {
                            application_id: a.id.clone(),
                        })
                        .await
                        .unwrap();
                }
                NeedKind::SignIn if first => {
                    site.sign_in(Family::Workday, WizardPosting::of(Family::Workday).tenant);
                    let _ = client
                        .call::<methods::AppsAnswer>(AnswerParams {
                            application_id: a.id.clone(),
                            need_id: n.id.clone(),
                            value: "done".into(),
                            save: false,
                        })
                        .await;
                }
                NeedKind::Question if first => {
                    if !n
                        .options
                        .iter()
                        .any(|o| o == nv_host::services::ai_use::ASK_YES)
                    {
                        asked.push(Asked {
                            label: n.field_label.clone().unwrap_or_else(|| n.prompt.clone()),
                            options: n.options.clone(),
                            suggestion: n.suggestion.clone(),
                            remember: n.remember.clone(),
                        });
                    }
                    let _ = client
                        .call::<methods::AppsAnswer>(AnswerParams {
                            application_id: a.id.clone(),
                            need_id: n.id.clone(),
                            value: answer_for(n),
                            save: true,
                        })
                        .await;
                }
                NeedKind::Consent if first => {
                    let _ = client
                        .call::<methods::AppsAnswer>(AnswerParams {
                            application_id: a.id.clone(),
                            need_id: n.id.clone(),
                            value: nv_core::CONSENT_AGREE.into(),
                            save: false,
                        })
                        .await;
                }
                NeedKind::StepHelp if first => {
                    // A field to fill in the takeover view: recorded, and the walk ends here.
                    takeovers.push(n.prompt.clone());
                    done = true;
                }
                _ => {}
            }
        }
        if done {
            let _ = client
                .call::<methods::AppsStop>(StopParams {
                    application_id: id.clone(),
                    reason: Some("test: the takeover need was seen".into()),
                })
                .await;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let app = host.ctx.store().unwrap().application(&id).unwrap().unwrap();
    let library = host.ctx.store().unwrap().workspace_view().unwrap().library;
    let submits = site.posts().iter().filter(|p| p.submit).count();
    let submitted_body = site
        .posts()
        .iter()
        .filter(|p| p.submit)
        .map(|p| {
            String::from_utf8_lossy(&p.body)
                .replace("%5B", "[")
                .replace("%5D", "]")
                .replace("%20", " ")
                .replace('+', " ")
        })
        .collect::<Vec<_>>()
        .join("\n");
    client.close();
    host.shutdown().await;
    Walk {
        app,
        asked,
        takeovers,
        library,
        submits,
        edited,
        submitted_body,
    }
}

/// An earlier application on the Workday-like company site, submitted with its confirmation, so
/// its switches may be on (as the wizard suites do).
fn qualify(host: &RunningHost) {
    let w = WizardPosting::of(Family::Workday);
    let key = nv_core::PostingKey::new(Family::Workday.portal(), w.key_board, "watched-before");
    let at = nv_core::Timestamp::from_unix(1_700_000_000);
    let app = Application {
        id: "app-watched-pinecrest".into(),
        posting: key,
        company: "Earlier run".into(),
        role: "Earlier role".into(),
        status: AppStatus::Submitted,
        proof: Some(nv_core::Proof {
            confirmation_id: Some("W-1".into()),
            submitted_at: at,
            host: "127.0.0.1".into(),
            resume_file: "resume.pdf".into(),
            answers: Vec::new(),
            fingerprint: "watched".into(),
            headline: "Application received".into(),
            signal: nv_core::ConfirmSignal::Page,
        }),
        created: at,
        updated: at,
        ..Application::default()
    };
    host.ctx.store().unwrap().upsert_application(&app).unwrap();
}

/// No run of the form-filling agent: no `fill` usage, no agent line in the log.
fn no_agent(w: &Walk) {
    assert!(
        !w.app.usage.by_step.contains_key("fill"),
        "the form agent ran: {:?}\n{}",
        w.app.usage.by_step,
        log_of(&w.app)
    );
    assert!(
        !w.app.log.iter().any(|l| l.op == "agent"),
        "{}",
        log_of(&w.app)
    );
}

fn submitted(w: &Walk) {
    assert_eq!(w.app.status, AppStatus::Submitted, "{}", log_of(&w.app));
    assert_eq!(w.submits, 1, "exactly one submit");
}

fn answer<'a>(w: &'a Walk, question: &str) -> &'a nv_core::Answer {
    w.app
        .answers
        .iter()
        .find(|a| a.question.trim().trim_end_matches('*').trim() == question)
        .unwrap_or_else(|| panic!("no answer to {question:?}: {:#?}", w.app.answers))
}

fn ask(mode: AnswerMode) -> Setup {
    Setup {
        mode,
        unlabelled: false,
        unknown_fields: AiPosition::Follow,
        edit: None,
        change_on_site: None,
        no_disability: false,
    }
}

const ON_CALL: &str = "Are you open to working on call one week in six?";
const START: &str = "When could you start?";
const DISABILITY: &str = "Please check one of the boxes below";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lever_asks_directly_in_ask_me_and_answers_for_you_in_automatic() {
    if !chrome_available() {
        return;
    }
    let w = walk(Target::Single(Replica::Lever), ask(AnswerMode::SemiManual)).await;
    submitted(&w);
    no_agent(&w);
    // Round 7 correction: the start rule is something the app knows (both modes).
    let start = answer(&w, START);
    assert_eq!(
        (start.answer.as_str(), start.source),
        ("Two weeks after an offer", RowSource::Profile)
    );
    let labels: Vec<&str> = w.asked.iter().map(|a| a.label.as_str()).collect();
    assert_eq!(labels, [ON_CALL], "only the on-call question is asked");
    let on_call = &w.asked[0];
    assert_eq!(on_call.options, ["Yes", "No"], "the form's own options");
    assert_eq!(on_call.suggestion, None);
    assert_eq!(on_call.remember, Some(AnswerScope::Global));
    assert!(
        w.app
            .answers
            .iter()
            .all(|a| a.source != RowSource::AnsweredForYou)
    );
    // Remembered, so it is asked once.
    assert!(
        w.library
            .iter()
            .any(|a| a.question == ON_CALL && a.scope == AnswerScope::Global)
    );

    let w = walk(Target::Single(Replica::Lever), ask(AnswerMode::Automatic)).await;
    submitted(&w);
    no_agent(&w);
    assert!(w.asked.is_empty(), "{:?}", w.asked);
    let a = answer(&w, ON_CALL);
    assert_eq!(
        (a.answer.as_str(), a.source),
        ("Yes", RowSource::AnsweredForYou)
    );
    assert_eq!(a.rule.as_deref(), Some("willingness.onCall"));
    assert_eq!(a.options, ["Yes", "No"]);
    assert_eq!(answer(&w, START).source, RowSource::Profile);
    let lines: Vec<&str> = w.app.log.iter().map(|l| l.summary.as_str()).collect();
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Answered \"Are you open to working on call")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Kept 1 answer chosen for you")),
        "{lines:?}"
    );
    assert!(
        w.library
            .iter()
            .any(|a| a.question == ON_CALL && a.answer == "Yes"),
        "kept: the form sent it as chosen"
    );
}

/// Round 7 correction: an answer chosen for the user that the user changed on the site itself
/// is never saved as theirs (the form is read just before the submit click).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_changed_on_the_site_is_not_saved() {
    if !chrome_available() {
        return;
    }
    let w = walk(
        Target::Single(Replica::Lever),
        Setup {
            change_on_site: Some((ON_CALL, "No")),
            ..ask(AnswerMode::Automatic)
        },
    )
    .await;
    submitted(&w);
    assert!(
        w.submitted_body.contains("[field1]\"\r\n\r\nNo\r\n"),
        "the site sent the user's change"
    );
    assert!(
        !w.library.iter().any(|a| a.question == ON_CALL),
        "the rule's Yes is not saved: {:?}",
        w.library.iter().map(|a| &a.question).collect::<Vec<_>>()
    );
    assert!(
        w.app
            .log
            .iter()
            .any(|l| l.summary.starts_with("Did not keep \"Are you open")),
        "{}",
        log_of(&w.app)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_workday_like_disability_box_is_asked_or_declined() {
    if !chrome_available() {
        return;
    }
    // Round 7 correction: the persona's saved "prefer not to say" is its answer, both modes.
    for mode in [AnswerMode::SemiManual, AnswerMode::Automatic] {
        let w = walk(Target::Workday, ask(mode)).await;
        submitted(&w);
        no_agent(&w);
        assert!(
            w.asked.iter().all(|a| a.label != DISABILITY),
            "{:?}",
            w.asked
        );
        let a = answer(&w, DISABILITY);
        assert_eq!(
            (a.answer.as_str(), a.source),
            ("I do not want to answer", RowSource::Profile),
            "{mode:?}"
        );
    }
    // Nothing saved: Ask me asks it; Automatic takes the decline option for the user, and on a
    // multi-step site that is never saved to the library.
    let w = walk(
        Target::Workday,
        Setup {
            no_disability: true,
            ..ask(AnswerMode::SemiManual)
        },
    )
    .await;
    submitted(&w);
    no_agent(&w);
    let d = w
        .asked
        .iter()
        .find(|a| a.label == DISABILITY)
        .unwrap_or_else(|| panic!("asked: {:?}\n{}", w.asked, log_of(&w.app)));
    assert_eq!(d.options.len(), 3);
    let w = walk(
        Target::Workday,
        Setup {
            no_disability: true,
            ..ask(AnswerMode::Automatic)
        },
    )
    .await;
    submitted(&w);
    no_agent(&w);
    let a = answer(&w, DISABILITY);
    assert_eq!(
        (a.answer.as_str(), a.source),
        ("I do not want to answer", RowSource::AnsweredForYou)
    );
    assert_eq!(a.rule.as_deref(), Some("selfId.decline"));
    assert!(
        !w.library
            .iter()
            .any(|l| l.question.contains("check one of the boxes")),
        "never saved from a multi-step site"
    );
    assert!(
        w.app.log.iter().any(|l| l
            .summary
            .starts_with("Answers chosen for you on a multi-step site are not saved")),
        "{}",
        log_of(&w.app)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn greenhouse_classic_needs_no_agent_in_either_mode() {
    if !chrome_available() {
        return;
    }
    for mode in [AnswerMode::SemiManual, AnswerMode::Automatic] {
        let w = walk(Target::Single(Replica::GreenhouseClassic), ask(mode)).await;
        submitted(&w);
        no_agent(&w);
        // The work-authorization question is a fact: from the profile and library, never a rule.
        assert!(
            w.app
                .answers
                .iter()
                .all(|a| a.source != RowSource::AnsweredForYou),
            "{mode:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_field_with_no_label_reaches_the_agent_or_the_takeover_view() {
    if !chrome_available() {
        return;
    }
    // AI use allows it: one narrowed run, which asks the user about the field and sets it.
    let w = walk(
        Target::Single(Replica::Lever),
        Setup {
            mode: AnswerMode::Automatic,
            unlabelled: true,
            unknown_fields: AiPosition::Automatic,
            ..ask(AnswerMode::Automatic)
        },
    )
    .await;
    submitted(&w);
    assert_eq!(
        w.app.usage.by_step.get("fill").map(|u| u.turns),
        Some(1),
        "one agent run\n{}",
        log_of(&w.app)
    );
    assert!(
        w.app
            .log
            .iter()
            .any(|l| l.op == "agent" && l.summary.starts_with("Asked the agent to set 1 field")),
        "{}",
        log_of(&w.app)
    );
    let asked: Vec<&str> = w.asked.iter().map(|a| a.label.as_str()).collect();
    assert!(
        asked.iter().any(|l| l.starts_with("(no label) ")),
        "{asked:?}"
    );
    assert!(w.takeovers.is_empty());

    // AI use is off for it: the field is the user's, in the takeover view.
    let w = walk(
        Target::Single(Replica::Lever),
        Setup {
            mode: AnswerMode::Automatic,
            unlabelled: true,
            unknown_fields: AiPosition::Never,
            ..ask(AnswerMode::Automatic)
        },
    )
    .await;
    assert!(
        !w.app.usage.by_step.contains_key("fill"),
        "{}",
        log_of(&w.app)
    );
    assert_eq!(w.takeovers.len(), 1, "{}", log_of(&w.app));
    assert!(w.takeovers[0].contains("Fill this one yourself in the takeover view"));
    assert_eq!(w.submits, 0);
}

/// The submit review's edit (`apps.edit_answer`): on a single-page form the correction is set on
/// the open form, posted, recorded as the user's and remembered instead of the rule's answer; on
/// a multi-step site it is refused with one sentence and nothing changes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_chosen_for_you_can_be_changed_before_approval() {
    if !chrome_available() {
        return;
    }
    let w = walk(
        Target::Single(Replica::Lever),
        Setup {
            edit: Some((ON_CALL, "No")),
            ..ask(AnswerMode::Automatic)
        },
    )
    .await;
    submitted(&w);
    assert_eq!(w.edited, Some(Ok(())));
    let a = answer(&w, ON_CALL);
    assert_eq!((a.answer.as_str(), a.source), ("No", RowSource::User));
    assert_eq!(a.rule, None);
    assert!(
        w.submitted_body.contains("[field1]\"\r\n\r\nNo\r\n"),
        "the form posted the correction"
    );
    let kept: Vec<&str> = w
        .library
        .iter()
        .filter(|l| l.question == ON_CALL)
        .map(|l| l.answer.as_str())
        .collect();
    assert_eq!(kept, ["No"], "the correction replaces the rule's answer");
    assert!(
        w.app.log.iter().any(|l| l
            .summary
            .starts_with("You changed the answer to \"Are you open")),
        "{}",
        log_of(&w.app)
    );

    let w = walk(
        Target::Workday,
        Setup {
            edit: Some((DISABILITY, "No, I do not have a disability")),
            no_disability: true,
            ..ask(AnswerMode::Automatic)
        },
    )
    .await;
    submitted(&w);
    let refused = w.edited.clone().unwrap().unwrap_err();
    assert!(refused.contains("earlier step"), "{refused}");
    assert_eq!(answer(&w, DISABILITY).source, RowSource::AnsweredForYou);
}
