// Bank › Forms, pure (spec §6.4): ordered lists (move, add, remove), the pay preview line, the
// start rule's date for today, the legacy one-line answers (`FROM BEFORE`) and the scales' words.
// No React; tested in forms.logic.test.ts.

import type { ApplicationProfile, CountryFact, LanguageLevel, PermitAnswer, Rung, SalaryRule, SelfRatingRule, StartRule } from "../host/gen";

/* ------------------------------------------------------------------ */
/* Ordered lists                                                      */
/* ------------------------------------------------------------------ */

/** `list` with the item at `from` moved to `to` (clamped). The same array when nothing moves. */
export function moveItem<T>(list: readonly T[], from: number, to: number): T[] {
  if (from < 0 || from >= list.length) return [...list];
  const at = Math.max(0, Math.min(list.length - 1, to));
  if (at === from) return [...list];
  const next = list.slice();
  const [item] = next.splice(from, 1);
  next.splice(at, 0, item);
  return next;
}

const norm = (s: string) => s.trim().replace(/\s+/g, " ");

/** Add at the end: trimmed, never empty, no case-blind duplicate. */
export function addOrdered(list: readonly string[], item: string): string[] {
  const v = norm(item);
  if (!v || list.some((x) => x.toLowerCase() === v.toLowerCase())) return [...list];
  return [...list, v];
}

export function removeAt<T>(list: readonly T[], index: number): T[] {
  return list.filter((_, i) => i !== index);
}

/** Add or replace a country's answer (case-blind on the country). */
export function setCountry(list: readonly CountryFact[], country: string, answer: PermitAnswer): CountryFact[] {
  const c = norm(country);
  if (!c) return [...list];
  const at = list.findIndex((x) => x.country.toLowerCase() === c.toLowerCase());
  if (at < 0) return [...list, { country: c, answer }];
  return list.map((x, i) => (i === at ? { country: x.country, answer } : x));
}

/* ------------------------------------------------------------------ */
/* Pay                                                                */
/* ------------------------------------------------------------------ */

/** `175000` → `175,000`. */
export function money(n: number): string {
  return Math.round(n).toLocaleString("en-US");
}

/** What a single-number pay field would receive: the figure (never a guess from the range). */
export function payPreview(rule: SalaryRule | null): string {
  if (!rule || rule.figure === null) return "A SINGLE FIELD ASKS YOU";
  const cur = rule.currency.trim().toUpperCase();
  return `A SINGLE FIELD GETS ${money(rule.figure)}${cur ? ` ${cur}` : ""}`;
}

/** An ISO 4217 code as typed (`usd` → `USD`); `null` when it is not three letters. */
export function currencyCode(text: string): string | null {
  const t = text.trim().toUpperCase();
  if (t === "") return "";
  return /^[A-Z]{3}$/.test(t) ? t : null;
}

export const EMPTY_PAY: SalaryRule = { figure: null, low: null, high: null, currency: "" };

/* ------------------------------------------------------------------ */
/* Start                                                              */
/* ------------------------------------------------------------------ */

export type StartKind = StartRule["kind"];

const DAY_RE = /^(\d{4})-(\d{2})-(\d{2})$/;

function parseDay(day: string): Date | null {
  const m = DAY_RE.exec(day);
  if (!m) return null;
  const d = new Date(Date.UTC(+m[1], +m[2] - 1, +m[3]));
  return Number.isNaN(d.getTime()) ? null : d;
}

function dayOf(d: Date): string {
  return `${d.getUTCFullYear()}-${String(d.getUTCMonth() + 1).padStart(2, "0")}-${String(d.getUTCDate()).padStart(2, "0")}`;
}

/**
 * The day a start rule gives when a form asks today (`today`: `YYYY-MM-DD`): a date that has
 * passed gives today; weeks after an offer count from today (an offer today); immediately is
 * today. `null` without a rule or with an unreadable date.
 */
export function startDay(rule: StartRule | null, today: string): string | null {
  const t = parseDay(today);
  if (!rule || !t) return null;
  if (rule.kind === "immediately") return today;
  if (rule.kind === "weeksAfterOffer") {
    const d = new Date(t.getTime() + Math.max(0, rule.value) * 7 * 86_400_000);
    return dayOf(d);
  }
  const d = parseDay(rule.value);
  if (!d) return null;
  return d.getTime() < t.getTime() ? today : rule.value;
}

const MONTHS = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

/** `2026-12-04` → `4 DEC 2026`. */
export function dayWords(day: string): string {
  const d = parseDay(day);
  return d ? `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}` : day;
}

/** `YYYY-MM-DD` of an instant in this PC's calendar. */
export function localDay(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** The mono line under the start rule: `TODAY THAT IS 4 DEC 2026`. */
export function startLine(rule: StartRule | null, today: string): string {
  const d = startDay(rule, today);
  return d ? `TODAY THAT IS ${dayWords(d)}` : "A DATE FIELD ASKS YOU";
}

/** Weeks typed into the field: a whole number 0..52, else null. */
export function parseWeeks(text: string): number | null {
  const t = text.trim();
  if (!/^\d{1,2}$/.test(t)) return null;
  const n = Number(t);
  return n <= 52 ? n : null;
}

/* ------------------------------------------------------------------ */
/* Legacy one-line answers (`FROM BEFORE`)                             */
/* ------------------------------------------------------------------ */

/** The old one-line answers a rule has not replaced yet (shown with `FROM BEFORE`). */
export function legacyOf(p: Pick<ApplicationProfile, "salary" | "salaryRule" | "startDate" | "startRule" | "hearAbout" | "hearAboutOrder">): {
  pay: string | null;
  start: string | null;
  heard: string | null;
} {
  const s = (v: string) => (v.trim() ? v.trim() : null);
  return {
    pay: p.salaryRule ? null : s(p.salary),
    start: p.startRule ? null : s(p.startDate),
    heard: p.hearAboutOrder.length > 0 ? null : s(p.hearAbout),
  };
}

/** Round 4 (D11): the old one-line self ratings, until a ratings rule replaces them. */
export function legacyRatings(p: Pick<ApplicationProfile, "selfRatings" | "ratingRule">): string | null {
  return p.ratingRule ? null : p.selfRatings.trim() || null;
}

/* ------------------------------------------------------------------ */
/* `Use it`: a rule from an old one-line answer                        */
/* ------------------------------------------------------------------ */

export type OldKind = "pay" | "start" | "heard" | "ratings";

/** What `Use it` does: fill the rule, or put the text where the user can finish it. */
export type UseOld = { kind: "rule"; patch: Partial<ApplicationProfile> } | { kind: "finish"; text: string };

const CODES = ["usd", "eur", "gbp", "cad", "aud", "nzd", "chf", "sek", "nok", "dkk", "jpy", "inr", "sgd"];

/**
 * Pay from an old answer: one amount is the figure, two are the range (`160-190k`). A currency
 * is taken only when it is stated (`€`, `£`, or a code such as `USD`; a bare `$` names no
 * country, so it is left for the user). `null` when no amount reads.
 */
export function parseOldPay(text: string): SalaryRule | null {
  // Thousands separators (`170,000`, `85.000`, `85 000`) go; a decimal (`1.5m`) stays.
  const t = text.toLowerCase().replace(/(\d)[,. ](?=\d{3}\b)/g, "$1");
  const code = CODES.find((c) => new RegExp(`\\b${c}\\b`).test(t));
  const currency = code ? code.toUpperCase() : t.includes("€") ? "EUR" : t.includes("£") ? "GBP" : "";
  const found = [...t.matchAll(/(\d+(?:\.\d+)?)\s*(k|m)?\b/g)].map((m) => ({ n: Number(m[1]), unit: m[2] ?? "" }));
  if (found.length === 0 || found.length > 2) return null;
  // `160-190k`: the unit on the second amount counts for the first.
  const unit = found[found.length - 1].unit;
  const value = (a: { n: number; unit: string }) => a.n * ((a.unit || unit) === "k" ? 1_000 : (a.unit || unit) === "m" ? 1_000_000 : 1);
  const amounts = found.map(value).map(Math.round);
  if (amounts.some((a) => !Number.isFinite(a) || a <= 0)) return null;
  if (amounts.length === 1) return { figure: amounts[0], low: null, high: null, currency };
  const [low, high] = amounts[0] <= amounts[1] ? amounts : [amounts[1], amounts[0]];
  return { figure: null, low, high, currency };
}

const NUMBER_WORDS: Record<string, number> = { a: 1, an: 1, one: 1, two: 2, three: 3, four: 4, five: 5, six: 6, seven: 7, eight: 8, nine: 9, ten: 10, eleven: 11, twelve: 12 };
const MONTH_NAMES = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/**
 * The start rule from an old answer, from known phrases only: `Immediately` (`ASAP`, `right
 * away`), `Two weeks after an offer` / `2 weeks' notice` (weeks after an offer), or a written
 * date (`2027-01-11`, `11 Jan 2027`, `January 11, 2027`). Months are not turned into weeks.
 */
export function parseOldStart(text: string): StartRule | null {
  const t = text.trim().toLowerCase().replace(/[’']/g, "");
  if (!t) return null;
  if (/\b(immediately|asap|right away|straight away|at once|now)\b/.test(t)) return { kind: "immediately" };
  const w = /\b(\d{1,2}|a|an|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve)[\s-]*(weeks?|wks?)\b/.exec(t);
  if (w) {
    const n = /^\d+$/.test(w[1]) ? Number(w[1]) : NUMBER_WORDS[w[1]];
    if (n >= 0 && n <= 52) return { kind: "weeksAfterOffer", value: n };
  }
  const iso = /\b(\d{4})-(\d{2})-(\d{2})\b/.exec(t);
  const day = (y: number, m: number, d: number): StartRule | null => {
    const at = new Date(Date.UTC(y, m - 1, d));
    if (at.getUTCFullYear() !== y || at.getUTCMonth() !== m - 1 || at.getUTCDate() !== d) return null;
    return { kind: "date", value: `${y}-${String(m).padStart(2, "0")}-${String(d).padStart(2, "0")}` };
  };
  if (iso) return day(Number(iso[1]), Number(iso[2]), Number(iso[3]));
  const month = (word: string) => (word.length >= 3 ? MONTH_NAMES.findIndex((m) => word.startsWith(m)) + 1 : 0);
  const dmy = /\b(\d{1,2})(?:st|nd|rd|th)?\s+([a-z]+)\.?,?\s+(\d{4})\b/.exec(t);
  if (dmy && month(dmy[2])) return day(Number(dmy[3]), month(dmy[2]), Number(dmy[1]));
  const mdy = /\b([a-z]+)\.?\s+(\d{1,2})(?:st|nd|rd|th)?,?\s+(\d{4})\b/.exec(t);
  if (mdy && month(mdy[1])) return day(Number(mdy[3]), month(mdy[1]), Number(mdy[2]));
  return null;
}

/**
 * Self ratings from an old answer: a rung alone (`Advanced`) is the default; `Rust: expert,
 * Go: working` are subjects. `null` when any part does not read.
 */
export function parseOldRatings(text: string): SelfRatingRule | null {
  const rung = (w: string): Rung | null => RUNGS.find((r) => r.value === w.trim().toLowerCase())?.value ?? null;
  const t = text.trim();
  if (!t) return null;
  const alone = rung(t.replace(/[.!]$/, ""));
  if (alone) return { default: alone, overrides: [], keepPrefilled: false };
  const parts = t.split(/[;,\n]/).map((p) => p.trim()).filter(Boolean);
  const overrides: SelfRatingRule["overrides"] = [];
  for (const p of parts) {
    const m = /^(.+?)\s*[:=-]\s*([a-z]+)$/i.exec(p);
    const r = m ? rung(m[2]) : null;
    if (!m || !r) return null;
    overrides.push({ subject: m[1].trim(), rung: r });
  }
  return overrides.length ? { default: null, overrides, keepPrefilled: false } : null;
}

/** `Use it` on an old answer: the rule where it reads (how you heard always does), else the text to finish. */
export function fromOld(kind: OldKind, text: string): UseOld {
  const t = text.trim();
  switch (kind) {
    case "pay": {
      const r = parseOldPay(t);
      return r ? { kind: "rule", patch: { salaryRule: r } } : { kind: "finish", text: t };
    }
    case "start": {
      const r = parseOldStart(t);
      return r ? { kind: "rule", patch: { startRule: r } } : { kind: "finish", text: t };
    }
    case "heard":
      return t ? { kind: "rule", patch: { hearAboutOrder: addOrdered([], t) } } : { kind: "finish", text: t };
    case "ratings": {
      const r = parseOldRatings(t);
      return r ? { kind: "rule", patch: { ratingRule: r } } : { kind: "finish", text: t };
    }
  }
}

/** `Dismiss` on an old answer: the old field emptied (the rule stays unset). */
export function dismissOld(kind: OldKind): Partial<ApplicationProfile> {
  return kind === "pay" ? { salary: "" } : kind === "start" ? { startDate: "" } : kind === "heard" ? { hearAbout: "" } : { selfRatings: "" };
}

/* ------------------------------------------------------------------ */
/* Scales                                                             */
/* ------------------------------------------------------------------ */

export const LEVELS: { value: LanguageLevel; label: string }[] = [
  { value: "none", label: "None" },
  { value: "basic", label: "Basic" },
  { value: "conversational", label: "Conversational" },
  { value: "fluent", label: "Fluent" },
  { value: "native", label: "Native" },
];

export const RUNGS: { value: Rung; label: string }[] = [
  { value: "none", label: "None" },
  { value: "limited", label: "Limited" },
  { value: "working", label: "Working" },
  { value: "advanced", label: "Advanced" },
  { value: "expert", label: "Expert" },
];

/** A count of facts still `NOT SET` on the sheet's head. */
export function unsetCount(p: ApplicationProfile, hasAddress: boolean, hasPhone: boolean, languages: number): number {
  const missing = [
    !hasAddress,
    !hasPhone,
    languages === 0,
    p.locationOrder.length === 0,
    p.hearAboutOrder.length === 0,
    p.salaryRule === null,
    p.startRule === null,
    p.workPermit.length === 0,
    p.citizenship.length === 0,
    p.ratingRule === null,
    p.workedBefore.default === null && p.workedBefore.employers.length === 0,
  ];
  return missing.filter(Boolean).length;
}
