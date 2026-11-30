// Settings › PORTALS, pure: the session words, the trust switches' rules (when they are locked,
// when turning one asks first) and the notes' grouping. No React; tested in portals.logic.test.ts.

import type { PortalNote, PortalNoteKind, PortalSession, SessionState, TenantTrust } from "../host/gen";
import { agoWords } from "../host/time";

export const SESSION_WORD: Record<SessionState, string> = {
  signedIn: "SIGNED IN",
  signedOut: "SIGNED OUT",
  stale: "STALE",
  unknown: "NOT SEEN",
};

/** The state word's glyph tone (settings/controls `StateWord`). */
export const SESSION_TONE: Record<SessionState, "ok" | "off" | "warn"> = {
  signedIn: "ok",
  signedOut: "off",
  stale: "warn",
  unknown: "off",
};

export const NOTE_KIND: Record<PortalNoteKind, string> = {
  stepOrder: "STEP ORDER",
  optionName: "OPTION NAME",
  widget: "WIDGET",
  parser: "PARSER",
  session: "SESSION",
  confirmation: "CONFIRMATION",
  endpoint: "ENDPOINT",
  other: "NOTE",
};

/** `SIGNED IN 2H AGO`, or `NEVER SIGNED IN`. */
export function signedWords(lastSignedIn: string | null, now: number): string {
  if (!lastSignedIn) return "NEVER SIGNED IN";
  const a = agoWords(lastSignedIn, now);
  return a ? `SIGNED IN ${a}` : "NEVER SIGNED IN";
}

export type TrustKey = keyof TenantTrust;

/**
 * Why a site's switches are locked, if they are: a site that saves and submits through one
 * endpoint can never be automatic (it wins); on another PC the switches are that PC's alone;
 * a site with no watched run yet (no application there sent with its confirmation captured)
 * cannot be switched on (`AFTER ONE WATCHED RUN`; the host refuses it too).
 */
export function trustLock(s: Pick<PortalSession, "sharedEndpoint" | "watchedRun">, remote: boolean): "shared" | "remote" | "watch" | null {
  if (s.sharedEndpoint) return "shared";
  if (remote) return "remote";
  if (!s.watchedRun) return "watch";
  return null;
}

/**
 * One switch cannot be pressed: the site is locked, except that a switch already on (set before
 * the watched-run rule) can always be switched off.
 */
export function switchLocked(s: Pick<PortalSession, "sharedEndpoint" | "watchedRun" | "trust">, key: TrustKey, remote: boolean): boolean {
  const lock = trustLock(s, remote);
  if (lock === "watch") return !s.trust[key];
  return lock !== null;
}

/** Turning a switch on asks once (`Only after a run you watched.`); turning it off does not. */
export function asksFirst(current: TenantTrust, key: TrustKey, next: boolean): boolean {
  return next && !current[key];
}

/** The trust after one switch changes. */
export function withTrust(current: TenantTrust, key: TrustKey, on: boolean): TenantTrust {
  return { ...current, [key]: on };
}

/** Stable key of a company site. */
export const siteKey = (s: Pick<PortalSession, "portal" | "tenant">) => `${s.portal}:${s.tenant}`;

/** The site a note is about, by name (`Tallowind`), else its tenant, else the portal family. */
export function noteSite(n: Pick<PortalNote, "portal" | "tenant">, sessions: readonly Pick<PortalSession, "portal" | "tenant" | "company">[]): string {
  const s = sessions.find((x) => x.portal === n.portal && x.tenant === n.tenant);
  if (s?.company) return s.company;
  return n.tenant || n.portal;
}

/**
 * The notes the user judges: proposed first (most seen, then newest), then accepted (newest);
 * rejected notes are not listed. The host's observed requests (`endpoint`) are not notes to
 * judge (accepting one changes nothing): they are listed under their site (`requestsOf`).
 */
export function sortNotes(notes: readonly PortalNote[]): { proposed: PortalNote[]; accepted: PortalNote[] } {
  const newest = (a: PortalNote, b: PortalNote) => (a.created < b.created ? 1 : a.created > b.created ? -1 : 0);
  const judged = notes.filter((n) => n.kind !== "endpoint");
  return {
    proposed: judged.filter((n) => n.state === "proposed").sort((a, b) => b.seen - a.seen || newest(a, b)),
    accepted: judged.filter((n) => n.state === "accepted").sort(newest),
  };
}

/** What the host can tell a request was, by its path (`services/portal_notes.rs` `request_kind`). */
const REQUEST_KINDS = ["SIGN-IN", "UPLOAD", "PARSE", "STEP SAVE"];

/** The requests the host saw on one company site (its `endpoint` notes), most seen first. */
export function requestsOf(notes: readonly PortalNote[], s: Pick<PortalSession, "portal" | "tenant">): PortalNote[] {
  return notes
    .filter((n) => n.kind === "endpoint" && n.portal === s.portal && n.tenant === s.tenant)
    .sort((a, b) => b.seen - a.seen || (a.text < b.text ? -1 : a.text > b.text ? 1 : 0));
}

/**
 * One request as listed: what it was when the host could tell (`SIGN-IN`, `UPLOAD`, `PARSE`,
 * `STEP SAVE`; else null), the method and path shape, and how often it was seen in all.
 */
export function requestWords(n: Pick<PortalNote, "text" | "field" | "seen">): { kind: string | null; request: string; seen: string } {
  const text = n.text.replace(/\s+/g, " ").trim();
  const method = n.field.trim().toUpperCase();
  const at = method ? text.indexOf(`${method} /`) : -1;
  let kind: string | null = null;
  let request = text;
  if (at > 0) {
    const word = text.slice(0, at).replace(/[\s·:]+$/, "").trim().toUpperCase();
    // Only what the host words it as; older notes (`Step saves go to PUT /x`) say nothing more.
    kind = REQUEST_KINDS.includes(word) ? word : null;
    request = text.slice(at);
  }
  return { kind, request, seen: `SEEN ${Math.max(1, n.seen + 1)}×` };
}

/** `SEEN 3×` (from the second sighting), else null. */
export function seenWords(seen: number): string | null {
  return seen > 1 ? `SEEN ${seen}×` : null;
}

/** A note as the host will keep it: one line, no links, at most 160 characters. */
export function cleanNote(text: string): string {
  return text
    .replace(/https?:\/\/\S+/g, "")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 160);
}
