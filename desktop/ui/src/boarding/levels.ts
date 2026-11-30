// 05's level chips (round 4, D2 and D9): the `Seniority` values, and the ones the résumé's
// experience points to, preselected. The rule is the engine's (port-fixes §3.2): years from
// the jobs (internships at half weight), then under 2 → Intern, Entry, Mid; 2 to 5 → Entry,
// Mid, Senior; 5 to 9 → Mid, Senior, Staff; more → Senior, Staff, Principal. Leaving every chip
// off means "work it out from my experience". Pure; tested in levels.test.ts.

import type { ExperienceEntry, Seniority } from "../host/gen";

export const LEVELS: { id: Seniority; label: string }[] = [
  { id: "intern", label: "Intern" },
  { id: "entry", label: "Entry" },
  { id: "mid", label: "Mid" },
  { id: "senior", label: "Senior" },
  { id: "staff", label: "Staff" },
  { id: "principal", label: "Principal" },
  { id: "manager", label: "Manager" },
  { id: "director", label: "Director" },
  { id: "executive", label: "Executive" },
];

const ORDER = new Map(LEVELS.map((l, i) => [l.id, i]));

/** In the chips' order, each once. */
export function sortLevels(levels: Seniority[]): Seniority[] {
  return [...new Set(levels)].sort((a, b) => (ORDER.get(a) ?? 0) - (ORDER.get(b) ?? 0));
}

export function toggleLevel(levels: Seniority[], level: Seniority): Seniority[] {
  return levels.includes(level) ? levels.filter((l) => l !== level) : sortLevels([...levels, level]);
}

/**
 * What sits beside the `Level` label (round 4 correction): the quiet `NONE: FROM YOUR
 * EXPERIENCE` only while no chip is on; with a choice, a quiet `Clear` that goes back to none.
 */
export function levelAside(levels: readonly Seniority[]): "none" | "clear" {
  return levels.length === 0 ? "none" : "clear";
}

const MONTHS = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const NOW_WORDS = /^(present|now|current|today|ongoing)$/i;

/** One side of a date range as a month index (year × 12 + month); `end` reads a bare year as December. */
function monthOf(text: string, end: boolean, now: number): number | null {
  const t = text.trim().toLowerCase().replace(/\.$/, "");
  if (!t) return null;
  if (NOW_WORDS.test(t)) return now;
  let m = /^(\d{1,2})\s*[/.-]\s*(\d{4})$/.exec(t);
  if (m) return Number(m[2]) * 12 + Math.min(11, Math.max(0, Number(m[1]) - 1));
  m = /^(\d{4})\s*[/.-]\s*(\d{1,2})$/.exec(t);
  if (m) return Number(m[1]) * 12 + Math.min(11, Math.max(0, Number(m[2]) - 1));
  m = /^([a-z]{3,9})\.?\s+(\d{4})$/.exec(t);
  if (m) {
    const i = MONTHS.indexOf(m[1].slice(0, 3));
    return i < 0 ? null : Number(m[2]) * 12 + i;
  }
  m = /^(\d{4})$/.exec(t);
  if (m) return Number(m[1]) * 12 + (end ? 11 : 0);
  return null;
}

/** `Mar 2023 – Present` → [start, end) in month indexes; `null` when it cannot be read. */
export function spanOf(dates: string, nowMs: number): [number, number] | null {
  const d = new Date(nowMs);
  const now = d.getUTCFullYear() * 12 + d.getUTCMonth();
  let parts = dates.split(/\s+(?:–|—|-|to)\s+|\s*[–—]\s*/i).filter((p) => p.trim());
  // `2020-2024`, `03/2021-05/2022`: a hyphen right after a year.
  const tight = parts.length === 1 ? /^(.*?\d{4})-(.+)$/.exec(parts[0].trim()) : null;
  if (tight) parts = [tight[1], tight[2]];
  if (parts.length === 0) return null;
  const start = monthOf(parts[0], false, now);
  if (start === null) return null;
  const end = parts.length > 1 ? monthOf(parts[parts.length - 1], true, now) : monthOf(parts[0], true, now);
  if (end === null) return null;
  const to = Math.min(end, now) + 1;
  return to > start ? [start, to] : null;
}

/** Months covered by the spans, overlaps counted once. */
function covered(spans: [number, number][]): number {
  const sorted = [...spans].sort((a, b) => a[0] - b[0]);
  let total = 0;
  let at = -Infinity;
  for (const [s, e] of sorted) {
    const from = Math.max(s, at);
    if (e > from) total += e - from;
    at = Math.max(at, e);
  }
  return total;
}

const INTERN = /\b(intern|internship|co-?op|trainee|apprentice)\b/i;

/** Years of work on the résumé: jobs in full, internships at half weight, overlaps once. */
export function yearsOf(experiences: Pick<ExperienceEntry, "title" | "dates">[], nowMs: number): number {
  const jobs: [number, number][] = [];
  const interns: [number, number][] = [];
  for (const e of experiences) {
    const span = spanOf(e.dates, nowMs);
    if (span) (INTERN.test(e.title) ? interns : jobs).push(span);
  }
  return (covered(jobs) + covered(interns) / 2) / 12;
}

/** The levels the experience points to (nothing when the résumé shows no dated job). */
export function levelsFor(experiences: Pick<ExperienceEntry, "title" | "dates">[], nowMs: number): Seniority[] {
  if (!experiences.some((e) => spanOf(e.dates, nowMs))) return [];
  const years = yearsOf(experiences, nowMs);
  if (years < 2) return ["intern", "entry", "mid"];
  if (years < 5) return ["entry", "mid", "senior"];
  if (years < 9) return ["mid", "senior", "staff"];
  return ["senior", "staff", "principal"];
}
