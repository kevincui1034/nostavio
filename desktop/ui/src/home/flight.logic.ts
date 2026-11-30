// Home's "In flight", pure: the applications running or queued, as the deck counts them under
// `IN FLIGHT` (`matchesStatus(app, "flying")`), in the deck's order (`sortApps`: the furthest
// along first, then the queue by place), at most four, each with a mono word for where it is.
// Tested in flight.logic.test.ts.

import { matchesStatus } from "../deck/manifest-filter.logic";
import { sortApps, type DeckApp } from "../deck/model";
import { stepWords } from "../deck/sheets/track.logic";

export const FLIGHT_SHOWN = 4;

const STAGE_WORD: Record<DeckApp["stage"], string> = {
  read: "READING THE POSTING",
  tailor: "TAILORING THE RÉSUMÉ",
  fill: "FILLING THE FORM",
  submit: "SENDING",
};

/** `FILLING THE FORM`, `STEP 3 OF 7`, `QUEUED 2`. */
export function flightWord(app: Pick<DeckApp, "status" | "stage" | "queuePosition" | "wizard">): string {
  if (app.status === "queued") return app.queuePosition ? `QUEUED ${app.queuePosition}` : "QUEUED";
  return stepWords(app.wizard) ?? STAGE_WORD[app.stage];
}

export function inFlightOf(apps: readonly DeckApp[]): { shown: DeckApp[]; total: number } {
  const flying = sortApps(apps.filter((a) => matchesStatus(a, "flying")));
  return { shown: flying.slice(0, FLIGHT_SHOWN), total: flying.length };
}
