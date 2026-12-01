// Boarding — owned by area 3 (Bank and boarding): `boarding/*`; round 5 by area E.
//
// Spec section 13 (round 5: `import-simplify` §6, `round5-build` §3 E): the website's boarding
// flow (src/components/boarding/) forked and re-pointed at the host — the 3D scene (scene.tsx),
// the pass with its stub and perforation (pass.tsx), the step track and turning copy
// (overlay.tsx) — with four steps: TOOLS (only while an automation agent or Chrome needs setup),
// YOUR WORK, WHAT YOU WANT, GO, then CLEARED. The numbers follow the steps shown (`01 YOUR WORK`
// when the tools are ready). A step already done is ticked on the track and skipped; the flow
// resumes at the first one not done (flow.ts `firstOpen`); a ticked step can be reopened from
// the track. The pass stub reads PASSENGER, PACKET, ROUTE and fills in as steps complete.
// `LOOK AROUND FIRST →` goes to the deck. Website accounts do not exist here.
//
// When it shows: the shell opens `#/boarding` once per session when the window starts on the
// deck and `needsBoarding` (flow.ts): no résumé imported, no ready text agent, or no Chrome profile.
//
// Faces (steps/): tools.tsx (automation agent and Chrome: Install, Sign in, Set up, Check
// again), work.tsx (the pass's face for YOUR WORK; the step itself is the wide work sheet in
// boarding.tsx holding `<BringWorkIn embedded onSkip onApplied />` from import/), want.tsx (roles
// with the round 4 suggestions, level, places, work modes, relocating, salary, countries,
// sponsorship on one scrolling card), go.tsx (the flight plan and `Find my roles`).
//
// YOUR WORK is done when the bank holds work (a résumé imported, or any job, project or
// experience), or `Skip for now` was pressed, or a review was applied in this window's life
// (draft-store.ts `remember`). After an apply the step stays in front, showing what was added,
// until `Next`.
//
// Reads: useStatus (chrome, resumeImported), useAgents, useBank, useSettings (preferences), useConn
// (on another PC Chrome set-up says `ON THAT PC ONLY`; the import screen uploads files),
// useLong(LONG.chrome). Actions: openUrl (Install, where it is a link), setup/agent-setup.ts
// (`Install Claude Code` in a host terminal, `Sign in`), refreshStatus (Check again),
// setupChrome (long), saveSettings (WHAT YOU WANT and GO write settings.preferences),
// refreshRoles.
// Mock flags: `boarding=tools|work|want|go` (the round 4 values still work: claude and signin
// open on TOOLS, chrome on TOOLS, resume and check on YOUR WORK, next and where on WHAT YOU
// WANT, terms on GO), `state=first-run`, `longfail=chrome`, `slow`, `state=remote`,
// `install=fail|slow|off`, `signin=slow` (TOOLS with `boarding=claude`).
//
// Round 4 (port-fixes D9, D12), kept: each part's entries live in the flow (drafts.ts, held by
// draft-store.ts) until `Find my roles`, so back, forward and leaving lose nothing; Enter in a
// field adds its value or does nothing, never advancing (keys.ts, step-parts `holdEnter`); role
// suggestions come from the résumé's titles and skills through a table of families (roles.ts);
// up to ten roles and places; the level (levels.ts, saved to `preferences.levels`).

import type { ReactNode } from "react";
import type { Step } from "./flow";

export type BoardingViewProps = Record<string, never>;

/** children = the pass, placed in the slot. */
export type SceneProps = { step: Step; ready: boolean; children: ReactNode };
