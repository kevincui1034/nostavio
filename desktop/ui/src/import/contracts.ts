// Import — owned by round 5 area E (import window): `import/*`, plus the merged Bank sheets,
// first run cut to four steps, `settings/import-rules.*` (`RULES`), `settings/ai-use.*`
// (`AI USE`) and the résumé sheet's "confirm these skills to unlock n bullets" line. Spec:
// `plans/nostavio-import-simplify.md` §2, §4, §6; `plans/nostavio-round5-build.md` §3 E.
//
// Route: `#/import` (`{ view: "import" }`, not in the top bar), opened by the Bank's `Bring your
// work in`; the same screen is first run's YOUR WORK step (`<BringWorkIn embedded />`).
//
// Files: import.tsx (the stage: title at left, one paper sheet), bring-work-in.tsx (the screen,
// three phases: gather, review, applied; its sticky foot), drop-area.tsx (drop, `Choose files`,
// `Choose a folder of notes`), source-list.tsx (a row per source, its progress and result line,
// `Read with AI`, a tracker's columns), code-doors.tsx (`Do you have code projects?`,
// `Find my projects` with its two ways, GitHub), projects-list.tsx (the windowed checklist),
// review-list.tsx and review-row.tsx (the review). Logic, pure and tested: kinds.ts (a file's
// door by its name), sources.ts (the source-row reducer and its words), projects.ts (the
// checklist, the fact card's words, windowing), review.ts (the review reducer, counts, the apply
// payload, where each row was read). session.ts: the screen's state for the window's life and
// the flows that call the host.
//
// Reads (host/store.ts): `useBank()` (a held project's drafts), `useSettings()` (the AI USE
// positions and the answer mode: `settings/ai-use.logic.ts` `gateOf`), `useConn()` (another PC:
// files are uploaded; folders, `Find my projects` and the scan rules are `ON THAT PC ONLY`).
// Actions (host/actions-import.ts): `readOne` (a path or bytes), `readOneWithAi`,
// `findProjectsNow`, `readGithubNow`, `reviewBatches`, `applyReview`, `draftBullets`;
// (host/actions-rules.ts) `getRules`, `setRules` (the scan rules); (host/actions.ts) `pickFile`,
// `onFileDrop`.
// Mock flags: `importread=fail|poor|slow|many`, `projects=<n>`, `github=limited|none|nogh`,
// `state=remote`.

export type ImportViewProps = Record<string, never>;
