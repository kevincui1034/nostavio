# Oracle Recruiting

| | |
|---|---|
| Status | Expected shape only. **Untested**: seen but never driven in the user's workflow; never driven by this product |
| Hosts | `<pod>.fa.<region>.oraclecloud.com/hcmUI/CandidateExperience/<lang>/sites/<site>/job/<id>` |
| Tested here | Nothing (no replica) |

Everything below is the expected shape, not fact. Read each page.

## Expected
- Sign-in by email with a one-time code sent to the applicant: that code is the user's
  (`ask_user(kind: signIn)`); never read or fetch it.
- A multi-step flow: contact information, experience and education (often from a résumé
  parse), supporting documents, questions, disclosures, and an e-signature or review step
  before the submit.
- `Next` moves on; the final step's submit is the real submit. Never press either.

## Check
- Parsed experience and education rows against the user's real ones; report invented rows.
- An e-signature that types the user's name is a certification: treat it as a consent
  (SKILL.md limit 3).

Follow SKILL.md for everything else.
