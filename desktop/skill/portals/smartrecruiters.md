# SmartRecruiters

| | |
|---|---|
| Status | Expected shape only. **Untested**: never driven in the user's workflow or by this product |
| Hosts | `jobs.smartrecruiters.com/<company>/<id>-<slug>` |
| Tested here | Nothing (no replica) |

Everything below is the expected shape, not fact. Read each page.

## Expected
- Usually one page, no account required; some employers add a short second page of
  screening questions.
- A résumé upload that parses into the experience and education sections; verify them.
- Optional sign-in buttons for other services (SSO): never press them.
- The final button submits. Never press it.

## Check
- Parsed rows against the user's real jobs; report invented rows.
- Optional opt-ins (follow the company, job alerts) stay unticked.
- Confirmation: the site's own success message.

Follow SKILL.md for everything else.
