//! Sandbox mode end to end, headless: the host starts with `sandbox`, and one application on
//! each of the four replica forms is walked through the real RPC surface to its natural end.
//! The two Greenhouse replicas and Lever reach `Submitted` with a proof after approval, with
//! exactly one post each and none before approval; the generic form stops at `SubmitYourself`
//! and is never submitted by the host. Everything is fictional and on 127.0.0.1; no Claude Code
//! runs (the sandbox's stand-in agent). Skips when Chrome is not installed.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use nv_core::{AppStatus, Application, NeedKind};
use nv_host::sandbox::{Replica, SandboxOptions};
use nv_host::{HostConfig, RunningHost, start};
use nv_proto::*;

const LIMIT: Duration = Duration::from_secs(240);

fn chrome_available() -> bool {
    match nv_browser::find_chrome() {
        Ok(_) => true,
        Err(_) => {
            eprintln!("SKIPPED: Chrome was not found on this machine");
            false
        }
    }
}

/// The site path each replica posts to.
fn post_path(r: Replica) -> &'static str {
    match r {
        Replica::GreenhouseClassic => "/gh-classic/",
        Replica::GreenhouseReact => "/gh-react/",
        Replica::Lever => "/lever/",
        Replica::Generic => "/generic/",
    }
}

fn posts_for(host: &RunningHost, r: Replica) -> usize {
    host.sandbox_site
        .as_ref()
        .unwrap()
        .posts()
        .iter()
        .filter(|p| p.path.starts_with(post_path(r)))
        .count()
}

/// A fictional answer a person might type for a question the sandbox asks.
fn answer_for(n: &nv_core::Need) -> String {
    if let Some(first) = n.options.first() {
        // Prefer a yes for yes/no questions.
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
    } else if l.contains("salary") {
        "100000".into()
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

/// Ends whatever still runs on the sandbox's Chrome profile, also when the test fails (declared
/// after the temp folder, so it runs before the folder is removed).
struct EndChrome(std::path::PathBuf);

impl Drop for EndChrome {
    fn drop(&mut self) {
        let _ = nv_browser::kill_profile_processes(&self.0);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn four_replicas_reach_their_natural_end() {
    if !chrome_available() {
        return;
    }
    let dir = tempfile::Builder::new()
        .prefix("nv-sandbox-test-")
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
    let site = host.sandbox_site.clone().unwrap();
    assert!(site.addr.ip().is_loopback());
    let ep = LocalEndpoint::read(&host.endpoint_path()).unwrap();
    let (client, _events) = Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap();
    assert!(client.welcome().unwrap().sandbox);
    let status = client.call::<methods::SysStatus>(Empty {}).await.unwrap();
    assert!(status.sandbox && !status.demo);
    assert_eq!(status.status_upload, StatusUploadState::Off);
    assert!(status.resume_imported, "the demo persona's bank is seeded");
    // Every repository a skill credits is listed under Bank -> Sources.
    let bank = client.call::<methods::BankGet>(Empty {}).await.unwrap();
    for sk in &bank.view.skills {
        for src in &sk.sources {
            if let nv_core::SkillSource::Repo { note_id } = src {
                assert!(
                    bank.repos.iter().any(|r| &r.note_id == note_id),
                    "{} credits {note_id}, which is not a source",
                    sk.name
                );
            }
        }
    }

    // One application per replica, from the sandbox's postings (all on 127.0.0.1).
    let ws = nv_core::demo::workspace();
    let keys: Vec<(Replica, nv_core::PostingKey)> = Replica::ALL
        .iter()
        .map(|r| {
            let p = ws
                .postings
                .iter()
                .find(|p| p.key.board == r.board())
                .unwrap();
            (*r, p.key.clone())
        })
        .collect();
    // The one local sweep lists all four in Roles (that is where the window adds them from).
    let listed = Instant::now();
    loop {
        let roles = client
            .call::<methods::RolesList>(RolesListParams { page: 0, size: 50 })
            .await
            .unwrap();
        if keys
            .iter()
            .all(|(_, k)| roles.items.iter().any(|r| &r.posting.key == k))
        {
            break;
        }
        assert!(
            listed.elapsed() < Duration::from_secs(20),
            "roles: {:?}",
            roles
                .items
                .iter()
                .map(|r| r.posting.key.to_string())
                .collect::<Vec<_>>()
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let added = client
        .call::<methods::AppsAddPosting>(AddPostingParams {
            keys: keys.iter().map(|(_, k)| k.clone()).collect(),
            source: nv_core::AppSource::Pad,
        })
        .await
        .unwrap();
    assert!(added.rejected.is_empty(), "{:?}", added.rejected);
    assert_eq!(added.added.len(), 4);
    let ids: BTreeMap<String, Replica> = keys
        .iter()
        .map(|(r, k)| {
            let a = added.added.iter().find(|a| &a.posting == k).unwrap();
            (a.id.clone(), *r)
        })
        .collect();

    let started = Instant::now();
    let mut approved_submit: BTreeMap<String, bool> = BTreeMap::new();
    let mut submit_yourself_seen = false;
    loop {
        assert!(started.elapsed() < LIMIT, "the sandbox walk timed out");
        let page = client
            .call::<methods::AppsList>(AppsListParams::default())
            .await
            .unwrap();
        let mine: Vec<&Application> = page
            .items
            .iter()
            .filter(|a| ids.contains_key(&a.id))
            .collect();
        let mut done = 0;
        for a in mine {
            let r = ids[&a.id];
            match a.status {
                AppStatus::Submitted => {
                    done += 1;
                    continue;
                }
                AppStatus::Stopped | AppStatus::Uncertain => {
                    if r == Replica::Generic && submit_yourself_seen {
                        done += 1;
                        continue;
                    }
                    panic!(
                        "{:?} ended {:?}: {:?}\n{}",
                        r,
                        a.status,
                        a.stop_reason,
                        log_of(a)
                    );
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
                        assert_eq!(posts_for(&host, r), 0, "{r:?}: a post before approval");
                        approved_submit.insert(a.id.clone(), true);
                        client
                            .call::<methods::AppsApproveSubmit>(AppIdParams {
                                application_id: a.id.clone(),
                            })
                            .await
                            .unwrap();
                    }
                    NeedKind::SubmitYourself => {
                        assert_eq!(r, Replica::Generic, "{r:?} is a form the host submits");
                        assert!(approved_submit.contains_key(&a.id));
                        // One line from the host; the status the user sees is NEEDS YOU,
                        // counted and filtered that way (the machine keeps Submitting).
                        assert_eq!(n.prompt, "Check the form and submit it.");
                        assert_eq!(a.status, AppStatus::Submitting);
                        assert_eq!(a.shown_status(), AppStatus::NeedsYou);
                        let needing = client
                            .call::<methods::AppsList>(AppsListParams {
                                filter: AppFilter::NeedsYou,
                                ..AppsListParams::default()
                            })
                            .await
                            .unwrap();
                        assert!(needing.items.iter().any(|x| x.id == a.id));
                        let sent = client
                            .call::<methods::AppsList>(AppsListParams {
                                filter: AppFilter::Sent,
                                ..AppsListParams::default()
                            })
                            .await
                            .unwrap();
                        assert!(sent.items.iter().all(|x| x.id != a.id));
                        let st = client.call::<methods::SysStatus>(Empty {}).await.unwrap();
                        assert!(st.queue.needs_you >= 1);
                        submit_yourself_seen = true;
                        // Give a wrong click a moment to show, then stop: the user would
                        // submit it themselves.
                        tokio::time::sleep(Duration::from_millis(1500)).await;
                        assert_eq!(posts_for(&host, r), 0, "the host never submits it");
                        let stopped = client
                            .call::<methods::AppsStop>(StopParams {
                                application_id: a.id.clone(),
                                reason: Some("Sandbox test: not submitting by hand.".into()),
                            })
                            .await
                            .unwrap();
                        assert_eq!(stopped.status, AppStatus::Uncertain);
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
                    NeedKind::ApproveSubmit | NeedKind::Budget => {}
                    other => panic!(
                        "{r:?}: unexpected need {other:?}: {}\n{}",
                        n.prompt,
                        log_of(a)
                    ),
                }
            }
        }
        if done == 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    // The three known forms: submitted once, after approval, with a proof from the site.
    for (id, r) in &ids {
        let a = host.ctx.store().unwrap().application(id).unwrap().unwrap();
        match r {
            Replica::Generic => {
                assert_eq!(a.status, AppStatus::Uncertain);
                assert!(a.proof.is_none());
                assert_eq!(posts_for(&host, *r), 0);
            }
            _ => {
                assert_eq!(a.status, AppStatus::Submitted, "{r:?}\n{}", log_of(&a));
                assert_eq!(posts_for(&host, *r), 1, "{r:?}: exactly one post");
                let proof = a.proof.clone().unwrap();
                assert_eq!(proof.host, "127.0.0.1");
                if *r == Replica::GreenhouseReact {
                    // The React replica stays on its page and says so in a live region; the
                    // site's number is not shown there.
                    assert_eq!(proof.headline, "Application submitted");
                } else {
                    // The navigating forms land on the site's confirmation page.
                    assert_eq!(proof.headline, "Application received");
                    assert!(
                        proof
                            .confirmation_id
                            .as_deref()
                            .is_some_and(|c| c.starts_with("NV-2")),
                        "{proof:?}"
                    );
                }
                assert_eq!(proof.resume_file, "Juno_Marsh_Resume.pdf");
                assert!(approved_submit.contains_key(id));
            }
        }
    }
    assert_eq!(site.posts().len(), 3, "nothing else was posted");
    eprintln!("sandbox walk: {:?}", started.elapsed());

    client.close();
    host.shutdown().await;
    let profile = dir.path().join("chrome-profile");
    let left = nv_browser::profile_processes(&profile).unwrap_or_default();
    assert!(
        left.is_empty(),
        "Chrome left running on the sandbox profile: {left:?}"
    );
}

#[tokio::test]
async fn the_sandbox_refuses_a_real_database() {
    let dir = tempfile::tempdir().unwrap();
    // An ordinary host's database (not a sandbox's).
    drop(nv_store::Store::open(&dir.path().join(nv_store::DB_FILE)).unwrap());
    let r = start(HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        sandbox: Some(SandboxOptions {
            headless: true,
            ..Default::default()
        }),
        ..HostConfig::default()
    })
    .await;
    let err = r.err().unwrap().to_string();
    assert!(err.contains("sandbox"), "{err}");
    let r = start(HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        demo: true,
        sandbox: Some(SandboxOptions {
            headless: true,
            ..Default::default()
        }),
        ..HostConfig::default()
    })
    .await;
    assert!(r.is_err(), "sandbox and demo cannot be combined");
}

/// `--sandbox-jobs`: synthetic fictional postings fill the Jobs catalog beside the eight replica
/// postings, which keep their keys, stay open and stay on the site. Seeded into a fresh folder
/// only: a restart keeps the catalog it has. Nothing is launched, so no Chrome starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sandbox_seeds_a_synthetic_catalog_beside_the_replicas() {
    let dir = tempfile::Builder::new()
        .prefix("nv-sandbox-test-")
        .tempdir()
        .unwrap();
    let _end_chrome = EndChrome(dir.path().join("chrome-profile"));
    let config = |jobs: u32| HostConfig {
        data_dir: Some(dir.path().to_path_buf()),
        sandbox: Some(SandboxOptions {
            headless: true,
            jobs,
            ..Default::default()
        }),
        ..HostConfig::default()
    };
    const N: u32 = 600;
    let host = start(config(N)).await.unwrap();
    assert!(host.outside.is_offline(), "{:?}", host.outside);
    let ws = nv_core::demo::workspace();
    let mut replicas: Vec<nv_core::PostingKey> = Replica::ALL
        .iter()
        .map(|r| {
            ws.postings
                .iter()
                .find(|p| p.key.board == r.board())
                .unwrap()
                .key
                .clone()
        })
        .collect();
    replicas.extend(nv_host::sandbox::WIZARD_POSTINGS.iter().map(|w| w.key()));
    assert_eq!(replicas.len(), 8);

    // The backfill and the local sweep index everything.
    let started = Instant::now();
    loop {
        let (count, all_rows) = {
            let r = host.ctx.reader().unwrap();
            let rows = replicas
                .iter()
                .all(|k| r.job(k).unwrap().is_some_and(|j| j.fit > 0));
            (r.jobs_count().unwrap(), rows)
        };
        if count >= N + 8 && all_rows && !host.ctx.services.feed.is_running() {
            break;
        }
        assert!(
            started.elapsed() < LIMIT,
            "the catalog was not indexed: {count} rows"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let site = host.sandbox_site.clone().unwrap();
    for k in &replicas {
        let r = host.ctx.reader().unwrap();
        let row = r.job(k).unwrap().unwrap();
        assert_eq!(row.closed, None, "{k} stays open");
        let p = r.posting(k).unwrap().unwrap();
        assert!(
            p.apply_url.starts_with(&site.url("/")),
            "{k} applies on the replica site: {}",
            p.apply_url
        );
        // Round 4's rule-outs leave every replica matched except Pinecrest, which is on-site
        // and the persona works remote or hybrid (Halden, in Berlin, stays: the persona is
        // authorised in Germany).
        if k.board.contains("pinecrest") {
            assert_eq!(row.hard_rule, Some(nv_core::HardRule::Mode), "{k}");
            assert_eq!(row.hard_note, "On-site only", "{k}");
        } else {
            assert_eq!(row.hard_rule, None, "{k} is matched: {}", row.hard_note);
        }
    }
    // Round 4: the persona's résumé imports are seeded, newest first.
    let imports = host.ctx.reader().unwrap().resume_imports().unwrap();
    assert_eq!(imports, ws.view.resume_imports);
    assert!(!imports.is_empty());
    // The synthetic ones are searchable, fictional and on boards no feed reads.
    let ep = LocalEndpoint::read(&host.endpoint_path()).unwrap();
    let (client, _events) = Client::connect(&ep.addr, Auth::LocalToken(ep.token.clone()))
        .await
        .unwrap();
    let page = client
        .call::<methods::JobsSearch>(JobsSearchParams {
            query: "alder works".into(),
            limit: 100,
            filters: nv_core::JobFilters {
                eligibility: nv_core::Eligibility::All,
                ..nv_core::JobFilters::default()
            },
            ..JobsSearchParams::default()
        })
        .await
        .unwrap();
    assert!(page.total > 0);
    assert!(page.items.iter().all(|c| c.company == "Alder Works"));
    let all = client
        .call::<methods::JobsSearch>(JobsSearchParams {
            limit: 10,
            facets: true,
            filters: nv_core::JobFilters {
                eligibility: nv_core::Eligibility::All,
                ..nv_core::JobFilters::default()
            },
            ..JobsSearchParams::default()
        })
        .await
        .unwrap();
    assert!(all.total >= N, "{}", all.total);
    let count = host.ctx.reader().unwrap().jobs_count().unwrap();
    client.close();
    host.shutdown().await;

    // A restart on the same folder keeps its catalog (no second seeding).
    let host = start(config(N * 2)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(host.ctx.reader().unwrap().jobs_count().unwrap(), count);
    host.shutdown().await;
}
