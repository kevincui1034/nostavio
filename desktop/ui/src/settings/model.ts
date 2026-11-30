// Settings, pure: number parsing (`150k`), list edits, the usage gauge, and the reducer behind
// each section's `SAVED` / failure line. The value itself lives in the store: `saveSettings`
// writes it at once and puts the old value back when the host refuses.

import type { HostError } from "../host/transport";
import type { UsageSummary, WorkMode } from "../host/gen";

/* ------------------------------------------------------------------ */
/* Numbers                                                            */
/* ------------------------------------------------------------------ */

export type Parsed = { ok: true; value: number | null } | { ok: false };

/**
 * A typed amount: `150000`, `150,000`, `150 000`, `150k`, `1.5m`, `$150K`. Empty is `null`
 * (none). Negative or unreadable input is not ok.
 */
export function parseAmount(text: string): Parsed {
  const t = text.trim().toLowerCase().replace(/[$€£\s_]/g, "").replace(/,/g, "");
  if (t === "") return { ok: true, value: null };
  const m = /^(\d+(?:\.\d+)?|\.\d+)([km]?)$/.exec(t);
  if (!m) return { ok: false };
  const n = Number(m[1]) * (m[2] === "k" ? 1_000 : m[2] === "m" ? 1_000_000 : 1);
  if (!Number.isFinite(n)) return { ok: false };
  return { ok: true, value: Math.round(n) };
}

/** A whole number within bounds (`pacing`). Empty and unreadable are not ok. */
export function parseCount(text: string, min: number, max: number): Parsed {
  const p = parseAmount(text);
  if (!p.ok || p.value === null || p.value < min || p.value > max) return { ok: false };
  return p;
}

/** `150000` → `150,000`. */
export function formatAmount(n: number | null): string {
  if (n === null) return "";
  return Math.round(n).toLocaleString("en-US");
}

/** `263500` → `264K`; `1250000` → `1.3M`; `950` → `950`. */
export function formatTokens(n: number): string {
  const v = Math.max(0, n);
  if (v >= 1_000_000) {
    const m = v / 1_000_000;
    return `${m >= 10 ? Math.round(m) : Math.round(m * 10) / 10}M`;
  }
  if (v >= 1_000) return `${Math.round(v / 1_000)}K`;
  return String(Math.round(v));
}

/* ------------------------------------------------------------------ */
/* Lists                                                              */
/* ------------------------------------------------------------------ */

/** The most roles and places (round 4: the host's `Preferences::MAX_ROLES` / `MAX_LOCATIONS`). */
export const MAX_LIST = 10;

/** Add to a short list (roles, places): trimmed, no case-blind duplicates, at most `max`. */
export function addItem(list: readonly string[], item: string, max = MAX_LIST): string[] {
  const v = item.trim().replace(/\s+/g, " ");
  if (!v || list.length >= max || list.some((x) => x.toLowerCase() === v.toLowerCase())) return [...list];
  return [...list, v];
}

export function removeItem(list: readonly string[], item: string): string[] {
  return list.filter((x) => x !== item);
}

export const WORK_MODES: { mode: WorkMode; label: string }[] = [
  { mode: "remote", label: "Remote" },
  { mode: "hybrid", label: "Hybrid" },
  { mode: "onsite", label: "On-site" },
];

/** Toggle a work mode; at least one stays on. Keeps the canonical order. */
export function toggleMode(modes: readonly WorkMode[], mode: WorkMode): WorkMode[] {
  const on = modes.includes(mode);
  if (on && modes.length === 1) return [...modes];
  const next = on ? modes.filter((m) => m !== mode) : [...modes, mode];
  return WORK_MODES.map((w) => w.mode).filter((m) => next.includes(m));
}

/* ------------------------------------------------------------------ */
/* Usage                                                              */
/* ------------------------------------------------------------------ */

/**
 * The ring gauge: today's tokens against the budget. The outer ring fills to one budget; what
 * passes it fills a thinner inner lap (capped at a second budget). `null` without a budget.
 */
export function gauge(today: number, budget: number | null): { first: number; second: number; times: number } | null {
  if (budget === null || budget <= 0) return null;
  const times = Math.max(0, today) / budget;
  return { first: Math.min(1, times), second: Math.max(0, Math.min(1, times - 1)), times };
}

/** Share of applications whose résumé needed no AI, as a whole percent. */
export function noAiShare(u: Pick<UsageSummary, "applications" | "noAiApplications">): number | null {
  if (u.applications <= 0) return null;
  return Math.round((100 * u.noAiApplications) / u.applications);
}

/* ------------------------------------------------------------------ */
/* Save marks: `SAVED` by a heading, or the reason it failed           */
/* ------------------------------------------------------------------ */

export type SectionId = "matching" | "looking" | "rules" | "assembly" | "submission" | "answersForYou" | "pacing" | "usage" | "automation" | "claude" | "chrome" | "webView" | "about" | "updates";

export type Mark = { state: "saving"; seq: number } | { state: "saved"; seq: number } | { state: "failed"; seq: number; reason: string };

export type Marks = Partial<Record<SectionId, Mark>>;

export type MarkAction =
  | { type: "start"; section: SectionId; seq: number }
  | { type: "ok"; section: SectionId; seq: number }
  | { type: "fail"; section: SectionId; seq: number; reason: string }
  /** The moment is over: clear the mark if it is still this save's. */
  | { type: "settle"; section: SectionId; seq: number };

/** How long `SAVED` stays, and how long a failure line stays (shared with the Bank). */
export { FAILED_MS, SAVED_MS } from "../theme/marks";

export function marksReducer(marks: Marks, action: MarkAction): Marks {
  const cur = marks[action.section];
  switch (action.type) {
    case "start":
      return { ...marks, [action.section]: { state: "saving", seq: action.seq } };
    case "ok":
      // A newer change in the same section is still in flight: its own answer decides.
      if (!cur || cur.seq !== action.seq) return marks;
      return { ...marks, [action.section]: { state: "saved", seq: action.seq } };
    case "fail":
      if (!cur || cur.seq !== action.seq) return marks;
      return { ...marks, [action.section]: { state: "failed", seq: action.seq, reason: action.reason } };
    case "settle": {
      if (!cur || cur.seq !== action.seq || cur.state === "saving") return marks;
      const next = { ...marks };
      delete next[action.section];
      return next;
    }
  }
}

/** The host's answer to a browser-agent change from anything but its own window (H2). */
export const BROWSER_AGENT_HOST_ONLY = "The browser agent is set on that PC only, in its own window.";

/**
 * Security round (H2): the experimental browser agent is changed only in the real window on the
 * host PC. From a paired PC every save carries the value the host holds, so a browser-agent
 * change is never sent from there (the other settings save as before).
 */
export function keepBrowserAgent<T extends { browserAgent: string }>(next: T, held: Pick<T, "browserAgent">, remote: boolean): T {
  return remote && next.browserAgent !== held.browserAgent ? { ...next, browserAgent: held.browserAgent } : next;
}

/** One line of reason, in plain words, for a refused save. */
export function reasonOf(e: Pick<HostError, "code" | "message">): string {
  switch (e.code) {
    case "unavailable":
    case "timeout":
      return firstSentence(e.message) || "The host did not answer";
    case "forbidden":
      return "On that PC only";
    case "bad_request":
      return firstSentence(e.message) || "The host refused it";
    default:
      return firstSentence(e.message) || "Not saved";
  }
}

function firstSentence(s: string): string {
  const t = s.trim().split(/(?<=[.;!?])\s/)[0]?.replace(/[.;]$/, "") ?? "";
  return t ? t.charAt(0).toUpperCase() + t.slice(1) : "";
}
