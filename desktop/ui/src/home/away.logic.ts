// "While you were away", pure: what changed between the time the window was last here on this
// host and the moment this page first saw it again, from timestamps already on the data:
// applications sent (`proof.submittedAt`), those the employer's site itself listed
// (`proof.signal`: its applications list or candidate home), applications stopped (`updated` of
// a stopped one), new openings (`JobCard.posted` of jobs not yet seen, from one page of the
// newest). Anything after this session began is this session's own doing and is never shown.
// The first visit (no last-here) shows nothing. Tested in away.logic.test.ts.

import type { StatusChip } from "../deck/manifest-filter.logic";
import type { Application, BoardStatus, JobCard } from "../host/gen";
import type { Route } from "../shell/router";

/** Where a line leads: a route, or the deck under one of its status chips. */
export type AwayTarget = { route: Route } | { deck: StatusChip };

export type AwayLine = { key: string; text: string; target: AwayTarget };

/** One page of the newest unseen jobs (`jobs.search`, states `new`, sort `newest`). */
export type NewJobs = { items: readonly Pick<JobCard, "posted" | "fit">[]; limit: number };

export const STRONG_FIT = 4;

export type AwayInput = {
  /** When the window was last here (ms), null on the first visit. */
  previous: number | null;
  /** When this page first saw the host (ms): later changes are this session's. */
  start: number;
  apps: readonly Application[];
  boards: readonly BoardStatus[] | null;
  jobs: NewJobs | null;
  now: number;
};

const SITE_LISTED = new Set(["applicationsList", "candidateHome"]);

function within(iso: string | null | undefined, from: number, to: number): boolean {
  if (!iso) return false;
  const t = Date.parse(iso);
  return Number.isFinite(t) && t > from && t <= to;
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** `Posting closed.` → `posting closed`. */
function reasonWords(app: Application): string {
  if (app.stopCode === "alreadyApplied") return "already applied there";
  const r = (app.stopReason ?? "").trim().replace(/[.\s]+$/, "");
  if (!r) return "stopped";
  return r.charAt(0).toLowerCase() + r.slice(1);
}

/** How many of one page of the newest jobs were posted in the window; `capped` when the page was full. */
export function newOpenings(jobs: NewJobs, from: number, to: number): { count: number; strong: number; capped: boolean } {
  const fresh = jobs.items.filter((j) => within(j.posted, from, to));
  return { count: fresh.length, strong: fresh.filter((j) => j.fit >= STRONG_FIT).length, capped: fresh.length >= jobs.limit && jobs.limit > 0 };
}

export function awayLines({ previous, start, apps, boards, jobs, now }: AwayInput): AwayLine[] {
  if (previous === null || previous >= start) return [];
  const lines: AwayLine[] = [];

  const sent = apps.filter((a) => a.status === "submitted" && within(a.proof?.submittedAt, previous, start));
  if (sent.length > 0) lines.push({ key: "sent", text: `${plural(sent.length, "application", "applications")} sent`, target: { deck: "submitted" } });
  const listed = sent.filter((a) => a.proof && SITE_LISTED.has(a.proof.signal));
  if (listed.length > 0) lines.push({ key: "listed", text: `${listed.length} confirmed by the employer's site`, target: { deck: "submitted" } });

  const stopped = apps.filter((a) => a.status === "stopped" && within(a.updated, previous, start));
  if (stopped.length === 1) {
    const a = stopped[0];
    lines.push({ key: "stopped", text: `1 stopped: ${reasonWords(a)} at ${a.company}`, target: { route: { view: "deck", appId: a.id } } });
  } else if (stopped.length > 1) {
    lines.push({ key: "stopped", text: `${stopped.length} stopped`, target: { deck: "stopped" } });
  }

  if (jobs) {
    const fresh = newOpenings(jobs, previous, start);
    if (fresh.count > 0) {
      const count = fresh.capped ? `At least ${fresh.count} new openings` : plural(fresh.count, "new opening", "new openings");
      const strong = fresh.strong > 0 ? `, ${plural(fresh.strong, "strong match", "strong matches")}` : "";
      lines.push({ key: "jobs", text: `${count}${strong}`, target: { route: { view: "jobs", key: null } } });
    }
  }

  // Not a change itself: said only beside changes, so the block is never just this line.
  if (lines.length > 0 && boards) {
    const last = boards.reduce<string | null>((m, b) => (b.lastSweep && (!m || b.lastSweep > m) ? b.lastSweep : m), null);
    if (last) lines.push({ key: "boards", text: `Job boards last checked ${ageWords(Date.parse(last), now)}`, target: { route: { view: "settings", page: "boards" } } });
  }
  return lines;
}

/** Mono words for a past instant: `JUST NOW`, `20 MIN AGO`, `3 HOURS AGO`, `2 DAYS AGO`. */
export function ageWords(at: number, now: number): string {
  if (!Number.isFinite(at)) return "";
  const s = Math.max(0, Math.floor((now - at) / 1000));
  if (s < 60) return "JUST NOW";
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} MIN AGO`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h} ${h === 1 ? "HOUR" : "HOURS"} AGO`;
  const d = Math.floor(h / 24);
  return `${d} ${d === 1 ? "DAY" : "DAYS"} AGO`;
}

/** `LAST HERE 2 DAYS AGO` (null on the first visit). */
export function lastHereWords(previous: number | null, now: number): string | null {
  return previous === null ? null : `LAST HERE ${ageWords(previous, now)}`;
}
