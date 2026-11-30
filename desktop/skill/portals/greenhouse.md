# Greenhouse

| | |
|---|---|
| Status | Expected shape (Greenhouse's public form); not driven in the user's workflow |
| Tested here | Against the local replicas (`greenhouse-classic`, `greenhouse-react`) only |

Hosts: `boards.greenhouse.io`, `job-boards.greenhouse.io`, or a Greenhouse form embedded in the employer's own careers page. Usually the fastest portal.

Untested here: this section is written from Greenhouse's public form shape, not from runs in this product. Read the page; do not assume a field exists because it is listed below.

## Shape
- Single long page. No account, no sign-in.
- Top: first name, last name, email, phone (often with a country-code picker), location.
- Resume and cover-letter inputs near the top. Each may offer Attach, cloud pickers (Dropbox, Google Drive) and "Enter manually" (a paste box). Use `file_upload` on the attach input only. Never use the cloud pickers (they need a sign-in) or paste text into "Enter manually".
- Optional education block on some boards: school, degree, discipline, dates, each usually a typeahead.
- Custom questions in the middle: LinkedIn and website URLs, work authorization, sponsorship, relocation, salary, start date, "how did you hear", free-text essays. Text, textarea, single select, multi-select checkboxes, and yes/no selects all appear.
- EEO / demographic block at the end, marked voluntary.
- Consent or data-privacy acknowledgement near the end on some boards.
- Submit button at the bottom ("Submit application"). Never click it.

## Quirks
- **Location is an autocomplete.** Typing alone may not register; the value must be chosen from the suggestion list. After `field_set`, `page_read` again; if suggestions are listed, `click` the one that matches the saved answer exactly. If none match, ask.
- **Selects are often custom comboboxes, not native selects.** Set by exact option text, then verify. Options can be long and similar; match by exact text, never by position.
- **Answers can reveal follow-ups.** A yes on work authorization or a Hispanic/Latino answer may show new questions. Re-read the page after these.
- **Phone country code** may be a separate picker. Verify the full number after entry.
- **Education typeaheads** may not list the school. If no exact match, ask; do not pick "Other" without the user's answer.

## EEO block
Typically gender, Hispanic/Latino, race/ethnicity (may appear only after the Hispanic/Latino answer), veteran status, and a disability self-identification section. Most options include "Decline to self-identify" or "I don't wish to answer". Follow SKILL.md answer modes: saved answer; else decline only if the saved preference says so; else ask. Newer boards may use multi-select checkboxes for demographics: tick only the options the saved answer names.

## CAPTCHA and verification
- Greenhouse uses an invisible reCAPTCHA. Normally nothing shows. If a challenge appears (image grid, checkbox, "verify you are human"), `ask_user(kind: captcha)` and stop.
- Some boards send a security code to the applicant's email at submit time. That is a verification step: `ask_user(kind: signIn)` and wait. Never read or fetch the code yourself.

## Consents
A data-privacy acknowledgement needed to continue is a consent (limit 3). An optional "consider me for future roles" or "keep my data" box stays unticked.

## Confirmation
Success is a "thank you for applying" / "application submitted" page or message, often with a URL change to a confirmation route. Inline red "This field is required" errors mean it did not go through: fix and report.

Untested here: the email security-code step, the embedded-form case, and the multi-select demographics variant.
