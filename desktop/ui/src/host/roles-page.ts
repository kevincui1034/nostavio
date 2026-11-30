// The launch pad's roles page as the store keeps it (round 4 correction). `UPDATED 3H AGO` was
// seen to stay put after a refresh had finished: the store ignored the time `roles.updated`
// carries and waited for a second read (`roles.list`), and nothing ordered those reads, so one
// started before the sweep's end (the pad's retry, an earlier event, a reconnect's reload) could
// land last and put the old time back. Now the event's time goes in at once, and a page read
// never moves the time backwards. Pure; tested in roles-page.test.ts.

import type { RolesPage } from "./gen";

const ms = (iso: string | null): number => {
  const t = iso ? Date.parse(iso) : NaN;
  return Number.isNaN(t) ? -Infinity : t;
};

/** The later of two times (`null` loses to any time). */
export function laterTime(a: string | null, b: string | null): string | null {
  return ms(b) > ms(a) ? b : a;
}

/** `roles.updated`: the held page with the event's time and board count, before the re-read. */
export function withRolesEvent(held: RolesPage | null, data: { boards: number; updatedAt: string }): RolesPage | null {
  if (!held) return held;
  const updatedAt = laterTime(held.updatedAt, data.updatedAt);
  if (updatedAt === held.updatedAt && data.boards === held.boards) return held;
  return { ...held, updatedAt, boards: data.boards };
}

/** A page read arrived: its rows and counts, but never an older time than the one held. */
export function mergeRolesPage(held: RolesPage | null, next: RolesPage): RolesPage {
  if (!held) return next;
  const updatedAt = laterTime(next.updatedAt, held.updatedAt);
  return updatedAt === next.updatedAt ? next : { ...next, updatedAt };
}
