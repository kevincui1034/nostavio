// Preferences: limits and cleaning (forked from the website's src/lib/jobs/prefs.ts and
// places.ts). Pure. The host's `Preferences` has the website's shape, so the boarding steps write
// `settings.preferences` with these rules.

import type { Currency, Direction, Preferences, WorkMode } from "../host/gen";

/** Round 4: `Preferences::MAX_ROLES` and `MAX_LOCATIONS` on the host (was 3). */
export const MAX_ROLES = 10;
export const MAX_PLACES = 10;
export const MAX_COUNTRIES = 5;
/** Longest role, place or country, in characters. */
export const MAX_TEXT = 60;
/** Highest minimum salary accepted (anything above is a typo). */
export const MAX_SALARY = 10_000_000;

export const DIRECTIONS: readonly Direction[] = ["same", "step-up", "different"];
export const WORK_MODES: readonly WorkMode[] = ["remote", "hybrid", "onsite"];
export const CURRENCIES: readonly Currency[] = ["USD", "EUR", "GBP"];

export const EMPTY_PREFERENCES: Preferences = {
  direction: "same",
  roles: [],
  locations: [],
  workModes: [],
  relocate: false,
  salaryMin: null,
  currency: "USD",
  authorizedIn: [],
  needsSponsorship: false,
  levels: [],
};

/** Trims, collapses whitespace, drops control characters and caps the length. */
export function cleanText(value: string): string {
  return Array.from(value, (ch) => {
    const code = ch.charCodeAt(0);
    return code < 32 || code === 127 ? " " : ch;
  })
    .join("")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, MAX_TEXT)
    .trim();
}

/** Adds `value` (cleaned, deduped, capped). Returns the same array when nothing changes. */
export function addTo(list: string[], value: string, max: number): string[] {
  const text = cleanText(value);
  if (!text || list.length >= max) return list;
  if (list.some((item) => item.toLowerCase() === text.toLowerCase())) return list;
  return [...list, text];
}

/** Removes `value` (case-insensitive). Returns the same array when it is not there. */
export function removeFrom(list: string[], value: string): string[] {
  const key = value.trim().toLowerCase();
  const next = list.filter((item) => item.toLowerCase() !== key);
  return next.length === list.length ? list : next;
}

/** 06 may be left once a work mode is chosen and, unless the only mode is remote, a place. */
export function whereReady(prefs: Pick<Preferences, "workModes" | "locations">): boolean {
  if (prefs.workModes.length === 0) return false;
  const remoteOnly = prefs.workModes.length === 1 && prefs.workModes[0] === "remote";
  return remoteOnly || prefs.locations.length > 0;
}

export function clampSalary(v: number | null): number | null {
  return v === null || !Number.isFinite(v) || v <= 0 ? null : Math.min(MAX_SALARY, Math.round(v));
}

/** 120000 → "120,000" (plain digits and commas, the same in every locale). */
export const thousands = (n: number) => String(n).replace(/\B(?=(\d{3})+(?!\d))/g, ",");

/* ------------------------------------------------------------------ */
/* Places (a best guess, offered as a suggestion, never prefilled)    */
/* ------------------------------------------------------------------ */

const COUNTRIES = [
  "Argentina", "Australia", "Austria", "Belgium", "Brazil", "Canada", "Chile", "China", "Colombia",
  "Czechia", "Denmark", "Estonia", "Finland", "France", "Germany", "Greece", "Hungary", "India",
  "Indonesia", "Ireland", "Israel", "Italy", "Japan", "Kenya", "Latvia", "Lithuania", "Luxembourg",
  "Malaysia", "Mexico", "Netherlands", "New Zealand", "Nigeria", "Norway", "Philippines", "Poland",
  "Portugal", "Romania", "Singapore", "South Africa", "South Korea", "Spain", "Sweden", "Switzerland",
  "Turkey", "Ukraine", "United Arab Emirates", "United Kingdom", "United States", "Vietnam",
];

const ALIASES: Record<string, string> = {
  usa: "United States", us: "United States", "u.s.": "United States", "united states of america": "United States",
  america: "United States", uk: "United Kingdom", "u.k.": "United Kingdom", "great britain": "United Kingdom",
  britain: "United Kingdom", england: "United Kingdom", scotland: "United Kingdom", wales: "United Kingdom",
  holland: "Netherlands", "the netherlands": "Netherlands", deutschland: "Germany", "czech republic": "Czechia",
  korea: "South Korea", uae: "United Arab Emirates",
};

const CITIES: Record<string, string> = {
  lisbon: "Portugal", porto: "Portugal", madrid: "Spain", barcelona: "Spain", london: "United Kingdom",
  manchester: "United Kingdom", edinburgh: "United Kingdom", dublin: "Ireland", paris: "France", lyon: "France",
  berlin: "Germany", munich: "Germany", hamburg: "Germany", amsterdam: "Netherlands", rotterdam: "Netherlands",
  brussels: "Belgium", zurich: "Switzerland", geneva: "Switzerland", vienna: "Austria", copenhagen: "Denmark",
  stockholm: "Sweden", oslo: "Norway", helsinki: "Finland", warsaw: "Poland", prague: "Czechia", milan: "Italy",
  rome: "Italy", "new york": "United States", "san francisco": "United States", "los angeles": "United States",
  seattle: "United States", tacoma: "United States", boston: "United States", austin: "United States",
  chicago: "United States", denver: "United States", portland: "United States", toronto: "Canada",
  montreal: "Canada", vancouver: "Canada", sydney: "Australia", melbourne: "Australia", auckland: "New Zealand",
  singapore: "Singapore", tokyo: "Japan", seoul: "South Korea", bangalore: "India", bengaluru: "India",
};

const US_STATES = new Set(
  "al ak az ar ca co ct de fl ga hi id il in ia ks ky la me md ma mi mn ms mo mt ne nv nh nj nm ny nc nd oh ok or pa ri sc sd tn tx ut vt va wa wv wi wy dc".split(" "),
);
const CA_PROVINCES = new Set("on qc bc ab mb sk ns nb nl pe".split(" "));
const BY_NAME = new Map(COUNTRIES.map((c) => [c.toLowerCase(), c]));

function lookup(part: string): string | null {
  const key = part.trim().toLowerCase().replace(/\s+/g, " ");
  if (!key) return null;
  return BY_NAME.get(key) ?? ALIASES[key] ?? CITIES[key] ?? null;
}

/** "Lisbon" → "Portugal"; "Austin, TX" → "United States"; "Atlantis" → null. */
export function guessCountry(place: string): string | null {
  const parts = place
    .split(",")
    .map((p) => p.trim())
    .filter(Boolean);
  for (let i = parts.length - 1; i >= 0; i--) {
    const found = lookup(parts[i]);
    if (found) return found;
    const code = parts[i].toLowerCase();
    if (i > 0 && US_STATES.has(code)) return "United States";
    if (i > 0 && CA_PROVINCES.has(code)) return "Canada";
  }
  return null;
}
