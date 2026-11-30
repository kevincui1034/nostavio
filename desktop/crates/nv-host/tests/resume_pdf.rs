//! `apps.resume_pdf` returns exactly the résumé the form received, in sandbox mode (headless
//! Chrome, the local replica site, the scripted stand-in for Claude Code; all fictional, all on
//! 127.0.0.1). Under `All posting keywords` that is the application's own copy, with the
//! posting's extra keywords in the skills section only; under `My skills` it is the version's
//! PDF. Either way the bytes equal the file part the replica server received, and the proof
//! names that file and fingerprints it. Skips when Chrome is not installed.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use std::time::{Duration, Instant};

use nv_core::{AppStatus, Application, NeedKind, PostingKey, SkillMatching};
use nv_host::sandbox::{Replica, SandboxOptions};
use nv_host::{HostConfig, RunningHost, start};
use nv_proto::*;

const LIMIT: Duration = Duration::from_secs(180);

fn chrome_available() -> bool {
    match nv_browser::find_chrome() {
        Ok(_) => true,
        Err(_) => {
            eprintln!("SKIPPED: Chrome was not found on this machine");
            false
        }
    }
}

/// Ends whatever still runs on the sandbox's Chrome profile, also when the test fails.
struct EndChrome(std::path::PathBuf);

impl Drop for EndChrome {
    fn drop(&mut self) {
        let _ = nv_browser::kill_profile_processes(&self.0);
    }
}

fn key_of(r: Replica) -> PostingKey {
    nv_core::demo::workspace()
        .postings
        .iter()
        .find(|p| p.key.board == r.board())
        .unwrap()
        .key
        .clone()
}

fn answer_for(n: &nv_core::Need) -> String {
    if let Some(first) = n.options.first() {
        return n
            .options
            .iter()
            .find(|o| o.eq_ignore_ascii_case("yes"))
            .unwrap_or(first)
            .clone();
    }
    let l = n.prompt.to_lowercase();
    if l.contains("email") {
        "reference@sandbox.example".into()
    } else if l.contains("phone") || l.contains("mobile") {
        "555-0100".into()
    } else if l.contains("url") || l.contains("linkedin") || l.contains("github") {
        "https://sandbox.example/profile".into()
    } else {
        "A fictional answer for the sandbox.".into()
    }
}

fn log_of(a: &Application) -> String {
    a.log
        .iter()
        .map(|l| format!("  {}: {}", l.op, l.summary))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Add the posting from Roles and answer everything until the site confirms it.
async fn run_to_submitted(client: &Client, key: PostingKey) -> Application {
    let listed = Instant::now();
    loop {
        let roles = client
            .call::<methods::RolesList>(RolesListParams { page: 0, size: 50 })
            .await
            .unwrap();
        if roles.items.iter().any(|r| r.posting.key == key) {
            break;
        }
        assert!(listed.elapsed() < Duration::from_secs(20), "not in Roles");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let added = client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: vec![key.clone()],
            source: nv_core::AppSource::Pad,
        })
        .await
        .unwrap();
    let id = added.added[0].id.clone();
    let started = Instant::now();
    loop {
        assert!(started.elapsed() < LIMIT, "timed out");
        let page = client
            .call::<methods::AppsList>(AppsListParams::default())
            .await
            .unwrap();
        let a = page.items.into_iter().find(|a| a.id == id).unwrap();
        match a.status {
            AppStatus::Submitted => return a,
            AppStatus::Stopped | AppStatus::Uncertain => {
                panic!("ended {:?}: {:?}\n{}", a.status, a.stop_reason, log_of(&a))
            }
            _ => {}
        }
        for n in &a.needs {
            match n.kind {
                NeedKind::ApproveVersion => {
                    let _ = client
                        .call::<methods::AppsApproveVersion>(ApproveVersionParams {
                            application_id: a.id.clone(),
                            version_id: n.version_id.clone().or(a.version_id.clone()).unwrap(),
                        })
                        .await;
                }
                NeedKind::ApproveSubmit if a.status == AppStatus::ReadyToSubmit => {
                    let _ = client
                        .call::<methods::AppsApproveSubmit>(AppIdParams {
                            application_id: a.id.clone(),
                        })
                        .await;
                }
                NeedKind::Question | NeedKind::Consent => {
                    let value = if n.kind == NeedKind::Consent {
                        nv_core::CONSENT_AGREE.to_string()
                    } else {
                        answer_for(n)
                    };
                    let _ = client
                        .call::<methods::AppsAnswer>(AnswerParams {
                            application_id: a.id.clone(),
                            need_id: n.id.clone(),
                            value,
                            save: false,
                        })
                        .await;
                }
                _ => {}
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The bytes of the file part named `field` in the one post to `path_prefix`.
fn posted_file(host: &RunningHost, path_prefix: &str, field: &str) -> (String, Vec<u8>) {
    let posts: Vec<_> = host
        .sandbox_site
        .as_ref()
        .unwrap()
        .posts()
        .into_iter()
        .filter(|p| p.path.starts_with(path_prefix))
        .collect();
    assert_eq!(posts.len(), 1, "exactly one post to {path_prefix}");
    let post = &posts[0];
    let boundary = post
        .content_type
        .split("boundary=")
        .nth(1)
        .unwrap()
        .trim_matches('"')
        .to_string();
    let delim = format!("--{boundary}").into_bytes();
    let body = &post.body;
    let mut starts = Vec::new();
    let mut i = 0;
    while let Some(at) = find(&body[i..], &delim) {
        starts.push(i + at);
        i += at + delim.len();
    }
    for w in starts.windows(2) {
        let part = &body[w[0] + delim.len()..w[1]];
        let head_end = find(part, b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&part[..head_end]).to_string();
        if !head.contains(&format!("name=\"{field}\"")) {
            continue;
        }
        let name = head
            .split("filename=\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .unwrap_or_default()
            .to_string();
        let content = &part[head_end + 4..];
        let content = content.strip_suffix(b"\r\n").unwrap_or(content);
        return (name, content.to_vec());
    }
    panic!("no `{field}` part in the post to {path_prefix}");
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

/// Case-insensitive byte offsets of `word` in `text`.
fn offsets(text: &str, word: &str) -> Vec<usize> {
    let (t, w) = (text.to_lowercase(), word.to_lowercase());
    t.match_indices(&w).map(|(i, _)| i).collect()
}

async fn set_matching(client: &Client, m: SkillMatching) {
    let mut settings = client.call::<methods::SettingsGet>(Empty {}).await.unwrap();
    settings.skill_matching = m;
    let back = client
        .call::<methods::SettingsSet>(SettingsSetParams { settings })
        .await
        .unwrap();
    assert_eq!(back.skill_matching, m);
}

async fn resume_pdf(client: &Client, app: &Application) -> PdfFile {
    client
        .call::<methods::AppsResumePdf>(AppIdParams {
            application_id: app.id.clone(),
        })
        .await
        .unwrap()
}

async fn version_pdf(client: &Client, app: &Application) -> PdfFile {
    client
        .call::<methods::VersionsPdf>(VersionIdParams {
            version_id: app.version_id.clone().unwrap(),
        })
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pdf_opened_is_the_pdf_sent() {
    if !chrome_available() {
        return;
    }
    let dir = tempfile::Builder::new()
        .prefix("nv-resume-pdf-test-")
        .tempdir()
        .unwrap();
    let _end_chrome = EndChrome(dir.path().join("chrome-profile"));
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
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    let ep = LocalEndpoint::read(&host.endpoint_path()).unwrap();
    let (client, _events) = Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap();

    // 1. `All posting keywords`: Fernway (Greenhouse classic, multipart) asks for keywords the
    //    persona has no skill for; they go into this application's own copy only.
    set_matching(&client, SkillMatching::AllPostingKeywords).await;
    let a = run_to_submitted(&client, key_of(Replica::GreenhouseClassic)).await;
    assert!(!a.overlay.added.is_empty(), "the posting adds keywords");
    let opened = resume_pdf(&client, &a).await;
    let (sent_name, sent) = posted_file(&host, "/gh-classic/", "job_application[resume]");
    assert_eq!(
        opened.pdf.0, sent,
        "apps.resume_pdf is the uploaded file, byte for byte"
    );
    assert_eq!(opened.file_name, sent_name);
    assert_eq!(opened.file_name, "Juno_Marsh_Resume.pdf");
    let version = version_pdf(&client, &a).await;
    assert_ne!(
        version.pdf.0, sent,
        "the version itself carries no posting keywords"
    );
    // The proof names and fingerprints the file that was sent.
    let proof = a.proof.clone().unwrap();
    assert_eq!(proof.resume_file, sent_name);
    let intent = {
        let store = host.ctx.store().unwrap();
        store.intent(&a.id).unwrap().unwrap().intent
    };
    assert_eq!(proof.fingerprint, intent.fingerprint);
    let expected = nv_host::run::confirm::fingerprint(&sha256_hex(&sent), &proof.answers);
    assert_eq!(
        proof.fingerprint, expected,
        "fingerprint over the uploaded bytes"
    );
    // The copy stays on disk while (and after) the application runs.
    assert!(
        dir.path()
            .join("uploads")
            .join(&a.id)
            .join("Juno_Marsh_Resume.pdf")
            .is_file()
    );

    // The added keywords the persona lacks appear in the skills section, and only there.
    let sent_text = nv_render::pdf_text(&sent).unwrap();
    let version_text = nv_render::pdf_text(&version.pdf.0).unwrap();
    let skills_at = offsets(&sent_text, "technical skills");
    assert_eq!(skills_at.len(), 1, "one skills heading:\n{sent_text}");
    let lacking: Vec<&String> = a
        .overlay
        .added
        .iter()
        .filter(|k| offsets(&version_text, k).is_empty())
        .collect();
    assert!(!lacking.is_empty(), "added: {:?}", a.overlay.added);
    for k in lacking {
        let at = offsets(&sent_text, k);
        assert!(!at.is_empty(), "{k} is in the sent résumé");
        assert!(
            at.iter().all(|i| *i > skills_at[0]),
            "{k} appears outside the skills section:\n{sent_text}"
        );
    }

    // 2. `My skills`: Northcove (Greenhouse React, multipart by script) adds nothing; what is
    //    opened is the version's own PDF, and that is what was sent.
    set_matching(&client, SkillMatching::MySkills).await;
    let b = run_to_submitted(&client, key_of(Replica::GreenhouseReact)).await;
    assert!(b.overlay.added.is_empty());
    let opened = resume_pdf(&client, &b).await;
    let version = version_pdf(&client, &b).await;
    assert_eq!(opened.pdf.0, version.pdf.0, "the version's PDF");
    let (sent_name, sent) = posted_file(&host, "/gh-react/", "resume");
    assert_eq!(opened.pdf.0, sent);
    assert_eq!(opened.file_name, sent_name);
    assert_eq!(b.proof.clone().unwrap().resume_file, sent_name);

    // An unknown application is not found, not a server error.
    let err = client
        .call::<methods::AppsResumePdf>(AppIdParams {
            application_id: "app-missing".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound), "{err:?}");

    client.close();
    host.shutdown().await;
}
