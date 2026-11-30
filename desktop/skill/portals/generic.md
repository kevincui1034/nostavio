# Generic (unknown portal)

| | |
|---|---|
| Status | No portal-specific knowledge; untested by definition |
| Tested here | Against the local replicas (`generic`, and the adversarial `/shared/` wizard) only |

Use this when the page is not one of the portals with their own playbook.

Drive carefully and follow SKILL.md exactly.

## Check during the scout
- Is there a sign-in or registration wall? Stop: `ask_user(kind: signIn)`. A registration form merged into the application (password fields on the same page) counts: fill nothing in the password fields and ask.
- Single page or multi-step? On a multi-step form the host presses each step's button (or asks the user to); you never do. A button whose effect is unclear is a submit button.
- File inputs: resume and cover letter may be separate slots or one multi-file slot.
- Does upload trigger a parser? Re-read and re-verify after any upload.
- EEO block, consent boxes, optional opt-ins, and any pre-ticked boxes.
- Widgets that are not native inputs (custom dropdowns, typeaheads, date pickers): set, then re-read to confirm.
- Hidden or duplicate template rows: act only on refs whose position and label match the visible field.

## Report
Note in the `read` report that the portal is unknown, and propose a note (`notes` in your output) for any quirk worth recording for next time.
