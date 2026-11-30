# Lever

| | |
|---|---|
| Status | Expected shape (Lever's public form); not driven in the user's workflow |
| Tested here | Against the local replica (`lever`) only |

Hosts: `jobs.lever.co/<employer>/<id>/apply` (or `jobs.eu.lever.co`), sometimes linked from the employer's careers page.

Untested here: this section is written from Lever's public form shape, not from runs in this product. Read the page; do not assume a field exists because it is listed below.

## Shape
- Single page. No account, no sign-in.
- Top: "Resume/CV" attach button, then full name (one field, not first/last), email, phone, current company, sometimes current location.
- Links block: LinkedIn, GitHub, portfolio, other website. Optional unless marked required.
- Custom question cards in the middle: work authorization, sponsorship, location choice for multi-location postings, salary, start date, free text, yes/no, multiple choice.
- "Additional information" textarea near the end.
- Optional EEO survey section at the end.
- Submit button at the bottom ("Submit application"). Never click it.

## Quirks
- **Resume upload triggers a parser** that autofills name, email, phone and current company, and can overwrite values the host already set. After `file_upload(ref, "resume")`, `page_read` again and re-verify every top field; fix any overwritten value from `answer_lookup`.
- **Full name is one field.** Look it up under the form's own label.
- **Current company** is filled by the parser from the resume. Verify it against `answer_lookup`; if no saved answer, ask rather than trust the parser.
- **Location fields may be autocomplete.** After `field_set`, re-read; pick the exact matching suggestion with `click`. If none matches, ask.
- **Multi-location postings** may ask which location you are applying for. That is the user's choice: saved answer or ask.
- **Cover letter:** many boards have no cover-letter file input. Use `file_upload(ref, "coverLetter")` only if a slot exists. Do not paste a letter into a textarea.

## Additional information
"Add a cover letter or anything else you want to share." Leave it empty unless `answer_lookup` returns a saved answer for that label. Never write something for it.

## EEO survey
Usually a section headed as voluntary U.S. EEO information: gender, race/ethnicity, veteran status, sometimes disability. Options typically include "Decline to self-identify". Follow SKILL.md answer modes: saved answer; else decline only if the saved preference says so; else ask. Some boards also ask optional pronouns: saved answer or leave empty.

## CAPTCHA
A CAPTCHA challenge may appear at submit time. `ask_user(kind: captcha)` and stop.

## Consents
Some boards (EU especially) show a privacy-policy acknowledgement (limit 3) and an optional "contact me about future opportunities" box. The optional one stays unticked.

## Confirmation
Success is an "application submitted" / "thanks for applying" page, usually with the URL changing to a thanks route. Field errors shown inline mean it did not go through: fix and report.

Untested here: parser overwrite behaviour, the EU host variant, and when the submit-time CAPTCHA appears.
