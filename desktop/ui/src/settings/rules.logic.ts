// Settings › MATCHING RULES, ASSEMBLY and the level chips (round 4), pure: the weights and their
// live normalised shares (`40 → 38%`), the checks that keep invalid input from the host, the
// keyword chip lists (trimmed, no duplicates, a length cap, never in both lists), and the level
// choice. Tested in rules.logic.test.ts.

import type { AssemblyRules, MatchRules, ScoreWeights, Seniority } from "../host/gen";

/* ------------------------------------------------------------------ */
/* Weights                                                            */
/* ------------------------------------------------------------------ */

export type WeightKey = keyof ScoreWeights;

/** The parts in the window's order (the host's `ScoreWeights::parts()`), with their names. */
export const WEIGHTS: { key: WeightKey; label: string }[] = [
  { key: "title", label: "Title" },
  { key: "skills", label: "Skills" },
  { key: "mode", label: "Work mode" },
  { key: "location", label: "Place" },
  { key: "level", label: "Level" },
  { key: "freshness", label: "Freshness" },
  { key: "base", label: "Base" },
];

export const DEFAULT_WEIGHTS: ScoreWeights = { title: 40, skills: 20, mode: 10, location: 10, level: 10, freshness: 5, base: 5 };

/** Each weight is a whole number 0 to 100 (`ScoreWeights::MAX`). */
export const WEIGHT_MIN = 0;
export const WEIGHT_MAX = 100;

/**
 * Each part's share of 100 as the engine scales them, each rounded to a whole percent on its
 * own (so equal weights always read the same; the shown shares may add up to 99 or 101). All
 * zero: every share is 0.
 */
export function shares(w: ScoreWeights): Record<WeightKey, number> {
  const keys = WEIGHTS.map((p) => p.key);
  const sum = keys.reduce((s, k) => s + Math.max(0, w[k]), 0);
  return Object.fromEntries(keys.map((k) => [k, sum <= 0 ? 0 : Math.round((Math.max(0, w[k]) * 100) / sum)])) as Record<WeightKey, number>;
}

/** `40 → 38%`. */
export function shareWord(weight: number, share: number): string {
  return `${weight} → ${share}%`;
}

export const sameWeights = (a: ScoreWeights, b: ScoreWeights): boolean => WEIGHTS.every(({ key }) => a[key] === b[key]);

/** Why these weights cannot be saved, or `null` when they can. */
export function checkWeights(w: ScoreWeights): string | null {
  for (const { key } of WEIGHTS) {
    const v = w[key];
    if (!Number.isInteger(v) || v < WEIGHT_MIN || v > WEIGHT_MAX) return "EACH 0 TO 100";
  }
  if (WEIGHTS.every(({ key }) => w[key] === 0)) return "ONE WEIGHT ABOVE ZERO";
  return null;
}

/* ------------------------------------------------------------------ */
/* Steppers                                                           */
/* ------------------------------------------------------------------ */

/** A whole number typed into a stepper, within bounds; `null` when it is not one. */
export function parseWhole(text: string, min: number, max: number): number | null {
  const t = text.trim();
  if (!/^\d{1,3}$/.test(t)) return null;
  const n = Number(t);
  return n >= min && n <= max ? n : null;
}

/** One step up or down, kept within bounds. */
export function step(value: number, by: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, Math.round(value) + by));
}

/** The experience margin (`MARGIN 2 YEARS`): whole years, 0 to 20; on by default at 2. */
export const MARGIN = { min: 0, max: 20, fallback: 2 } as const;

/**
 * `Reset weights and rules` (round 4 correction): the six weights and the three rule-outs (with
 * the margin) go back to the host's defaults; the two keyword lists are the user's own words and
 * stay as they are.
 */
export function resetRules(r: MatchRules): MatchRules {
  return { ...r, weights: { ...DEFAULT_WEIGHTS }, experienceGapYears: MARGIN.fallback, ruleOutLevels: true, ruleOutOtherCountries: true };
}

/** Nothing for `Reset weights and rules` to change. */
export function rulesAtDefaults(r: MatchRules): boolean {
  const d = resetRules(r);
  return sameWeights(r.weights, d.weights) && r.experienceGapYears === d.experienceGapYears && r.ruleOutLevels === d.ruleOutLevels && r.ruleOutOtherCountries === d.ruleOutOtherCountries;
}

/** Bullets per entry: 1 to 8. */
export const BULLETS = { min: 1, max: 8 } as const;

/** Why these rules cannot be saved, or `null`. */
export function checkRules(r: MatchRules): string | null {
  const w = checkWeights(r.weights);
  if (w) return w;
  const g = r.experienceGapYears;
  if (g !== null && (!Number.isInteger(g) || g < MARGIN.min || g > MARGIN.max)) return "MARGIN 0 TO 20 YEARS";
  if (r.extraKeywords.length > KEYWORDS_MAX || r.ignoredKeywords.length > KEYWORDS_MAX) return `AT MOST ${KEYWORDS_MAX} WORDS`;
  return null;
}

export function checkAssembly(a: AssemblyRules): string | null {
  const n = a.maxBulletsPerEntry;
  return Number.isInteger(n) && n >= BULLETS.min && n <= BULLETS.max ? null : "1 TO 8 BULLETS";
}

/* ------------------------------------------------------------------ */
/* Keyword chips                                                      */
/* ------------------------------------------------------------------ */

/** The longest word or phrase, and the most in one list. */
export const KEYWORD_MAX = 40;
export const KEYWORDS_MAX = 50;

export type KeywordAdd = { list: string[]; other: string[]; refused: null | "ALREADY THERE" | "TOO LONG" | "LIST IS FULL" };

/**
 * Add a word to one keyword list: trimmed, inner spaces folded, no case-blind duplicate, at
 * most `KEYWORD_MAX` characters, at most `KEYWORDS_MAX` words. A word in the other list moves
 * (a word is never both a skill and not one). An empty word changes nothing.
 */
export function addKeyword(list: readonly string[], word: string, other: readonly string[]): KeywordAdd {
  const v = word.replace(/\s+/g, " ").trim();
  const same = (x: string) => x.toLowerCase() === v.toLowerCase();
  if (!v) return { list: [...list], other: [...other], refused: null };
  if (v.length > KEYWORD_MAX) return { list: [...list], other: [...other], refused: "TOO LONG" };
  if (list.some(same)) return { list: [...list], other: [...other], refused: "ALREADY THERE" };
  if (list.length >= KEYWORDS_MAX) return { list: [...list], other: [...other], refused: "LIST IS FULL" };
  return { list: [...list, v], other: other.filter((x) => !same(x)), refused: null };
}

export function removeKeyword(list: readonly string[], word: string): string[] {
  return list.filter((x) => x !== word);
}

/* ------------------------------------------------------------------ */
/* Levels                                                             */
/* ------------------------------------------------------------------ */

export const LEVELS: { value: Seniority; label: string }[] = [
  { value: "intern", label: "Intern" },
  { value: "entry", label: "Entry" },
  { value: "mid", label: "Mid" },
  { value: "senior", label: "Senior" },
  { value: "staff", label: "Staff" },
  { value: "principal", label: "Principal" },
  { value: "manager", label: "Manager" },
  { value: "director", label: "Director" },
  { value: "executive", label: "Executive" },
];

/** Toggle a level; none is allowed (worked out from experience). Keeps the ladder's order. */
export function toggleLevel(levels: readonly Seniority[], level: Seniority): Seniority[] {
  const next = levels.includes(level) ? levels.filter((l) => l !== level) : [...levels, level];
  return LEVELS.map((l) => l.value).filter((v) => next.includes(v));
}
