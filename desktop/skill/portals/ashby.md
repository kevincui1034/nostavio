# Ashby

| | |
|---|---|
| Status | Expected shape only; untested here |
| Tested here | Nothing beyond the generic replica |

Host: `jobs.ashbyhq.com/<employer>/...`, sometimes embedded in the employer's site.

Untested: not driven in this product. Treat everything below as expected shape, not fact.

## Expected
- Single-page form, no account.
- Resume upload (drag-and-drop or button) that may parse and autofill fields. Re-read and re-verify after upload.
- Custom questions, often free text; yes/no may be button toggles (use `click` on the ref).
- An optional EEO / demographic section may appear.

## Check
- Did the parser overwrite host-filled values?
- Are toggles and selects actually set after `click` (re-read)?
- Any CAPTCHA at submit: `ask_user(kind: captcha)`.
- Confirmation: the site's own success message or URL change only.

Follow SKILL.md for everything else.
