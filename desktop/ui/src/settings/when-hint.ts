// Settings › a search hit (or a link) on a row drawn only under a condition that does not hold
// now (round 7: the `ANSWERED FOR YOU` rows while Answers is `Ask me`). Instead of landing on
// nothing, the page lands on the row that decides it (Answers), focuses its control and shows
// one quiet line under it until the page changes. Pure landing rule, plus a tiny module store
// for the line. Tested in when-hint.test.ts.

import { useSyncExternalStore } from "react";
import type { AnswerMode } from "../host/gen";
import type { SettingsPageId } from "../shell/router";
import { rowDef } from "./pages";

/** The quiet line under Answers. */
export const WHEN_AUTOMATIC = "Shown when Answers is Automatic";

/** The row that decides whether an `automatic`-only row is drawn. */
export const DECIDING_ROW = "answers";

export type Landing = { row: string; hint: boolean };

/**
 * Where a route to `row` on `page` lands: the row itself, or, for a row drawn only while Answers
 * is Automatic when it is not (`answers` unknown while settings load: the row itself, which is
 * tried again until it draws), the Answers row with the hint.
 */
export function landing(page: SettingsPageId, row: string, answers: AnswerMode | null): Landing {
  const def = rowDef(page, row);
  if (def?.when === "automatic" && answers !== null && answers !== "automatic") {
    return { row: DECIDING_ROW, hint: true };
  }
  return { row, hint: false };
}

let hintPage: SettingsPageId | null = null;
const listeners = new Set<() => void>();

function emit() {
  listeners.forEach((fn) => fn());
}

/** Show the line on `page` (null: hide it). */
export function setWhenHint(page: SettingsPageId | null) {
  if (hintPage === page) return;
  hintPage = page;
  emit();
}

/** The page the line is shown on, if any. */
export function whenHint(): SettingsPageId | null {
  return hintPage;
}

export function useWhenHint(): SettingsPageId | null {
  return useSyncExternalStore(
    (fn) => {
      listeners.add(fn);
      return () => {
        listeners.delete(fn);
      };
    },
    whenHint,
    whenHint,
  );
}
