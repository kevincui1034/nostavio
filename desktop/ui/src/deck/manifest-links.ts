// Pasted job links: splitting, checking, and reading the host's answer back as one result the
// dock and the launch pad both show. Pure; unit-tested in manifest-links.test.ts.
// Owned by area 1 (Deck live).

import type { AddResult, RejectedLink } from "../host/gen";
import type { LaunchResult } from "./contracts";
import { parseJobUrl } from "./model";

/**
 * One link or several: split on any whitespace (spaces, tabs, new lines), so pasted lines never
 * run together. Repeats are dropped, order kept.
 */
export function splitLinks(text: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const part of text.split(/\s+/)) {
    const link = part.trim().replace(/^<(.*)>$/, "$1");
    if (!link || seen.has(link)) continue;
    seen.add(link);
    out.push(link);
  }
  return out;
}

/**
 * What a paste puts into a one-line field: the links it holds, one space apart. (A plain
 * `<input>` drops new lines, which would glue two links into one.)
 */
export function flattenPaste(text: string): string {
  return splitLinks(text).join(" ");
}

/** Links that look like links (sent to the host) and those that do not (rejected here). */
export function sortLinks(links: string[]): { valid: string[]; invalid: string[] } {
  const valid: string[] = [];
  const invalid: string[] = [];
  for (const l of links) (parseJobUrl(l).ok ? valid : invalid).push(l);
  return { valid, invalid };
}

/** The host's answer to an add, plus the links that never left the window. */
export function resultOf(r: AddResult, invalid: string[] = []): LaunchResult {
  const ids = r.added.map((a) => a.id);
  const existing = r.existing.map((a) => a.id);
  const rejected: RejectedLink[] = [...invalid.map((link) => ({ link, reason: "Not a link", appliedBefore: false })), ...r.rejected];
  if (ids.length > 0) return { ok: true, ids, existing, rejected };
  if (existing.length > 0 && rejected.length === 0) return { ok: false, reason: "duplicate", ids: existing, existing, rejected };
  if (existing.length > 0) return { ok: false, reason: "rejected", ids: existing, existing, rejected };
  return { ok: false, reason: "rejected", existing, rejected };
}

/** `NOT A LINK` when nothing in the paste could be a link at all. */
export function invalidResult(links: string[]): LaunchResult {
  return { ok: false, reason: "invalid", rejected: links.map((link) => ({ link, reason: "Not a link", appliedBefore: false })) };
}

export const DOCK_WORDS = {
  invalid: "NOT A LINK",
  duplicate: "ALREADY ON CHART",
  failed: "HOST DID NOT ANSWER",
} as const;

/** `2 LINKS NOT RECOGNISED`, `1 LINK NOT RECOGNISED`. */
export function notRecognised(n: number): string {
  return `${n} ${n === 1 ? "LINK" : "LINKS"} NOT RECOGNISED`;
}

/**
 * The one mono line a launch leaves under the field, or null for a clean single launch.
 * Rejections speak first (they need the person), then repeats, then a count of launches.
 */
export function messageOf(result: LaunchResult): string | null {
  const rejected = result.rejected?.length ?? 0;
  if (!result.ok && result.reason === "invalid") return DOCK_WORDS.invalid;
  if (!result.ok && result.reason === "failed") return result.message ?? DOCK_WORDS.failed;
  if (rejected > 0) return notRecognised(rejected);
  if ((result.existing?.length ?? 0) > 0) return DOCK_WORDS.duplicate;
  if (result.ok && result.ids.length > 1) return `${result.ids.length} LAUNCHED`;
  return null;
}
