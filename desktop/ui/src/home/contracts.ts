// Home (`plans/nostavio-home.md`): where a returning user lands. Owned by the Home round.
//
// Route: `#/home` (`{ view: "home" }`), first in the top bar (`HOME`), and the first route: the
// main window's boot script names it (`nv-shell` `MAIN_ROUTE`) and an empty hash reads as it; the
// shell sends a PC whose first run is not finished on to boarding once (landing.ts). Home's
// follow-up rows name a dossier sheet: `#/deck/a/<id>/track` (`{ view: "deck", appId, sheet }`).
//
// Files:
//   home.tsx            the view: Stage `FIG. 00 · HOME`, one paper sheet, the state line, blocks
//   sections.tsx        pick-up card, Needs you, In flight, While you were away (+ Block, TextLink)
//   start.tsx           Start something: the blocking line, paste-bar.tsx, the strong matches
//   strip.tsx           THE LAST 14 DAYS (optional, shown only with a tick or a mark)
//   needs.logic.ts      what needs the user (the deck's NEEDS YOU, plus import, follow-ups, no-reply)
//   pickup.logic.ts     the remembered place checked against live data (exists, unfinished, 14 days)
//   away.logic.ts       what changed between the last visit and this session's start
//   blocks.logic.ts     the state line, which blocks show, what blocks a launch
//   flight.logic.ts     In flight; strip.logic.ts the 14 days
//   memory.ts           per-host storage (`nostavio.home.<host>`), places of routes (pure)
//   remember.ts         the live mirror, the per-host session, the shell's recorder (`useRecordPlaces`)
//   landing.ts          the first-route decision
//   use-home-jobs.ts    `jobs.search` / `jobs.get` reads (matches, newest unseen, the remembered job)
//
// Store hooks: useConn, useStatus, useApps, useDeckApps, useTrackingAll, useChats, useBank,
// useBoards, useSettings, useAgents (actions-chat), the import session (`import/session.ts`
// useSession, read only), useUpdates (to stay clear of the update card).
// Actions: addLinks, searchJobs, getJob, launchJobs, setupChrome, refreshAgents, openUrl; the
// deck's `setAppFilter` to open the deck under a status chip.
// Mock: host/mock-home.ts, flag `home=quiet|busy|first|long|throw` plus `nochrome,paused,slowload,chat` (README).

export type { NeedRow, NeedRowKind } from "./needs.logic";
export type { PickUp } from "./pickup.logic";
export type { Place, PlaceObject } from "./memory";
