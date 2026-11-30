// Which sheet the dossier's pile opens on, and the order of the rest. Pure; tested in
// front-sheet.test.ts.

import type { DeckApp, SheetId } from "./model";

type FrontInput = Pick<DeckApp, "status" | "stage" | "resume" | "needs">;

/** Every sheet of the pile (a sheet named in a link must be one of these). */
export const SHEET_IDS: readonly SheetId[] = ["proof", "resume", "answers", "log", "track", "posting"];

/**
 * Front sheet: submitted → Proof; tailoring, or a version waiting → Résumé; questions → Answers;
 * else Log.
 */
export function frontSheetOf(app: FrontInput): SheetId {
  if (app.status === "submitted") return "proof";
  if (app.resume.awaitingApproval || app.needs.some((n) => n.kind === "approveVersion")) return "resume";
  if (app.stage === "tailor" && (app.status === "flying" || app.status === "needs-you")) return "resume";
  if (app.needs.some((n) => n.kind === "question")) return "answers";
  return "log";
}

/** The pile's first order: the front sheet, then the rest. `asked`: a sheet a link named
 * (`#/deck/a/<id>/track`) comes to the front instead; anything else keeps the usual order. */
export function initialOrder(app: FrontInput, asked: SheetId | null = null): SheetId[] {
  const front = asked && SHEET_IDS.includes(asked) ? asked : frontSheetOf(app);
  // Round 3: TRACK and POSTING sit at the back until owner G decides when they come forward.
  const rest: SheetId[] =
    front === "proof" ? ["resume", "answers", "log", "track", "posting"] : ["log", "answers", "resume", "proof", "track", "posting"];
  return [front, ...rest.filter((s) => s !== front)];
}
