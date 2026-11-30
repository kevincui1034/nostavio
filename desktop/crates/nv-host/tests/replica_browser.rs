//! Round 3 (`nostavio-jobs-portals-build.md` §5.2, §8): the four wizard replicas driven in
//! headless Chrome on temp profiles, in loopback-only mode, through `nv_browser`'s own methods:
//! `read_step` on every step of every replica, the step gate live (the site's own post log is
//! the witness), the password refusal, Enter never sent, `AuthFailed` after
//! `Site::expire_session`. Everything is fictional and on 127.0.0.1; the user's sign-in is the
//! `Site::sign_in` hook (the app never types a password).

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use std::path::PathBuf;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::channel::mpsc;
use nv_browser::{
    Browser, BrowserError, BrowserEvent, ChromeBrowser, ChromeLaunch, GatePolicy, PageInput, TabId,
};
use nv_core::wizard::{RepeaterKind, StepControl, StepField, StepFieldKind, StepOutline};
use nv_host::sandbox::{Family, Site, WizardPage, WizardPosting, wizard_postings};

static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
const WAIT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(600);

struct Rig {
    b: Option<ChromeBrowser>,
    site: Site,
    rx: mpsc::UnboundedReceiver<BrowserEvent>,
    profile: PathBuf,
    files: tempfile::TempDir,
    _dir: tempfile::TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        // A failed test: end what still runs on the temp profile (ours only).
        if self.b.is_some() {
            let _ = nv_browser::kill_profile_processes(&self.profile);
        }
    }
}

impl Rig {
    fn b(&self) -> &ChromeBrowser {
        self.b.as_ref().unwrap()
    }

    /// The fictional résumé, as the one upload entry point takes it (round 8: a file inside the
    /// test's own folder).
    fn pdf(&self) -> nv_browser::PreparedFile {
        let p = self.files.path().join("juno-marsh-resume.pdf");
        std::fs::write(
            &p,
            b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[]/Count 0>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n",
        )
        .unwrap();
        nv_browser::PreparedFile::checked(&p, &[self.files.path().to_path_buf()]).unwrap()
    }

    async fn finish(mut self) {
        let b = self.b.take().unwrap();
        b.shutdown().await.unwrap();
        let left = nv_browser::profile_processes(&self.profile).unwrap_or_default();
        assert!(left.is_empty(), "processes left on the profile: {left:?}");
    }

    /// The next gate event (passed, blocked, allowed).
    async fn gate_event(&mut self) -> Option<BrowserEvent> {
        tokio::time::timeout(WAIT, async {
            while let Some(e) = self.rx.next().await {
                if matches!(
                    e,
                    BrowserEvent::StepPassed { .. }
                        | BrowserEvent::StepBlocked { .. }
                        | BrowserEvent::SubmitBlocked { .. }
                        | BrowserEvent::SubmitAllowed { .. }
                ) {
                    return Some(e);
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
    }

    async fn event(&mut self, pred: impl Fn(&BrowserEvent) -> bool) -> Option<BrowserEvent> {
        tokio::time::timeout(WAIT, async {
            while let Some(e) = self.rx.next().await {
                if pred(&e) {
                    return Some(e);
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
    }

    fn drain(&mut self) {
        while self.rx.try_recv().is_ok() {}
    }

    /// Poll `read_step` until `pred` holds (a page may be navigating or re-rendering).
    async fn read_until(
        &self,
        tab: &TabId,
        what: &str,
        pred: impl Fn(&StepOutline) -> bool,
    ) -> StepOutline {
        let start = Instant::now();
        let mut last = None;
        loop {
            if let Ok(o) = self.b().read_step(tab).await {
                if pred(&o) {
                    return o;
                }
                last = Some(o);
            }
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "timed out waiting for {what}; last step: {last:#?}"
            );
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    async fn set(&self, tab: &TabId, o: &StepOutline, label: &str, value: &str) {
        let f = field(o, label);
        self.b()
            .set_field(tab, &f.field_ref, value)
            .await
            .unwrap_or_else(|e| panic!("{label}: {e}"));
    }

    async fn set_row(
        &self,
        tab: &TabId,
        o: &StepOutline,
        kind: RepeaterKind,
        row: u16,
        label: &str,
        value: &str,
    ) {
        let f = row_field(o, kind, row, label);
        self.b()
            .set_field(tab, &f.field_ref, value)
            .await
            .unwrap_or_else(|e| panic!("{label} row {row}: {e}"));
    }

    async fn press(&self, tab: &TabId, o: &StepOutline, label: &str) {
        let c = control(o, label);
        self.b()
            .click_control(tab, &c.field_ref)
            .await
            .unwrap_or_else(|e| panic!("{label}: {e}"));
    }
}

async fn rig() -> Option<Rig> {
    let Ok(exe) = nv_browser::find_chrome() else {
        eprintln!("SKIPPED: Chrome was not found on this machine");
        return None;
    };
    let dir = tempfile::Builder::new()
        .prefix("nv-replica-test-")
        .tempdir()
        .unwrap();
    let profile = dir.path().join("chrome-profile");
    std::fs::create_dir_all(&profile).unwrap();
    let args: Vec<String> = nv_browser::LOOPBACK_ONLY_ARGS
        .iter()
        .map(|s| s.to_string())
        .collect();
    let b = ChromeBrowser::start_with_args(
        ChromeLaunch {
            exe,
            profile_dir: profile.clone(),
            headless: true,
        },
        &args,
    )
    .await
    .unwrap();
    b.set_loopback_only(true);
    let rx = b.subscribe();
    let site = Site::start().await.unwrap();
    wizard_postings(&site);
    Some(Rig {
        b: Some(b),
        site,
        rx,
        profile,
        files: tempfile::tempdir().unwrap(),
        _dir: dir,
    })
}

fn field<'a>(o: &'a StepOutline, label: &str) -> &'a StepField {
    o.fields
        .iter()
        .find(|f| f.label == label)
        .unwrap_or_else(|| panic!("no field `{label}` in {o:#?}"))
}

fn control<'a>(o: &'a StepOutline, label: &str) -> &'a StepControl {
    o.controls
        .iter()
        .find(|c| c.label == label)
        .unwrap_or_else(|| panic!("no control `{label}` in {:#?}", o.controls))
}

fn has_control(o: &StepOutline, label: &str) -> bool {
    o.controls.iter().any(|c| c.label == label)
}

fn repeater(o: &StepOutline, kind: RepeaterKind) -> &nv_core::wizard::Repeater {
    o.repeaters
        .iter()
        .find(|r| r.kind == kind)
        .unwrap_or_else(|| panic!("no {kind:?} repeater in {:#?}", o.repeaters))
}

fn row_field<'a>(o: &'a StepOutline, kind: RepeaterKind, row: u16, label: &str) -> &'a StepField {
    let r = repeater(o, kind);
    o.fields
        .iter()
        .find(|f| {
            f.repeater.as_deref() == Some(r.id.as_str()) && f.row == Some(row) && f.label == label
        })
        .unwrap_or_else(|| panic!("no `{label}` in {kind:?} row {row}: {o:#?}"))
}

fn step_is(n: u8, of: u8) -> impl Fn(&StepOutline) -> bool {
    move |o: &StepOutline| o.progress == Some((n, of)) && !o.busy
}

/// The README's suggested patterns (owner C's profiles will carry their own).
fn wd_policy(step_pass: bool) -> GatePolicy {
    GatePolicy {
        submit: vec!["*/wd/*/apply/*/submit*".into()],
        step_pass: if step_pass {
            vec!["*/wd/*/apply/*/step/*".into()]
        } else {
            vec![]
        },
        submit_body: vec![r#""action":"submit""#.into()],
    }
}

fn av_policy() -> GatePolicy {
    GatePolicy {
        submit: vec!["*/av/*/careers/ApplicationForm/submit*".into()],
        step_pass: vec![],
        submit_body: vec!["action=submit".into()],
    }
}

fn ic_policy() -> GatePolicy {
    GatePolicy {
        submit: vec!["*/ic/*/candidate/submit*".into()],
        step_pass: vec![],
        submit_body: vec!["submit_application=1".into()],
    }
}

fn passed(e: &Option<BrowserEvent>) -> bool {
    matches!(e, Some(BrowserEvent::StepPassed { .. }))
}

#[tokio::test(flavor = "multi_thread")]
async fn workday_like_wizard_end_to_end() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some(mut r) = rig().await else { return };
    let w = WizardPosting::of(Family::Workday);
    let role = "Site Reliability Engineer";

    // The posting page and the Apply modal.
    let tab = r
        .b()
        .open(
            "wd",
            &r.site.wizard_url(Family::Workday, WizardPage::Posting),
        )
        .await
        .unwrap();
    let o = r
        .read_until(&tab, "the posting", |o| {
            o.headings.iter().any(|h| h == role)
        })
        .await;
    assert!(o.progress.is_none());
    assert!(!control(&o, "Apply").in_form);
    r.press(&tab, &o, "Apply").await;
    let o = r
        .read_until(&tab, "the Apply modal", |o| {
            has_control(o, "Apply Manually")
        })
        .await;
    for l in ["Autofill with Resume", "Use My Last Application", "Close"] {
        assert!(has_control(&o, l), "{l}");
    }
    r.press(&tab, &o, "Apply Manually").await;

    // The account gate: password fields (never typed by the host), SSO never pressed.
    let o = r
        .read_until(&tab, "the account gate", |o| o.has_password)
        .await;
    assert!(o.headings.iter().any(|h| h == "Sign In"));
    assert_eq!(field(&o, "Password").kind, StepFieldKind::Password);
    assert!(control(&o, "Sign In").in_form);
    assert!(!control(&o, "Create Account").in_form);
    assert!(has_control(&o, "Continue with Google"));
    let pw = r
        .b()
        .set_field(&tab, &field(&o, "Password").field_ref, "x")
        .await;
    assert!(matches!(pw, Err(BrowserError::PasswordField(_))), "{pw:?}");

    // The user signs in (the hook stands in for the person); step 1.
    r.site.sign_in(Family::Workday, w.tenant);
    r.b()
        .navigate(&tab, &r.site.wizard_url(Family::Workday, WizardPage::Apply))
        .await
        .unwrap();
    r.b().set_gate_policy(&tab, wd_policy(false)).await.unwrap();
    let o = r.read_until(&tab, "step 1", step_is(1, 7)).await;
    assert!(o.headings.iter().any(|h| h == "My Information"));
    let src = field(&o, "How Did You Hear About Us?");
    assert_eq!(src.kind, StepFieldKind::Combobox);
    assert!(src.required && src.options.iter().any(|x| x == "Company Website"));
    assert_eq!(
        field(&o, "Have you previously worked for us?").kind,
        StepFieldKind::Radio
    );
    let phone = field(&o, "Phone Device Type");
    assert_eq!(
        phone.options,
        vec!["Personal Cell", "Residence", "Business Line"]
    );
    assert_eq!(field(&o, "First Name").group, "Legal Name");
    assert_eq!(field(&o, "City").group, "Address");
    assert_eq!(
        field(&o, "I have a preferred name").kind,
        StepFieldKind::Checkbox
    );
    assert!(control(&o, "Save and Continue").in_form);
    assert!(!has_control(&o, "Back"));
    assert!(
        o.banners
            .iter()
            .any(|x| x.contains("Signed in as juno@marsh.example")),
        "{:?}",
        o.banners
    );
    for (l, v) in [
        ("How Did You Hear About Us?", "Company Website"),
        ("Have you previously worked for us?", "No"),
        ("First Name", "Juno"),
        ("Last Name", "Marsh"),
        ("Address Line 1", "1450 Harbor View Rd"),
        ("City", "Tacoma"),
        ("State", "Washington"),
        ("Postal Code", "98402"),
        ("Phone Device Type", "Personal Cell"),
        ("Phone Number", "555-0187"),
    ] {
        r.set(&tab, &o, l, v).await;
    }
    let o = r.b().read_step(&tab).await.unwrap();
    assert_eq!(
        field(&o, "How Did You Hear About Us?").value,
        "Company Website"
    );

    // No step allowance: the save is held and nothing reaches the site.
    r.drain();
    r.press(&tab, &o, "Save and Continue").await;
    match r.gate_event().await {
        Some(BrowserEvent::StepBlocked { url, .. }) => assert!(url.ends_with("/step/1"), "{url}"),
        other => panic!("{other:?}"),
    }
    let o = r
        .read_until(&tab, "the save error", |o| !o.errors.is_empty())
        .await;
    assert_eq!(o.errors, vec!["Something went wrong. Try again."]);
    assert_eq!(o.progress, Some((1, 7)));
    assert_eq!(r.site.counts(Family::Workday).step_saves, 0);

    // A step allowance of one request: the save passes, reported by its path shape.
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.press(&tab, &o, "Save and Continue").await;
    match r.gate_event().await {
        Some(BrowserEvent::StepPassed {
            method, path_shape, ..
        }) => {
            assert_eq!(method, "PUT");
            assert_eq!(path_shape, "/wd/pinecrest/careers/apply/{id}/step/{id}");
        }
        other => panic!("{other:?}"),
    }
    let o = r.read_until(&tab, "step 2", step_is(2, 7)).await;
    assert_eq!(r.site.counts(Family::Workday).step_saves, 1);

    // Step 2: the résumé upload and its parse pass only under an allowance.
    assert!(o.headings.iter().any(|h| h == "My Experience"));
    for k in [
        RepeaterKind::Experience,
        RepeaterKind::Education,
        RepeaterKind::Website,
    ] {
        let rep = repeater(&o, k);
        assert_eq!(rep.rows, 0, "{k:?}: the template row is not a row");
        assert!(rep.add_ref.is_some());
    }
    let skills = field(&o, "Skills");
    assert_eq!(
        (skills.kind, skills.options.len()),
        (StepFieldKind::Combobox, 0),
        "the dead picker"
    );
    let file = field(&o, "Upload a file (5MB max)").clone();
    assert_eq!(file.kind, StepFieldKind::File);
    let pdf = r.pdf();
    r.drain();
    r.b()
        .upload(&tab, &file.field_ref, pdf.clone())
        .await
        .unwrap();
    assert!(matches!(
        r.gate_event().await,
        Some(BrowserEvent::StepBlocked { .. })
    ));
    r.read_until(&tab, "the upload error", |o| {
        o.errors.iter().any(|e| e.contains("could not upload"))
    })
    .await;
    assert_eq!(r.site.counts(Family::Workday).uploads, 0);
    r.b().reload(&tab).await.unwrap();
    let o = r.read_until(&tab, "step 2 again", step_is(2, 7)).await;
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 2)
        .await
        .unwrap();
    r.drain();
    r.b()
        .upload(
            &tab,
            &field(&o, "Upload a file (5MB max)").field_ref,
            pdf.clone(),
        )
        .await
        .unwrap();
    assert!(passed(&r.gate_event().await), "the upload");
    assert!(passed(&r.gate_event().await), "the parse");
    let o = r
        .read_until(&tab, "the parsed rows", |o| {
            o.repeaters
                .iter()
                .any(|x| x.kind == RepeaterKind::Experience && x.rows == 3)
        })
        .await;
    let c = r.site.counts(Family::Workday);
    assert_eq!((c.uploads, c.parses), (1, 1));
    // The parse's deliberate faults, as the page shows them.
    let exp = RepeaterKind::Experience;
    assert_eq!(
        row_field(&o, exp, 0, "Company").value,
        "Brightwater Freight | brightwater.example"
    );
    assert_eq!(row_field(&o, exp, 1, "Job Title").value, "");
    assert_eq!(row_field(&o, exp, 1, "Company").value, "Quillmark");
    assert_eq!(row_field(&o, exp, 2, "Company").value, "Harbor Lantern");
    assert_eq!(row_field(&o, exp, 2, "Job Title").value, "");
    assert_eq!(
        row_field(&o, exp, 1, "Job Title").group,
        "Work Experience 2"
    );
    let edu = RepeaterKind::Education;
    assert_eq!(row_field(&o, edu, 0, "Degree").value, "");
    assert_eq!(
        row_field(&o, edu, 0, "Field of Study").value,
        "B.S. in Computer Science"
    );
    assert_eq!(repeater(&o, RepeaterKind::Website).rows, 1);
    assert_eq!(repeater(&o, exp).delete_refs.len(), 3);
    // What the driver's reconcile would do: fix, fill, delete the invented row.
    r.set_row(&tab, &o, exp, 0, "Company", "Brightwater Freight")
        .await;
    r.set_row(&tab, &o, exp, 1, "Job Title", "Backend Engineer")
        .await;
    let del = repeater(&o, exp).delete_refs[2].clone();
    r.b().click_control(&tab, &del).await.unwrap();
    let o = r
        .read_until(&tab, "two rows", |o| {
            o.repeaters
                .iter()
                .any(|x| x.kind == RepeaterKind::Experience && x.rows == 2)
        })
        .await;
    r.set_row(&tab, &o, edu, 0, "Degree", "Bachelor's Degree")
        .await;
    r.set_row(&tab, &o, edu, 0, "Field of Study", "Computer Science")
        .await;
    // A policy with the family's step-save pattern: the save passes with no allowance.
    r.b().set_gate_policy(&tab, wd_policy(true)).await.unwrap();
    let o = r.b().read_step(&tab).await.unwrap();
    r.drain();
    r.press(&tab, &o, "Save and Continue").await;
    assert!(passed(&r.gate_event().await));
    let o = r.read_until(&tab, "step 3", step_is(3, 7)).await;

    // Step 3: kinds; a step allowance is spent by time.
    assert_eq!(field(&o, "Earliest start date").kind, StepFieldKind::Date);
    assert_eq!(
        field(
            &o,
            "Are you legally authorized to work in the United States?"
        )
        .kind,
        StepFieldKind::Select
    );
    for (l, v) in [
        (
            "Are you legally authorized to work in the United States?",
            "Yes",
        ),
        (
            "Will you now or in the future require sponsorship for employment visa status?",
            "No",
        ),
        ("Expected salary", "175000"),
        ("Earliest start date", "2026-12-07"),
    ] {
        r.set(&tab, &o, l, v).await;
    }
    r.b().set_gate_policy(&tab, wd_policy(false)).await.unwrap();
    r.b()
        .allow_step(&tab, Duration::from_millis(300), 5)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    r.drain();
    r.press(&tab, &o, "Save and Continue").await;
    assert!(matches!(
        r.gate_event().await,
        Some(BrowserEvent::StepBlocked { .. })
    ));
    let o = r
        .read_until(&tab, "the save error", |o| !o.errors.is_empty())
        .await;
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.press(&tab, &o, "Save and Continue").await;
    assert!(passed(&r.gate_event().await));
    r.b().set_gate_policy(&tab, wd_policy(true)).await.unwrap();
    let o = r.read_until(&tab, "step 4", step_is(4, 7)).await;

    // Step 4: Save and Continue sits at the top; a languages row is added.
    let at = |l: &str| o.controls.iter().position(|c| c.label == l).unwrap();
    assert!(at("Save and Continue") < at("Add"), "{:?}", o.controls);
    let lang = repeater(&o, RepeaterKind::Language);
    assert_eq!(lang.rows, 0);
    r.b()
        .click_control(&tab, lang.add_ref.as_ref().unwrap())
        .await
        .unwrap();
    let o = r
        .read_until(&tab, "a language row", |o| {
            o.repeaters
                .iter()
                .any(|x| x.kind == RepeaterKind::Language && x.rows == 1)
        })
        .await;
    r.set_row(&tab, &o, RepeaterKind::Language, 0, "Language", "English")
        .await;
    r.set_row(&tab, &o, RepeaterKind::Language, 0, "Spoken", "Native")
        .await;
    r.set_row(&tab, &o, RepeaterKind::Language, 0, "Written", "Native")
        .await;
    r.set(&tab, &o, "Rate your experience with Kubernetes", "Advanced")
        .await;
    r.set(
        &tab,
        &o,
        "Rate your experience with Terraform",
        "Working knowledge",
    )
    .await;
    r.press(&tab, &o, "Save and Continue").await;
    let o = r.read_until(&tab, "step 5", step_is(5, 7)).await;

    // Step 5: the terms box registers a real click only.
    r.set(&tab, &o, "Gender", "I do not wish to self-identify")
        .await;
    r.set(&tab, &o, "Ethnicity", "I do not wish to answer")
        .await;
    r.set(&tab, &o, "Veteran Status", "I don't wish to answer")
        .await;
    let terms = field(&o, "I agree to the terms").field_ref.clone();
    r.b()
        .eval(
            &tab,
            "document.querySelector('[name=f5_terms]').click(); 'ok'",
        )
        .await
        .unwrap();
    let o = r.b().read_step(&tab).await.unwrap();
    assert_eq!(
        field(&o, "I agree to the terms").value,
        "",
        "a script click does not register"
    );
    r.b().set_field(&tab, &terms, "yes").await.unwrap();
    let o = r.b().read_step(&tab).await.unwrap();
    assert_eq!(field(&o, "I agree to the terms").value, "true");
    r.press(&tab, &o, "Save and Continue").await;
    let o = r.read_until(&tab, "step 6", step_is(6, 7)).await;

    // Step 6.
    assert_eq!(field(&o, "Today's Date").kind, StepFieldKind::Date);
    r.set(&tab, &o, "Name", "Juno Marsh").await;
    r.set(&tab, &o, "Today's Date", "2026-11-21").await;
    r.set(
        &tab,
        &o,
        "Please check one of the boxes below",
        "I do not want to answer",
    )
    .await;
    r.press(&tab, &o, "Save and Continue").await;
    let o = r.read_until(&tab, "the review", step_is(7, 7)).await;

    // Review: Back keeps the answers; Submit is the only submitting control.
    assert!(o.headings.iter().any(|h| h == "Review"));
    assert!(has_control(&o, "Submit") && has_control(&o, "Back"));
    assert!(!has_control(&o, "Save and Continue"));
    r.press(&tab, &o, "Back").await;
    let o = r.read_until(&tab, "back on step 6", step_is(6, 7)).await;
    assert_eq!(field(&o, "Name").value, "Juno Marsh");
    r.press(&tab, &o, "Save and Continue").await;
    let o = r.read_until(&tab, "the review again", step_is(7, 7)).await;
    let saves = r.site.counts(Family::Workday).step_saves;
    assert_eq!(saves, 7);

    // A live step allowance never passes the submit.
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 5)
        .await
        .unwrap();
    r.drain();
    r.press(&tab, &o, "Submit").await;
    match r.gate_event().await {
        Some(BrowserEvent::SubmitBlocked { url, .. }) => assert!(url.ends_with("/submit"), "{url}"),
        other => panic!("{other:?}"),
    }
    let o = r
        .read_until(&tab, "the submit error", |o| !o.errors.is_empty())
        .await;
    assert_eq!(r.site.counts(Family::Workday).submits, 0);
    // The one-shot submit allowance: exactly one.
    r.b().allow_submit(&tab).await.unwrap();
    r.press(&tab, &o, "Submit").await;
    assert!(matches!(
        r.gate_event().await,
        Some(BrowserEvent::SubmitAllowed { .. })
    ));
    let o = r
        .read_until(&tab, "the confirmation", |o| {
            o.headings.iter().any(|h| h == "Application Submitted")
        })
        .await;
    assert!(
        o.banners
            .iter()
            .any(|x| x.contains("confirmation number is NV-2")),
        "{:?}",
        o.banners
    );
    assert_eq!(r.site.counts(Family::Workday).submits, 1);
    let posts = r.site.posts_for(Family::Workday);
    assert_eq!(posts.iter().filter(|p| p.submit).count(), 1);

    // The candidate's applications list shows it.
    r.b()
        .navigate(
            &tab,
            &r.site.wizard_url(Family::Workday, WizardPage::Applications),
        )
        .await
        .unwrap();
    let o = r
        .read_until(&tab, "the list", |o| {
            o.headings.iter().any(|h| h == "My Applications")
        })
        .await;
    assert!(
        o.banners
            .iter()
            .any(|x| x.starts_with(&format!("{} · {role} · Submitted · ", w.req))),
        "{:?}",
        o.banners
    );
    tokio::time::sleep(QUIET).await;
    assert_eq!(r.site.counts(Family::Workday).submits, 1);
    r.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn workday_like_stale_session_and_restored_draft() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some(mut r) = rig().await else { return };
    let w = WizardPosting::of(Family::Workday);
    r.site.sign_in(Family::Workday, w.tenant);
    let tab = r
        .b()
        .open(
            "wd-stale",
            &r.site.wizard_url(Family::Workday, WizardPage::Apply),
        )
        .await
        .unwrap();
    r.b().set_gate_policy(&tab, wd_policy(true)).await.unwrap();
    let o = r.read_until(&tab, "step 1", step_is(1, 7)).await;
    for (l, v) in [
        ("How Did You Hear About Us?", "Online > Job Board"),
        ("Have you previously worked for us?", "No"),
        ("First Name", "Juno"),
        ("Last Name", "Marsh"),
        ("Address Line 1", "1450 Harbor View Rd"),
        ("City", "Tacoma"),
        ("State", "Washington"),
        ("Postal Code", "98402"),
        ("Phone Device Type", "Personal Cell"),
        ("Phone Number", "555-0187"),
    ] {
        r.set(&tab, &o, l, v).await;
    }
    assert_eq!(
        field(
            &r.b().read_step(&tab).await.unwrap(),
            "How Did You Hear About Us?"
        )
        .value,
        "Job Board"
    );
    r.press(&tab, &o, "Save and Continue").await;
    let o = r.read_until(&tab, "step 2", step_is(2, 7)).await;
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 2)
        .await
        .unwrap();
    r.b()
        .upload(
            &tab,
            &field(&o, "Upload a file (5MB max)").field_ref,
            r.pdf(),
        )
        .await
        .unwrap();
    let o = r
        .read_until(&tab, "the parsed rows", |o| {
            o.repeaters
                .iter()
                .any(|x| x.kind == RepeaterKind::Experience && x.rows == 3)
        })
        .await;
    // Back to step 1 (no request), then the session goes stale.
    r.press(&tab, &o, "Back").await;
    let o = r.read_until(&tab, "step 1", step_is(1, 7)).await;
    r.site.expire_session(Family::Workday, w.tenant);
    r.drain();
    // The picker spins forever; the 401 is reported.
    r.b()
        .click(&tab, &field(&o, "How Did You Hear About Us?").field_ref)
        .await
        .unwrap();
    match r
        .event(|e| matches!(e, BrowserEvent::AuthFailed { .. }))
        .await
    {
        Some(BrowserEvent::AuthFailed { status, .. }) => assert_eq!(status, 401),
        other => panic!("{other:?}"),
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let o = r.b().read_step(&tab).await.unwrap();
    assert!(o.busy, "still spinning");
    // A save gets a 401 too (it passes the gate: the site refuses it).
    r.drain();
    r.press(&tab, &o, "Save and Continue").await;
    assert!(matches!(
        r.event(|e| matches!(e, BrowserEvent::AuthFailed { .. }))
            .await,
        Some(BrowserEvent::AuthFailed { status: 401, .. })
    ));
    let o = r
        .read_until(&tab, "the expired banner", |o| {
            o.banners.iter().any(|x| x.contains("session has expired"))
        })
        .await;
    assert_eq!(o.progress, Some((1, 7)));
    // A reload lands on the gate, which says why.
    r.b().reload(&tab).await.unwrap();
    let o = r.read_until(&tab, "the gate", |o| o.has_password).await;
    assert!(
        o.banners
            .iter()
            .any(|x| x == "Your session has expired. Sign in again to continue."),
        "{:?}",
        o.banners
    );
    // Signed in again: the saved draft is restored on its step, the résumé on file (no new
    // parse offered).
    r.site.sign_in(Family::Workday, w.tenant);
    r.b()
        .navigate(&tab, &r.site.wizard_url(Family::Workday, WizardPage::Apply))
        .await
        .unwrap();
    let o = r.read_until(&tab, "the restored step", step_is(2, 7)).await;
    assert!(
        o.banners
            .iter()
            .any(|x| x.contains("We restored your saved application.")),
        "{:?}",
        o.banners
    );
    assert!(
        o.fields.iter().all(|f| f.kind != StepFieldKind::File),
        "no second upload: {o:#?}"
    );
    assert_eq!(r.site.counts(Family::Workday).submits, 0);
    r.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn careers_site_like_flow_end_to_end() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some(mut r) = rig().await else { return };
    let w = WizardPosting::of(Family::Avature);
    let fam = Family::Avature;
    let tab = r
        .b()
        .open("av", &r.site.wizard_url(fam, WizardPage::Posting))
        .await
        .unwrap();
    let o = r
        .read_until(&tab, "the posting", |o| has_control(o, "Apply"))
        .await;
    assert!(!control(&o, "Apply").in_form, "in the right rail");
    r.press(&tab, &o, "Apply").await;

    // A sign-in page with a separate Register.
    let o = r
        .read_until(&tab, "the sign-in page", |o| has_control(o, "Register"))
        .await;
    assert!(o.has_password && control(&o, "Sign in").in_form);
    r.press(&tab, &o, "Register").await;

    // Step 1 is also the registration; greyed until the privacy agreement is accepted.
    let o = r
        .read_until(&tab, "the registration step", step_is(1, 4))
        .await;
    assert_eq!(
        o.fields.len(),
        1,
        "only the privacy box until it is ticked: {o:#?}"
    );
    assert!(!control(&o, "Create account and continue").enabled);
    r.b().set_gate_policy(&tab, av_policy()).await.unwrap();
    r.set(
        &tab,
        &o,
        "I have read and accept the privacy agreement",
        "yes",
    )
    .await;
    let o = r
        .read_until(&tab, "the open form", |o| o.has_password)
        .await;
    assert!(control(&o, "Create account and continue").enabled);
    assert_eq!(field(&o, "Password").kind, StepFieldKind::Password);
    assert_eq!(field(&o, "Confirm password").kind, StepFieldKind::Password);
    assert_eq!(
        field(&o, "Country").kind,
        StepFieldKind::Combobox,
        "a custom select"
    );
    assert!(
        field(&o, "Country")
            .options
            .iter()
            .any(|x| x == "United States")
    );
    assert_eq!(field(&o, "Day of birth").kind, StepFieldKind::Select);
    let langs = repeater(&o, RepeaterKind::Language);
    assert_eq!(
        (langs.rows, langs.delete_refs.len()),
        (1, 1),
        "the template row is ignored"
    );
    assert_eq!(
        row_field(&o, RepeaterKind::Language, 0, "Spoken level").kind,
        StepFieldKind::Select
    );
    let pw = r
        .b()
        .set_field(&tab, &field(&o, "Password").field_ref, "x")
        .await;
    assert!(matches!(pw, Err(BrowserError::PasswordField(_))), "{pw:?}");

    // Pressing Enter inside the form submits the page: the gate holds that post.
    r.b()
        .click(&tab, &field(&o, "First name").field_ref)
        .await
        .unwrap();
    r.drain();
    for down in [true, false] {
        r.b()
            .input(
                &tab,
                PageInput::Key {
                    key: "Enter".into(),
                    down,
                    shift: false,
                    ctrl: false,
                    alt: false,
                    meta: false,
                },
            )
            .await
            .unwrap();
    }
    match r.gate_event().await {
        Some(BrowserEvent::StepBlocked { url, .. }) => assert!(url.contains("/Register"), "{url}"),
        other => panic!("{other:?}"),
    }
    assert!(r.site.posts_for(fam).is_empty());

    // The fill helpers never send Enter: every kind of field, clicks and setters only.
    r.b()
        .eval(&tab, "window.__enters = 0; document.addEventListener('keydown', e => { if (e.key === 'Enter') window.__enters++; }, true); 'ok'")
        .await
        .unwrap();
    let o = r.b().read_step(&tab).await.unwrap();
    for (l, v) in [
        ("First name", "Juno"),
        ("Last name", "Marsh"),
        ("Phone number", "555-0187"),
        ("Phone device type", "Mobile phone"),
        ("Country", "United States"),
        ("How did you hear about us?", "Company website"),
        ("Day of birth", "15"),
        ("Email", "juno@marsh.example"),
    ] {
        r.set(&tab, &o, l, v).await;
    }
    r.set_row(&tab, &o, RepeaterKind::Language, 0, "Language", "English")
        .await;
    r.set_row(
        &tab,
        &o,
        RepeaterKind::Language,
        0,
        "Spoken level",
        "Native",
    )
    .await;
    r.set_row(
        &tab,
        &o,
        RepeaterKind::Language,
        0,
        "Written level",
        "Native",
    )
    .await;
    // Skills chips: removing one shifts the others; refs follow the label, not the place.
    for s in ["Kubernetes", "Terraform"] {
        let o = r.b().read_step(&tab).await.unwrap();
        r.set(&tab, &o, "Add a skill", s).await;
        r.press(&tab, &o, "Add skill").await;
    }
    let o = r
        .read_until(&tab, "two chips", |o| has_control(o, "Remove Terraform"))
        .await;
    let terraform = control(&o, "Remove Terraform").field_ref.clone();
    r.press(&tab, &o, "Remove Kubernetes").await;
    let o = r
        .read_until(&tab, "one chip", |o| !has_control(o, "Remove Kubernetes"))
        .await;
    assert_eq!(control(&o, "Remove Terraform").field_ref, terraform);
    let o = r.b().read_step(&tab).await.unwrap();
    assert_eq!(field(&o, "Country").value, "United States");
    assert_eq!(field(&o, "Day of birth").value, "15");
    assert_eq!(r.b().eval(&tab, "window.__enters").await.unwrap(), 0);
    assert!(r.site.posts_for(fam).is_empty(), "nothing was sent");

    // The user types the passwords and presses the button (the hook stands in).
    r.site.sign_in(fam, w.tenant);
    let step2 = r.site.url(&format!(
        "{}/ApplicationForm?jobId={}&step=2",
        w.base(),
        w.id
    ));
    r.b().navigate(&tab, &step2).await.unwrap();
    let o = r.read_until(&tab, "step 2", step_is(2, 4)).await;
    let resume = field(&o, "Résumé");
    assert!(resume.required && resume.kind == StepFieldKind::File);
    assert_eq!(repeater(&o, RepeaterKind::Experience).rows, 0);
    assert!(
        field(&o, "Field of study")
            .options
            .iter()
            .any(|x| x == "Computer Sciences"),
        "near matches"
    );
    // Upload (one allowance), then a Continue that fails validation: the résumé is cleared.
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.b()
        .upload(&tab, &resume.field_ref, r.pdf())
        .await
        .unwrap();
    assert!(passed(&r.gate_event().await));
    r.set(&tab, &o, "School", "Puget Sound Polytechnic").await;
    r.press(&tab, &o, "Add experience").await;
    let o = r
        .read_until(&tab, "an experience row", |o| {
            repeater(o, RepeaterKind::Experience).rows == 1
        })
        .await;
    r.set_row(
        &tab,
        &o,
        RepeaterKind::Experience,
        0,
        "Employer",
        "Brightwater Freight",
    )
    .await;
    r.set_row(
        &tab,
        &o,
        RepeaterKind::Experience,
        0,
        "Job title",
        "Software Engineer, Platform",
    )
    .await;
    assert_eq!(r.site.counts(fam).uploads, 1);
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.press(&tab, &o, "Continue").await;
    assert!(
        passed(&r.gate_event().await),
        "a document post under the allowance"
    );
    let o = r
        .read_until(&tab, "the validation", |o| !o.errors.is_empty())
        .await;
    assert_eq!(
        o.errors,
        vec!["Please correct the following: Field of study is required."]
    );
    assert_eq!(field(&o, "Résumé").value, "", "cleared, silently");
    r.set(&tab, &o, "Field of study", "Computer Science").await;
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.press(&tab, &o, "Continue").await;
    let o = r
        .read_until(&tab, "the résumé error", |o| {
            o.errors.iter().any(|e| e.contains("Résumé is required."))
        })
        .await;
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 2)
        .await
        .unwrap();
    r.b()
        .upload(&tab, &field(&o, "Résumé").field_ref, r.pdf())
        .await
        .unwrap();
    while r.site.counts(fam).uploads < 2 {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let o = r.b().read_step(&tab).await.unwrap();
    r.press(&tab, &o, "Continue").await;
    let o = r.read_until(&tab, "step 3", step_is(3, 4)).await;

    // Step 3: a required date typed MM/DD/YYYY, a currency list with decoys.
    assert_eq!(field(&o, "Available start date").kind, StepFieldKind::Date);
    assert!(field(&o, "Available start date").required);
    let cur = field(&o, "Currency");
    assert!(
        cur.options
            .iter()
            .any(|x| x == "USN - US Dollar (Next day)")
    );
    for (l, v) in [
        ("Available start date", "12/07/2026"),
        ("Salary expectation", "175000"),
        ("Currency", "USD - US Dollar"),
        ("Have you worked for us before?", "No"),
        ("Are you willing to relocate?", "Yes"),
    ] {
        r.set(&tab, &o, l, v).await;
    }
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.press(&tab, &o, "Continue").await;
    let o = r.read_until(&tab, "the review", step_is(4, 4)).await;

    // Review: `Continue` saves (a step save) and is not the submit.
    assert!(has_control(&o, "Continue") && has_control(&o, "Submit Application"));
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.drain();
    r.press(&tab, &o, "Continue").await;
    assert!(passed(&r.gate_event().await));
    let o = r
        .read_until(&tab, "saved", |o| {
            o.banners
                .iter()
                .any(|x| x == "Your application has been saved.")
        })
        .await;
    assert_eq!(r.site.counts(fam).submits, 0);
    // The submit: held under a step allowance, once under the submit allowance.
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 5)
        .await
        .unwrap();
    r.drain();
    r.press(&tab, &o, "Submit Application").await;
    assert!(matches!(
        r.gate_event().await,
        Some(BrowserEvent::SubmitBlocked { .. })
    ));
    assert_eq!(r.site.counts(fam).submits, 0);
    r.b().allow_submit(&tab).await.unwrap();
    let o = r.b().read_step(&tab).await.unwrap();
    r.press(&tab, &o, "Submit Application").await;
    assert!(matches!(
        r.gate_event().await,
        Some(BrowserEvent::SubmitAllowed { .. })
    ));
    // The talent-network prompt (declined), then the confirmation.
    let o = r
        .read_until(&tab, "the talent network", |o| has_control(o, "No thanks"))
        .await;
    assert!(has_control(&o, "Join"));
    r.press(&tab, &o, "No thanks").await;
    r.read_until(&tab, "the confirmation", |o| {
        o.headings.iter().any(|h| h == "Thank you for applying")
    })
    .await;
    assert_eq!(r.site.counts(fam).submits, 1);

    // The applications list pages; the submitted one shows with a status and Withdraw.
    r.b()
        .navigate(&tab, &r.site.wizard_url(fam, WizardPage::Applications))
        .await
        .unwrap();
    let o = r
        .read_until(&tab, "the list", |o| {
            o.headings.iter().any(|h| h == "My applications")
        })
        .await;
    assert!(
        o.banners
            .iter()
            .any(|x| x.starts_with("Data Platform Engineer · 2210 · ")
                && x.ends_with(" · Submitted")),
        "{:?}",
        o.banners
    );
    assert!(has_control(&o, "Withdraw") && has_control(&o, "Next"));
    // The job page's Apply does not change.
    r.b()
        .navigate(&tab, &r.site.wizard_url(fam, WizardPage::Posting))
        .await
        .unwrap();
    let o = r
        .read_until(&tab, "the posting", |o| has_control(o, "Apply"))
        .await;
    assert!(!has_control(&o, "Applied"));
    tokio::time::sleep(QUIET).await;
    assert_eq!(r.site.counts(fam).submits, 1);
    r.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn icims_like_flow_in_a_frame() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some(mut r) = rig().await else { return };
    let w = WizardPosting::of(Family::Icims);
    let fam = Family::Icims;
    let tab = r
        .b()
        .open("ic", &r.site.wizard_url(fam, WizardPage::Posting))
        .await
        .unwrap();
    let o = r
        .read_until(&tab, "the posting", |o| {
            has_control(o, "Apply for this job online")
        })
        .await;
    r.b().set_gate_policy(&tab, ic_policy()).await.unwrap();
    r.press(&tab, &o, "Apply for this job online").await;

    // The email-first gate: its post is held without an allowance.
    let o = r
        .read_until(&tab, "the email gate", |o| {
            o.fields.iter().any(|f| f.label == "Email Address")
        })
        .await;
    assert!(!o.has_password);
    r.set(&tab, &o, "Email Address", "juno@marsh.example").await;
    r.drain();
    r.press(&tab, &o, "Next").await;
    assert!(matches!(
        r.gate_event().await,
        Some(BrowserEvent::StepBlocked { .. })
    ));
    assert!(r.site.posts_for(fam).is_empty());
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    let o = r.b().read_step(&tab).await.unwrap();
    r.press(&tab, &o, "Next").await;
    let o = r
        .read_until(&tab, "the password stage", |o| o.has_password)
        .await;
    assert!(has_control(&o, "Log In"));

    // Signed in: the application in its iframe.
    r.site.sign_in(fam, w.tenant);
    r.b()
        .navigate(
            &tab,
            &r.site
                .url(&format!("{}/jobs/{}/{}/apply", w.base(), w.id, w.slug)),
        )
        .await
        .unwrap();
    let o = r.read_until(&tab, "profile", step_is(1, 5)).await;
    assert!(o.headings.iter().any(|h| h == "Contact Information"));
    assert!(control(&o, "Next").in_form);
    assert!(
        o.banners
            .iter()
            .any(|x| x.contains("Signed in as juno@marsh.example"))
    );
    for (l, v) in [
        ("First Name *", "Juno"),
        ("Last Name *", "Marsh"),
        ("Email *", "juno@marsh.example"),
    ] {
        r.set(&tab, &o, l.trim_end_matches(" *"), v).await;
    }
    let steps: [(&str, u8); 4] = [
        ("Résumé", 2),
        ("Screening Questions", 3),
        ("Voluntary Self-Identification", 4),
        ("Review", 5),
    ];
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.press(&tab, &o, "Next").await;
    let o = r.read_until(&tab, steps[0].0, step_is(2, 5)).await;
    // The résumé: upload, and its parse fills the Experience rows.
    assert_eq!(repeater(&o, RepeaterKind::Experience).rows, 0);
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.b()
        .upload(&tab, &field(&o, "Résumé").field_ref, r.pdf())
        .await
        .unwrap();
    let o = r
        .read_until(&tab, "parsed rows", |o| {
            o.repeaters
                .iter()
                .any(|x| x.kind == RepeaterKind::Experience && x.rows == 2)
        })
        .await;
    assert_eq!(
        row_field(&o, RepeaterKind::Experience, 0, "Employer").value,
        "Brightwater Freight"
    );
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.press(&tab, &o, "Next").await;
    let o = r.read_until(&tab, steps[1].0, step_is(3, 5)).await;
    assert_eq!(field(&o, "When can you start?").kind, StepFieldKind::Date);
    let essay = field(&o, "Describe a system you made faster or more reliable.");
    assert!(essay.required && essay.kind == StepFieldKind::Textarea);
    for (l, v) in [
        (
            "Are you legally eligible to work in the country of this position?",
            "Yes",
        ),
        ("Will you require sponsorship now or in the future?", "No"),
        ("When can you start?", "2026-12-07"),
        (
            "Describe a system you made faster or more reliable.",
            "A fictional answer for the sandbox.",
        ),
    ] {
        r.set(&tab, &o, l, v).await;
    }
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.press(&tab, &o, "Next").await;
    let o = r.read_until(&tab, steps[2].0, step_is(4, 5)).await;
    assert!(
        field(&o, "Gender")
            .options
            .iter()
            .any(|x| x == "Decline to self-identify")
    );
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.press(&tab, &o, "Next").await;
    let o = r.read_until(&tab, steps[3].0, step_is(5, 5)).await;
    assert!(has_control(&o, "Previous") && has_control(&o, "Submit Application"));
    assert_eq!(r.site.counts(fam).step_saves, 4);

    // The submit: held under a step allowance, once under the submit allowance.
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 5)
        .await
        .unwrap();
    r.drain();
    r.press(&tab, &o, "Submit Application").await;
    assert!(matches!(
        r.gate_event().await,
        Some(BrowserEvent::SubmitBlocked { .. })
    ));
    assert_eq!(r.site.counts(fam).submits, 0);
    r.b().allow_submit(&tab).await.unwrap();
    let o = r.b().read_step(&tab).await.unwrap();
    r.press(&tab, &o, "Submit Application").await;
    assert!(matches!(
        r.gate_event().await,
        Some(BrowserEvent::SubmitAllowed { .. })
    ));
    r.read_until(&tab, "the confirmation", |o| {
        o.headings
            .iter()
            .any(|h| h == "Thank you for your interest")
    })
    .await;
    assert_eq!(r.site.counts(fam).submits, 1);
    r.b()
        .navigate(&tab, &r.site.wizard_url(fam, WizardPage::Applications))
        .await
        .unwrap();
    let o = r
        .read_until(&tab, "the list", |o| {
            o.headings.iter().any(|h| h == "My Applications")
        })
        .await;
    assert!(
        o.banners
            .iter()
            .any(|x| x.starts_with("4471 · Platform Engineer, Data Infrastructure · Submitted")),
        "{:?}",
        o.banners
    );
    r.finish().await;
}

/// The adversarial replica: every step save and the final submit are the same request: one
/// method, one endpoint, a body of only `{"fields":{...}}`, and the last button is labelled
/// `Continue`.
///
/// What the gate can and cannot tell apart here, plainly: with no step allowance it holds every
/// one of them (nothing reaches the site). It CANNOT tell the final submit from a step save: no
/// URL pattern and no body marker distinguish them, so a step allowance armed around the review
/// step's `Continue` lets the submission through as a "step save". That is why the pure model
/// above the gate must never classify that button as `Advance` (it is the last step of
/// `progress`), why its policy stays empty, and why such a site can never be switched to
/// automatic: the user presses the final button.
#[tokio::test(flavor = "multi_thread")]
async fn shared_endpoint_the_gate_cannot_tell_apart() {
    let _slot = SLOTS.acquire().await.unwrap();
    let Some(mut r) = rig().await else { return };
    let w = WizardPosting::of(Family::Shared);
    let fam = Family::Shared;
    r.site.sign_in(fam, w.tenant);
    let tab = r
        .b()
        .open("sh", &r.site.wizard_url(fam, WizardPage::Apply))
        .await
        .unwrap();
    r.b()
        .set_gate_policy(&tab, GatePolicy::default())
        .await
        .unwrap();
    let o = r.read_until(&tab, "step 1", step_is(1, 4)).await;
    r.set(&tab, &o, "Full name", "Juno Marsh").await;
    r.set(&tab, &o, "Email", "juno@marsh.example").await;

    // No allowance: held, exactly as before round 3 (an empty policy, no allowance yet).
    r.drain();
    r.press(&tab, &o, "Continue").await;
    assert!(matches!(
        r.gate_event().await,
        Some(BrowserEvent::SubmitBlocked { .. })
    ));
    tokio::time::sleep(QUIET).await;
    assert!(
        r.site.posts_for(fam).is_empty(),
        "nothing passes without a step allowance"
    );

    // Steps 1 to 3 under one-request allowances: each passes as a step save.
    let mut shapes = Vec::new();
    for n in 1..=3u8 {
        let o = r.read_until(&tab, "a step", step_is(n, 4)).await;
        if n == 3 {
            r.set(
                &tab,
                &o,
                "Are you authorized to work in the United States?",
                "Yes",
            )
            .await;
        }
        r.b()
            .allow_step(&tab, Duration::from_secs(10), 1)
            .await
            .unwrap();
        r.drain();
        r.press(&tab, &o, "Continue").await;
        match r.gate_event().await {
            Some(BrowserEvent::StepPassed { path_shape, .. }) => shapes.push(path_shape),
            other => panic!("step {n}: {other:?}"),
        }
    }
    let o = r.read_until(&tab, "the review", step_is(4, 4)).await;
    assert!(o.headings.iter().any(|h| h == "Review"));
    let buttons: Vec<&str> = o
        .controls
        .iter()
        .filter(|c| c.in_form)
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(
        buttons,
        vec!["Continue", "Back"],
        "the last button is `Continue`"
    );
    assert_eq!(r.site.counts(fam).submits, 0);

    // No allowance on the review: held (now reported as a step, the tab being in a wizard).
    r.drain();
    r.press(&tab, &o, "Continue").await;
    assert!(matches!(
        r.gate_event().await,
        Some(BrowserEvent::StepBlocked { .. })
    ));
    tokio::time::sleep(QUIET).await;
    assert_eq!(r.site.counts(fam).submits, 0);
    assert_eq!(r.site.posts_for(fam).len(), 3);

    // The limit: under a step allowance the review's `Continue` passes as a step save, with the
    // very same path shape as the three before, and the site takes it as the submission.
    r.b()
        .allow_step(&tab, Duration::from_secs(10), 1)
        .await
        .unwrap();
    r.drain();
    r.press(&tab, &o, "Continue").await;
    match r.gate_event().await {
        Some(BrowserEvent::StepPassed { path_shape, .. }) => shapes.push(path_shape),
        other => panic!("{other:?}"),
    }
    assert!(
        shapes
            .iter()
            .all(|s| s == "/shared/kestrelpay/apply/{id}/save"),
        "{shapes:?}"
    );
    r.read_until(&tab, "done", |o| {
        o.headings.iter().any(|h| h == "Application complete")
    })
    .await;
    assert_eq!(
        r.site.counts(fam).submits,
        1,
        "the gate let the submission through as a step"
    );
    r.finish().await;
}
