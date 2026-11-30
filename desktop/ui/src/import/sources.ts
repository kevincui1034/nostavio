// The source rows of "Bring your work in" (round 5, area E): one row per file, folder, project
// search or GitHub user, each with its own progress and result line. A reducer and the words;
// pure, tested in sources.test.ts.

import type { ImportBatch, ImportSource } from "../host/gen";

/** How the host gets the file: by its path on the host PC, or its bytes (an upload). */
export type Via = { path: string } | { bytes: Uint8Array } | null;

export type SourceState =
  /** The rules are reading it. */
  | "reading"
  /** Read; the batch is in. */
  | "read"
  /** Read, but the reader scored itself low (a résumé): offers an AI read. */
  | "poor"
  /** The agent is reading it (the résumé fallback). */
  | "ai"
  /** The host refused or failed: the reason. */
  | "failed"
  /** Never sent: the window knows it cannot be read (an image, an old .doc). */
  | "unreadable";

export type SourceRow = {
  id: string;
  /** What the person sees: the file or folder name, `GitHub juno`, `Projects on this PC`. */
  name: string;
  /** `null` for an unreadable file. */
  source: ImportSource | null;
  via: Via;
  state: SourceState;
  batch: ImportBatch | null;
  /** Why it failed or cannot be read; an AI read's failure while still `poor`. */
  error: string | null;
  /** When the current read started (window clock, ms). */
  started: number;
  /** The agent of the fallback read, from the moment it starts. */
  aiReader: string | null;
};

export type SourcesAction =
  | { type: "add"; row: SourceRow }
  | { type: "read"; id: string; batch: ImportBatch }
  | { type: "failed"; id: string; reason: string }
  | { type: "retry"; id: string; at: number }
  | { type: "ai"; id: string; at: number; agent: string }
  | { type: "aiRead"; id: string; batch: ImportBatch }
  | { type: "aiFailed"; id: string; reason: string }
  | { type: "remove"; id: string };

/** The same thing read again replaces its row (same door and name). */
export function sameSource(a: SourceRow, b: SourceRow): boolean {
  if (a.source === null || b.source === null) return a.source === b.source && a.name === b.name;
  if (a.source.kind !== b.source.kind) return false;
  if (a.source.kind === "projects") return true;
  if (a.source.kind === "github" && b.source.kind === "github") return a.source.user.toLowerCase() === b.source.user.toLowerCase();
  return a.name === b.name;
}

/**
 * A résumé the rules read poorly is shown as `COULD NOT BE READ BY RULES` and offers `Read it
 * with AI`. The host decides it (`ReaderReport.poor`, one threshold on the host:
 * `ReaderReport::POOR_BELOW`); the window never compares the score.
 */
export function isPoor(batch: ImportBatch): boolean {
  return batch.source.kind === "resume" && batch.reader.poor;
}

export function sourcesReducer(rows: readonly SourceRow[], action: SourcesAction): SourceRow[] {
  const patch = (id: string, fn: (r: SourceRow) => SourceRow) => rows.map((r) => (r.id === id ? fn(r) : r));
  switch (action.type) {
    case "add": {
      const at = rows.findIndex((r) => sameSource(r, action.row));
      if (at < 0) return [...rows, action.row];
      const next = [...rows];
      next[at] = action.row;
      return next;
    }
    case "read":
      return patch(action.id, (r) => (r.state === "reading" ? { ...r, state: isPoor(action.batch) ? "poor" : "read", batch: action.batch, error: null, aiReader: null } : r));
    case "failed":
      return patch(action.id, (r) => (r.state === "reading" ? { ...r, state: "failed", batch: null, error: action.reason } : r));
    case "retry":
      return patch(action.id, (r) => (r.state === "failed" && r.source !== null ? { ...r, state: "reading", error: null, started: action.at } : r));
    case "ai":
      return patch(action.id, (r) => (r.state === "poor" ? { ...r, state: "ai", aiReader: action.agent, error: null, started: action.at } : r));
    case "aiRead":
      return patch(action.id, (r) => (r.state === "ai" ? { ...r, state: "read", batch: action.batch, error: null } : r));
    case "aiFailed":
      return patch(action.id, (r) => (r.state === "ai" ? { ...r, state: "poor", aiReader: null, error: action.reason } : r));
    case "remove":
      return rows.filter((r) => r.id !== action.id);
  }
}

/* ------------------------------------------------------------------ */
/* Words                                                               */
/* ------------------------------------------------------------------ */

const PLURAL: Record<string, string> = { REPOSITORY: "REPOSITORIES", "COVER POINT": "COVER POINTS" };

/** `1 JOB`, `3 JOBS`. */
export function count(n: number, word: string): string {
  return `${n} ${n === 1 ? word : (PLURAL[word] ?? `${word}S`)}`;
}

/** Every nonempty category, in result-line order. */
export function batchParts(batch: ImportBatch): string[] {
  const kinds = { job: 0, project: 0, education: 0 };
  let bullets = 0;
  for (const e of batch.entries) {
    kinds[e.kind] += 1;
    bullets += e.bullets.length;
  }
  const project = batch.source.kind === "github" ? "REPOSITORY" : "PROJECT";
  const parts: [number, string][] = [
    [kinds.job, "JOB"],
    [kinds.project, project],
    [kinds.education, "SCHOOL"],
    [bullets, "BULLET"],
    [batch.skills.length, "SKILL"],
    [batch.answers.length, "ANSWER"],
    [batch.coverPoints.length, "COVER POINT"],
    [batch.applications.length, "APPLICATION"],
  ];
  const shown = parts.filter(([n]) => n > 0).map(([n, w]) => count(n, w));
  if (shown.length === 0 && batch.identity.length > 0) shown.push(count(batch.identity.length, "FACT"));
  const skipped = batch.draftsSkipped ?? 0;
  if (skipped > 0) shown.push(`${count(skipped, "DRAFT")} SKIPPED`);
  return shown;
}

/** The mono result line under a row (`READ · 3 JOBS · 14 BULLETS · 22 SKILLS`). */
export function resultLine(row: SourceRow, seconds: number): string {
  switch (row.state) {
    case "reading":
      return row.source?.kind === "projects" ? `LOOKING ${seconds}s` : `READING ${seconds}s`;
    case "ai":
      return `${(row.aiReader ?? "the agent").toUpperCase()} IS READING ${seconds}s`;
    case "unreadable":
      return "NOT A FILE WE CAN READ";
    case "failed":
      switch (row.source?.kind) {
        case "github":
          return "GITHUB COULD NOT BE READ";
        case "projects":
          return "COULD NOT LOOK";
        case "notesFolder":
          return "NOT A FOLDER WE CAN READ";
        default:
          return "NOT A FILE WE CAN READ";
      }
    case "poor":
      return "COULD NOT BE READ BY RULES";
    case "read": {
      const b = row.batch;
      if (!b) return "READ";
      const head = row.aiReader ? `READ BY ${row.aiReader.toUpperCase()}` : b.source.kind === "projects" ? "FOUND" : "READ";
      const parts = batchParts(b);
      if (parts.length === 0) return b.source.kind === "github" || b.source.kind === "projects" ? `${head} · NONE FOUND` : `${head} · NOTHING TO ADD`;
      const skipped = b.notImported.length > 0 ? [`${b.notImported.length} NOT IMPORTED`] : [];
      return [head, ...parts, ...skipped].join(" · ");
    }
  }
}

/** Every batch read so far (poor reads included: nothing is used until confirmed). */
export function readBatches(rows: readonly SourceRow[]): ImportBatch[] {
  return rows.flatMap((r) => ((r.state === "read" || r.state === "poor") && r.batch ? [r.batch] : []));
}

/** Rows still reading (the review waits for them). */
export function stillReading(rows: readonly SourceRow[]): number {
  return rows.filter((r) => r.state === "reading" || r.state === "ai").length;
}
