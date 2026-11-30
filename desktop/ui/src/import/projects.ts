// The found-projects checklist (round 5, area E; `import-simplify` §2.2, §2.3): every project
// `Find my projects` or GitHub found, ticked to include, with a filter, `Tick all` / `None` and a
// window over the rows (fast with hundreds). Pure; tested in projects.test.ts.

import type { FactCard, FoundEntry, ImportBatch } from "../host/gen";

export type ProjectFrom = "pc" | "github";

export type FoundProject = {
  /** `pc:saltwatersync`, `github:buoyfeed`. */
  key: string;
  entry: FoundEntry;
  from: ProjectFrom;
  ticked: boolean;
};

export type ProjectsState = { items: FoundProject[]; filter: string };

export const NO_PROJECTS: ProjectsState = { items: [], filter: "" };

export type ProjectsAction =
  | { type: "found"; batch: ImportBatch }
  | { type: "tick"; key: string }
  | { type: "tickAll" }
  | { type: "none" }
  | { type: "filter"; text: string }
  | { type: "drop"; from: ProjectFrom };

/** Letters and digits only, lower case (`Saltwater-Sync` → `saltwatersync`). */
export function keyOf(name: string): string {
  return name.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "");
}

const fromOf = (batch: ImportBatch): ProjectFrom | null => (batch.source.kind === "projects" ? "pc" : batch.source.kind === "github" ? "github" : null);

/** Ticked at first: clearly the person's own work (most of the commits are theirs). */
export function tickedAtFirst(entry: FoundEntry): boolean {
  const share = entry.facts?.yourShare;
  return share !== null && share !== undefined && share >= 50;
}

/** The words a project is found by (name, line, stack, languages), lower case. */
function haystack(e: FoundEntry): string {
  const f = e.facts;
  return [e.name, e.summary, ...e.skills, ...(f?.stack ?? []), ...(f?.languages.map((l) => l.language) ?? []), f?.readmeLine ?? ""].join(" ").toLowerCase();
}

/** The rows the filter keeps (every word must match). */
export function visibleProjects(state: ProjectsState): FoundProject[] {
  const words = state.filter.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return state.items;
  return state.items.filter((p) => {
    const hay = haystack(p.entry);
    return words.every((w) => hay.includes(w));
  });
}

export function projectsReducer(state: ProjectsState, action: ProjectsAction): ProjectsState {
  switch (action.type) {
    case "found": {
      const from = fromOf(action.batch);
      if (!from) return state;
      const held = new Map(state.items.map((p) => [p.key, p]));
      // A new search from the same door replaces its rows (ticks kept for what is found again).
      const kept = state.items.filter((p) => p.from !== from);
      const found: FoundProject[] = [];
      const seen = new Set<string>();
      for (const entry of action.batch.entries) {
        if (entry.kind !== "project") continue;
        const key = `${from}:${keyOf(entry.name)}`;
        if (seen.has(key)) continue;
        seen.add(key);
        found.push({ key, entry, from, ticked: held.get(key)?.ticked ?? tickedAtFirst(entry) });
      }
      return { ...state, items: [...kept, ...found] };
    }
    case "tick":
      return { ...state, items: state.items.map((p) => (p.key === action.key ? { ...p, ticked: !p.ticked } : p)) };
    case "tickAll":
    case "none": {
      const on = action.type === "tickAll";
      const shown = new Set(visibleProjects(state).map((p) => p.key));
      return { ...state, items: state.items.map((p) => (shown.has(p.key) ? { ...p, ticked: on } : p)) };
    }
    case "filter":
      return { ...state, filter: action.text };
    case "drop":
      return { ...state, items: state.items.filter((p) => p.from !== action.from) };
  }
}

export function tickedCount(state: ProjectsState): number {
  return state.items.reduce((n, p) => n + (p.ticked ? 1 : 0), 0);
}

/**
 * The batches as the review takes them: a projects or GitHub batch keeps only its ticked
 * projects, and only the skills seen in them (or in none in particular).
 */
export function withTicked(batches: readonly ImportBatch[], state: ProjectsState): ImportBatch[] {
  const ticked = new Set(state.items.filter((p) => p.ticked).map((p) => p.key));
  return batches.flatMap((b) => {
    const from = fromOf(b);
    if (!from) return [b];
    const entries = b.entries.filter((e) => ticked.has(`${from}:${keyOf(e.name)}`));
    if (entries.length === 0) return [];
    const names = new Set(entries.map((e) => keyOf(e.name)));
    const all = new Set(b.entries.map((e) => keyOf(e.name)));
    const skills = b.skills.flatMap((s) => {
      if (s.seenIn.length === 0) return [s];
      const seenIn = s.seenIn.filter((w) => !all.has(keyOf(w)) || names.has(keyOf(w)));
      return seenIn.length > 0 ? [{ ...s, seenIn }] : [];
    });
    return [{ ...b, entries, skills }];
  });
}

/* ------------------------------------------------------------------ */
/* Words                                                               */
/* ------------------------------------------------------------------ */

const MONTHS = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

function monthYear(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : `${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
}

/** `FEB 2025 – NOV 2026`; one end when both fall in the same month; `""` when unknown. */
export function datesLine(f: FactCard | null): string {
  if (!f) return "";
  const a = f.firstChange ? monthYear(f.firstChange) : "";
  const b = f.lastChange ? monthYear(f.lastChange) : "";
  if (!a && !b) return "";
  if (!a || !b || a === b) return a || b;
  return `${a} – ${b}`;
}

/** `YOURS · 92% OF 345 COMMITS`, `345 COMMITS`, or `""` (no history). */
export function yoursLine(f: FactCard | null): string {
  if (!f || f.commits === null) return "";
  const commits = `${f.commits} COMMIT${f.commits === 1 ? "" : "S"}`;
  return f.yourShare === null ? commits : `YOURS · ${f.yourShare}% OF ${commits}`;
}

/** The stack as chips: frameworks and tools first, then the languages not already named. */
export function stackChips(e: FoundEntry, max = 6): string[] {
  const f = e.facts;
  const out: string[] = [];
  const add = (s: string) => {
    if (s && !out.some((o) => o.toLowerCase() === s.toLowerCase())) out.push(s);
  };
  f?.languages.forEach((l) => add(l.language));
  f?.stack.forEach(add);
  e.skills.forEach(add);
  return out.slice(0, max);
}

/* ------------------------------------------------------------------ */
/* Windowing                                                           */
/* ------------------------------------------------------------------ */

export type Slice = { start: number; end: number; top: number; bottom: number };

/**
 * The rows to draw for a scroller of fixed-height rows: `[start, end)` and the spacer heights
 * above and below. `overscan` rows either side keep a fast scroll from showing gaps.
 */
export function windowSlice(scrollTop: number, viewport: number, rowH: number, count: number, overscan = 4): Slice {
  if (count === 0 || rowH <= 0) return { start: 0, end: 0, top: 0, bottom: 0 };
  const first = Math.max(0, Math.floor(Math.max(0, scrollTop) / rowH) - overscan);
  const last = Math.min(count, Math.ceil((Math.max(0, scrollTop) + Math.max(0, viewport)) / rowH) + overscan);
  const start = Math.min(first, count);
  const end = Math.max(start, last);
  return { start, end, top: start * rowH, bottom: (count - end) * rowH };
}
