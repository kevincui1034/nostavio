// The TRACK sheet's pure logic (spec §6.3): the outcome track's states, the follow-up's due
// state, the no-reply suggestion, days and dates for the small date fields, and the words the
// manifest shares. No React; tested in track.logic.test.ts.

import type { AppSource, Outcome, Tracking } from "../../host/gen";

/** The main line, in order: sent, then an interview, then an offer. */
export const MAIN: readonly Outcome[] = ["waiting", "interviewing", "offer"];
/** Where it can end, branching below the main line. */
export const ENDS: readonly Outcome[] = ["rejected", "noReply", "withdrawn"];

/** The node's label. `waiting` is drawn as `Sent`: sent, nothing heard yet. */
export const OUTCOME_LABEL: Record<Outcome, string> = {
  waiting: "Sent",
  interviewing: "Interview",
  offer: "Offer",
  rejected: "Rejected",
  noReply: "No reply",
  withdrawn: "Withdrawn",
};

/** The mono word (manifest rows, the CSV). */
export const OUTCOME_WORD: Record<Outcome, string> = {
  waiting: "WAITING",
  interviewing: "INTERVIEW",
  offer: "OFFER",
  rejected: "REJECTED",
  noReply: "NO REPLY",
  withdrawn: "WITHDRAWN",
};

export const SOURCE_WORD: Record<AppSource, string> = {
  jobs: "FROM JOBS",
  link: "FROM A LINK",
  pad: "FROM THE PAD",
  company: "FROM COMPANY ROLES",
};

export const NOTES_MAX = 4000;
/** The counter shows from here on. */
export const NOTES_WARN = 3600;

export const isEnd = (o: Outcome) => ENDS.includes(o);

/** Order along the track: the main line 0..2, every end state 3. */
export function rank(o: Outcome): number {
  return isEnd(o) ? 3 : MAIN.indexOf(o);
}

/** Picking `pick` while `current` stands goes back along the track (asks once). */
export function isEarlier(current: Outcome | null, pick: Outcome): boolean {
  if (current === null) return false;
  return rank(pick) < rank(current);
}

/**
 * `current`: the cobalt ring. `passed`: an ink disc with a check. `todo`: hollow, not yet.
 * `beyond`: a main-line node past an end state (greyed). `idle`: an end state not reached.
 */
export type NodeState = "current" | "passed" | "todo" | "beyond" | "idle";
/** The wire after a main-line node: to a reached node, still open, or past an end (grey). */
export type WireState = "done" | "todo" | "beyond";

export type TrackView = {
  /** The application was sent (the track is live). */
  sent: boolean;
  /** The outcome standing now (`waiting` once sent with nothing heard), `null` before. */
  current: Outcome | null;
  /** The main-line node an end state branched from. */
  from: number;
  ended: boolean;
  nodes: Record<Outcome, { state: NodeState; at: string | null }>;
  /** Wires after MAIN[0] and MAIN[1]. */
  wires: [WireState, WireState];
};

type Row = Pick<Tracking, "outcome" | "outcomeAt" | "history">;

/** When `o` was last entered (the history is oldest first). */
function lastAt(row: Row | null, o: Outcome): string | null {
  if (!row) return null;
  for (let i = row.history.length - 1; i >= 0; i--) if (row.history[i].outcome === o) return row.history[i].at;
  return null;
}

/**
 * The outcome track for one application. `sentAt` dates `Sent` when the history has no entry
 * (the proof's time). Nothing is inferred beyond what the row says, except that a sent
 * application stands at `Sent` until the user records more.
 */
export function outcomeTrack(row: Row | null | undefined, sent: boolean, sentAt: string | null): TrackView {
  const r = row ?? null;
  const nodes = {} as TrackView["nodes"];
  for (const o of [...MAIN, ...ENDS]) nodes[o] = { state: isEnd(o) ? "idle" : "todo", at: null };
  if (!sent) return { sent, current: null, from: 0, ended: false, nodes, wires: ["todo", "todo"] };

  const current: Outcome = r?.outcome ?? "waiting";
  const ended = isEnd(current);
  // The main-line state the track stood on last (going back along the line moves it back).
  let from = 0;
  if (ended) {
    for (const h of r?.history ?? []) if (!isEnd(h.outcome)) from = MAIN.indexOf(h.outcome);
  } else from = MAIN.indexOf(current);

  MAIN.forEach((o, i) => {
    const state: NodeState = !ended && i === from ? "current" : i <= from ? "passed" : ended ? "beyond" : "todo";
    const at = state === "todo" || state === "beyond" ? null : i === 0 ? (lastAt(r, o) ?? sentAt) : lastAt(r, o);
    nodes[o] = { state, at: state === "current" ? (r?.outcomeAt ?? at) : at };
  });
  if (ended) nodes[current] = { state: "current", at: r?.outcomeAt ?? lastAt(r, current) };

  const wire = (i: number): WireState => (i < from ? "done" : ended ? "beyond" : "todo");
  return { sent, current, from, ended, nodes, wires: [wire(0), wire(1)] };
}

/* ------------------------------------------------------------------ */
/* Days                                                               */
/* ------------------------------------------------------------------ */

const DAY_RE = /^(\d{4})-(\d{2})-(\d{2})$/;

/** `YYYY-MM-DD` of an instant in this PC's calendar. */
export function localDay(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** Whole days from `a` to `b` (both `YYYY-MM-DD`); NaN when either is not a day. */
export function daysBetween(a: string, b: string): number {
  const ma = DAY_RE.exec(a);
  const mb = DAY_RE.exec(b);
  if (!ma || !mb) return Number.NaN;
  const ta = Date.UTC(+ma[1], +ma[2] - 1, +ma[3]);
  const tb = Date.UTC(+mb[1], +mb[2] - 1, +mb[3]);
  return Math.round((tb - ta) / 86_400_000);
}

export type FollowUp = { state: "none" } | { state: "later"; days: number } | { state: "today" } | { state: "overdue"; days: number };

/** Where a follow-up day stands against today (both local days). */
export function followUpState(day: string | null | undefined, today: string): FollowUp {
  if (!day) return { state: "none" };
  const d = daysBetween(today, day);
  if (Number.isNaN(d)) return { state: "none" };
  if (d > 0) return { state: "later", days: d };
  if (d === 0) return { state: "today" };
  return { state: "overdue", days: -d };
}

/** The follow-up's mono words: `IN 4 DAYS`, `DUE TODAY`, `OVERDUE 3D`. */
export function followUpWords(f: FollowUp): string {
  switch (f.state) {
    case "none":
      return "";
    case "later":
      return f.days === 1 ? "TOMORROW" : `IN ${f.days} DAYS`;
    case "today":
      return "DUE TODAY";
    case "overdue":
      return `OVERDUE ${f.days}D`;
  }
}

/** A due follow-up: today or before. */
export const isDue = (f: FollowUp) => f.state === "today" || f.state === "overdue";

/** The value a date field shows for an instant (local day), `""` for none. */
export function dayOfIso(iso: string | null | undefined): string {
  if (!iso) return "";
  const t = Date.parse(iso);
  return Number.isNaN(t) ? "" : localDay(t);
}

const MON = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

/** `2026-11-24` → `24 NOV` (with the year when it is not `thisYear`). */
export function shortDay(day: string, thisYear?: number): string {
  const m = DAY_RE.exec(day);
  if (!m) return "";
  const year = +m[1];
  const base = `${+m[3]} ${MON[+m[2] - 1]}`;
  return thisYear !== undefined && year !== thisYear ? `${base} ${year}` : base;
}

/** A local day as an instant (local noon, so no zone moves it to another day). */
export function isoOfDay(day: string): string | null {
  const m = DAY_RE.exec(day);
  if (!m) return null;
  const d = new Date(+m[1], +m[2] - 1, +m[3], 12, 0, 0);
  return Number.isNaN(d.getTime()) ? null : d.toISOString().replace(/\.\d{3}Z$/, "Z");
}

/* ------------------------------------------------------------------ */
/* The no-reply suggestion (suggested only, never written)            */
/* ------------------------------------------------------------------ */

/** The host says the suggestion is due, nothing was heard, and the time has come. */
export function noReplyDue(row: Pick<Tracking, "outcome" | "noReplyAfter"> | null | undefined, now: number): boolean {
  if (!row?.noReplyAfter) return false;
  if (row.outcome !== null && row.outcome !== "waiting") return false;
  const t = Date.parse(row.noReplyAfter);
  return !Number.isNaN(t) && t <= now;
}

/** Days the suggestion waited, for `No reply in 30 days`: the setting, else from the sent day. */
export function noReplyDays(setting: number | null | undefined, sentAt: string | null, noReplyAfter: string | null): number {
  if (setting && setting > 0) return setting;
  if (sentAt && noReplyAfter) {
    const d = Math.round((Date.parse(noReplyAfter) - Date.parse(sentAt)) / 86_400_000);
    if (Number.isFinite(d) && d > 0) return d;
  }
  return 30;
}

/** The notes' quiet counter (`3,812 / 4,000`), only near the limit. */
export function notesCounter(length: number): string | null {
  if (length < NOTES_WARN) return null;
  return `${length.toLocaleString("en-US")} / ${NOTES_MAX.toLocaleString("en-US")}`;
}

/* ------------------------------------------------------------------ */
/* Manifest                                                           */
/* ------------------------------------------------------------------ */

/** The word a sent row shows in place of its time, once past `Waiting`. */
export function rowOutcomeWord(outcome: Outcome | null): string | null {
  return outcome && outcome !== "waiting" ? OUTCOME_WORD[outcome] : null;
}

/**
 * `STEP 3/7` (manifest) or `STEP 3 OF 7` (dossier). When the site gives no total: the dossier
 * names the step by its title (`MY EXPERIENCE`), the manifest says `STEP 3`.
 */
export function stepWords(w: { step: number; of: number | null; label?: string } | null | undefined, long = false): string | null {
  if (!w) return null;
  if (w.of === null) {
    const title = long ? (w.label ?? "").trim().toUpperCase() : "";
    return title || `STEP ${w.step}`;
  }
  return long ? `STEP ${w.step} OF ${w.of}` : `STEP ${w.step}/${w.of}`;
}

/** An export's size for its mono line: `840 B`, `2.1 KB`, `1.4 MB`. */
export function sizeWords(bytes: number): string {
  const b = Math.max(0, Math.round(bytes));
  if (b < 1000) return `${b} B`;
  if (b < 1_000_000) return `${(b / 1000).toFixed(b < 10_000 ? 1 : 0)} KB`;
  return `${(b / 1_000_000).toFixed(1)} MB`;
}
