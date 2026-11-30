// The field's words and when it can be drawn, pure: tested in field.logic.test.ts.

import type { JobPoint } from "../host/gen";

/** `jobs.points` answers at most this many dots. */
export const POINTS_CAP = 6000;

/**
 * The points have scores to place them by. While the catalog is still being ranked every job
 * scores 0 and would sit flat on the zero line: the field stays a ghost until a score exists.
 * No points at all is a plain empty field, not a ghost.
 */
export function scoresReady(points: readonly Pick<JobPoint, "score">[] | null): boolean {
  if (!points) return false;
  return points.length === 0 || points.some((p) => p.score > 0);
}

/** `212 JOBS · 14 POSTED TODAY` (posted in the last 24 hours). */
export function fieldSummary(total: number | null, points: JobPoint[] | null): string {
  const n = total ?? points?.length ?? 0;
  const jobs = `${n.toLocaleString("en-US")} ${n === 1 ? "JOB" : "JOBS"}`;
  // Past the cap the dots are a sample: say how many are drawn, not a count they cannot give.
  if (points && points.length >= POINTS_CAP && n > points.length) return `${jobs} · ${points.length.toLocaleString("en-US")} DRAWN`;
  const today = points ? points.filter((p) => p.ageDays < 1).length : 0;
  return `${jobs} · ${today.toLocaleString("en-US")} POSTED TODAY`;
}
