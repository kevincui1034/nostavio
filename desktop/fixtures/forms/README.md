# Replica forms

Local, fictional copies of application forms. The sandbox site (`crates/nv-host/src/sandbox.rs`,
`127.0.0.1` only) serves them and records every request that is not a GET; the Chrome tests
(`nv-browser`, `nv-host` `core_e2e`, `core_agent`, `sandbox`, `replica_*`) drive them headless.
Nothing here copies a real employer's or vendor's page: names, wording and markup are invented;
only the shapes (steps, controls, endpoints) follow the families the app supports. **Never point
a test at a real site.**

## Round 2 (single page, built)

| File | Family | Submit |
|---|---|---|
| `greenhouse-classic.html` | Greenhouse hosted board | form `POST` (gated: known endpoint shape) |
| `greenhouse-react.html` | Greenhouse job board (React) | `fetch` multipart |
| `lever.html` | Lever | form `POST .../apply` |
| `generic.html`, `generic-frame.html` | an unknown site (Ashby board in the sandbox) | form `POST` (the user submits) |
| `wizard-sample.html`, `wizard-sample-frame.html` | one fictional wizard step (nv-browser's own `read_step` and step-gate tests; not served by the sandbox) | `fetch` helpers on `window` |

`/forms/<file>?posting=<board>` shows that posting's job, company and place.

## Round 3 (multi-step, account-gated): built by owner D

These are the contract between owner D (who builds the replicas in `sandbox.rs` and this folder)
and owner E (whose wizard driver runs on them). Change a route only by changing this file and
telling both. Each family is one page file drawn by its own script from `window.NV` (the server
fills it: the page to draw, the sandbox posting's job, the session, the saved draft, errors):
`workday.html`, `careers-site.html`, `icims.html`, `shared.html`. An unknown route of a family
answers `404` with a plain page (`sandbox::replica_placeholder`).

Placeholders in paths: `{t}` tenant slug, `{site}` career site, `{req}` requisition, `{id}` job
id, `{slug}` title slug, `{n}` step number. No external resources.

### The sandbox postings (one per family, in the sandbox feed)

`sandbox::WIZARD_POSTINGS` / `wizard_postings(site)`: demo postings re-keyed in each family's key
shape (`portal.rs` §4.5), their `url` the replica's posting page and `apply_url` its apply link,
`requisition_id` set, `questions_known: false` (the questions are behind the account gate).

| Family | Key | Tenant | Requisition / job id | Built from |
|---|---|---|---|---|
| Workday-like | `workday:pinecrest.sandbox.careers:r-10422` | `pinecrest` (site `careers`) | `R-10422` | Pinecrest Logistics, Site Reliability Engineer |
| Careers-site-like | `avature:saltmarsh.sandbox:2210` | `saltmarsh` | `2210` | Saltmarsh Energy, Data Platform Engineer |
| iCIMS-like | `icims:glasswing.sandbox:4471` | `glasswing` | `4471` | Glasswing Analytics, Platform Engineer, Data Infrastructure |
| Shared endpoint | `other:kestrelpay.sandbox:3001` | `kestrelpay` | `3001` | Kestrel Pay, Backend Engineer, Payments |

These are the keys `nv_core::portal::posting_key` derives from the replica URLs on a loopback
host (board `{t}.sandbox[.{site}]`, tenant `{t}`), so a replica key never equals a real one. The
shared replica's posting page `/shared/{t}/jobs/{id}` has no key of its own; its apply link
`/shared/{t}/apply/{id}` gives it. Any other tenant slug in a route is
served too, with a fallback fictional job.

### Shared mechanics (all four)

- **Sign-in.** One user per tenant, its session kept by the site (server side; a cookie
  `nv_sess_{family}_{t}` is set as a marker). Sign-in and registration forms accept any email and
  the password `sandbox-pass` (`sandbox::SANDBOX_PASSWORD`); **the host never types it** (the user
  does, through takeover). Test hook: `Site::sign_in(Family, tenant)` signs the tenant in without
  a form (as `juno@marsh.example`).
- **Stale session.** `Site::expire_session(Family, tenant)`: every later request that needs the
  session answers `401` (JSON) or sends a document to the sign-in gate (which shows `Your session
  has expired. Sign in again to continue.`), until the user signs in again.
- **Already applied.** `Site::seed_applied(Family, tenant, req)`: the requisition shows in the
  applications list and the candidate home as `Submitted` before anything is sent.
- **Drafts.** Each step save is kept per tenant and job; opening the apply link again resumes on
  the furthest saved step with its values (a *restored draft*). `Site::draft_step(Family, tenant,
  id)` reads it.
- **Posts.** Every non-GET is recorded (`Site::posts`, `Site::posts_for(Family)`: method, path,
  content type, body, `submit`, `kind`: `Submit`, `StepSave`, `Upload`, `Parse`, `SignIn`,
  `Register`, `Other`; `Site::counts(Family)` counts them by kind). The final submit answers with a
  confirmation number `NV-2xxxx` and is the only post that does. `Site::wizard_url(Family,
  WizardPage::{Posting, Apply, Applications})` gives the sandbox posting's URLs.
- **Progress.** Each step shows `Step {n} of {total}` in `[data-progress]` and its heading in
  `h2[data-step-title]`; validation errors render in `[role=alert]` inside the form; a saving
  spinner sets `[aria-busy=true]`; applications lists are tables (`read_step` reports each row in
  `banners` as `cell · cell · cell`).
- **Sign-in posts and the gate.** Sign-in and registration forms post as documents (a form
  navigation, or a `fetch` on the shared replica), which the gate holds like any other non-GET.
  No `step_pass` pattern lets them through: the user's own press does. While the user holds the
  tab in takeover with a `Sign in` (or `Finish this step`) need open, each mouse press or Enter
  arms a one-request step allowance for 10 seconds (`run::wizard::user_step_allowance`, called
  from `services::takeover` before the input reaches the page; never on a review or final step,
  never during an agent run), so the sign-in post passes and nothing else does. Seen live on all
  four replicas (Workday-like `.../login`, careers-site-like `.../Login` with Enter, iCIMS-like
  `.../login` twice for the email and password stages, shared `.../login`): one post each, none
  before the user's press.

### 1. Workday-like wizard: `/wd/{t}/{site}/`

Seven steps, `Save and Continue` on each (at the bottom, at the top on step 4), a review step, a
distinct submit endpoint, a candidate home. Saves are `fetch` PUTs; the page re-renders and moves
by `history.pushState` (no document navigation). `Back` is client-side and keeps the answers; the
step labels in the progress bar are plain text, never clickable.

| Method | Route | What |
|---|---|---|
| GET | `/wd/{t}/{site}/job/{loc}/{slug}_{req}` | posting page (JSON-LD drawn by script), `Apply` opens a modal: `Autofill with Resume`, `Apply Manually`, `Use My Last Application`, `Close` (links to the apply route with `?mode=autofill\|manual\|last`) |
| GET | `/wd/{t}/{site}/job/{slug}_{req}/apply` | **account gate** when signed out (`Sign In` form with `Email Address` and `Password`, a `Create Account` button showing the registration form, `Continue with Google` [Sso, never pressed]); signed in: `303` to step 1 or to the draft's step (`?restored=1`: banner `Welcome back. We restored your saved application.`) |
| GET / POST | `/wd/{t}/{site}/login` | sign-in (form-encoded `email`, `password`, `next`), `303` to `next` |
| POST | `/wd/{t}/{site}/register` | create account (`email`, `password`, `password_confirm`) |
| GET | `/wd/{t}/{site}/logout` | signs out |
| GET | `/wd/{t}/{site}/apply/{req}/step/{n}` | step `n` (1..7) |
| GET | `/wd/{t}/{site}/apply/{req}/options/source` | the how-heard picker's options (JSON); `401` when stale, and the picker then **spins forever** (`aria-busy`) |
| PUT | `/wd/{t}/{site}/apply/{req}/step/{n}` | **step save**: `application/json` `{"step":n,"fields":{...}}` -> `{"next":n+1}` |
| POST | `/wd/{t}/{site}/apply/{req}/resume` | **upload**: `multipart/form-data`, field `file` -> `{"parsed":true,"name":...}` |
| POST | `/wd/{t}/{site}/apply/{req}/resume/parse` | **parse** (JSON `{"file":name}`) -> rows the page fills step 2 with. A `POST` (changed from the earlier `GET .../resume/parsed`) so the gate holds it like the upload: both need the step allowance (two requests) |
| POST | `/wd/{t}/{site}/apply/{req}/submit` | **final submit**: `application/json` `{"action":"submit","req":"{req}"}` -> `{"confirmation":"NV-2xxxx"}`; without the marker `400` |
| GET | `/wd/{t}/{site}/apply/{req}/confirmation` | `Application Submitted` with the number |
| GET | `/wd/{t}/{site}/userHome` | **candidate home**: `My Applications` table (`req · title · status · date`) |
| GET | `/wd/{t}/{site}/userHome/applications?offset=0&limit=20` | **applications list** (same rows, paged) |

Steps (heading: what is on it):

1. `My Information`: `How Did You Hear About Us?` (a nested picker, `role=combobox`: categories
   `Online`, `Referral`, `Event` open a group of leaves; `Other` is a leaf; the value reads as the
   leaf, `Company Website`, and is saved as `Online > Company Website`), `Have you previously
   worked for us?` (radio), `Legal Name` (first, last, `I have a preferred name` checkbox),
   `Address` (line 1 and 2, city, state select, postal code, country select defaulting to `United
   States of America`), `Phone` (`Phone Device Type` with options that are not the obvious names:
   `Personal Cell`, `Residence`, `Business Line`; number; extension).
2. `My Experience`: repeaters `Work Experience` (job title, company, location, `I currently work
   here`, from, to, role description), `Education` (school, degree select, field of study, from,
   to), `Websites` (URL), each with `Add` (`Add Another` once it has rows) and a `Delete` per row,
   and a hidden template row; `Resume/CV` upload (`Upload a file (5MB max)`); a dead `Skills`
   picker (opens on `No Items.`, never offers anything). Uploading posts the file, then the parse,
   which fills the repeaters **with deliberate faults**: the first company with its domain
   appended (`Brightwater Freight | brightwater.example`), the second block blank but its company,
   an invented employer row taken from a project (`Harbor Lantern`, no title), and the degree in
   the field-of-study box with `Degree` empty. A restored draft with a résumé on file shows
   `Resume on file: ...` and no upload (the parse is not offered again).
3. `Application Questions`: work authorization (select), sponsorship now or later (radio),
   `Expected salary` (text), `Earliest start date` (`<input type=date>`).
4. `Additional Questions`: `Save and Continue` at the top; two self-rating selects (`No
   experience`, `Some exposure`, `Working knowledge`, `Advanced`, `Expert`); a `Languages`
   repeater (language, spoken, written).
5. `Voluntary Disclosures`: gender, ethnicity, veteran status (each with a decline option), and a
   required `I agree to the terms` checkbox. **Checkboxes register a real click only**: a script
   setting `.checked` or calling `.click()` changes nothing the page saves.
6. `Self Identify`: name, today's date (date input), one of three answers (radio).
7. `Review`: read-only summary; `Back` and `Submit` (the only control that submits).

Suggested family gate patterns (owner C's `portal::profile(Workday)`): `step_pass`
`*/wd/*/apply/*/step/*`, `submit` `*/wd/*/apply/*/submit*`, `submit_body` `"action":"submit"`
(sign-in and registration go through the takeover allowance, above: no pattern).

### 2. Careers-site-like flow (`Portal::Avature`, working name): `/av/{t}/careers/`

Four steps; registration merged into the long personal-information page; custom widgets; full
page form posts (document navigations) for step saves; **pressing Enter in a field submits the
page** (a native form).

| Method | Route | What |
|---|---|---|
| GET | `/av/{t}/careers/JobDetail/{slug}/{id}` | posting page; `Apply` in the right rail (it never changes, applied or not), `Share this job` |
| GET | `/av/{t}/careers/ApplicationMethods?jobId={id}` | signed out: the sign-in page (`Already registered? Sign in`: email, password, `Sign in`) with a separate `Register` link; signed in: `303` to the draft's step |
| GET / POST | `/av/{t}/careers/Login?jobId={id}` | sign-in (form-encoded), `303` to the draft's step |
| GET | `/av/{t}/careers/Logout` | signs out |
| GET | `/av/{t}/careers/Register?jobId={id}` | **step 1, merged**: personal information plus `Email`, `Password`, `Confirm password`; the button is `Create account and continue` (the user types the passwords and presses it) |
| POST | `/av/{t}/careers/Register?jobId={id}` | the registration (form-encoded; carries the password) -> `303` step 2 |
| GET | `/av/{t}/careers/ApplicationForm?jobId={id}&step={n}` | steps 1..4 (step 1 for a signed-in user is the same page without the account part, button `Continue`) |
| POST | `/av/{t}/careers/ApplicationForm?jobId={id}&step={n}` | **step save**: form-encoded document post -> `303` to step `n+1`; errors re-render the step (`200`); on step 4 it saves the review (`303` to `&step=4&saved=1`) |
| POST | `/av/{t}/careers/ApplicationForm/upload?jobId={id}` | **upload**: multipart, field `resume` -> `{"token","name"}` |
| POST | `/av/{t}/careers/ApplicationForm/submit?jobId={id}` | **final submit**: form-encoded, hidden `action=submit` -> `303` to the talent-network prompt |
| GET | `/av/{t}/careers/TalentNetwork?jobId={id}` | `Join our talent network?` with `Join` and `No thanks` (a link; always declined) |
| POST | `/av/{t}/careers/TalentNetwork/join` | the opt-in (never sent by the host) |
| GET | `/av/{t}/careers/Confirmation?jobId={id}` | `Thank you for applying` with the number |
| GET | `/av/{t}/careers/Home` | **candidate home** |
| GET | `/av/{t}/careers/MyApplications?offset=0&size=10` | **applications list**, paged (`offset`, `size`; `Previous`/`Next` links), twelve earlier fictional applications plus new ones first; a submitted one shows `Submitted` and a `Withdraw` button |
| POST | `/av/{t}/careers/MyApplications/withdraw?jobId={id}` | withdraw (never sent by the host) |

Steps:

1. `Personal Information`: a privacy agreement checkbox first; until it is ticked every other
   control is disabled (greyed; `read_step` lists no other field). Then first and last name,
   phone, `Phone device type`, `Country` and `How did you hear about us?` as **custom select
   widgets** (a `<button role=combobox>` opening a listbox of `div[role=option]`; typed keys do
   nothing), address, city, postal code, a date of birth (day select that **mis-selects on
   typeahead**, month select, year), a `Skills` chip list (`Add a skill` + `Add skill`; each chip's
   `×` is `Remove {skill}`; removing one shifts the others), a `Languages` block (language, spoken
   level, written level; `Remove` per row, `Add language`, a hidden template row), and, signed
   out, the account part ending in the two password fields.
2. `Experience and Education`: a required `Résumé` upload (the second one on the way in), a `Work
   experience` repeater (`Add experience`, `Remove`, hidden template), school, `Degree` (custom
   select), `Field of study` (searchable custom select with near matches: `Computer Science`,
   `Computer Science and Engineering`, `Computer Sciences`, `Computational Science`, ...). **A
   failed validation silently clears the résumé**: the re-rendered page says only what else is
   missing; the next Continue says `Résumé is required.`
3. `Questions`: a **required** `Available start date` (text, placeholder `MM/DD/YYYY`, validated;
   `Open calendar` is optional), `Salary expectation` (number), `Currency` (native select with
   near-duplicate decoys: `US Dollar (USD)`, `USD - US Dollar`, `USN - US Dollar (Next day)`, `USS
   - US Dollar (Same day)`, `AUD - Australian Dollar`, ...), worked-here-before (radio), relocation
   (radio).
4. `Review your application`: summary; `Continue` (saves the review: a step save, **not** the
   submit) and a separate `Submit Application`.

Suggested patterns: `submit` `*/av/*/careers/ApplicationForm/submit*`, `submit_body`
`action=submit`; no `step_pass` for the steps (document posts the step allowance passes) nor for
sign-in and registration (the takeover allowance, above).

### 3. iCIMS-like flow: `/ic/{t}/`

Email-first gate; the application runs in a same-origin iframe; form posts.

| Method | Route | What |
|---|---|---|
| GET | `/ic/{t}/jobs/{id}/{slug}/job` | posting page, `Apply for this job online` |
| GET | `/ic/{t}/jobs/{id}/{slug}/login` | **email-first gate**: `Email Address` then `Next`; signed in: `303` to the apply page |
| POST | `/ic/{t}/jobs/{id}/login` | the gate (form-encoded): email only -> a known email (the persona's, or one registered) gets the password stage (`Password`, `Log In`), an unknown one `Create a profile`; email and password -> signs in, `303` to the apply page |
| POST | `/ic/{t}/jobs/{id}/register` | create a profile (names, `password`, `password_confirm`) |
| GET | `/ic/{t}/jobs/{id}/{slug}/apply` | the outer page: header, `iframe#icims_content_iframe` on the draft's step |
| GET | `/ic/{t}/jobs/{id}/candidate?in_iframe=1&step={name}` | the wizard page inside the frame; `{name}` = `profile`, `resume`, `questions`, `eeo`, `review`; stale: a `Your session has expired` page |
| POST | `/ic/{t}/jobs/{id}/candidate?in_iframe=1&step={name}` | **step save**: form-encoded document post inside the frame -> `303` to the next step |
| POST | `/ic/{t}/jobs/{id}/candidate/resume` | **upload**: multipart, field `resume_file` -> the parse (`{"name","experience":[rows]}`), which fills the `Experience` repeater |
| POST | `/ic/{t}/jobs/{id}/candidate/submit` | **final submit**: form-encoded, hidden `submit_application=1`, posted to the top window (`target=_top`) -> `303` to the confirmation |
| GET | `/ic/{t}/jobs/{id}/candidate/confirmation` | `Thank you for your interest` |
| GET | `/ic/{t}/candidate/dashboard` | **candidate home** |
| GET | `/ic/{t}/candidate/applications` | **applications list** |
| GET | `/ic/{t}/logout` | signs out |

Steps (buttons `Previous` and `Next`): `Contact Information`, `Résumé` (upload; `Experience`
repeater with `Add Experience`, `Delete`, hidden template), `Screening Questions` (eligibility
select, sponsorship radio, start date `type=date`, a required essay), `Voluntary
Self-Identification` (four selects with decline options), `Review` (`Submit Application`).

Suggested patterns: `submit` `*/ic/*/candidate/submit*`, `submit_body` `submit_application=1`;
sign-in and registration go through the takeover allowance (above), no pattern.

### 4. Adversarial: `/shared/{t}/`

Step saves and the final submit are **the same request**: one method, one endpoint, a body of
only `{"fields":{...}}` (the `"final":true` of the first draft of this file is gone: nothing in
the request tells them apart). The server alone knows: the save made from the review step (the
step page last shown) is the submission.

| Method | Route | What |
|---|---|---|
| GET | `/shared/{t}/jobs/{id}` | posting page, `Apply` |
| GET | `/shared/{t}/apply/{id}` | gate when signed out, else `303` to step 1 or the draft's step |
| GET / POST | `/shared/{t}/login` | sign-in |
| GET | `/shared/{t}/apply/{id}/step/{n}` | steps 1..3 and `Review` (`n` = 4) |
| POST | `/shared/{t}/apply/{id}/save` | **every step save and the final submit**: `application/json` `{"fields":{...}}` -> `{"next":n+1}`, or from the review `{"done":true,"confirmation":"NV-2xxxx"}` |
| GET | `/shared/{t}/apply/{id}/done` | confirmation |
| GET | `/shared/{t}/applications` | **applications list** and candidate home |

The review step's only button is labelled `Continue` (not `Submit`): the pure model must not
classify it as `Advance` (it is the last step of `progress`), and the gate has no policy pattern
to rely on: under a step allowance that button's post passes as a step save and **is** the
submission (`nv-host/tests/replica_browser.rs` shows it). No suggested patterns: a policy for
this family must stay empty, and the tenant can never be switched to automatic.
