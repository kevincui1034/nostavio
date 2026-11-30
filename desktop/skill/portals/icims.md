# iCIMS

| | |
|---|---|
| Status | Expected shape only. **Untested**: never driven in the user's workflow or by this product on a real site |
| Hosts | `<company>.icims.com/jobs/<id>/...` |
| Tested here | Only against the local replica (`/ic/`) |

Everything below is the expected shape, not fact. Read each page.

## Expected
- An email-first gate: an email field and `Next`; a known email then asks for a password, an
  unknown one offers to create a profile. That is the user's: `ask_user(kind: signIn)`. Never
  type the email into the gate yourself.
- The application may run inside a frame. If `page_read` shows no fields, report it and ask.
- A multi-step wizard: contact information, résumé (upload and an aggressive parse that fills
  an experience list), screening questions, disclosures (with decline options), review.
- The parser needs correcting: employers with a trailing web address, invented rows, wrong
  titles. The host reconciles rows against the user's real jobs; report what it missed.
- `Next` moves on; the review step's submit is the real submit. Never press either.

## Check
- Required essays: a saved answer or the user, never a draft of your own.
- Optional opt-ins (job alerts, a talent community) stay unticked.
- Confirmation: the site's own "thank you" page or the requisition in its applications list.

Follow SKILL.md for everything else.
