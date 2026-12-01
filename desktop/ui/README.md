# Nostavio window UI

The window's interface: Vite + React 19 + TypeScript (strict) + CSS Modules. It runs inside the
Tauri window (`desktop/crates/nv-shell`, binary `nostavio`) and, for design work, in any browser
on a mock host. The design spec is `plans/nostavio-window-design.md` (its section 16 rules are
repeated at the end of this file).

## Run

```sh
cd desktop/ui
npm install            # .npmrc sets legacy-peer-deps (npm 10 trips over a peer set otherwise)
npm run dev            # http://localhost:1420 (strict port), the browser demo: /?demo (Home), /?demo#/deck
npm run typecheck      # tsc --noEmit
npm run lint           # ESLint (typescript-eslint, react-hooks incl. the compiler rules)
npm test               # vitest (src/**/*.test.ts)
npm run build          # dist/, which the Tauri binary embeds
npm run gen            # regenerate src/host/gen/ and src/host/fixtures/demo.json from Rust
```

`npm run gen` runs `cargo run -p nv-proto --features ts --bin gen-ts`; cargo must be on PATH
(`export PATH="$HOME/.cargo/bin:$PATH"` in Git Bash). Never edit `src/host/gen/` by hand.

A plain browser always uses the mock. The Tauri window uses the Rust bridge, or the mock with
`nostavio --demo`. How to build and run the window (demo, sandbox, for real), drive it live and
take screenshots is in `desktop/README.md`.

Hot reload inside the window: keep `npm run dev` running and
`cargo run -p nv-shell --no-default-features -- --demo` (without the default `custom-protocol`
feature the window loads `http://localhost:1420`).

## Mock state flags

Query string (`?demo&state=sandbox&needs=budget,consent#/deck`) or, in the window,
`nostavio --demo --state sandbox --needs budget,consent`. The list lives in `src/host/mock.ts`
(`MOCK_FLAGS`); the dossier's in `src/host/mock-dossier.ts`.

| Flag | Values | What it does |
|---|---|---|
| `state` | `empty` | no applications: the first-run deck (launch pad centred) |
| | `first-run` | no résumé, Claude signed out (no sign-in method), empty bank: boarding |
| | `sandbox` | the chip reads `THIS PC · SANDBOX` |
| | `remote` | attached to "Studio PC" (the host's paired-device refusals: `ON THAT PC ONLY`) |
| | `connecting`, `reconnecting`, `offline` | the connection states (calls fail while down) |
| `needs` | `question,options,approve-version,approve-submit,captcha,sign-in,submit-yourself,system-dialog,budget,consent,step-help,uncertain` | those needs open on Fernway (`#/deck/a/app-fernway`), newest last |
| | `consent-required` | (with the others) a required consent (`REQUIRED`); `budget` also pushes Fernway past the budget |
| | `question-suggest`, `options-suggest` | round 7: a question asked directly with the app's suggestion pre-filled (`When could you start?`, `Two weeks after an offer`) · a choice with the suggested option marked `SUGGESTED` (the Workday-like disability box, `I do not want to answer`); both show `Remember this · FOR EVERY APPLICATION` |
| `foryou` | `review`, `wizard`, `auto` (comma list) | round 7: Fernway waits for approval with three answers Automatic mode chose: `ANSWERED FOR YOU · 3` on `Ready to send`, each with its rule in plain words and `Change` (the other options, or a box) · `wizard`: the same on a multi-step site, where a change is refused with the host's sentence · `auto`: Answers is Automatic, so Settings › Applying shows `ANSWERED FOR YOU` (`#/settings/applying`; its topic table in Advanced) |
| `live` | (present) | queued and working applications move on every 4 s |
| `batch` | (present) | submission is Batch; three applications wait to be sent |
| | `fail` | the same, and `batch.approve` fails (the manifest's `COULD NOT APPROVE`) |
| `apps` | a number | that many extra fictional applications across every status (deck density: 40, 120) |
| `roles` | a number | extra matched roles beyond the fixture's 16 (`roles=204` → `1–30 OF 212`; some `CLEARANCE`) |
| `feed` | `loading`, `empty`, `failed`, `slow` | `roles.list` never answers / has no roles / fails; `slow`: `roles.refresh` takes 8 s |
| `load` | `failed` | `roles.list` and `bank.get` fail |
| `drop` | ms (default 1500) | loads, then the connection drops to reconnecting and stays (views keep their data) |
| `resume` | `diff`, `added`, `stale`, `short`, `unlock` (comma list) | on Fernway: a gap-filled version (bold moved, a bullet written for the posting) · `All posting keywords` with four keywords added · the version stale · the version ran out of confirmed material (`SHORT OF MATERIAL · ADD OR CONFIRM BULLETS IN THE BANK`) · `unlock` (round 5, with `short`): four held bullets name unconfirmed skills (`CONFIRM n SKILLS TO UNLOCK 4 BULLETS`) |
| `answers` | `full` | Fernway's form filled in every section, a low-confidence answer, consents, an open question |
| `log` | `empty` | Halden's log is empty (`NOTHING LOGGED YET`) |
| `proof` | `noid` | Saltmarsh's site gave no confirmation number (`NO ID GIVEN`) |
| `fail` | `needs` | answering, approving, reconciling, stopping, retrying and (round 7) changing an answer in the submit review fail: the card shakes, one mono line |
| `terms` | `empty`, `ended` | no sessions; every session ended (the first recorded `EXIT 0`, the rest plain `ENDED`) |
| | `rich`, `failed` | the first screen has colour, a table, wide characters; `term.attach` fails (`Try again`) |
| `takeover` | `inuse`, `lost`, `failed` | held by Juno's iPhone; the connection drops; Chrome down |
| | `notab`, `closed`, `blip` | no tab open; the host closes the tab 3 s in; the connection drops 2 s in and returns With `notab` every application has no tab: on an open sign-in, CAPTCHA or page dialog (`needs=sign-in`, open `?demo&takeover=notab&needs=sign-in#/takeover/app-fernway`) `NO TAB OPEN` offers `Open the page again` (`OPENING THE PAGE AGAIN`, then control is taken when the sign-in is asked again), and the main window's card, told of the refusal, offers it too |
| `pair` | `code`, `request`, `expired` | a live pairing code; a device asks at once; the first code already expired |
| `hosts` | `popover`, `connect`, `waiting`, `revoked` | the switcher opens on the list, the form, `WAITING FOR THAT PC`; Studio PC revoked this device (the chip reads `STUDIO PC · REVOKED`) |
| | `declined`, `expired`, `unreachable` | pairing with another PC fails that way (a wrong code always fails; `48213907` pairs with Workshop PC; `Cancel` while waiting abandons it) |
| `devices` | `many`, `none` | a fresh, an older, a Mac (`MAC`) and a revoked device; no paired devices |
| `tailscale` | `none`, `down` | `pair.start` fails (`TAILSCALE NOT FOUND`); no Tailscale address yet |
| `settings` | `fail` | `settings.set` and `website.set_token` fail: the old value comes back with the reason (open a page: `#/settings/looking`) |
| `budget` | `none` | no usage budget (the usage gauge is a plain numeral) |
| `platform` | `windows`, `macos`, `linux` | the macOS port, a plain browser only (the window says its own system): the bars laid out as in the window on that system. `windows`, `linux`: the three drawn window controls at the right (inert in a browser). `macos`: no drawn controls, the bars start after `--traffic-lights-inset` (78px) where the system's traffic lights would be; the terminal's Cmd+C (with a selection) and Cmd+V; `⌘ F` in Settings |
| `bank` | a sheet name | the Bank's first sheet |
| `boarding` | `tools`, `work`, `want`, `go` (round 5; the round 4 values still work: `claude`, `signin`, `chrome` → TOOLS, `resume`, `check` → YOUR WORK, `next`, `where` → WHAT YOU WANT, `terms` → GO) | a first run where every step before that one is done; open `#/boarding` |
| `longfail` | `import`, `repo`, `sync`, `template`, `chrome` (comma list) | those long calls fail after their wait, with a reason |
| `slow` | (present) | the long calls take 90 s (`READING 12s`, `SCANNING 4s`, `REBUILDING 40s` can be seen) |
| **Round 3** | | declared by the foundation; the owner in brackets implements the behaviour |
| `jobs` | a number | that many jobs in the catalog, from a seeded generator beyond the fixture's 45 (F) |
| `jobsfeed` | `loading`, `empty`, `failed`, `indexing` | `jobs.search` never answers / finds nothing / fails; `INDEXING n OF m` (F) |
| `icons` | `none`, `slow` | no company has an icon; `companies.icons` takes 2 s (F) |
| `ruledout` | (present) | more jobs fail a hard rule (F) |
| `boards` | `failing`, `empty` | a board's sweep fails; no boards (G) |
| `notes` | `proposed`, `none` | several proposed portal notes; none (G) |
| `sessions` | `signedout`, `stale` | every company site signed out; one went stale (G) |
| `outcome` | `waiting`, `interviewing`, `offer`, `rejected`, `noReply`, `withdrawn` | that outcome on Saltmarsh (G) |
| `noreply` | (present) | Saltmarsh's no-reply suggestion is due (G) |
| `wizard` | `3of7` | Fernway runs a multi-step portal on step 3 of 7 (G) |
| **Round 4** | | window A (`src/host/mock-r4a.ts`) |
| `skills` | `many` | eighteen proposed skills, so first run's CHECK block scrolls (with `boarding=check`) |
| **Round 4** | | window B (`src/host/mock-r4b.ts`) |
| `bankfail` | (present) | bank edits (`bank.update`, confirm and dismiss skills, confirm and remove bullets) fail after 0.6 s; what showed at once goes back, `NOT SAVED` and the reason |
| `oldanswers` | (present) | old one-line pay, start, how-you-heard and self-rating answers with no rule: FORMS shows `Use it` / `Dismiss` |
| `looking` | `ten`, `nolevels` (comma list) | ten roles and ten places; no level chosen (`NONE CHOSEN · WORKED OUT FROM YOUR EXPERIENCE`) |
| `repos` | `r4` | also a repository attached to Harbor Map (`ADDED TO HARBOR MAP`) and a folder without history (`NO HISTORY · FILES ONLY`) |
| **Round 4 correction** | | `src/host/mock-r4fix.ts` |
| `ranking` | `hold` | the host is re-ranking (`RANKING 18 OF 45` on the Jobs rail, `RANKING` beside `UPDATED …` on the launch pad) and never finishes |
| **Round 5** | | import: `src/host/mock-import.ts` (E) |
| `importread` | `fail`, `poor`, `slow`, `many` (comma list) | every `import.read` fails with the reader's reason · the résumé reads with score 38 and four unplaced lines, with a fallback on the selected automation agent · reads take 8 s · the résumé holds 200 more jobs and 200 more skills (a review of about 400 rows) |
| `projects` | a number | `Find my projects` finds that many fictional projects (`30`, `200`: the windowed checklist) |
| `github` | `limited`, `none`, `nogh` | `import.github` is rate limited · the user has no public repositories · the PC's `gh` is not signed in (private repositories refused; the switch is then no longer offered) |
| | | rules and AI use: `src/host/mock-rules.ts` (E) |
| `rules` | `fail` | `rules.set`, `rules.reset` and `rules.import` fail (the old rules stay) |
| `aiuse` | `quiet` | no AI calls today (`0 AI CALLS TODAY · RULES DID THE REST`) |
| `automation` | `codex`, `blocked` | `codex` makes Codex the default for capable uses, with form fields on Claude Code when detected · `blocked` shows a signed-out Codex problem under Written answers |
| `check` | `fail`, `slow`, `stale` | In Settings → Agents, Codex's simulated confinement check runs 13 steps at about 400 ms each. `fail` fails the planted-instruction step and records nothing. `slow` uses two seconds per step. `stale` starts with a pass from an older version. Flags can be combined with commas. Use `state=remote` for the read-only control. |
| | | chat: `src/host/mock-chat.ts` (G) |
| `chat` | `empty`, `fail`, `locked`, `slow`, `missing`, `long`, `agentgone`, `hidden`, `links` (comma list) | no chats · every turn fails · the Tidewatch chat is open in a terminal · text streams at a quarter of the speed · the Tidewatch chat's folder is gone (a send is refused: `FOLDER NOT FOUND`) · the Tidewatch chat holds 100 turns (400 items) · the Tidewatch chat runs on Gemini CLI, which is no longer detected (read-only, `Switch agent…`) · security round: Ledgerline's waiting card hides a right-to-left override, a zero-width space and joiner (`⟨U+202E⟩`, `HIDDEN CHARACTERS SHOWN AS ⟨U+…⟩`; `#/chat/chat-ledgerline`) · the Tidewatch chat ends with links whose words name other sites (`This link goes to …`, `Open it`, `Cancel`; `#/chat/chat-tidewatch`) |
| `agents` | `none`, `one`, any of `claude`, `codex`, `opencode`, `gemini`, `signedout` (comma list) | which agent CLIs are detected (default: all four) · `none`: no agent (the picker says what to install) · `one`: Claude Code only · a list: those only · `signedout`: Codex CLI is signed out |
| **Installing an agent** | | `Install Claude Code` and its sign-in (`src/host/mock-setup.ts`). Open `?demo&boarding=claude#/boarding` (first run, no agent found); `?demo&agents=none&boarding=claude#/settings/agents`; or `New chat` on `?demo&agents=none&boarding=claude#/chat` |
| `install` | (absent) | the button shows what it will run first (`RUNS ANTHROPIC'S OFFICIAL INSTALLER`, the host's line, `NEEDS A PAID CLAUDE PLAN OR A CONSOLE ACCOUNT`, `Instructions`). Pressed, a terminal plays a fictional installer for about 3 s and ends (`ENDED · EXIT 0`); Claude Code is then found, signed out (`agents.updated`), and the strip under the terminal reads `CLAUDE CODE IS INSTALLED` with `Sign in` and `Back to setup`. `Sign in` opens a terminal that "signs in" 2.6 s later; `Back to …` looks for the agents again and returns. Nothing is downloaded, started or contacted |
| | `fail` | the installer ends with `EXIT 1` and nothing is found (`THE INSTALLER STOPPED`) |
| | `slow` | the installer runs for 30 s: `INSTALLING CLAUDE CODE`, and back on the page it was started from the button reads `Watch the installer` |
| | `off` | the host offers no install of its own (`claudeInstallCommand: null`, as on macOS and Linux): the button opens the instructions, as it does with `state=remote` (only that PC's own window installs) |
| `signin` | `slow` | the sign-in terminal never completes by itself (`SIGN IN TO CLAUDE CODE` stays) |
| `perf` | (present, with `demo`) | the chat's measurement hooks (`window.__chatPerf`, `__chatFeed`) in a production build (`vite preview`); always on under `npm run dev` |
| `perms` | `managed`, `ask`, `everything` | a company's managed Claude Code policy was found · the preset in force starts as `Ask` / `Everything` (Codex CLI's test run is declined under `Ask`) |
| **Updates** | | this window's own updates, Settings › About › `UPDATES` (`src/host/mock-updates.ts`; open `#/settings/about`) |
| `update` | (absent) | `Up to date · CHECKED 2 MIN AGO`; `Check for updates` plays `Checking`, then up to date |
| | `available` | `0.3.2 is available` with `What's new in 0.3.2` (plain text, one https link), `Download and install`, `Later`; the top bar's `UPDATE 0.3.2` chip and the About dot. `Download and install` fills in about 3 s, then installs: `Installing 0.3.2`, and the window "comes back" up to date on 0.3.2 |
| | `downloading` | `Downloading 42%` with the hairline (frozen) |
| | `ready` | `0.3.2 is ready · RESTART TO UPDATE`, `Restart to update`, `Later`. With the default demo's applications (two running: Northcove working, one submitting) the button is off: `2 applications are running. Install when they finish.` Add `state=empty` to install |
| | `blocked` | the same as `ready` (named for the screenshot of the refusal) |
| | `failed` | `The download did not pass the signature check, so nothing was installed.` and `Try again` (downloads again) |
| | `none` | `No update information yet` (as a 404 or no network reads) |
| | `notInstalled` | `Updates are for the installed app` (a development run) |
| **Web view** | | the link to the user's account on the Nostavio website, Settings › Web view (`src/host/mock-webview.ts`; open `#/settings/web-view`). The demo's website is `https://nostavio.example` (fictional); nothing is ever contacted |
| `webview` | (absent) | off, the address known. Turning the switch on shows the code `KTQX-4MRN` (`Open the website`, `WAITING FOR YOU TO SIGN IN · 9:59`, `Cancel`); about 8 s later the "website" approves it: `ON · CONNECTED AS juno@example.com`, and 1.5 s after that the projects found on GitHub for `juno-marsh` arrive (`import.found`): the import review opens with `Projects found on GitHub for juno-marsh` and Home lists it |
| | `linking` | the code shown, `· 9:41` counting down, no approval comes |
| | `on` | connected as juno@example.com, `LAST SENT 4 MIN AGO`, `Open my status page`; turning it off asks once (`Stops sending and disconnects this PC on the website...`) |
| | `failing` | connected, `ON · NOT SENDING`, the host's line, the rail's attention dot on Web view |
| | `expired`, `denied` | off, with the host's line (the code expired; `Not mine` was pressed on the website) |
| | `noaddress` | off and no website address yet: the page asks for it inline (the switch waits for it) |
| `githuboffer` | a GitHub name (`githuboffer=juno-dev`; `githubOffer` also read) | security round (H7): connected, and the website's re-check shows that name: `Your account now shows the GitHub name juno-dev. Look up its projects?` with `Look up` (the import review opens, `A GitHub name your website account showed later. ...` under its title) and `Not now`; with `state=remote` the line without buttons, `ON THAT PC ONLY` |
| | | with `state=remote`: the switch, the website's address and the status address are `ON THAT PC ONLY` (the host refuses `website.*` from a paired device, and a `settings.set` that changes where status is sent); while linking that PC shows `The code is shown on that PC.` (the code is never in the status: `website.link_start` and `website.link_view` give it to the window on the host PC only) |
| | `live` | in the window only (`nostavio --demo --update live`): the shell's real updater, with its timed checks, behind the demo page |
| | `dismissed` | `available`, with the update card already closed this session: only the chip and the About dot |
| | `waiting` | `available` with nothing running (Northcove waits its turn, Loomstack waits to be sent), so five applications wait on you (Pinecrest, not confirmed, is not one: its tab was already closed): `Update` (card) or `Download and install` (About) shows the warning first, `5 applications are waiting on you. Updating closes their browser tabs. Nostavio fills each form again when you continue with it.`, three names and `and 2 more`, with `Update anyway` and `Later` (focus on `Later`). `Update anyway` downloads and installs; the window "comes back" on 0.3.2 with the marks below |
| | `waitingready` | the same, downloaded: `Restart to update` shows the warning. For the automatic case set `nostavio.updates.automatic` to `on` in the browser's storage (or the About toggle) and use `waiting`: the download runs by itself, the card comes up at `Restart to update`, and pressing it shows the warning. With `state=remote` the page knows none of this PC's applications: the mock refuses the install as the shell does and the warning names the ones it gave (`data.waiting`) |
| | `interrupted` | the window back on 0.3.2 two minutes after an update that closed the waiting applications' tabs: `INTERRUPTED BY THE UPDATE` on Fernway, Tallowind and Kestrel Pay in the manifest (`#/deck`), on Home's Needs you (`#/home`) and in each dossier's header with its line (`#/deck/a/app-kestrel`: `Its form will be filled again when you approve it. ...`). Glasswing waits on a version raised since (its mark cleared); Pinecrest (not confirmed) was never recorded. Their takeover is refused (`NO TAB OPEN`) until the page is opened again. Combines with `needs=` (`update=interrupted&needs=sign-in`: Fernway's card offers `Open the page again` in place of `Take over tab`, its line `Its tab closed with the update. Open the page again to carry on.`; pressing it clears the sign-in, Fernway fills again, and 2.5 s later asks again with a live tab, its mark gone). Answering, stopping or sending one clears its mark for good; the record is `nostavio.interrupted.local:demo` |
| | | The update card (bottom right, `src/shell/update-card.tsx`) shows in the demo only for `available`, `downloading`, `ready`, `blocked`, `failed`, `waiting`, `waitingready` (and `live`); try it over the deck and over a chat (`#/chat/chat-tidewatch`, where it sits above the composer). `Update` on the card and the About page drive the same state. |
| | | With `state=remote` the block adds `These updates are for this window on this PC, not for Studio PC.` `Automatic updates` is kept in this browser's storage (`nostavio.updates.automatic`); on, an offer starts downloading by itself and stops at `Restart to update`. The demo never checks by itself. |
| **Home** | | `#/home` (`src/host/mock-home.ts`; comma list) |
| `home` | `quiet` | a quiet day: every application sent or stopped, nothing running, no follow-up due, last here an hour ago, nothing changed (`Nothing needs you.`, Start something) |
| | `busy` | last here 2 days ago with changes since (two sent, one listed by the employer's site, one stopped at Ombra Studio), the last place Glasswing's dossier on the Résumé (with `state=remote`: Kestrel Pay's, the paired PC's own), Saltmarsh's follow-up overdue, Halden Data's no-reply due, an import review waiting (read and reviewed about 1.5 s after load) |
| | `first` | nothing remembered on this PC: the first visit (no `LAST HERE`, no away block) |
| | `long` | `busy` with very long company and role names |
| | `nochrome` | Chrome found, its profile not set up (`Set up Chrome`); with `agents=none` no agent is ready (`Find agents`). A fresh start goes to boarding first: press `HOME`. Combines: `home=busy,nochrome` |
| | `throw` | `busy`, then the browser's storage throws on every call (Home keeps its memory for the page's life) |
| | `paused` | the host's queue is paused: In flight shows `QUEUE PAUSED` (no `Resume`: the protocol has no call for it). Combines: `home=busy,paused` |
| | `slowload` | the first reads Home waits on (status, applications, tracking, agents, chats) take 2.5 s: the one-column skeleton, then the sheet widening. Combines: `home=busy,slowload` |
| | `chat` | the Tidewatch chat also waits on the user, with a question (`Asked you a question`); the fixture's Ledgerline chat already waits on a permission card (`Waiting for your permission`). Combines: `home=busy,chat` |
| | | Loading: `state=connecting` (skeleton lines, `CONNECTING`); the host lost: `drop=1500` (the data stays, `RECONNECTING`), `state=offline`. Paired PC: `state=remote` (`ON THAT PC ONLY` beside `Set up Chrome`). The update card: `update=available` (the sheet moves left of the card). Without a flag the browser's own storage is used (`nostavio.home.local:demo`), so a reload shows `LAST HERE JUST NOW`. |

Round 4 (window B) without flags: connecting a local folder named `missing` or `empty` fails with
the host's sentence (`That folder does not exist on this PC.`, `That folder has no project files
we can read.`); a folder whose name holds `sketch` or `draft` has no history; a repository whose
folder name, or README's first heading (`README_TITLES` in `mock-r4b.ts`: `tw-core` is
Tidewatch, `ferry-times` Harbor Map, `ledger` Ledgerline), names a project as the host compares
names (`nameKey`) attaches to it with a proposed bullet there (`mergedInto`); one that matches
nothing gets its own project with two proposed bullets. A proposed bullet is `confirmed: false`;
confirming one checks it and drops its `(verify)` marker, as the host does. The fixture's jobs
are scored by the engine (seven parts; `HardRule` `experience`, `level`, `country` with the
engine's notes, such as `Asks 10+ years`). The browser demo has no host, so when the weights, a
rule-out or the levels change the mock re-scores every job with the engine's rules ported to
`mock-r4b.ts` (`mock-r4b.test.ts` checks that they reproduce the fixture exactly) and announces
it (`jobs.updated`).

Round 4 correction without flags: a re-rank (a rules change, a skills change) waits the host's 2 s,
then reports `ranking` done of total in four steps (`sys.updated`) and ends with `jobs.updated` and
`roles.updated`; `roles.refresh` sweeps, indexes and ranks the same way (`feed=slow`: about 8 s).
The window says `RANKING` from the moment the change is saved and `REFRESHING` from the press,
until the host's pass is through (`src/host/ranking.ts`). A connected folder that matches no
project gets a proper name (its README's first heading, else its folder name in words), a
one-line description and the dates of its history, as the host names it.

Round 3 without flags: the fixture carries 63 catalog jobs across 12 companies and 12 boards; the
mock serves only what the host's feed reads (Greenhouse, Lever, Ashby: 45 jobs on 9 boards, some
ruled out, closed or duplicated; Tallowind on Workday, Cindervale on iCIMS and Brackenridge on
Avature have no board and no catalog jobs, and their applications read as pasted links; pasting
such a careers link in Settings answers `NOT A BOARD WE READ`), tracking rows with every outcome, Saltmarsh's frozen snapshot,
two company-site sessions (Tallowind signed in, Brackenridge signed out), three portal notes (one
proposed), and Tallowind's application on step 3 of 7 with a `stepHelp` need. Launching a job
(`apps.add_posting` with `source: "jobs"`) queues it and creates its tracking row.

Mock behaviour without flags: answering clears the need; approving a version moves to Fill;
approving a submit sends it (Submitted with a proof after 2.5 s); adding a link or a role queues
an application; settings persist in memory; `pair.start` shows code `48213907` and a device asks
to pair 4 s later; terminals echo (`exit` ends one with `EXIT 0`); takeover draws a sample form.
Every address in the mock is fictional (`100.64.0.x:7420`). Fixed clock: the fixture's `now`
(2026-11-20 09:00 UTC) plus real seconds since load.

Round 5 without flags (the foundation's mocks; each area changes behaviour inside its module):

- **Import** (`mock-import.ts`). `import.read` answers a canned fictional batch per source after
  1.2 s: a résumé (a job the bank holds with one new bullet, one with other dates, a new job, a
  degree, skills old and new, a changed phone number), a LinkedIn export, a tracker (its columns
  and guesses; one row already in the history), a notes folder (`resume-tailor` layout: answers,
  cover points, voice, a project, two things not imported). `import.review` compares them with
  the mock bank and history (`new`, `same`, `adds`, `conflict`; one row per thing found in
  several sources); `import.apply` adds the selected rows and raises `bank.updated`;
  `import.find_projects` gives three projects with fact cards (one the bank holds);
  `import.github` two repositories; `import.draft_bullets` three `(verify)` proposals per note;
  `history.*` on the fixture's four rows. `import.read_with_ai` reads in 3 s (score 95). On
  another PC (`state=remote`) only uploads are taken, and `Find my projects` is refused. Area E
  added: a `.zip` whose name does not look like a LinkedIn export (`linkedin`, `export`, `basic`,
  `complete`) is refused with the reader's reason, so the host's answer settles a file's kind.
- **"Bring your work in"** (`src/import/`, area E). The browser demo has no native drop: the page's
  own HTML drop takes files (their bytes are uploaded), so a scripted `DragEvent('drop')` with a
  `DataTransfer` of named `File`s on `[data-drop]` reads them; `Choose files` (this PC) answers the
  mock's résumé path, `Choose a folder of notes` its folder (read as a notes folder). The
  screen's state (sources, ticks, the review, the last apply) lives in `import/session.ts` for
  the page's life.
- **As the real host** (round 5 integration): a reader's report carries `poor`; rows carry
  `foundIn` (structured sources) and `sensitive` (the notes folder's gender and veteran answers,
  unticked); an entry that both adds and conflicts is two rows; a conflict is unticked with the
  found value ready (ticking takes it); an unticked skill row is applied as a proposed skill;
  `import.apply` answers `ImportApplied` (`notes`, `changed`) and raises `bank.updated` only
  when something changed; a job applied to before is refused once (`appliedBefore`), then
  launches; `bank.rebuild_template` asks under `Ask` (`confirm`); `chat.get` reports
  `folderMissing` and `branch` (Tidewatch is on `main`); every agent lists `Default` (an empty
  model id) first; `agent_perms.get` carries `defaultAllowedCommands` and `defaultFolder`;
  `pickFiles` answers fictional paths (the chat's `+`, the import screen, a rules file).
- **Rules and AI use** (`mock-rules.ts`). The differences round-trip in memory over a small
  fictional built-in set; the rules in force are computed as the host will; export and import
  move the set as JSON; a scan change from another PC is refused. `ai_use.get` answers the
  switches, the answer mode and fictional counts for today; `ai_use.set` saves into settings.
- **Chat** (`mock-chat.ts`). Four fictional detected agents (`agents.list`; `agents.refresh`
  raises `agents.updated`). The fixture's two Claude Code chats (Ledgerline waits on a card),
  plus Harbor map on Codex CLI and Quarry notes on OpenCode when those are detected. Each send
  plays one turn on the chat's agent, differing as the real ones do: Claude Code streams, raises a
  permission card that waits for `chat.decide`, then `RAN npm test` (or denied); Codex CLI sends
  whole messages and, under `Ask`, its sandbox declines `npm test` (a declined tool card with the
  host's line); OpenCode sends whole messages and its tool cards arrive finished; Gemini CLI
  streams and declines a shell command unless `Everything`. A message with `explain` or
  `overview` gets a long reply (headings, lists, code); one with `fail` fails. `chat.stop` ends a
  turn (`STOPPED`); `Always allow` grows the allowed commands; `chat.set_model`; `chat.set_agent`
  adds the `CONTINUED WITH … · STARTS FRESH` divider; `chat.open_terminal` locks the chat until
  `chat.release`. `agent_perms.*` round-trip (host PC only), the document recomputed as the host
  does, with each detected agent's flags for the preset in force.

## Round 5 ownership (`plans/nostavio-round5-build.md` §1)

| Area | Owns in `ui/` |
|---|---|
| G. Chat window | `src/chat/**`, `src/settings/agent-perms.{tsx,module.css}`, `src/settings/agents.*`, `src/host/{actions-chat,mock-chat,chat-items}.ts` |
| E. Import window | `src/import/**`, `src/settings/{import-rules,ai-use}.{tsx,module.css}`, `src/host/{actions-import,actions-rules,mock-import,mock-rules}.ts`, `src/bank/**`, `src/boarding/**` |

Seams the foundation left (shared files, additive only): routes `#/chat`, `#/chat/<id>`
(`{ view: "chat"; chatId }`, `CHAT` between `BANK` and `TERMINALS`) and `#/import`
(`{ view: "import" }`, not in the top bar); store slices and hooks `useHistory()`, `useChats()`,
`useChatItems(chatId)` (merged by id from `chat.get`, `chat.item`, `chat.permission`:
`host/chat-items.ts`), `putChatItems`, `upsertChat`; the three Settings blocks mounted in
`settings.tsx` (RULES after ASSEMBLY, AI USE after USAGE, WHAT CLAUDE MAY DO HERE after CLAUDE
CODE); the Bank stub's `?import` switch (`bank/stub.tsx`; area E replaced it: `Bring your work
in` always opens `#/import`). Views: `<Stage
fig="09" figLabel="CHAT">`, `<Stage fig="10" figLabel="BRING YOUR WORK IN">`.

## Round 3 ownership (`plans/nostavio-jobs-portals-build.md` §7)

| Area | Owns in `ui/` |
|---|---|
| F. Jobs page | `src/jobs/**`, `src/theme/company-icon.*`, `src/host/{icons,mock-jobs}.ts`, the `All jobs →` link in `src/deck/launch-pad.tsx` |
| G. Dossier, Bank, Settings | `src/deck/{dossier,manifest}.tsx`, `src/deck/sheets/{track,posting}.*`, `src/deck/needs/**`, `src/bank/forms*`, `src/settings/{boards,portals}.*`, `src/host/{mock-tracking,mock-portals}.ts`, the chart's outcome keel |

Shared, additive only: `shell/router.ts`, `shell/top-bar.tsx`, `shell/shell.tsx`,
`host/{store,actions,adapter,mock,mock-types}.ts`, `deck/model.ts`. The foundation left every seam
these areas need, so neither edits a shared file:

- **Routes.** `#/jobs` (`{ view: "jobs", key: null }`) and `#/jobs/j/<key>`; `JOBS` sits between
  `DECK` and `BANK`. The Bank gains the `forms` sheet (`#/bank/forms`); the dossier gains the
  `track` and `posting` sheets (`SheetId`).
- **How the Jobs view gets data.** Not through the global store: `jobs/use-jobs.ts` (F) calls
  `searchJobs`, `jobPoints`, `getJob`, `markJobs`, `jobsSeen`, `launchJobs` (host/actions.ts)
  and listens to `jobs.updated` / `jobs.marked` with `onHostEvent`. The catalog's progress is
  `useCatalog()` (from `sys.status.catalog`). Icons: `<CompanyIcon id name etag size />`
  (theme/company-icon.tsx) reads `host/icons.ts` (`useCompanyIcon`, `requestIcons`); a company
  with no cached icon draws its letter tile.
- **Store hooks.** `useTracking(appId)`, `useTrackingAll()`, `useBoards()`, `usePortalNotes()`,
  `useSessions()`, `useCatalog()`; the store applies `tracking.updated`, `boards.updated`,
  `portal_notes.updated`, `sessions.updated`. `DeckApp` gains `outcome`, `wizard`, `stopCode`
  and `origin` (the tracking row's `source`; `source` already names the host application).
- **Mock modules.** `host/mock-jobs.ts`, `host/mock-tracking.ts`, `host/mock-portals.ts` each
  export `handlers(ctx: MockCtx)` (host/mock-types.ts: `db`, `emit`, `status`, `host`, `flag`,
  `flagList`, `nowMs`, `nowIso`, `newId`) and their flags (`JOBS_FLAGS`, `TRACKING_FLAGS`,
  `PORTALS_FLAGS`); `mock.ts` spreads them into its table and `MOCK_FLAGS`. Change behaviour
  inside your module; never the table.

## Layout

```
src/
  main.tsx  app.tsx               boot: mock or Tauri transport, the store, the router
  theme/                          tokens.css, fonts, surfaces.css, terminal.css; parts.tsx (shared
                                  pieces), confirm.ts (confirm once), marks.ts, motion.ts
  host/                           gen/ (generated), transport, tauri, mock, mock-dossier, store,
                                  actions, adapter, resume-diff, file-drop, time, boot, bytes
  shell/                          shell (views, transition, focus), top bar, router, stage,
                                  backdrop, hosts (the host switcher)
  deck/                           flightdeck, manifest, chart, launch-pad, launch-flight, dossier,
                                  front-sheet, sheets/, needs/, pile/, model.ts, contracts.ts
  home/                           Home, the landing: its blocks, their pure logic, the per-host
                                  memory of the last place (contracts.ts lists the files)
  setup/                          setting an agent up: `Install Claude Code` in a host terminal,
                                  `Sign in`, what is shown before either (contracts.ts)
  bank/  boarding/  devices/  settings/  terminals/  takeover/
xterm-freeze.ts                   the Vite plugin that lets xterm load under freezePrototype
```

Every folder has a `contracts.ts` naming its props, the store hooks it reads and the actions it
calls.

### Shared pieces (use these, do not copy them)

- `theme/parts.tsx`: `Tag` (mono chip; tones plain, cobalt, citron, ink, `added`), `ThatPcOnly`
  (`ON THAT PC ONLY` beside a disabled control on another PC), `LongCall` (`SCANNING 4s` with its
  arc; feed it `useLong(task).seconds`), `SaveMark` (`✓ SAVED` / `NOT SAVED`; how long it stays is
  `theme/marks.ts`), `InkPill`, `Icon`, `StatusChip`, `Dart`, `Fig`, `Glass`.
- `theme/confirm.ts` `useConfirmOnce`: the inline confirm for anything that cannot be undone
  (`Stop`, `Revoke`, `Forget`). Focus moves to the safe answer; Escape goes back and returns focus
  to the button that asked.
- `theme/motion.ts`: `prefersReducedMotion()` and `EASE_OUT` for every script animation.
- `host/time.ts`: every time shown (local, with the zone in mono where it matters): `clock`,
  `clockSeconds`, `day`, `zone`, `ago`, `agoWords` (`2H AGO`, never `NOW AGO`), `useNow`.

### The shell

The current view rises in (260 ms), the leaving one fades and sinks 12 px (180 ms); cut under
reduced motion. Views other than the deck sit over the chart in `backdrop` mode (blurred, no
idle spin, its animations paused). Focus: a view that focuses something itself (the dossier's
heading, a terminal) keeps it; otherwise when focus would be lost it moves to the incoming view.
Escape always closes the innermost thing open (a confirm, a note, a popover, the launch pad,
the dossier) and never leaves a view.

## How to

**Read data.** Hooks from `host/store.ts`: `useConn`, `useStatus`, `useApps`, `useApp(id)`,
`useRoles`, `useBank`, `useDevices`, `useGrants`, `useSettings`, `useUsage`, `useTerminals`,
`usePairRequests`, `useLong(task)`, and the deck's `useDeckApps`, `useDeckApp(id)`,
`useDeckRoles`. Each returns a `Loadable<T>` (`loading` / `ready` / `failed`) or a ready value.
Views never call the transport. The store keeps the newer of two application snapshots (an
action's reply can arrive after the events that followed it).

**Call an action.** Import from `host/actions.ts`; each is one host call and rejects with a
`HostError` (`code`, `message`, `data`, `inUseBy`). Long ones (import, template rebuild, repo
connect/sync, Chrome set-up) run through `runLong(task)`; show progress with `LongCall`.

**Add an action.** One exported function in `actions.ts` calling `t().call("method", params)`
(typed by `gen/methods.ts`); put any result the store holds back with `setState` or `upsertApp`
(the host does not always raise an event for it: `setupChrome` keeps the Chrome status it gets).
Give the mock's handler in `mock.ts` believable behaviour and an event if the host raises one.

**Add a view.** A route in `shell/router.ts` (`Route`, `parseHash`, `hrefOf`; `NAV` if it is in
the top bar), a case in `shell/shell.tsx` `renderView`, a folder with `contracts.ts` and the
view wrapped in `<Stage fig figLabel layout>` (the stage draws the `FIG. 0x` annotation; the
view does not repeat it).

**Home** (`plans/nostavio-home.md`, `src/home/`). The landing: the main window's boot script
names `#/home` (`nv-shell` `MAIN_ROUTE`) and an empty hash reads as Home, so `/?demo` opens it;
the shell sends a PC whose first run is not finished on to boarding once (`home/landing.ts`,
the same `needsBoarding` rule; `?demo&state=first-run`), and Home shows its skeleton until that
is decided. "Needs you" is the deck's `NEEDS YOU` (the adapter's status), one row per
application (at most five, then `All 7 in the deck`, the deck's own count), plus every chat the
chat rail tags `NEEDS YOU` (`Open chat`), an import review waiting, follow-ups due and no-reply
suggestions, which always show; the state line counts all of them. The last place with an
object (a dossier and the sheet in front, a job, a chat, a Bank sheet, an import review) and the
last time here are kept per host in this browser's storage (`nostavio.home.<host>`: `local`,
`local:sandbox`, `local:demo`, `remote:<device id>`), recorded by the shell on entering and
leaving a place and on hide or close, never on Home and never on render. The skeleton takes the
one-column layout; the sheet widens (220 ms, cut under reduced motion) when the page needs two.

**The dossier's sheet in the route.** `#/deck/a/<id>/<sheet>` (`proof`, `resume`, `answers`,
`log`, `track`, `posting`) opens that application's dossier with that sheet in front; an unknown
name falls back to the usual front sheet (`deck/front-sheet.ts` `initialOrder`). Turning the
pile writes the sheet into the route with a replace (no history entry), so Back and Forward and
the manifest's selection behave as before, and Home's pick-up card returns to the sheet the user
had in front (`You were reading the posting for …`). Home's `Follow up` and `Mark no reply` open
`…/track`.

**Settings pages** (`plans/nostavio-settings-pages.md`). Settings is one paper sheet (`<Stage
layout="rail-sheet">`) with a rail at left and one page at a time at right, each with its own
scroll. Routes: `#/settings` (the last page viewed this session, else Looking for),
`#/settings/<page>` and `#/settings/<page>/<row>` (`{ view: "settings", page?, row? }`; the row
is brought into view, marked for a moment and focused, then dropped from the route). The page
ids are `SETTINGS_PAGE_IDS` in `shell/router.ts`; `settings/pages.ts` is the index (groups,
pages, rows with their level and search synonyms) and `settings/page.tsx` says which blocks a
page holds. A row carries its index id as `data-row` (`Row`/`WideRow` take `row`, or derive it
from a string name; the blocks' own rows set it themselves). Add a row: draw it with its id and
add it to `pages.ts`; `settings/pages.render.test.ts` renders every page on the demo data and
fails if the two differ. Basic hides what only Advanced shows (`<Advanced row="…" changed?>` in
`settings/level.tsx`; display only, the setting keeps working; a page counts what it hides:
`4 MORE IN ADVANCED · 1 CHANGED`). The choice is kept in this browser's storage
(`nostavio.settings.level`, Basic when storage cannot be read). Rail dots
(`settings/attention.ts`): try `?demo&boarding=chrome#/settings/chrome` (Chrome's profile not set
up), `?demo&agents=none`, `?demo&boards=failing`, the default demo's signed-out company site. Long
calls shown on a page live in the store, so they read the same after leaving and returning
(`?demo&slow#/settings/chrome`, `?demo&check=slow#/settings/agents`). Web view (the Website
page renamed, `#/settings/web-view`; an old `#/settings/website` link lands there) dots the rail
while it is `failing`. `Ctrl+F` focuses `Search
settings` only while Settings is the open view.

**Add a need card or a sheet.** Need cards: `deck/needs/` (contract there). Sheets: a component
taking `SheetProps` in `deck/sheets/`, added to the dossier's `sheets` list for `<Pile>`
(`{ id, label, count?, node }`). The front sheet is `deck/front-sheet.ts`: Proof once sent,
Résumé while tailoring or a version waits, Answers for a question, else Log. A sheet that goes
to the back scrolls to its top.

**The Résumé sheet.** `host/resume-diff.ts`: `diffResume` compares the bank's page and the
version row by row; `foldForPage` draws the Tailored side like the PDF, each run of rows the
version left out folded into one thin marker row (`3 NOT ASKED FOR`) whose note lists them. The
Original side keeps every row; its markers step aside when the wipe brings it over the gutter.

**Bank and boarding.** On another PC (`state=remote`) the mock refuses what the host refuses for
a paired device (import, template file, local folders, Chrome set-up); the views disable those
with `ThatPcOnly` and never hide them. Boarding shows when the window starts on the deck and
`needsBoarding` holds for the host status and detected agents (`boarding/flow.ts`). Try
`?demo&boarding=tools&agents=codex#/boarding` to see a ready text agent while Chrome is awaiting
setup. A file dropped on the window: the window's
native drag and drop takes system files (the web view's own HTML drop events do not fire), and
`getCurrentWebview().onDragDropEvent` hands the paths to `onFileDrop` (`host/file-drop.ts`);
"Bring your work in" (`#/import`, and first run's YOUR WORK) reads every dropped file on this PC
by its path, each recognised by its name (`import/kinds.ts`). From another PC a dropped path
cannot be uploaded (the window has no reader for local files): the screen says so and `Choose
files` opens the web view's own file picker, whose files are uploaded as bytes. The mock has no
native drop (see "Bring your work in" above for the browser's).

**Channels.** Terminals: `attachTerminal(sessionId, onData)` resolves to `{ attach, detach }`;
`onData` gets `{ kind: "reset" }` then `{ kind: "data", bytes }`, in order and de-duplicated by
the Rust side; call `detach()` on unmount. Takeover: `takeoverFrames(appId, onFrame)` resolves
to an unsubscribe; frames are newest-only `{ width, height, seq, jpeg }`.

**Terminals and takeover.** One xterm.js screen per session lives for the page's life
(`terminals/screens.ts`, its own lazily loaded chunk): switching tabs or views moves it, never
re-attaches. The palette is `theme/terminal.css` (`--term-*`). An ended session reads
`ENDED · EXIT n` (the code from `term.closed`, or the one the host recorded, `TermSession.exitCode`)
or just `ENDED` when unknown. xterm is the published `@xterm/xterm`: under Tauri's
`freezePrototype` its one assignment to `toString` would throw at import, so `xterm-freeze.ts`
rewrites that single assignment at build time (and in the dev server; `optimizeDeps` excludes
xterm so the transform reaches it). The build fails unless it finds exactly that one line, and
`src/terminals/xterm-freeze.test.ts` proves the published build throws under a frozen prototype
and the transformed one loads; run `npm test` after upgrading xterm. xterm's answers to queries
in the output are never sent to the host (`keys.ts` `isTerminalReport`). Paste reads the web
view's `paste` event; copy uses the web clipboard. `Hand back` closes the takeover window with
`getCurrentWindow().close()` (capability `takeover`); closing the main window hands back every
takeover and closes it.

**Performance.** One `requestAnimationFrame` loop per object, stopped when nothing moves (drags,
inertia, parallax and tweens run at the display's rate). Every looping ambient animation (the
planes' bob and shadow, pings, running trails, comets, glyph halos and status pulses, the
dossier's pulses) and the chart's and orbit's idle spin advance together on one shared 30 Hz
clock (`theme/ambient.ts`), whatever the display's refresh rate, and stop while the window is
not focused, hidden or minimised. An ambient animation is plain CSS: keyframes named `ambient…`
plus `animation-play-state: paused` inside `@media (prefers-reduced-motion: no-preference)`; the
clock sets its time each tick (it reads nothing back: reading a CSS animation's state flushes
style). `[data-ambient="off"]` holds a subtree still (the chart in backdrop, filter-dimmed planes,
past 48 planes every plane but needs-you / hovered / selected); `[data-ambient-cull]` holds a
scroller's off-screen rows still. Per-frame values are written as plain `transform` / `rotate` /
`opacity` declarations on the elements that use them (the disc, each tag's post, each stem and
tag, the camera), never as custom properties: a changed custom property restyles every
descendant of its element, registered and non-inheriting or not. The top bar's needle reads
`--spin` from its own `[data-spin-sink]` (its own small layer). No composited 3D leaf carries a
`clip-path` or `mask` itself (each becomes a masked render surface redrawn every frame): cut
shapes inside the leaf. Measured on a 240 Hz display (release): default deck about 20% of one
core while focused (it was 1.5 cores), 0.2% unfocused or minimised; 120 planes about 30 fps.

## Rules (design spec section 16)

- CSS Modules only, one per component. Tokens from `theme/tokens.css` and `theme/surfaces.css`;
  never a literal colour that has a token. Inline SVG only (1.5 stroke, round caps). No UI kit,
  no Tailwind, no CSS-in-JS, no animation library. New runtime dependencies beyond React,
  `@tauri-apps/*` and `@xterm/*` need a reason.
- 3D: nothing that flattens (`overflow`, `opacity`, `filter`, `mask`, `clip-path`, `isolation`,
  `mix-blend-mode`) between a perspective container and its 3D leaves. Fades and blur go on the
  root or the leaves.
- Animate `transform` and `opacity` (plus `stroke-dashoffset`, `clip-path` on leaves). Per-frame
  values are written on a ref, not React state. One `requestAnimationFrame` loop per object,
  stopped when nothing moves or the window is hidden or minimised. Looping ambient animations
  ride the shared 30 Hz ambient clock (see Performance), never the display's rate.
- `prefers-reduced-motion`: CSS durations collapse globally; every JS or WAAPI animation checks
  `prefersReducedMotion()`.
- Real buttons and links, visible focus, labels on icon buttons, contrast at least 4.5:1.
- TypeScript strict, no `any`. `npm run typecheck`, `npm run lint` and `npm test` pass.
- The mock transport must reach every state of a view.
- Sandbox and demo only. Never run the host without `--sandbox` or `--demo`, never the real
  `claude`, never a real site, never the real data folder.
- Fictional data only. Do not commit. Do not touch the website under `src/` or `plans/`.
- Links open through `openUrl` (`https:` and `http:` only); never `target="_blank"` (the window has no tabs).
