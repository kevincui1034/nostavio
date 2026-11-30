// MATCH, pure (round 4): the score's lines as the host sends them. Every part the breakdown
// carries is a line, in the window's order (title, skills, mode, location, level, freshness),
// then any part the window has no name for, then the base; nothing is fixed at six. Each line's
// `max` is its weight after the engine's scaling, so the bars share one scale: the largest
// weight fills the track. A part with negative points (an older host's level penalty) draws
// left of a zero line. Tested in match.logic.test.ts.

import type { MatchBreakdown, MatchPart } from "../../host/gen";

export type PartLine = { key: string; label: string; part: MatchPart };

const KNOWN: { key: string; label: string }[] = [
  { key: "title", label: "TITLE" },
  { key: "skills", label: "SKILLS" },
  { key: "mode", label: "MODE" },
  { key: "location", label: "LOCATION" },
  { key: "level", label: "LEVEL" },
  { key: "freshness", label: "FRESHNESS" },
];

const isPart = (v: unknown): v is MatchPart =>
  typeof v === "object" && v !== null && typeof (v as MatchPart).points === "number" && typeof (v as MatchPart).max === "number";

/** `yearsFit` → `YEARS FIT`. */
const labelOf = (key: string) => key.replace(/([a-z])([A-Z])/g, "$1 $2").toUpperCase();

/** The breakdown's lines: the known parts present, any others, then the base (`+ 5`). */
export function partLines(b: MatchBreakdown): PartLine[] {
  const rec = b as unknown as Record<string, unknown>;
  const known = new Set(KNOWN.map((k) => k.key));
  const lines: PartLine[] = [];
  for (const k of KNOWN) {
    const v = rec[k.key];
    if (isPart(v)) lines.push({ key: k.key, label: k.label, part: v });
  }
  for (const [key, v] of Object.entries(rec)) {
    if (!known.has(key) && isPart(v)) lines.push({ key, label: labelOf(key), part: v });
  }
  if (typeof b.base === "number") lines.push({ key: "base", label: "BASE", part: { points: b.base, max: b.base, note: "Every posting" } });
  return lines;
}

/** The track's scale: the largest weight (or points) on any line; at least 1. */
export function scaleOf(lines: readonly PartLine[]): number {
  return Math.max(1, ...lines.map((l) => Math.max(l.part.max, l.part.points)));
}

/** Room left of zero: only when some line is negative. */
export function zeroOf(lines: readonly PartLine[]): number {
  return lines.some((l) => l.part.points < 0) ? 0.2 : 0;
}

/** Where a line's bar starts and how wide it is, and its weight's width, as shares of the track. */
export function barGeometry(part: MatchPart, scale: number, zero: number): { left: number; width: number; max: number } {
  const unit = (1 - zero) / scale;
  const lowest = zero > 0 ? -zero / unit : 0;
  const p = Math.max(lowest, Math.min(scale, part.points));
  const left = p < 0 ? zero + p * unit : zero;
  return { left, width: Math.abs(p) * unit, max: Math.max(0, Math.min(scale, part.max)) * unit };
}

/**
 * `12.5`, `50`, `17.67`, `-12.5` → `12.5`, `50`, `17.67`, `−12.5`. The engine rounds every part
 * and the total to cents and the total is their exact sum, so the cents are shown as sent
 * (rounding each line to one decimal would break the sum on the sheet).
 */
export function points(n: number): string {
  const s = String(Math.round(Math.abs(n) * 100) / 100);
  return n < 0 ? `−${s}` : s;
}
