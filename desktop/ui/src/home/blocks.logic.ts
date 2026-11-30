// Home's page, pure: the serif state line, which blocks show in each state (a quiet day is
// short: no block draws an empty box or a zero), what blocks starting anything (no agent ready,
// Chrome missing or not set up), and the words of the date line. Tested in blocks.logic.test.ts.

import { readyTaskAgent } from "../boarding/flow";
import type { AgentInfo, HostStatus } from "../host/gen";

/** `Avery, 3 things need you.` / `2 applications are running.` / `Nothing needs you.` */
export function stateLine(count: number, running: number, firstName: string | null): string {
  const line =
    count > 0
      ? `${count} ${count === 1 ? "thing needs" : "things need"} you.`
      : running > 0
        ? `${running} ${running === 1 ? "application is" : "applications are"} running.`
        : "Nothing needs you.";
  if (!firstName) return line;
  return `${firstName}, ${line.charAt(0).toLowerCase()}${line.slice(1)}`;
}

/** The first word of the bank's name (`Avery Quinn` → `Avery`), or null. */
export function firstNameOf(name: string | null | undefined): string | null {
  const first = (name ?? "").trim().split(/\s+/)[0] ?? "";
  return first && /\p{L}/u.test(first) ? first : null;
}

/** What stops anything from being launched, the first one only (agents first). */
export type Blocker = { kind: "agent" } | { kind: "chromeMissing" } | { kind: "chromeSetup" };

export function blockerOf(status: HostStatus | null, agents: readonly AgentInfo[] | null): Blocker | null {
  if (agents && !readyTaskAgent(agents)) return { kind: "agent" };
  if (status && !status.chrome.found) return { kind: "chromeMissing" };
  if (status && !status.chrome.profileReady) return { kind: "chromeSetup" };
  return null;
}

export type BlocksInput = {
  /** The data the page needs is not in yet. */
  loading: boolean;
  pickUp: boolean;
  needs: number;
  running: number;
  /** The queue is paused (said in In flight, even with nothing running). */
  paused: boolean;
  away: number;
  /** The 14-day strip has at least one tick or mark to draw. */
  strip: boolean;
};

export type Blocks = { pickUp: boolean; needs: boolean; inFlight: boolean; away: boolean; start: boolean; strip: boolean };

/** Which blocks the page holds. Start something is always there; the others only with content. */
export function blocksOf(b: BlocksInput): Blocks {
  if (b.loading) return { pickUp: false, needs: false, inFlight: false, away: false, start: true, strip: false };
  return {
    pickUp: b.pickUp,
    needs: b.needs > 0,
    inFlight: b.running > 0 || b.paused,
    away: b.away > 0,
    start: true,
    strip: b.strip,
  };
}

const DAYS = ["SUNDAY", "MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY"];
const MONTHS = ["JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE", "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER", "DECEMBER"];

/** `FRIDAY 20 NOVEMBER` (local). */
export function dayWords(now: number): string {
  const d = new Date(now);
  return `${DAYS[d.getDay()]} ${d.getDate()} ${MONTHS[d.getMonth()]}`;
}
