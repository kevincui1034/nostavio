// What each step holds while the flow runs (round 4, D9). The faces are remounted when the pass
// turns, so their entries live here, in the flow's state, until the flow ends: going back a step
// and forward again loses nothing, saved or not. Pure; the state itself is in use-boarding.ts.
// Tested in drafts.test.ts.

import type { Currency, Direction, Preferences, Seniority, WorkMode } from "../host/gen";
import { EMPTY_PREFERENCES, MAX_COUNTRIES, MAX_PLACES, MAX_ROLES, addTo } from "./prefs";

export type NextDraft = { direction: Direction; roles: string[]; levels: Seniority[]; text: string };
export type WhereDraft = { locations: string[]; workModes: WorkMode[]; relocate: boolean; text: string };
export type TermsDraft = { salaryMin: number | null; currency: Currency; authorizedIn: string[]; needsSponsorship: boolean; text: string };

/**
 * One entry per part that has entries. Round 5: the three parts of WHAT YOU WANT (`next` roles
 * and level, `where` places and modes, `terms` pay, countries, sponsorship) keep their own
 * entries; TOOLS, YOUR WORK and GO have none (the host, and import/session.ts, hold theirs).
 */
export type Drafts = { next?: NextDraft; where?: WhereDraft; terms?: TermsDraft };
export type DraftStep = keyof Drafts;

export const NO_DRAFTS: Drafts = {};

/** The drafts with one step's entry replaced (the others untouched). */
export function withDraft<K extends DraftStep>(drafts: Drafts, step: K, value: NonNullable<Drafts[K]>): Drafts {
  return { ...drafts, [step]: value };
}

/**
 * Roles and level: what was chosen, else what is saved. Levels start from the experience on the résumé
 * (`suggested`) until the step has been saved once; after that the saved list stands, even
 * empty (empty = "work it out from my experience").
 */
export function nextDraft(drafts: Drafts, saved: Preferences | null, suggested: Seniority[]): NextDraft {
  if (drafts.next) return drafts.next;
  const p = saved ?? EMPTY_PREFERENCES;
  const fresh = p.roles.length === 0 && p.levels.length === 0;
  return { direction: p.direction, roles: p.roles, levels: fresh ? suggested : p.levels, text: "" };
}

export function whereDraft(drafts: Drafts, saved: Preferences | null): WhereDraft {
  if (drafts.where) return drafts.where;
  const p = saved ?? EMPTY_PREFERENCES;
  return { locations: p.locations, workModes: p.workModes, relocate: p.relocate, text: "" };
}

export function termsDraft(drafts: Drafts, saved: Preferences | null): TermsDraft {
  if (drafts.terms) return drafts.terms;
  const p = saved ?? EMPTY_PREFERENCES;
  return { salaryMin: p.salaryMin, currency: p.currency, authorizedIn: p.authorizedIn, needsSponsorship: p.needsSponsorship, text: "" };
}

/** Roles and level as saved preferences with this step's entries (a role still in the field counts). */
export function savedNext(saved: Preferences, d: NextDraft): Preferences {
  return { ...saved, direction: d.direction, roles: addTo(d.roles, d.text, MAX_ROLES), levels: d.levels };
}

/** Places and modes as saved (a place still in the field counts). */
export function savedWhere(saved: Preferences, d: WhereDraft): Preferences {
  return { ...saved, locations: addTo(d.locations, d.text, MAX_PLACES), workModes: d.workModes, relocate: d.relocate };
}

/** Pay, countries and sponsorship as saved (a country still in the field counts). */
export function savedTerms(saved: Preferences, d: TermsDraft): Preferences {
  return {
    ...saved,
    salaryMin: d.salaryMin,
    currency: d.currency,
    authorizedIn: addTo(d.authorizedIn, d.text, MAX_COUNTRIES),
    needsSponsorship: d.needsSponsorship,
  };
}

/** The whole WHAT YOU WANT card as saved preferences (every part, a value still in a field counts). */
export function savedWant(saved: Preferences, next: NextDraft, where: WhereDraft, terms: TermsDraft): Preferences {
  return savedTerms(savedWhere(savedNext(saved, next), where), terms);
}

/**
 * Why WHAT YOU WANT's `Next` waits, or `null` when it can go: a role, a work mode, and a place
 * unless remote only (a role or place still in its field counts).
 */
export function wantMissing(next: NextDraft, where: WhereDraft): "role" | "mode" | "place" | null {
  if (addTo(next.roles, next.text, MAX_ROLES).length === 0) return "role";
  if (where.workModes.length === 0) return "mode";
  const places = addTo(where.locations, where.text, MAX_PLACES);
  if (!(where.workModes.length === 1 && where.workModes[0] === "remote") && places.length === 0) return "place";
  return null;
}
