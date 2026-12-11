//! The project finder on a temp copy of the fictional profile: exactly the expected projects,
//! the traps avoided (dependency, vendored, build, hidden and venv folders, a project inside a
//! project, a monorepo's packages, a folder too deep), the limits honoured, links never
//! followed out of the roots, and the timing.

#![allow(clippy::unwrap_used)]

mod projects_support;

use std::time::Instant;

use nv_core::{ScanMode, ScanRules};
use nv_import::projects::{self, roots, scan};
use nv_import::{Limits, Stop, StopWhy};
use projects_support::{CANARY, EXPECTED, Profile, link_dir, rel, rules};

fn found(
    p: &Profile,
    scan_rules: ScanRules,
    limits: &Limits,
) -> (Vec<String>, projects::FindReport) {
    let home = p.home();
    let r = rules(scan_rules);
    let rs = roots(&home, &r.scan);
    let report = scan(&rs, &r, limits);
    let mut names: Vec<String> = report.projects.iter().map(|x| rel(&home, x)).collect();
    names.sort();
    (names, report)
}

#[test]
fn the_usual_places_are_under_the_profile_given() {
    let p = Profile::new();
    let home = p.home();
    let rs = roots(&home, &ScanRules::default());
    let mut names: Vec<String> = rs.iter().map(|x| rel(&home, x)).collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            "Desktop",
            "Documents",
            "Documents/Visual Studio 2022/Projects",
            "code",
            "projects",
            "source",
        ]
    );
    // Picked folders only: exactly those, the usual places not added.
    let picked = ScanRules {
        mode: ScanMode::PickedFolders,
        folders: vec![home.join("code").display().to_string()],
        ..ScanRules::default()
    };
    assert_eq!(roots(&home, &picked), vec![home.join("code")]);
}

#[test]
fn finds_exactly_the_expected_projects_and_avoids_the_traps() {
    let p = Profile::new();
    let (names, report) = found(&p, ScanRules::default(), &Limits::default());
    assert_eq!(names, EXPECTED, "found {names:#?}");
    assert!(report.stopped.is_none());
    assert!(report.missing.is_empty());
    for trap in [
        "node_modules",
        "deep-project",
        "hidden-project",
        "scratch-venv",
        "packages/web",
        "tools/helper",
        "vendor",
        "deps/phoenix",
        "old-stuff",
        "taxes-2025",
    ] {
        assert!(
            !names.iter().any(|n| n.contains(trap)),
            "{trap} was found as a project"
        );
    }
}

#[test]
fn depth_and_skip_are_honoured() {
    let p = Profile::new();
    let deeper = ScanRules {
        depth: 3,
        ..ScanRules::default()
    };
    let (names, _) = found(&p, deeper.clone(), &Limits::default());
    assert!(names.contains(&"code/archive/2019/deep-project".to_string()));
    let skipping = ScanRules {
        skip: vec!["Archive".to_string()],
        ..deeper
    };
    let (names, _) = found(&p, skipping, &Limits::default());
    assert!(!names.iter().any(|n| n.contains("deep-project")));
    // Depth 1: only the projects right under a root.
    let shallow = ScanRules {
        depth: 1,
        ..ScanRules::default()
    };
    let (names, _) = found(&p, shallow, &Limits::default());
    assert!(names.contains(&"code/big-app".to_string()));
    assert!(!names.contains(&"Documents/GitHub/tidewatch".to_string()));
    // Beyond the maximum: clamped to 4, never more.
    let huge = ScanRules {
        depth: 200,
        ..ScanRules::default()
    };
    let (names, _) = found(&p, huge, &Limits::default());
    assert!(names.contains(&"code/archive/2019/deep-project".to_string()));
}

#[test]
fn a_picked_folder_may_itself_be_a_project() {
    let p = Profile::new();
    let home = p.home();
    let picked = ScanRules {
        mode: ScanMode::PickedFolders,
        folders: vec![
            home.join("code").join("rails-pantry").display().to_string(),
            home.join("projects").display().to_string(),
            home.join("not-there").display().to_string(),
        ],
        ..ScanRules::default()
    };
    let (names, report) = found(&p, picked.clone(), &Limits::default());
    assert_eq!(
        names,
        vec![
            "code/rails-pantry",
            "projects/dotnet-fsharp-tally",
            "projects/vue-dune"
        ]
    );
    assert_eq!(report.missing, vec![home.join("not-there")]);
    let r = rules(picked);
    let batch = projects::read(&roots(&home, &r.scan), &r, None, &Limits::default()).unwrap();
    assert!(
        batch
            .not_imported
            .iter()
            .any(|s| s.what.contains("not-there") && s.why.contains("not a folder"))
    );
}

#[test]
fn a_stop_request_ends_the_scan_with_what_it_has() {
    let p = Profile::new();
    let home = p.home();
    let r = rules(ScanRules::default());
    let rs = roots(&home, &r.scan);

    // Never requested: the same as a plain scan.
    let stop = Stop::new();
    let all = projects::scan_until(&rs, &r, &Limits::default(), &stop);
    assert_eq!(all.stopped, None);
    assert_eq!(all.projects, scan(&rs, &r, &Limits::default()).projects);

    // Requested before it starts: nothing is looked at, and it says so.
    stop.request(StopWhy::Asked);
    // The first reason is the one kept.
    stop.request(StopWhy::TimeLimit);
    let none = projects::scan_until(&rs, &r, &Limits::default(), &stop);
    assert!(none.projects.is_empty());
    assert_eq!(none.entries_seen, 0);
    let why = none.stopped.unwrap();
    assert!(why.starts_with("stopped when you pressed Stop"), "{why}");

    // Reading the projects: none is read, and the count of those left is handed back.
    let now = nv_core::Timestamp::from_unix(1_764_000_000);
    let (batch, unread) =
        projects::read_folders_until(&all.projects, &r, None, &Limits::default(), now, &stop);
    assert!(batch.entries.is_empty());
    assert_eq!(unread, all.projects.len());
    let line = projects::unread_line(unread, StopWhy::Asked);
    assert!(
        line.what.ends_with("projects that were found"),
        "{}",
        line.what
    );
    assert_eq!(line.why, "not read: the scan stopped when you pressed Stop");
    assert_eq!(
        projects::unread_line(1, StopWhy::TimeLimit).why,
        "not read: the scan stopped at the time limit"
    );

    // A fresh request reads them all.
    let (batch, unread) = projects::read_folders_until(
        &all.projects,
        &r,
        None,
        &Limits::default(),
        now,
        &Stop::new(),
    );
    assert_eq!((batch.entries.len(), unread), (all.projects.len(), 0));
}

#[test]
fn the_scan_limit_stops_with_a_clear_partial_result() {
    let p = Profile::new();
    let limits = Limits {
        max_scan_files: 25,
        ..Limits::default()
    };
    let (names, report) = found(&p, ScanRules::default(), &limits);
    let why = report.stopped.clone().unwrap();
    assert!(why.contains("25") && why.contains("scan limit"), "{why}");
    assert!(names.len() < EXPECTED.len());
    assert!(report.entries_seen <= 26);
    let r = rules(ScanRules::default());
    let batch = projects::read(&roots(&p.home(), &r.scan), &r, None, &limits).unwrap();
    assert!(
        batch
            .not_imported
            .iter()
            .any(|s| s.what == "the rest of the scan" && s.why.contains("scan limit"))
    );
    assert!(batch.reader.score <= 70);
}

#[test]
fn links_and_junctions_are_never_followed_out_of_the_roots() {
    let p = Profile::new();
    let home = p.home();
    let code = home.join("code");
    // A loop (a link back to its own parent) and an escape (a link to the canary outside).
    let looped = link_dir(&code.join("loop"), &code);
    let escaped = link_dir(&code.join("escape"), &p.outside());
    let inside = link_dir(
        &home.join("Documents/GitHub/tidewatch/linked"),
        &p.outside().join("canary-project"),
    );
    if !(looped && escaped && inside) {
        eprintln!("links could not be made on this PC; the link part of the test is skipped");
        return;
    }
    let (names, report) = found(&p, ScanRules::default(), &Limits::default());
    assert_eq!(names, EXPECTED);
    assert!(report.stopped.is_none());
    assert!(!names.iter().any(|n| n.starts_with("OUTSIDE")));
    // Picking the linked folder's parent still never enters the link.
    let r = rules(ScanRules::default());
    let card = projects::fact_card(
        &home.join("Documents/GitHub/tidewatch"),
        &r,
        None,
        &Limits::default(),
    )
    .unwrap();
    let json = serde_json::to_string(&card).unwrap();
    assert!(
        !json.contains(CANARY) && !json.contains("Algolia"),
        "{json}"
    );
    assert!(!card.manifests.iter().any(|m| m.contains("linked")));
    let batch = projects::read(&roots(&home, &r.scan), &r, None, &Limits::default()).unwrap();
    let all = serde_json::to_string(&batch).unwrap();
    assert!(!all.contains(CANARY) && !all.contains("canary"));
}

#[test]
fn listing_thirty_projects_takes_under_two_seconds() {
    let p = Profile::new();
    // Six more copies of small projects, so the profile holds well over thirty.
    let home = p.home();
    for i in 0..8 {
        projects_support::copy_tree(
            &home.join("code").join("rails-pantry"),
            &home.join("projects").join(format!("pantry-copy-{i}")),
        );
    }
    let r = rules(ScanRules::default());
    let start = Instant::now();
    let rs = roots(&home, &r.scan);
    let report = scan(&rs, &r, &Limits::default());
    let listing = start.elapsed();
    assert!(report.projects.len() >= 30, "{}", report.projects.len());
    assert!(listing.as_secs_f64() < 2.0, "listing took {listing:?}");
    let start = Instant::now();
    let batch = projects::read_folders(
        &report.projects,
        &r,
        None,
        &Limits::default(),
        nv_core::Timestamp::from_unix(1_764_000_000),
    );
    let cards = start.elapsed();
    assert_eq!(batch.entries.len(), report.projects.len());
    eprintln!(
        "timing: listed {} projects ({} entries) in {:?}; read their fact cards in {:?}",
        report.projects.len(),
        report.entries_seen,
        listing,
        cards
    );
}
