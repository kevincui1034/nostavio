// The applications list's `HISTORY · n` (round 5, area E; `plans/nostavio-round5-build.md`
// §2.3): past applications from imported trackers ("applied elsewhere"). The deck's applications
// are the host's applications only, so history is not mixed into them: it is its own section at
// the foot of the list, under the same search (company, role, status as written, notes) and the
// same chips (history rows count as sent: shown under `ALL` and `SENT`, an outcome chip narrows
// them as it narrows sent applications). Newest first, a row without a day last. Pure; tested
// in manifest-history.test.ts.

import type { Outcome, PastApplication } from "../host/gen";
import { fold, matchesWords, queryWords, type AppFilter } from "./manifest-filter.logic";

/** What the search reads for one history row, folded. */
export function historyText(h: Pick<PastApplication, "company" | "role" | "status" | "notes">): string {
  return fold(`${h.company} ${h.role} ${h.status} ${h.notes}`);
}

/** The history rows a filter lets through, newest first. */
export function historyShown(history: readonly PastApplication[], filter: AppFilter): PastApplication[] {
  if (filter.status !== "all" && filter.status !== "submitted") return [];
  const words = queryWords(filter.query);
  return history
    .filter((h) => filter.outcome === null || h.outcome === filter.outcome)
    .filter((h) => words.length === 0 || matchesWords(historyText(h), words))
    .sort((a, b) => (b.date ?? "").localeCompare(a.date ?? ""));
}

const OUTCOME_WORD: Record<Outcome, string> = {
  waiting: "WAITING",
  interviewing: "INTERVIEW",
  offer: "OFFER",
  rejected: "REJECTED",
  noReply: "NO REPLY",
  withdrawn: "WITHDRAWN",
};

const MONTHS = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

/** The row's mono end: `12 AUG · REJECTED` (the year when not this one; the status as written without an outcome). */
export function historyState(h: Pick<PastApplication, "date" | "outcome" | "status">, thisYear: number): string {
  const m = h.date?.match(/^(\d{4})-(\d{2})-(\d{2})$/);
  const when = m ? `${Number(m[3])} ${MONTHS[Number(m[2]) - 1] ?? ""}${Number(m[1]) === thisYear ? "" : ` ${m[1]}`}` : "";
  const what = h.outcome ? OUTCOME_WORD[h.outcome] : h.status.trim().toUpperCase();
  return [when, what].filter(Boolean).join(" · ");
}
