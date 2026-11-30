import { describe, expect, it } from "vitest";
import type { Application, BoardStatus } from "../host/gen";
import { ageWords, awayLines, lastHereWords, newOpenings, type AwayInput } from "./away.logic";
import { DAY, HOUR, NOW, fixture, hostApps } from "./test-fixtures";

const iso = (ms: number) => new Date(ms).toISOString();
const previous = NOW - 2 * DAY;
const start = NOW;

/** The fixture with one application sent and one stopped while away. */
function awayApps(): Application[] {
  const apps = hostApps();
  const sent = apps.find((a) => a.id === "app-northcove-data");
  if (sent?.proof) sent.proof = { ...sent.proof, submittedAt: iso(NOW - 17 * HOUR), signal: "candidateHome" };
  const stopped = apps.find((a) => a.id === "app-ombra");
  if (stopped) {
    stopped.stopReason = "Sign-in expired.";
    stopped.updated = iso(NOW - 20 * HOUR);
  }
  return apps;
}

const boards = (): BoardStatus[] => structuredClone(fixture.boards);
const input = (patch: Partial<AwayInput> = {}): AwayInput => ({ previous, start, apps: awayApps(), boards: boards(), jobs: null, now: NOW, ...patch });

describe("while you were away", () => {
  it("shows nothing on the first visit", () => {
    expect(awayLines(input({ previous: null }))).toEqual([]);
  });

  it("says what was sent, what the employer's site listed, what stopped, with where each leads", () => {
    const lines = awayLines(input());
    expect(lines.map((l) => l.text)).toEqual([
      "2 applications sent",
      "1 confirmed by the employer's site",
      "1 stopped: sign-in expired at Ombra Studio",
      "Job boards last checked 2 HOURS AGO",
    ]);
    expect(lines[0].target).toEqual({ deck: "submitted" });
    expect(lines[2].target).toEqual({ route: { view: "deck", appId: "app-ombra" } });
    expect(lines[3].target).toEqual({ route: { view: "settings", page: "boards" } });
  });

  it("never shows what happened in this session", () => {
    // The session began before the sends and the stop: they are this session's own.
    expect(awayLines(input({ start: NOW - 2 * DAY + HOUR, previous: NOW - 2 * DAY }))).toEqual([]);
    // A send after the session began is not counted.
    const apps = awayApps();
    const late = apps.find((a) => a.id === "app-cindervale");
    if (late?.proof) late.proof = { ...late.proof, submittedAt: iso(NOW + HOUR) };
    expect(awayLines(input({ apps })).find((l) => l.key === "sent")?.text).toBe("2 applications sent");
  });

  it("several stopped lead to the deck under STOPPED", () => {
    const apps = awayApps();
    const halden = apps.find((a) => a.id === "app-halden");
    if (halden) {
      halden.status = "stopped";
      halden.updated = iso(NOW - HOUR);
    }
    const line = awayLines(input({ apps })).find((l) => l.key === "stopped");
    expect(line).toEqual({ key: "stopped", text: "2 stopped", target: { deck: "stopped" } });
  });

  it("counts new openings posted in the window, and the strong ones", () => {
    const jobs = { items: [{ posted: iso(NOW - HOUR), fit: 4 }, { posted: iso(NOW - DAY), fit: 2 }, { posted: iso(NOW - 3 * DAY), fit: 4 }, { posted: null, fit: 4 }], limit: 100 };
    expect(newOpenings(jobs, previous, start)).toEqual({ count: 2, strong: 1, capped: false });
    const line = awayLines(input({ jobs })).find((l) => l.key === "jobs");
    expect(line).toEqual({ key: "jobs", text: "2 new openings, 1 strong match", target: { route: { view: "jobs", key: null } } });
    const full = { items: Array.from({ length: 3 }, () => ({ posted: iso(NOW - HOUR), fit: 1 })), limit: 3 };
    expect(awayLines(input({ jobs: full })).find((l) => l.key === "jobs")?.text).toBe("At least 3 new openings");
  });

  it("does not invent counts: no change, no block (the boards line alone is not a change)", () => {
    expect(awayLines(input({ apps: hostApps(), previous: NOW - HOUR }))).toEqual([]);
  });
});

describe("words for time", () => {
  it("LAST HERE, from the first visit to days", () => {
    expect(lastHereWords(null, NOW)).toBeNull();
    expect(lastHereWords(NOW - 30_000, NOW)).toBe("LAST HERE JUST NOW");
    expect(lastHereWords(NOW - 20 * 60_000, NOW)).toBe("LAST HERE 20 MIN AGO");
    expect(lastHereWords(NOW - HOUR, NOW)).toBe("LAST HERE 1 HOUR AGO");
    expect(lastHereWords(NOW - 2 * DAY, NOW)).toBe("LAST HERE 2 DAYS AGO");
    expect(ageWords(NOW + HOUR, NOW)).toBe("JUST NOW");
  });
});
