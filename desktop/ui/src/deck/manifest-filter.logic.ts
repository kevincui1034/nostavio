// The applications list's search and filter chips (round 4, D15), pure. The search matches the
// company, the role and the tracking notes, case-insensitive with diacritics folded, every word
// of the query somewhere in them. One status chip at a time (`ALL`, `IN FLIGHT`, `NEEDS YOU`,
// `SENT`, `STOPPED`); the outcome chips (`INTERVIEW`, `OFFER`, `REJECTED`, `NO REPLY`) narrow
// within `SENT`. Counts are over what the search lets through. Tested in manifest-filter.test.ts.

import type { Outcome } from "../host/gen";
import type { DeckApp, Status } from "./model";

export type StatusChip = "all" | "flying" | "needs-you" | "submitted" | "stopped";
export type OutcomeChip = Extract<Outcome, "interviewing" | "offer" | "rejected" | "noReply">;

export type AppFilter = { query: string; status: StatusChip; outcome: OutcomeChip | null };

export const NO_FILTER: AppFilter = { query: "", status: "all", outcome: null };

export const STATUS_CHIPS: { id: StatusChip; label: string }[] = [
  { id: "all", label: "ALL" },
  { id: "flying", label: "IN FLIGHT" },
  { id: "needs-you", label: "NEEDS YOU" },
  { id: "submitted", label: "SENT" },
  { id: "stopped", label: "STOPPED" },
];

export const OUTCOME_CHIPS: { id: OutcomeChip; label: string }[] = [
  { id: "interviewing", label: "INTERVIEW" },
  { id: "offer", label: "OFFER" },
  { id: "rejected", label: "REJECTED" },
  { id: "noReply", label: "NO REPLY" },
];

const OUTCOME_IDS = new Set<string>(OUTCOME_CHIPS.map((c) => c.id));

export type ChipCounts = Record<StatusChip | OutcomeChip, number>;

/** Letters NFD does not take apart. */
const FOLD: Record<string, string> = { ø: "o", ł: "l", đ: "d", ð: "d", þ: "th", ß: "ss", æ: "ae", œ: "oe", ı: "i" };

/** Lower case, diacritics folded (`Zürich` → `zurich`, `Łódź` → `lodz`), spaces collapsed. */
export function fold(text: string): string {
  return text
    .toLowerCase()
    .normalize("NFD")
    .replace(/\p{M}+/gu, "")
    .replace(/[øłđðþßæœı]/g, (ch) => FOLD[ch] ?? ch)
    .replace(/\s+/g, " ")
    .trim();
}

/** What the search reads for one application: company, role and notes, folded once. */
export function searchText(app: Pick<DeckApp, "company" | "role">, notes = ""): string {
  return fold(`${app.company} ${app.role} ${notes}`);
}

/** The query's words, folded; empty when there is nothing to search for. */
export function queryWords(query: string): string[] {
  const q = fold(query);
  return q ? q.split(" ") : [];
}

/** Every word somewhere in the text (a word may be part of a longer one: `eng` finds `Engineer`). */
export function matchesWords(text: string, words: string[]): boolean {
  return words.every((w) => text.includes(w));
}

export function matchesStatus(app: Pick<DeckApp, "status">, status: StatusChip | Status): boolean {
  if (status === "all") return true;
  if (status === "flying") return app.status === "flying" || app.status === "queued";
  return app.status === status;
}

export function matchesOutcome(app: Pick<DeckApp, "status" | "outcome">, outcome: OutcomeChip | null): boolean {
  return outcome === null || (app.status === "submitted" && app.outcome === outcome);
}

/** The outcome chips show once any sent application has one of their outcomes. */
export function hasOutcomes(apps: Pick<DeckApp, "status" | "outcome">[]): boolean {
  return apps.some((a) => a.status === "submitted" && a.outcome !== null && OUTCOME_IDS.has(a.outcome));
}

/** Each chip's count among the applications the search lets through. */
export function chipCounts(apps: Pick<DeckApp, "status" | "outcome">[]): ChipCounts {
  const c: ChipCounts = { all: 0, flying: 0, "needs-you": 0, submitted: 0, stopped: 0, interviewing: 0, offer: 0, rejected: 0, noReply: 0 };
  for (const a of apps) {
    c.all += 1;
    if (a.status === "flying" || a.status === "queued") c.flying += 1;
    else if (a.status === "needs-you") c["needs-you"] += 1;
    else if (a.status === "submitted") {
      c.submitted += 1;
      if (a.outcome !== null && OUTCOME_IDS.has(a.outcome)) c[a.outcome as OutcomeChip] += 1;
    } else c.stopped += 1;
  }
  return c;
}

/**
 * The list and the chart under a filter: the applications the search lets through (for the
 * counts) and those that also pass the chips (shown), both in the order given. `textOf` gives
 * each application's search text (`searchText`), computed once per application elsewhere.
 */
export function applyFilter<A extends Pick<DeckApp, "id" | "status" | "outcome">>(
  apps: A[],
  filter: AppFilter,
  textOf: (app: A) => string,
): { searched: A[]; shown: A[] } {
  const words = queryWords(filter.query);
  const searched = words.length === 0 ? apps : apps.filter((a) => matchesWords(textOf(a), words));
  const chips = filter.status !== "all" || filter.outcome !== null;
  const shown = chips ? searched.filter((a) => matchesStatus(a, filter.status) && matchesOutcome(a, filter.outcome)) : searched;
  return { searched, shown };
}

/** A status chip pressed: it alone is on (an outcome is dropped). */
export function pickStatus(filter: AppFilter, status: StatusChip): AppFilter {
  return { ...filter, status, outcome: null };
}

/** An outcome chip pressed: on within `SENT`, or off again (back to all of `SENT`). */
export function pickOutcome(filter: AppFilter, outcome: OutcomeChip): AppFilter {
  return filter.outcome === outcome ? { ...filter, outcome: null } : { ...filter, status: "submitted", outcome };
}

/** A tally cell pressed: its status, or all again when it was already on. */
export function pickTally(filter: AppFilter, status: Status): AppFilter {
  const chip: StatusChip = status === "queued" ? "flying" : status;
  return pickStatus(filter, filter.status === chip && filter.outcome === null ? "all" : chip);
}

/** The tally cell that reads as pressed (`null`: none of the three). */
export function tallyOf(filter: AppFilter): Status | null {
  return filter.status === "flying" || filter.status === "needs-you" || filter.status === "submitted" ? filter.status : null;
}

/** Anything narrowing the list (the empty result offers `Clear`). */
export function isFiltering(filter: AppFilter): boolean {
  return queryWords(filter.query).length > 0 || filter.status !== "all" || filter.outcome !== null;
}

/** A key press meant for the page, not typed into a field (`/` focuses the search). */
export function isPageKey(event: Pick<KeyboardEvent, "defaultPrevented" | "altKey" | "ctrlKey" | "metaKey" | "target">): boolean {
  if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return false;
  const t = event.target as (Element & { isContentEditable?: boolean }) | null;
  if (!t || typeof t.closest !== "function") return true;
  return !(t.closest("input, textarea, select, [contenteditable='true']") || t.isContentEditable);
}
