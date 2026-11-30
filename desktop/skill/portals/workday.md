# Workday

| | |
|---|---|
| Status | Driven in the user's own workflow (two tenants, end to end); not driven by this product on a real site |
| Hosts | `<tenant>.wd<N>.myworkdayjobs.com`, `wd<N>.myworkdaysite.com/recruiting/<tenant>/...` |
| Tested here | Only against the local replica (`/wd/`); every real tenant is untested here |

Each employer is its own tenant: its own account, its own steps, its own option names.

## How a run goes

The host drives the wizard: it reads each step, fills what it knows, and presses the step's
`Save and Continue` itself (or asks the user to). You are called only for the fields it could
not place on one step. Never press a step button yourself; never press Enter.

Expected steps (they vary by tenant, so read each page): account gate, then My Information,
My Experience (résumé upload and its parse), Application Questions (absent on some tenants),
Voluntary Disclosures (EEO, then a terms box at the bottom), Self Identify (a disability form
with a name and today's date), Review. Review's Submit is the real submit: the host and the
user handle it.

## The 16 quirks

1. **Every tenant is a separate account and site.** A sign-in on one tenant does nothing on
   another, and what one tenant asked says nothing about the next.
2. **The account gate comes first.** Signed out, the tenant shows Sign In / Create Account (and
   sometimes SSO buttons) before anything else. `ask_user(kind: signIn)` and stop; never press
   an SSO button, never create the account, never type a password.
3. **Apply offers three ways in** (autofill with résumé, apply manually, use the last
   application). The host chooses. Autofill parses most of the form well but never cleanly.
4. **Wait for the upload's own confirmation.** After a résumé upload the site shows an
   "uploaded" message after a few seconds; re-read the step before judging any parsed field.
5. **The parser appends a domain to a company name** (`Name | domain`). The real name is the
   one in the user's real jobs; report a mangled one rather than leaving it.
6. **The parser leaves later work-experience blocks blank** except the company name. Those
   rows are the user's real jobs; never fill one from guesswork.
7. **The parser lets a role description overflow** into the next section's heading text. Trim
   it to the description only, or report it.
8. **"How did you hear about us" is a nested picker**: open it, choose the category, then the
   leaf, then close it by clicking outside. Re-read to confirm the value took.
9. **Phone device type is not named the same on every tenant** (the mobile option may carry
   another word). Match by reading the options, never by assuming one exists.
10. **Address is required on some tenants and optional on others.** It is the postal address,
    never the city-level location.
11. **The LinkedIn field can reject a bare-domain URL** ("invalid URL"); it may want the full
    `https://www.` form. Use the saved value's full form; report a rejection.
12. **Checkboxes need a real click.** A value set without a click leaves "field and value
    required". Click the ref, then re-read.
13. **Some searchable pickers are dead** (field of study, skills): every search returns
    nothing, even for terms that exist, and keyboard moves do nothing. Try one search; if the
    field is optional leave it blank; never scroll a virtualized list of hundreds.
14. **The step button moves from page to page.** Act on refs only, never coordinates; a missed
    coordinate click silently does nothing.
15. **Going back is safe**: Back keeps every answer, the consent box included. The progress
    bar's step names are not links; use Back.
16. **Sessions go stale fast.** A picker that spins forever, or a required field that refuses a
    value, usually means the session expired, not a broken widget. Report it; the host reloads
    once and then asks the user to sign in again. Do not retry in a loop.

## Also expected

- Tenants differ more than they look alike: the number of steps, whether a questions step
  exists, whether websites or role descriptions are asked, whether screening, salary or
  citizenship questions appear at all.
- A cover letter may go into the same résumé uploader (it takes several files) when there is
  no slot of its own.
- Permit questions may offer `Not Applicable` beside yes and no: the saved answer decides.
- A posted pay band below the user's figure is not a reason to lower it: report it.
- Confirmation is the site's own: an "application submitted" page, or the requisition in the
  candidate home's applications list.

Follow SKILL.md for everything else.
