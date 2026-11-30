// Applied before (round 5, `plans/nostavio-round5-build.md` §2.3): the words a job shows when a
// past application (an imported tracker row or a tracked application) has the same company and
// the same or a near-identical title, and the one question `Launch` asks first. The host works
// the mark out (`JobCard.appliedBefore`); the window only shows it. Pure; tested in
// actions-bar.logic.test.ts.

import type { AddResult, Application, AppliedBefore, JobCard } from "../host/gen";

const MONTHS = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

/** `12 AUG` (the year too when it is not this one); `null` when the day is unknown or unreadable. */
export function appliedDay(date: string | null, thisYear: number): string | null {
  const m = date?.match(/^(\d{4})-(\d{2})-(\d{2})$/);
  if (!m) return null;
  const [year, month, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
  if (month < 1 || month > 12 || d < 1 || d > 31) return null;
  return year === thisYear ? `${d} ${MONTHS[month - 1]}` : `${d} ${MONTHS[month - 1]} ${year}`;
}

/**
 * The detail's line under the actions, mono caps up to the role, the role as written:
 * `APPLIED 12 AUG AS` + `Junior Engineer`, or `APPLIED BEFORE AS` + the role without a day.
 */
export function appliedLine(ab: AppliedBefore, thisYear: number): { lead: string; role: string } {
  const when = appliedDay(ab.date, thisYear);
  return { lead: when ? `APPLIED ${when} AS` : "APPLIED BEFORE AS", role: ab.role.trim() || "this role" };
}

/** The row's quiet mark (`null`: none). */
export function appliedMark(card: Pick<JobCard, "appliedBefore">): string | null {
  return card.appliedBefore ? `APPLIED BEFORE AS ${card.appliedBefore.role.trim() || "this role"}` : null;
}

/** What a `Launch` came back with. */
export type LaunchOutcome =
  | { kind: "launched"; app: Application; added: boolean }
  | { kind: "ask"; reason: string }
  | { kind: "refused"; reason: string }
  | { kind: "none" };

/**
 * What `Launch` does with the host's answer: the application it made (or already had); the
 * host's refusal of a job applied to before (`appliedBefore`, the host's sentence ending
 * `Launch it again to apply anyway.`) asks inline, once (`again`: this was the relaunch, so a
 * second refusal is shown as it is); any other refusal is shown as the host's reason. The host
 * decides; the window never asks on its own.
 */
export function launchOutcome(r: AddResult, again: boolean): LaunchOutcome {
  const app = r.added[0] ?? r.existing[0];
  if (app) return { kind: "launched", app, added: r.added.length > 0 };
  const rej = r.rejected[0];
  if (!rej) return { kind: "none" };
  return rej.appliedBefore && !again ? { kind: "ask", reason: rej.reason } : { kind: "refused", reason: rej.reason };
}
