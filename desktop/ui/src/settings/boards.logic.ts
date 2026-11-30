// Settings › BOARDS, pure: the live preview's states, the system tag, the sweep and failure
// words and the summary line. No React; tested in boards.logic.test.ts.

import type { BoardCandidate, BoardStatus, Portal } from "../host/gen";
import { agoWords } from "../host/time";

export const PORTAL_WORD: Record<Portal, string> = {
  greenhouse: "GREENHOUSE",
  lever: "LEVER",
  ashby: "ASHBY",
  workable: "WORKABLE",
  workday: "WORKDAY",
  phenom: "PHENOM",
  icims: "ICIMS",
  avature: "AVATURE",
  oracle: "ORACLE",
  smartrecruiters: "SMARTRECRUITERS",
  other: "OTHER",
};

/** What the field's preview line says while a link is typed. */
export type Preview =
  | { kind: "empty" }
  | { kind: "checking" }
  | { kind: "board"; words: string }
  | { kind: "added"; words: string }
  | { kind: "not"; words: string; reason: string }
  | { kind: "failed"; words: string; reason: string };

/**
 * The preview for `text`, given the resolver's answer for `answered` (the text it answered).
 * An answer for older text never shows: the line reads `CHECKING` until the current one lands.
 */
export function previewOf(text: string, answered: string | null, candidate: BoardCandidate | null, error: string | null = null): Preview {
  const t = text.trim();
  if (!t) return { kind: "empty" };
  if (answered !== t) return { kind: "checking" };
  if (error) return { kind: "failed", words: "COULD NOT CHECK", reason: error };
  if (!candidate) return { kind: "checking" };
  if (!candidate.board) return { kind: "not", words: "NOT A BOARD WE READ", reason: candidate.reason || "Not a careers page" };
  if (candidate.alreadyAdded) return { kind: "added", words: "ALREADY ADDED" };
  return { kind: "board", words: `${PORTAL_WORD[candidate.board.portal]} · ${candidate.board.board}` };
}

/** `Add` is on offer only for a board not in the list. */
export const canAdd = (p: Preview) => p.kind === "board";

/** `24 BOARDS · 6,512 OPEN`. */
export function summaryOf(boards: readonly Pick<BoardStatus, "openCount">[]): string {
  const open = boards.reduce((n, b) => n + Math.max(0, b.openCount), 0);
  return `${boards.length.toLocaleString("en-US")} ${boards.length === 1 ? "BOARD" : "BOARDS"} · ${open.toLocaleString("en-US")} OPEN`;
}

/** `SWEPT 2H AGO`, `SWEPT NOW`, `NEVER SWEPT`. */
export function sweptWords(lastSweep: string | null, now: number): string {
  if (!lastSweep) return "NEVER SWEPT";
  const a = agoWords(lastSweep, now);
  return a ? `SWEPT ${a}` : "NEVER SWEPT";
}

/** `FAILING · 3 SWEEPS` while the sweeps fail, else null. */
export function failingWords(b: Pick<BoardStatus, "failures" | "lastError">): string | null {
  if (b.failures <= 0) return null;
  return `FAILING · ${b.failures} ${b.failures === 1 ? "SWEEP" : "SWEEPS"}`;
}

/** A typed domain as the host keeps it (`https://www.Acme.example/jobs` → `acme.example`); null when it is not one. */
export function cleanDomain(text: string): string | null {
  const t = text
    .trim()
    .toLowerCase()
    .replace(/^https?:\/\//, "")
    .replace(/^www\./, "")
    .replace(/[/?#].*$/, "");
  if (!t) return "";
  return /^(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z][a-z0-9-]*$/.test(t) ? t : null;
}

/** Stable key of a board row. */
export const boardKey = (b: Pick<BoardStatus, "portal" | "board">) => `${b.portal}:${b.board}`;
