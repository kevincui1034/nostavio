// `THE LAST 14 DAYS`, pure: one entry per local day, oldest first and today last, with how many
// applications were sent that day (`proof.submittedAt`) and whether a follow-up fell due on it
// (the tracking row's day). The only drawing Home allows, and the first to cut. Tested in
// strip.logic.test.ts.

import type { DeckApp } from "../deck/model";
import { dayOfIso, localDay } from "../deck/sheets/track.logic";
import type { Tracking } from "../host/gen";

export const STRIP_DAYS = 14;

export type StripDay = { day: string; sent: number; followUp: boolean };

export function stripOf(apps: readonly Pick<DeckApp, "status" | "proof">[], tracking: readonly Pick<Tracking, "followUp">[], now: number): StripDay[] {
  const days: StripDay[] = [];
  const d = new Date(now);
  for (let i = STRIP_DAYS - 1; i >= 0; i--) {
    const at = new Date(d.getFullYear(), d.getMonth(), d.getDate() - i, 12).getTime();
    days.push({ day: localDay(at), sent: 0, followUp: false });
  }
  const index = new Map(days.map((x, i) => [x.day, i] as const));
  for (const a of apps) {
    if (a.status !== "submitted" || !a.proof) continue;
    const i = index.get(dayOfIso(a.proof.submittedAt));
    if (i !== undefined) days[i].sent += 1;
  }
  for (const t of tracking) {
    const i = t.followUp ? index.get(t.followUp) : undefined;
    if (i !== undefined) days[i].followUp = true;
  }
  return days;
}
