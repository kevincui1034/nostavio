# Workable

| | |
|---|---|
| Status | Expected shape only. **Untested**: never driven in the user's workflow or by this product |
| Hosts | `apply.workable.com/<account>/j/<shortcode>` |
| Tested here | Nothing (no replica) |

Everything below is the expected shape, not fact. Read each page.

## Expected
- One page (sometimes split into a short wizard), no account required.
- A résumé upload that may autofill name, email and phone; re-read and verify after it.
- Custom questions as text, yes/no, single and multiple choice; a file question may ask for
  a document other than the résumé (ask if there is none on file).
- The final button submits. Never press it.

## Check
- Optional opt-ins stay unticked; a required privacy acknowledgement is a consent (limit 3).
- Confirmation: the site's own success message or URL change.

Follow SKILL.md for everything else.
