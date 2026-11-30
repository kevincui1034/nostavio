import type { SettingsPageId } from "../shell/router";

// Settings — owned by area 4 (Devices, settings, host switcher): `settings/*`.
//
// Spec section 10: one paper sheet, 720px, centred over the backdrop; FIG. 05 · SETTINGS;
// sections MATCHING · LOOKING FOR · SUBMISSION · PACING · USAGE · CLAUDE CODE · CHROME · WEBSITE;
// rows `name … control`; segmented pills; every change saves at once (the whole object) and
// shows `SAVED` by the heading; a failure restores the old value (saveSettings does that in the
// store) and the section shows one line of reason.
//
// Files: settings.tsx (the sheet and its sections), controls.tsx (Segmented, Toggle,
// ChipToggles, ChipList, NumberField, TextField, StateWord), usage.tsx (the ring gauge and the
// NO AI and median figures), model.ts (pure: parseAmount `150k`, lists, gauge, marksReducer).
// Reads: useSettings, useStatus (claude, chrome, statusUpload, usageTodayTokens), useUsage,
// useConn (remote: Chrome `Set up` and the website token are `ON THAT PC ONLY`), useLong(chrome).
// Actions: saveSettings(settings), setWebsiteToken(token) (write-only), setupChrome (long).
// Mock flags: `settings=fail`, `budget=none`, `state=remote`.
//
// Round 3 (owner G): `BOARDS` (settings/boards.tsx: useBoards; resolveBoard, addBoard,
// removeBoard, setCompanyDomain) and `PORTALS` (settings/portals.tsx: useSessions,
// usePortalNotes; setTrust, decideNote, addNote, removeNote). Both render their own section
// inside the sheet, before WEBSITE. Mock: host/mock-jobs.ts (boards), host/mock-portals.ts;
// flags `boards=failing|empty`, `notes=proposed|none`, `sessions=signedout|stale`.
//
// Round 5 (`plans/nostavio-round5-build.md` §1): three blocks, each in its own file and drawing
// its own section: `RULES` (settings/import-rules.tsx, area E) after ASSEMBLY, `AI USE`
// (settings/ai-use.tsx, area E) after USAGE, `WHAT CLAUDE MAY DO HERE` (settings/agent-perms.tsx,
// area G) after CLAUDE CODE. Actions: host/actions-rules.ts (rules, AI use) and
// host/actions-chat.ts (`getAgentPerms`, `setAgentPerms`). Mock: host/mock-rules.ts,
// host/mock-chat.ts.

//
// Pages (`plans/nostavio-settings-pages.md`): settings.tsx is the frame (the rail, the page
// switch, the saver), rail.tsx the rail and its search, page.tsx which blocks each page holds,
// sections.tsx the blocks that used to sit inline (MATCHING, LOOKING FOR, SUBMISSION, PACING,
// USAGE, CLAUDE CODE, CHROME, WEBSITE, ABOUT). pages.ts is the index (groups, pages, rows, levels,
// synonyms; pure, with the search); level.tsx `<Advanced>` and the Basic or Advanced choice
// (kept in this browser's storage, `nostavio.settings.level`); attention.ts the rail's dots.
// Route: `{ view: "settings", page?, row? }` (`#/settings/<page>/<row>`); a row id is the
// rendered row's `data-row`. Links into Settings: the chat's `Change in Settings` (permissions ·
// preset), AGENTS' `Automation runs on`, AUTOMATION's `Check it in Agents` (agents · agent-<kind>).
//
// Web view (`plans/nostavio-web-view-link.md` §4): the WEBSITE block became the `Web view` page
// (`#/settings/web-view`; `website` still routes there): web-view.tsx (the switch, the code
// while linking, connected, failing, the confirm-once on turning off, the GitHub look-up's
// switch; Advanced: the website's address and `Connect by hand`, the old status address and
// token), web-view.logic.ts (pure, tested). Reads `useStatus().webView`; actions linkWebView,
// cancelWebView, unlinkWebView, setWebsiteToken, openUrl (only addresses the host checked, and
// the website's own `/privacy` and `/app`). Mock: host/mock-webview.ts, flag `webview=`.

export type SettingsViewProps = { page?: SettingsPageId; row?: string };
