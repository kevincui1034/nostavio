//! Round 3: the wizard replicas' server side over plain HTTP (no Chrome): routes, the account
//! gate and the `Site` hooks (`sign_in`, `expire_session`, `seed_applied`), drafts, what each
//! post is recorded as, and that the final submit is the only post answered with a number.
//! Everything is fictional and on 127.0.0.1.

#![allow(clippy::unwrap_used, clippy::expect_used)] // tests

use nv_host::sandbox::{
    Family, PostKind, SANDBOX_PASSWORD, Site, WIZARD_POSTINGS, WizardPage, WizardPosting,
    wizard_postings,
};

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

async fn get(c: &reqwest::Client, url: &str) -> (u16, String, String) {
    let r = c.get(url).send().await.unwrap();
    let status = r.status().as_u16();
    let loc = r
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    (status, loc, r.text().await.unwrap())
}

async fn post_form(c: &reqwest::Client, url: &str, body: &str) -> (u16, String, String) {
    let r = c
        .post(url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body.to_string())
        .send()
        .await
        .unwrap();
    let status = r.status().as_u16();
    let loc = r
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    (status, loc, r.text().await.unwrap())
}

async fn send_json(c: &reqwest::Client, method: &str, url: &str, body: &str) -> (u16, String) {
    let m = reqwest::Method::from_bytes(method.as_bytes()).unwrap();
    let r = c
        .request(m, url)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .unwrap();
    (r.status().as_u16(), r.text().await.unwrap())
}

#[tokio::test]
async fn every_wizard_replica_serves_its_posting_personalised() {
    let site = Site::start().await.unwrap();
    let posts = wizard_postings(&site);
    assert_eq!(posts.len(), 4);
    let c = client();
    for (w, p) in WIZARD_POSTINGS.iter().zip(&posts) {
        assert_eq!(p.key, w.key());
        let (status, _, page) = get(&c, &p.url).await;
        assert_eq!(status, 200, "{}", p.url);
        assert!(page.to_lowercase().starts_with("<!doctype html"));
        let title = page
            .split("<title>")
            .nth(1)
            .and_then(|t| t.split("</title>").next())
            .unwrap();
        let role = p.role.replace('&', "&amp;");
        let company = p.company.replace('&', "&amp;");
        assert!(title.contains(&role) && title.contains(&company), "{title}");
        // The page's data carries the posting's job (the script draws it).
        assert!(
            page.contains(&format!("\"role\":\"{}\"", p.role)),
            "{:?}",
            w.family
        );
        assert!(page.contains("\"page\":\"posting\""));
        // The apply link is served too.
        let (status, _, _) = get(&c, &p.apply_url).await;
        assert!(status == 200 || status == 303, "{:?}: {status}", w.family);
    }
    // An unknown route of a family: a plain 404 page, no form.
    let (status, _, page) = get(&c, &site.url("/wd/pinecrest/careers/nowhere")).await;
    assert_eq!(status, 404);
    assert!(page.contains("Workday-like") && !page.contains("<form"));
    assert!(site.posts().is_empty());
}

#[tokio::test]
async fn workday_gate_hooks_drafts_and_one_submit() {
    let site = Site::start().await.unwrap();
    wizard_postings(&site);
    let c = client();
    let w = WizardPosting::of(Family::Workday);
    let apply = site.wizard_url(Family::Workday, WizardPage::Apply);
    let base = site.url(&w.base());

    // Signed out: the account gate (Sign In, Create Account, Continue with Google), no step.
    let (status, _, page) = get(&c, &apply).await;
    assert_eq!(status, 200);
    assert!(page.contains("\"page\":\"gate\""));
    let (status, loc, _) = get(&c, &format!("{base}/apply/{}/step/1", w.req)).await;
    assert_eq!((status, loc.as_str()), (303, w.apply_path().as_str()));
    // JSON needs the session too.
    let (status, _) = send_json(&c, "PUT", &format!("{base}/apply/{}/step/1", w.req), "{}").await;
    assert_eq!(status, 401);
    let saves_before = site.counts(Family::Workday);
    assert_eq!(saves_before.step_saves, 1, "recorded, refused");

    // A wrong password is refused; the sandbox password signs in (typed by the user, never the
    // host: here the test stands in for the person).
    let (status, _, page) = post_form(
        &c,
        &format!("{base}/login"),
        "email=juno%40marsh.example&password=nope",
    )
    .await;
    assert_eq!(status, 200);
    assert!(page.contains("Wrong email or password."));
    assert!(!site.signed_in(Family::Workday, w.tenant));
    let (status, loc, _) = post_form(
        &c,
        &format!("{base}/login"),
        &format!("email=juno%40marsh.example&password={SANDBOX_PASSWORD}"),
    )
    .await;
    assert_eq!((status, loc.as_str()), (303, w.apply_path().as_str()));
    assert!(site.signed_in(Family::Workday, w.tenant));
    let (status, loc, _) = get(&c, &apply).await;
    assert_eq!(status, 303);
    assert!(loc.ends_with("/step/1"), "{loc}");

    // Step saves keep a draft; opening the apply link again restores it.
    let (status, body) = send_json(
        &c,
        "PUT",
        &format!("{base}/apply/{}/step/1", w.req),
        r#"{"step":1,"fields":{"first_name":"Juno"}}"#,
    )
    .await;
    assert_eq!((status, body.as_str()), (200, r#"{"next":2}"#));
    assert_eq!(site.draft_step(Family::Workday, w.tenant, w.id), Some(2));
    let (_, loc, _) = get(&c, &apply).await;
    assert!(loc.ends_with("/step/2?restored=1"), "{loc}");
    let (_, _, page) = get(&c, &site.url(&loc)).await;
    assert!(page.contains("We restored your saved application."));
    assert!(page.contains("\"first_name\":\"Juno\""));

    // Upload, then the parse with its deliberate faults.
    let (status, body) = send_json(
        &c,
        "POST",
        &format!("{base}/apply/{}/resume/parse", w.req),
        "{}",
    )
    .await;
    assert_eq!(status, 200);
    let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
    let exp = parsed["experience"].as_array().unwrap();
    assert_eq!(exp.len(), 3);
    assert!(
        exp[0]["company"].as_str().unwrap().contains(" | "),
        "a URL appended"
    );
    assert_eq!(exp[1]["title"], "", "blank but the company");
    assert_ne!(exp[1]["company"], "");
    assert_eq!(exp[2]["title"], "", "invented from a project");
    assert_eq!(parsed["education"][0]["degree"], "");
    assert!(
        parsed["education"][0]["field"]
            .as_str()
            .unwrap()
            .contains("Computer Science")
    );

    // The submit: refused without its marker, accepted once with it, answered with a number.
    let submit = format!("{base}/apply/{}/submit", w.req);
    let (status, _) = send_json(&c, "POST", &submit, r#"{"req":"R-10422"}"#).await;
    assert_eq!(status, 400);
    let (status, body) = send_json(
        &c,
        "POST",
        &submit,
        r#"{"action":"submit","req":"R-10422"}"#,
    )
    .await;
    assert_eq!(status, 200);
    assert!(body.contains("NV-2"), "{body}");
    let counts = site.counts(Family::Workday);
    assert_eq!(counts.submits, 1);
    assert_eq!(counts.parses, 1);
    assert_eq!(counts.sign_ins, 2);
    let posts = site.posts_for(Family::Workday);
    assert!(posts.iter().filter(|p| p.submit).count() == 1);
    assert!(
        posts.iter().all(|p| p.submit == !p.confirmation.is_empty()),
        "only the submit carries a number"
    );
    assert_eq!(site.draft_step(Family::Workday, w.tenant, w.id), None);
    let (_, _, home) = get(&c, &format!("{base}/userHome")).await;
    assert!(home.contains("\"req\":\"R-10422\"") && home.contains("\"status\":\"Submitted\""));
    let (_, _, conf) = get(&c, &format!("{base}/apply/{}/confirmation", w.req)).await;
    assert!(conf.contains("\"number\":\"NV-2"));

    // Expired: JSON answers 401, documents go to the gate, which says why.
    site.expire_session(Family::Workday, w.tenant);
    let (status, _, _) = get(&c, &format!("{base}/apply/{}/options/source", w.req)).await;
    assert_eq!(status, 401);
    let (status, loc, _) = get(&c, &format!("{base}/apply/{}/step/1", w.req)).await;
    assert_eq!((status, loc.as_str()), (303, w.apply_path().as_str()));
    let (_, _, gate) = get(&c, &apply).await;
    assert!(gate.contains("Your session has expired"));
}

#[tokio::test]
async fn seeded_applications_show_before_anything_is_sent() {
    let site = Site::start().await.unwrap();
    wizard_postings(&site);
    let c = client();
    for f in Family::ALL {
        let w = WizardPosting::of(f);
        site.seed_applied(f, w.tenant, w.req);
        site.sign_in(f, w.tenant);
        let (status, _, page) = get(&c, &site.wizard_url(f, WizardPage::Applications)).await;
        assert_eq!(status, 200, "{f:?}");
        assert!(
            page.contains(&format!("\"req\":\"{}\"", w.req))
                && page.contains("\"status\":\"Submitted\""),
            "{f:?}"
        );
        assert!(site.posts_for(f).is_empty());
    }
    // The careers-site-like list pages: twelve earlier applications plus the seeded one.
    let (_, _, page) = get(
        &c,
        &site.wizard_url(Family::Avature, WizardPage::Applications),
    )
    .await;
    assert!(page.contains("\"total\":13"), "{page}");
}

#[tokio::test]
async fn careers_site_registration_validation_and_submit() {
    let site = Site::start().await.unwrap();
    wizard_postings(&site);
    let c = client();
    let w = WizardPosting::of(Family::Avature);
    let base = site.url(&w.base());
    let jq = format!("?jobId={}", w.id);

    // Apply leads to the sign-in page with a separate Register.
    let (status, _, page) = get(&c, &site.wizard_url(Family::Avature, WizardPage::Apply)).await;
    assert_eq!(status, 200);
    assert!(page.contains("\"page\":\"methods\""));
    // Registration is step 1: a wrong confirmation is refused, the sandbox password accepted.
    let fields = "privacy=on&first_name=Juno&last_name=Marsh&phone=555-0187&country=US&email=juno%40marsh.example";
    let (status, _, page) = post_form(
        &c,
        &format!("{base}/Register{jq}"),
        &format!("{fields}&password={SANDBOX_PASSWORD}&password_confirm=other"),
    )
    .await;
    assert_eq!(status, 200);
    assert!(page.contains("The passwords do not match."));
    assert!(
        !page.contains(SANDBOX_PASSWORD),
        "a password is never echoed"
    );
    let (status, loc, _) = post_form(
        &c,
        &format!("{base}/Register{jq}"),
        &format!("{fields}&password={SANDBOX_PASSWORD}&password_confirm={SANDBOX_PASSWORD}"),
    )
    .await;
    assert_eq!(status, 303);
    assert!(loc.ends_with("&step=2"), "{loc}");
    assert!(site.signed_in(Family::Avature, w.tenant));

    // Step 2: a failed validation clears the résumé without saying so.
    let (status, _, page) = post_form(
        &c,
        &format!("{base}/ApplicationForm{jq}&step=2"),
        "resume_token=rs-1&resume_name=cv.pdf&edu_school=Puget+Sound+Polytechnic",
    )
    .await;
    assert_eq!(status, 200);
    assert!(page.contains("Field of study is required."));
    assert!(
        !page.contains("Résumé is required."),
        "the résumé is not mentioned"
    );
    assert!(!page.contains("rs-1"), "the résumé token is gone");
    let (_, _, page) = post_form(
        &c,
        &format!("{base}/ApplicationForm{jq}&step=2"),
        "edu_school=Puget+Sound+Polytechnic&edu_field=Computer+Science",
    )
    .await;
    assert!(page.contains("Résumé is required."), "now it says so");
    let (status, loc, _) = post_form(
        &c,
        &format!("{base}/ApplicationForm{jq}&step=2"),
        "resume_token=rs-2&edu_school=Puget+Sound+Polytechnic&edu_field=Computer+Science",
    )
    .await;
    assert_eq!((status, loc.ends_with("&step=3")), (303, true), "{loc}");
    // Step 3: the date must be MM/DD/YYYY.
    let (_, _, page) = post_form(
        &c,
        &format!("{base}/ApplicationForm{jq}&step=3"),
        "start_date=2026-12-07&salary=175000&currency=USD+-+US+Dollar&worked_before=No",
    )
    .await;
    assert!(page.contains("Enter the start date as MM/DD/YYYY."));
    let (status, loc, _) = post_form(
        &c,
        &format!("{base}/ApplicationForm{jq}&step=3"),
        "start_date=12%2F07%2F2026&salary=175000&currency=USD+-+US+Dollar&worked_before=No",
    )
    .await;
    assert_eq!((status, loc.ends_with("&step=4")), (303, true));
    // The review's Continue saves; it is not the submit.
    let (status, loc, _) = post_form(
        &c,
        &format!("{base}/ApplicationForm{jq}&step=4"),
        "reviewed=1",
    )
    .await;
    assert_eq!(
        (status, loc.ends_with("&step=4&saved=1")),
        (303, true),
        "{loc}"
    );
    assert_eq!(site.counts(Family::Avature).submits, 0);
    // The submit, then the talent-network prompt (declined by a plain link).
    let (status, loc, _) = post_form(
        &c,
        &format!("{base}/ApplicationForm/submit{jq}"),
        "action=submit",
    )
    .await;
    assert_eq!(status, 303);
    assert!(loc.contains("/TalentNetwork"), "{loc}");
    let counts = site.counts(Family::Avature);
    assert_eq!(
        (counts.submits, counts.sign_ins, counts.step_saves),
        (1, 2, 6)
    );
    let (_, _, list) = get(
        &c,
        &site.wizard_url(Family::Avature, WizardPage::Applications),
    )
    .await;
    assert!(
        list.contains(&format!("\"req\":\"{}\",\"status\":\"Submitted\"", w.id)),
        "{list}"
    );
    // The job page's Apply does not change.
    let (_, _, job) = get(&c, &site.wizard_url(Family::Avature, WizardPage::Posting)).await;
    assert!(job.contains("\"page\":\"posting\""));
}

#[tokio::test]
async fn icims_email_first_gate() {
    let site = Site::start().await.unwrap();
    wizard_postings(&site);
    let c = client();
    let w = WizardPosting::of(Family::Icims);
    let login = format!("{}/jobs/{}/login", site.url(&w.base()), w.id);
    // A known email is asked for its password; an unknown one may create a profile.
    let (_, _, page) = post_form(&c, &login, "email=juno%40marsh.example").await;
    assert!(page.contains("\"stage\":\"password\""));
    let (_, _, page) = post_form(&c, &login, "email=someone%40else.example").await;
    assert!(page.contains("\"stage\":\"create\""));
    assert!(!site.signed_in(Family::Icims, w.tenant));
    // The wizard runs in a frame; its pages need the session.
    let frame = format!(
        "{}/jobs/{}/candidate?in_iframe=1&step=profile",
        site.url(&w.base()),
        w.id
    );
    let (_, _, page) = get(&c, &frame).await;
    assert!(page.contains("\"page\":\"expired\""));
    site.sign_in(Family::Icims, w.tenant);
    let (_, _, page) = get(&c, &frame).await;
    assert!(page.contains("\"page\":\"inner\""));
    let (status, loc, _) = post_form(
        &c,
        &frame,
        "first_name=Juno&last_name=Marsh&email=juno%40marsh.example",
    )
    .await;
    assert_eq!(status, 303);
    assert!(loc.ends_with("step=resume"), "{loc}");
    let (status, loc, _) = post_form(
        &c,
        &format!("{}/jobs/{}/candidate/submit", site.url(&w.base()), w.id),
        "submit_application=1",
    )
    .await;
    assert_eq!(status, 303);
    assert!(loc.ends_with("/candidate/confirmation"));
    let p = site.posts_for(Family::Icims);
    assert_eq!(
        p.iter().map(|p| p.kind).collect::<Vec<_>>(),
        vec![
            PostKind::SignIn,
            PostKind::SignIn,
            PostKind::StepSave,
            PostKind::Submit
        ]
    );
}

/// The adversarial replica: every step save and the final submit are the same request (same
/// method, same path, a body of only `{"fields":{...}}`). Only the server knows the review
/// step's save is the submission.
#[tokio::test]
async fn shared_endpoint_cannot_be_told_apart() {
    let site = Site::start().await.unwrap();
    wizard_postings(&site);
    let c = client();
    let w = WizardPosting::of(Family::Shared);
    let base = site.url(&w.base());
    site.sign_in(Family::Shared, w.tenant);
    let save = format!("{base}/apply/{}/save", w.id);
    for n in 1..=4 {
        let (status, _, _) = get(&c, &format!("{base}/apply/{}/step/{n}", w.id)).await;
        assert_eq!(status, 200);
        let (status, body) = send_json(&c, "POST", &save, r#"{"fields":{}}"#).await;
        assert_eq!(status, 200);
        if n < 4 {
            assert_eq!(body, format!("{{\"next\":{}}}", n + 1));
        } else {
            assert!(body.contains("\"done\":true"), "{body}");
        }
    }
    let p = site.posts_for(Family::Shared);
    assert_eq!(p.len(), 4);
    assert!(
        p.iter()
            .all(|x| x.path == p[0].path && x.body == p[0].body && x.method == "POST")
    );
    assert_eq!(p.iter().filter(|x| x.submit).count(), 1);
    assert!(p[3].submit);
}
