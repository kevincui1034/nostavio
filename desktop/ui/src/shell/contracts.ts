// The shell's contract. Shared (shell/* except hosts*: additive edits only); `shell/hosts*` is
// owned by area 4 (Devices, settings, host switcher).
//
// - router.ts: `Route`, `useRoute()`, `navigate(route, "push" | "replace")`, `canGoBack()`,
//   `parseHash`, `hrefOf`, `NAV`, `BANK_SHEETS`. Round 3: `{ view: "jobs"; key }` (`#/jobs`,
//   `#/jobs/j/<key>`), `JOBS` between `DECK` and `BANK`, the Bank's `forms` sheet. Round 5:
//   `{ view: "chat"; chatId }` (`#/chat`, `#/chat/<id>`), `CHAT` between `BANK` and `TERMINALS`
//   (area G); `{ view: "import" }` (`#/import`, not in the top bar; area E). Home round:
//   `{ view: "home" }` (`#/home`, and an empty hash), `HOME` first in the top bar and the first
//   route (boarding first for a new user: home/landing.ts); the deck route may name a dossier
//   sheet (`#/deck/a/<id>/track`, `sheet`), which the deck may honour.
// - shell.tsx: the root (`[data-flightdeck]`, the sky, the grain from tokens.css), the top bar,
//   the view host (enter 260ms rise, leave 180ms fade and sink 12px; cut under reduced motion),
//   the backdrop chart behind every view but the deck, the first-run redirect to `#/boarding`
//   (from Home or the bare deck), and Home's recorder of the last place (home/remember.ts).
// - stage.tsx: `<Stage fig figLabel layout owner>` — the frame every non-deck view sits in.
// - top-bar.tsx: `useHostLabel()` (`THIS PC · SANDBOX`...) and the host chip, which opens
//   `<HostSwitcher onClose>` (hosts.tsx).
//
// Store hooks the switcher uses: useConn (conn, host, sandbox, demo, revokedBy). Actions:
// listHosts, switchHost("local" | id), forgetHost(id), pairWithPc(addr, code).

export type { Route, ViewName, BankSheet } from "./router";
export type { HostSwitcherProps } from "./hosts";
export type { StageLayout } from "./stage";
