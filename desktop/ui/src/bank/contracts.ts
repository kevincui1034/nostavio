// Bank — owned by area 3 (Bank and boarding): `bank/*`.
//
// Route: `#/bank` or `#/bank/<sheet>` (round 5: you, work, skills, answers, template; the round 4
// names profile, forms → you and experience, sources → work redirect, shell/router.ts
// `bankSheetOf`); the front sheet follows the route (navigate(..., "replace") on a tab).
// Files: bank.tsx (the stage: left column, pile), stub.tsx (the résumé stub; `Bring your work in`
// opens `#/import`), you.tsx (+ you.logic.ts; its form sections in forms.tsx), experience.tsx
// (WORK, with sources.tsx's SOURCES strip), skills.tsx, answers.tsx, template.tsx (five sheets),
// parts.tsx (sheet head, in-place editor, SAVED, long-call line, failure, sheet states),
// model.ts (counts, category guess, marks, bold runs, barcode; tested in model.test.ts).
// Reads: useBank (BankSnapshot: view, versions, repos), useSettings (template), useConn (on a
// remote PC: import, template file, local folders and the folder picker read `ON THAT PC ONLY`;
// an `https://` link still connects), useLong(LONG.import / template / connectRepo /
// syncRepo(id)), useNow (sync ages).
// Actions: pickFile, importResume (long), updateBank(identity | profile | upsertNote patch),
// addSkill, removeSkill, confirmSkill, dismissSkill, connectRepo (long), syncRepo (long),
// removeRepo, setAnswer, removeAnswer, rebuildTemplate (long), approveTemplate, saveSettings
// (choosing the active template), openPath (template preview files), refreshAll (Try again).
// Pile: deck/pile (six sheets; tuned with --rise, --depth, --head, --sheet-h, --tab-gap, --tab-pad).
// Mock flags: `bank=<sheet>`, `state=first-run` (empty bank), `state=remote`, `load=failed`,
// `longfail=import,repo,sync,template`, `slow`.

import type { BankSheet, OldBankSheet } from "../shell/router";

/** An old sheet name (round 4) is redirected to its new home (`bankSheetOf`). */
export type BankViewProps = { sheet: BankSheet | OldBankSheet | null };
