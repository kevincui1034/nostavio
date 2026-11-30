// The Jobs page's query (spec §6.2): search text, filters and sort as the user set them, the
// reducer that changes them, `toParams` (what `jobs.search` / `jobs.points` are asked), the
// active-filter chips, and the keys the result cache is built on. Pure; tested in query.test.ts.

import type { EmploymentType, JobFilters, JobSort, JobState, Portal, Seniority, WorkMode } from "../host/gen";

/** The host's defaults: eligible, everything but hidden, open, duplicates folded. */
export const DEFAULT_FILTERS: JobFilters = {
  workModes: [],
  seniority: [],
  employment: [],
  countries: [],
  companies: [],
  portals: [],
  boards: [],
  salaryMin: null,
  postedWithinDays: null,
  yearsMax: null,
  minFit: null,
  sponsorshipOk: false,
  excludeClearance: false,
  eligibility: "eligible",
  states: [],
  hideApplied: false,
  savedOnly: false,
  includeClosed: false,
  includeDuplicates: false,
};

/** The tally cell that filters: none (`MATCHED`), `NEW`, `SAVED` or (round 4) `APPLIED`. */
export type Tally = "all" | "new" | "saved" | "applied";

/** A dimension whose values are chips. */
export type ListDim = "workModes" | "seniority" | "employment" | "countries" | "portals";

export type JobsQuery = {
  text: string;
  /** The sort the user chose; `relevance` only counts while there is text. */
  sort: JobSort;
  tally: Tally;
  workModes: WorkMode[];
  seniority: Seniority[];
  employment: EmploymentType[];
  countries: string[];
  portals: Portal[];
  postedWithinDays: number | null;
  salaryMin: number | null;
  excludeClearance: boolean;
  sponsorshipOk: boolean;
  showRuledOut: boolean;
  showClosed: boolean;
  showHidden: boolean;
};

export const EMPTY_QUERY: JobsQuery = {
  text: "",
  sort: "best",
  tally: "all",
  workModes: [],
  seniority: [],
  employment: [],
  countries: [],
  portals: [],
  postedWithinDays: null,
  salaryMin: null,
  excludeClearance: false,
  sponsorshipOk: false,
  showRuledOut: false,
  showClosed: false,
  showHidden: false,
};

export type QueryAction =
  | { type: "text"; text: string }
  | { type: "sort"; sort: JobSort }
  | { type: "tally"; tally: Tally }
  | { type: "toggle"; dim: ListDim; value: string }
  | { type: "posted"; days: number | null }
  | { type: "salary"; min: number | null }
  | { type: "flag"; flag: "excludeClearance" | "sponsorshipOk" | "showRuledOut" | "showClosed" | "showHidden" }
  | { type: "remove"; chip: string }
  | { type: "clear" };

const toggleIn = <T,>(list: T[], value: T): T[] => (list.includes(value) ? list.filter((v) => v !== value) : [...list, value]);

export function reduceQuery(q: JobsQuery, a: QueryAction): JobsQuery {
  switch (a.type) {
    case "text": {
      const had = q.text.trim() !== "";
      const has = a.text.trim() !== "";
      // Searching brings RELEVANCE in (from BEST FIT); clearing the text takes it away.
      const sort: JobSort = !had && has && q.sort === "best" ? "relevance" : had && !has && q.sort === "relevance" ? "best" : q.sort;
      return { ...q, text: a.text, sort };
    }
    case "sort":
      return { ...q, sort: a.sort === "relevance" && !q.text.trim() ? "best" : a.sort };
    case "tally":
      return { ...q, tally: q.tally === a.tally ? "all" : a.tally };
    case "toggle":
      return { ...q, [a.dim]: toggleIn(q[a.dim] as string[], a.value) };
    case "posted":
      return { ...q, postedWithinDays: q.postedWithinDays === a.days ? null : a.days };
    case "salary":
      return { ...q, salaryMin: a.min };
    case "flag":
      return { ...q, [a.flag]: !q[a.flag] };
    case "remove":
      return removeChip(q, a.chip);
    case "clear":
      return { ...EMPTY_QUERY, text: q.text, sort: q.sort };
  }
}

/** The sort that is asked for: `relevance` without text falls back to `best`. */
export function effectiveSort(q: JobsQuery): JobSort {
  return q.sort === "relevance" && !q.text.trim() ? "best" : q.sort;
}

const ALL_STATES: JobState[] = ["new", "viewed", "saved", "hidden", "added", "applied"];

/** The filters `jobs.search` and `jobs.points` are asked with. */
export function toFilters(q: JobsQuery): JobFilters {
  const states: JobState[] = q.tally === "new" ? ["new"] : q.tally === "saved" ? ["saved"] : q.tally === "applied" ? ["applied"] : q.showHidden ? ALL_STATES : [];
  return {
    ...DEFAULT_FILTERS,
    workModes: q.workModes,
    seniority: q.seniority,
    employment: q.employment,
    countries: q.countries,
    portals: q.portals,
    salaryMin: q.salaryMin,
    postedWithinDays: q.postedWithinDays,
    excludeClearance: q.excludeClearance,
    sponsorshipOk: q.sponsorshipOk,
    eligibility: q.showRuledOut ? "all" : "eligible",
    states,
    includeClosed: q.showClosed,
  };
}

export type QueryParams = { query: string; filters: JobFilters; sort: JobSort };

export function toParams(q: JobsQuery): QueryParams {
  return { query: q.text.trim(), filters: toFilters(q), sort: effectiveSort(q) };
}

/** The tally, the text and the filters, without the sort: what the facets and points depend on. */
export function filterKey(p: QueryParams): string {
  return JSON.stringify([p.query.toLowerCase(), p.filters]);
}

/** Everything a page of results depends on (the cache adds the catalog revision). */
export function resultKey(p: QueryParams): string {
  return `${p.sort}|${filterKey(p)}`;
}

/** The points ignore the posted window: the field dims dots outside it instead. */
export function pointsParams(p: QueryParams): { query: string; filters: JobFilters } {
  return { query: p.query, filters: { ...p.filters, postedWithinDays: null } };
}

/* ------------------------------------------------------------------ */
/* Words                                                              */
/* ------------------------------------------------------------------ */

export const MODE_WORD: Record<WorkMode, string> = { remote: "REMOTE", hybrid: "HYBRID", onsite: "ON-SITE" };
export const LEVEL_WORD: Record<Seniority, string> = {
  intern: "INTERN",
  entry: "ENTRY",
  mid: "MID",
  senior: "SENIOR",
  staff: "STAFF",
  principal: "PRINCIPAL",
  manager: "MANAGER",
  director: "DIRECTOR",
  executive: "EXECUTIVE",
};
export const TYPE_WORD: Record<EmploymentType, string> = {
  fullTime: "FULL-TIME",
  partTime: "PART-TIME",
  contract: "CONTRACT",
  internship: "INTERNSHIP",
  temporary: "TEMPORARY",
};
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
export const POSTED_DAYS = [1, 3, 7, 30] as const;
export const postedWord = (days: number) => (days === 1 ? "24H" : `${days}D`);

/** `150k`, `150,000`, `$150K`, `1.5m` → 150000; null when it is not a number. */
export function parsePay(text: string): number | null {
  const t = text.trim().toLowerCase().replace(/[$€£,\s]/g, "");
  if (!t) return null;
  const m = /^(\d+(?:\.\d+)?)(k|m)?$/.exec(t);
  if (!m) return null;
  const n = Number(m[1]) * (m[2] === "k" ? 1000 : m[2] === "m" ? 1_000_000 : 1);
  // A bare `150` means thousands: nobody earns 150 a year.
  const v = !m[2] && n < 1000 ? n * 1000 : n;
  return Number.isFinite(v) && v > 0 ? Math.round(v) : null;
}

/** 150000 → `150k`. */
export function payWord(n: number): string {
  return n >= 1_000_000 ? `${+(n / 1_000_000).toFixed(2)}m` : `${Math.round(n / 1000)}k`;
}

/* ------------------------------------------------------------------ */
/* Active filters as chips                                            */
/* ------------------------------------------------------------------ */

export type Chip = { id: string; label: string };

/** Every active filter as a removable chip, in a fixed order. `countryLabel` names a code. */
export function chipsOf(q: JobsQuery): Chip[] {
  const out: Chip[] = [];
  if (q.tally === "new") out.push({ id: "tally", label: "NEW" });
  if (q.tally === "saved") out.push({ id: "tally", label: "SAVED" });
  if (q.tally === "applied") out.push({ id: "tally", label: "APPLIED" });
  q.workModes.forEach((v) => out.push({ id: `workModes:${v}`, label: MODE_WORD[v] }));
  q.seniority.forEach((v) => out.push({ id: `seniority:${v}`, label: LEVEL_WORD[v] }));
  q.employment.forEach((v) => out.push({ id: `employment:${v}`, label: TYPE_WORD[v] }));
  q.countries.forEach((v) => out.push({ id: `countries:${v}`, label: v.toUpperCase() }));
  q.portals.forEach((v) => out.push({ id: `portals:${v}`, label: PORTAL_WORD[v] }));
  if (q.postedWithinDays !== null) out.push({ id: "posted", label: postedWord(q.postedWithinDays) });
  if (q.salaryMin !== null) out.push({ id: "salary", label: `≥ ${payWord(q.salaryMin).toUpperCase()}` });
  if (q.excludeClearance) out.push({ id: "excludeClearance", label: "NO CLEARANCE" });
  if (q.sponsorshipOk) out.push({ id: "sponsorshipOk", label: "SPONSORS" });
  if (q.showRuledOut) out.push({ id: "showRuledOut", label: "+ RULED OUT" });
  if (q.showClosed) out.push({ id: "showClosed", label: "+ CLOSED" });
  if (q.showHidden) out.push({ id: "showHidden", label: "+ HIDDEN" });
  return out;
}

function removeChip(q: JobsQuery, id: string): JobsQuery {
  const [dim, value] = id.split(":");
  switch (dim) {
    case "tally":
      return { ...q, tally: "all" };
    case "workModes":
    case "seniority":
    case "employment":
    case "countries":
    case "portals":
      return { ...q, [dim]: (q[dim] as string[]).filter((v) => v !== value) };
    case "posted":
      return { ...q, postedWithinDays: null };
    case "salary":
      return { ...q, salaryMin: null };
    case "excludeClearance":
    case "sponsorshipOk":
    case "showRuledOut":
    case "showClosed":
    case "showHidden":
      return { ...q, [dim]: false };
    default:
      return q;
  }
}

/** Anything to clear (the filters; the text has its own clear control). */
export function hasFilters(q: JobsQuery): boolean {
  return chipsOf(q).length > 0;
}
