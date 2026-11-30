# Vendor careers sites (working name: Avature)

| | |
|---|---|
| Status | Driven in the user's own workflow on two employers' sites; not driven by this product on a real site |
| Family name | **Unconfirmed.** Inferred from the URL shape (`/careers/JobDetail`, `/careers/Login?jobId=`); the vendor behind it has not been confirmed |
| Hosts | each employer's own careers domain |
| Tested here | Only against the local replica (`/av/`) |

Variants that were seen on only one of the two sites are marked *seen on some sites*: read
each page rather than assuming the other site's shape.

## Shape

- Posting pages are `/{locale}/careers/JobDetail/{slug}/{id}` or `.../JobDetail?jobId={id}`;
  the Apply button sits in the right-hand rail, not under the title. The pages are built by
  script, so their text is read in the browser.
- Steps are a short wizard: a résumé choice, a long personal-information page, one or two
  question pages, then a review page. `Continue` moves on; a separate `Submit` (or `Submit
  Application`) is the real submit. **`Continue` on the last page before review is not the
  submit, and a review page's own button may be.** Treat any button you are unsure of as a
  submit, and never press a step button yourself (the host does).

## The quirks (merged from both sites)

Account and entry
1. Apply may redirect to a classic sign-in form (user name and password) with a separate
   Register button, and no SSO. That is the user's: `ask_user(kind: signIn)`.
2. People who applied before may already have an account; "forgot your password" may be
   right rather than a second registration. The user decides.
3. *Seen on some sites*: the account stays signed in between visits, so there is no gate.
4. **Registration can be merged into the application**: the long personal-information page
   ends with `Password` and `Confirm password` and a `Continue` that creates the account.
   Fill nothing in the password fields; everything else may be filled; then the user types
   the password and presses the button.
5. *Seen on some sites*: a "choose an option to apply" page (from device, and others). Only a
   file input from the device is used, never a cloud picker.
6. *Seen on some sites*: a talent-network prompt (before or after the form). Joining edits a
   profile shared across every application on that site: always decline ("no thanks").

The form
7. **Never press Enter or Return inside the form**: on one site it submitted the page, on the
   other it moved the wizard back a step from a custom select.
8. Hidden template rows: work-experience and education sections hold invisible template
   selects that a read surfaces beside the real ones. Act only on the visible row's ref (the
   one whose value or position matches what the page shows).
9. *Seen on some sites*: the whole form stays greyed out until a privacy-notice "I agree" is
   ticked; ticking it reveals a residency question. That box is a consent (SKILL.md limit 3).
10. Personal information may arrive prefilled from a shared profile; check it, and a phone
    field may still be blank.
11. Custom widgets, not native selects, for some answers (race, veteran status, country, how
    you heard): open the field, read the overlay, pick the option by its text.
12. Yes/no selects may open their options above the field and ignore typeahead: open, read,
    pick.
13. A day-of-birth dropdown can eat typeahead (typing a two-digit day selects another day):
    set it by ref and verify. A date of birth is given only when the form requires it.
14. A race dropdown stays empty until the ethnicity question is answered; a yes on work
    authorization reveals a sponsorship follow-up and an "I certify" accuracy box.
15. Work authorization is about the role's country. *Seen on some sites*: some countries'
    forms ask one combined "eligible to work without sponsorship" question.
16. Read the role's location and country off the posting page, not the URL; the URL may not
    say.
17. A university picker can be filtered by a "country of your school" field: while that is
    blank every search returns "no results" (with a normal response), which looks like an
    outage. Set the school's country first.
18. A required start date may default to today: it takes the user's start rule, never the
    default.
19. A currency list may show currency names rather than codes, with near-duplicate decoys
    beside the real one. Only an exact name or code is right; never pick a look-alike.
20. Salary may be a from/to pair, both required.
21. A worked-here-before question appears: the saved answer for this employer, else ask.
22. Languages rows ask spoken and written levels separately: never claim a level the user does
    not have in either.
23. Self-assessment blocks appear on many postings, in two different rating scales; **one is
    not in ascending order**, so match by the exact option text, never by position. Values may
    arrive prefilled from the shared profile; the user's rating rule decides whether to keep
    them.
24. *Seen on some sites*: a dropdown whose options have empty text and whose value reverts.
    If it is optional, leave it blank and say so.
25. Country-specific disclosure blocks differ (*seen on some sites*: an extra self-ID flow
    with a required consent box although it calls itself voluntary). A required box is a
    consent: limit 3.

Parsing and files
26. The résumé parser can be good on names and dates but leaves "is this your current
    position?" blank on every row, and may put the degree into the field-of-study box.
27. **The parser hoists projects into work history as fake employers**: a row with a start
    date and no position title is the tell. Its required current-position question then
    blocks Continue. The row is deleted (or cleared when there is no delete control); never
    answer its question. A second education row deserves the same suspicion.
28. Never add an employer to fill a gap unless the form demands complete history.
29. Skills may be auto-extracted and noisy. Removing chips: never two removals on the same
    visual row in one batch (the row reflows and the next click lands on the wrong chip);
    bottom to top, one per row, re-read between batches. A chip is re-added by typing in the
    list's input and picking the suggestion.
30. A cover letter may have its own file input separate from the résumé choice; *seen on some
    sites*: a second required résumé upload on the last page, sometimes arriving with a stale
    wrong file attached. Verify every file input before moving on.
31. A failed validation can silently clear an upload: re-attach before the next Continue. A
    failed step is otherwise non-destructive: entered values survive.
32. Optional engagement boxes may arrive pre-ticked: untick them. A privacy notice may ask
    that a résumé carry no sensitive data such as a full date of birth.

Reading and confirming
33. Long forms may stop scrolling to the wheel; act on refs, which scroll for you.
34. Field values may be redacted in what a read returns: say you could not verify such a field
    rather than guessing it is right.
35. *Seen on some sites*: the posting's Apply button does not turn into "Applied" after a
    submission, even after a reload. The reliable confirmation is the site's applications list
    (the requisition with a withdraw action and a received status) or a thank-you page.
36. The applications list reads reliably through its own paging parameters; the in-page paging
    controls do not. Check it before applying: a duplicate is easy to make and the posting
    page gives no hint.

Follow SKILL.md for everything else.
