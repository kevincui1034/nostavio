//! Written answers by answer mode, and the confirmation signal read through `Browser::page_text`
//! the same way for every browser. Fake browsers and a scripted agent; fictional data only.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

mod core_support;

use std::sync::{Arc, Mutex};

use core_support::*;
use nv_agent::Task;
use nv_browser::{FakeBrowser, FieldKind, FormOutline, PageText};
use nv_core::{AnswerMode, AppStatus, Confidence, NeedKind, RowSource};
use nv_host::BrowserChoice;
use nv_proto::*;
use serde_json::{Value, json};

const WHY: &str = "Why do you want to join Pinecrest Logistics?";

/// A Lever-shaped form with one required written question no saved answer covers.
fn lever_form() -> FormOutline {
    FormOutline {
        url: String::new(),
        title: "Pinecrest Logistics - Site Reliability Engineer".into(),
        fields: vec![
            field("f1", "name", "Full name", FieldKind::Text, true, &[]),
            field("f2", "email", "Email", FieldKind::Text, true, &[]),
            field("f3", "resume", "Resume/CV", FieldKind::File, true, &[]),
            field("f4", "comments", WHY, FieldKind::Textarea, true, &[]),
            field("b1", "", "Submit application", FieldKind::Other, false, &[]),
        ],
    }
}

/// The task input inside a prompt's data fence.
fn input_of(prompt: &str) -> Value {
    let open = nv_agent::tasks::DATA_OPEN;
    let start = prompt.find(open).unwrap() + open.len();
    let end = prompt.find(nv_agent::tasks::DATA_CLOSE).unwrap();
    serde_json::from_str(prompt[start..end].trim()).unwrap()
}

/// Answer every question need except `skip`, approve any version; return when `done` holds.
async fn drive(
    t: &TestHost,
    id: &str,
    skip: Option<&str>,
    done: impl Fn(&nv_core::Application) -> bool,
) -> nv_core::Application {
    let start = std::time::Instant::now();
    loop {
        let a = t.app(id);
        if done(&a) {
            return a;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(60),
            "stuck at {:?}: {:?}\n{}",
            a.status,
            a.needs
                .iter()
                .map(|n| (n.kind, n.prompt.clone()))
                .collect::<Vec<_>>(),
            log_lines(&a).join("\n")
        );
        for n in &a.needs {
            match n.kind {
                NeedKind::ApproveVersion => {
                    let _ = t
                        .client
                        .call::<methods::AppsApproveVersion>(ApproveVersionParams {
                            application_id: id.into(),
                            version_id: a.version_id.clone().unwrap_or_default(),
                        })
                        .await;
                }
                NeedKind::Question if Some(n.prompt.as_str()) != skip => {
                    let _ = t
                        .client
                        .call::<methods::AppsAnswer>(AnswerParams {
                            application_id: id.into(),
                            need_id: n.id.clone(),
                            value: n
                                .options
                                .first()
                                .cloned()
                                .unwrap_or_else(|| "A fictional answer".into()),
                            save: false,
                        })
                        .await;
                }
                _ => {}
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    }
}

/// The scripted agent: the written answer for `NarrativeAnswer` (recording its input), nothing
/// for the other tasks.
fn agent(seen: Arc<Mutex<Vec<(Task, Value)>>>) -> Arc<ScriptedAgent> {
    ScriptedAgent::new(move |spec| {
        let seen = seen.clone();
        Box::pin(async move {
            let input = input_of(&spec.prompt);
            seen.lock().unwrap().push((spec.task, input));
            match spec.task {
                Task::NarrativeAnswer => result(
                    Some(
                        json!({ "answer": "I build reliable platforms and I like careful, well tested work." }),
                    ),
                    tokens(300),
                ),
                Task::FillUnknownFields => {
                    result(Some(json!({ "filled": [], "asked": [] })), tokens(10))
                }
                _ => result(Some(json!({ "bullets": [] })), tokens(10)),
            }
        })
    })
}

/// A text as the leak check compares it: `**` removed, lower case, whitespace collapsed.
fn plain(s: &str) -> String {
    s.replace("**", "")
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `phrase` stands in `text` as whole words (not inside a longer word).
fn has_phrase(text: &str, phrase: &str) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    text.match_indices(phrase).any(|(i, _)| {
        edge(text[..i].chars().next_back()) && edge(text[i + phrase.len()..].chars().next())
    })
}

/// The library answers that reached `facts`: one that is a fact by itself, or, when it is long
/// enough to be the user's own wording (three words or more), one that a fact quotes as whole
/// words. A short answer ("No", "Yes") inside a sentence is ordinary prose, not a copy.
fn leaked_answers<'a>(facts: &[String], library: &'a [nv_core::LibraryAnswer]) -> Vec<&'a str> {
    let facts: Vec<String> = facts.iter().map(|f| plain(f)).collect();
    library
        .iter()
        .filter(|l| {
            let a = plain(&l.answer);
            !a.is_empty()
                && facts
                    .iter()
                    .any(|f| *f == a || (a.split(' ').count() >= 3 && has_phrase(f, &a)))
        })
        .map(|l| l.question.as_str())
        .collect()
}

async fn run_mode(
    mode: AnswerMode,
) -> (
    nv_core::Application,
    Vec<(Task, Value)>,
    Option<nv_core::ResumeVersion>,
) {
    let dir = temp();
    let mut settings = test_settings();
    settings.answers = mode;
    seed(dir.path(), &settings);
    let p = demo_posting(
        "pinecrest",
        "https://fake.example/pinecrest/apply",
        Vec::new(),
    );
    let fake = MultiFake::new(lever_form());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(fake.clone()),
            Arc::new(nv_feed::FakeFeed::new(vec![p.clone()])),
            agent(seen.clone()),
        ),
    )
    .await;
    let id = t
        .client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: vec![p.url.clone()],
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap()
        .added[0]
        .id
        .clone();
    let a = match mode {
        // Automatic: the written question never reaches the user.
        AnswerMode::Automatic => {
            drive(&t, &id, Some(WHY), |a| a.status == AppStatus::ReadyToSubmit).await
        }
        // Semi-manual: the user is asked for it.
        AnswerMode::SemiManual => {
            drive(&t, &id, Some(WHY), |a| {
                a.needs
                    .iter()
                    .any(|n| n.kind == NeedKind::Question && n.prompt == WHY)
            })
            .await
        }
    };
    let seen = seen.lock().unwrap().clone();
    let version = a
        .version_id
        .as_deref()
        .and_then(|v| t.host.ctx.store().unwrap().version(v).unwrap());
    t.shutdown().await;
    (a, seen, version)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn automatic_mode_writes_the_answer_from_the_users_own_material() {
    let (a, seen, version) = run_mode(AnswerMode::Automatic).await;
    let narrative: Vec<&Value> = seen
        .iter()
        .filter(|(task, _)| *task == Task::NarrativeAnswer)
        .map(|(_, v)| v)
        .collect();
    assert_eq!(
        narrative.len(),
        1,
        "one written answer, written once: {seen:?}"
    );
    let input = narrative[0];
    assert_eq!(input["question"], WHY);
    assert_eq!(input["company"], "Pinecrest Logistics");
    // Only the user's own material: the cover points, the self-introduction and the version.
    let ws = nv_core::demo::workspace().view;
    let facts: Vec<String> = input["facts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap().to_string())
        .collect();
    for c in &ws.bank.cover {
        assert!(facts.contains(&c.skeleton.replace("**", "").trim().to_string()));
    }
    // Every fact comes from one of those three sources, and nothing else.
    let version = version.expect("the application's résumé version");
    let mut allowed: Vec<String> = ws.bank.cover.iter().map(|c| plain(&c.skeleton)).collect();
    allowed.push(plain(&ws.identity.self_intro));
    for e in version.doc.experience.iter().chain(&version.doc.projects) {
        let head = [e.sub.trim(), e.heading.trim(), e.dates.trim()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        allowed.push(plain(&head));
        allowed.extend(e.bullets.iter().map(|b| plain(&b.text)));
    }
    for f in &facts {
        assert!(
            allowed.contains(&plain(f)),
            "a fact from outside the user's cover points, introduction and version: {f}"
        );
    }
    // No library answer is among them. (A short one such as "No" may still occur as a word of
    // a bullet, "Node.js" or "no data": that is not a copy.) The check is not vacuous: the demo
    // library holds answers long enough to be compared as phrases.
    assert!(
        ws.library
            .iter()
            .any(|l| plain(&l.answer).split(' ').count() >= 3)
    );
    assert_eq!(
        leaked_answers(&facts, &ws.library),
        Vec::<&str>::new(),
        "a library answer leaked"
    );
    let text = facts.join("\n");
    assert!(!text.contains(&ws.identity.email), "no contact details");
    // Placed with low confidence, as a draft, and listed in the log.
    let ans = a.answers.iter().find(|x| x.question == WHY).unwrap();
    assert_eq!(ans.confidence, Confidence::Low);
    assert_eq!(ans.source, RowSource::Draft);
    assert!(ans.answer.starts_with("I build reliable platforms"));
    assert!(
        log_lines(&a)
            .iter()
            .any(|l| l.contains("automatic mode") && l.contains(WHY)),
        "{:?}",
        log_lines(&a)
    );
    assert!(
        a.usage.by_step.contains_key("narrativeAnswer"),
        "{:?}",
        a.usage.by_step.keys()
    );
}

/// The leak check itself: a library answer copied into the facts is caught, whole or quoted in
/// a sentence; a short answer that is only a word of a bullet is not a copy.
#[test]
fn the_leak_check_catches_a_copied_library_answer() {
    let library = nv_core::demo::workspace().view.library;
    let long = library
        .iter()
        .find(|l| plain(&l.answer).split(' ').count() >= 6)
        .expect("a written library answer");
    let short = library
        .iter()
        .find(|l| l.answer == "No")
        .expect("a one-word library answer");
    let own = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();

    // Ordinary prose: "No" inside "Node.js" or as a word of a sentence is not a leak.
    let prose = own(&[
        "Built the **Node.js** gateway.",
        "Replayed events so a bad deploy loses no data.",
    ]);
    assert_eq!(leaked_answers(&prose, &library), Vec::<&str>::new());

    // A written answer quoted inside a fact, and a short answer given as a fact by itself.
    let quoted = format!("As I said before: {} Thanks.", long.answer);
    assert_eq!(
        leaked_answers(&own(&[&quoted]), &library),
        vec![long.question.as_str()]
    );
    assert_eq!(
        leaked_answers(&own(&["Built things.", " no "]), &library),
        vec![short.question.as_str()]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn semi_manual_mode_asks_the_user_and_writes_nothing() {
    let (a, seen, _) = run_mode(AnswerMode::SemiManual).await;
    assert!(
        seen.iter().all(|(task, _)| *task != Task::NarrativeAnswer),
        "no AI answer in semi-manual mode: {seen:?}"
    );
    assert!(
        a.needs
            .iter()
            .any(|n| n.kind == NeedKind::Question && n.prompt == WHY)
    );
    assert!(a.answers.iter().all(|x| x.question != WHY));
}

/// `nv_browser::FakeBrowser`: the page's own headings and text decide, as with Chrome (the URL
/// here is not a confirmation route).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn confirmation_is_read_from_the_page_text_on_a_fake_browser() {
    let dir = temp();
    seed(dir.path(), &test_settings());
    let mut form = greenhouse_like();
    form.title = "Apply".into();
    let fake = Arc::new(FakeBrowser::new(form));
    let p = demo_posting(
        "fernway",
        "https://fake.example/fernway/apply",
        vec![
            q(
                "first_name",
                "First Name",
                true,
                nv_core::FormQuestionType::Text,
                &[],
            ),
            q(
                "last_name",
                "Last Name",
                true,
                nv_core::FormQuestionType::Text,
                &[],
            ),
            q("email", "Email", true, nv_core::FormQuestionType::Text, &[]),
            q(
                "resume",
                "Resume/CV",
                true,
                nv_core::FormQuestionType::File,
                &[],
            ),
        ],
    );
    let t = start_host(
        dir.path(),
        inject(
            BrowserChoice::Custom(fake.clone()),
            Arc::new(nv_feed::FakeFeed::new(vec![p.clone()])),
            agent(Arc::new(Mutex::new(Vec::new()))),
        ),
    )
    .await;
    let id = t
        .client
        .call::<methods::AppsAddLinks>(AddLinksParams {
            links: vec![p.url.clone()],
            source: nv_core::AppSource::Link,
        })
        .await
        .unwrap()
        .added[0]
        .id
        .clone();
    drive(&t, &id, None, |a| {
        a.status == AppStatus::ReadyToSubmit
            && a.needs.iter().any(|n| n.kind == NeedKind::ApproveSubmit)
    })
    .await;
    t.client
        .call::<methods::AppsApproveSubmit>(AppIdParams {
            application_id: id.clone(),
        })
        .await
        .unwrap();
    t.wait_app(&id, "the submit click", |a| {
        a.log
            .iter()
            .any(|l| l.summary.contains("Clicked the form's submit"))
    })
    .await;
    // The page answers as a real one would; the URL stays on the form.
    fake.set_page(PageText {
        headings: vec!["Thanks for your application".into()],
        text: "We will be in touch. Reference #NV-31337".into(),
        ..PageText::default()
    });
    let tab = nv_browser::Browser::tab_for(fake.as_ref(), &id).unwrap();
    assert!(fake.simulate_submit(&tab), "the gate holds one allowance");
    let a = t
        .wait_app(&id, "submitted", |a| a.status == AppStatus::Submitted)
        .await;
    let proof = a.proof.unwrap();
    assert_eq!(proof.headline, "Thanks for your application");
    assert_eq!(proof.confirmation_id.as_deref(), Some("NV-31337"));
    t.shutdown().await;
}

#[test]
fn a_failing_page_is_never_a_confirmation() {
    use nv_host::run::submit::confirmation_in;
    let page = |url: &str, headings: &[&str], text: &str| PageText {
        url: url.into(),
        title: "Apply".into(),
        headings: headings.iter().map(|s| s.to_string()).collect(),
        text: text.into(),
        captcha: false,
    };
    assert!(
        confirmation_in(&page(
            "http://127.0.0.1:9/a",
            &["Application submitted"],
            ""
        ))
        .is_some()
    );
    assert!(
        confirmation_in(&page(
            "http://127.0.0.1:9/a/confirmation",
            &["This field is required"],
            ""
        ))
        .is_none(),
        "a confirmation route with an error on it"
    );
    assert!(
        confirmation_in(&page(
            "http://127.0.0.1:9/a",
            &["Could not submit. Try again."],
            ""
        ))
        .is_none()
    );
    assert!(confirmation_in(&page("http://127.0.0.1:9/a", &[], "Apply now")).is_none());
}
