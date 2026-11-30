import { describe, expect, it } from "vitest";
import { assignBearings } from "../host/adapter";
import demo from "../host/fixtures/demo.json";
import type { Application, DemoFixture } from "../host/gen";
import { pageCount, pageLabel, padRoles, seeAllOpensJobs } from "./launch-pad-data";

const fixture = demo as unknown as DemoFixture;

describe("paging", () => {
  it("reads 1–30 OF 212", () => {
    expect(pageLabel(0, 30, 30, 212)).toBe("1–30 OF 212");
    expect(pageLabel(7, 30, 2, 212)).toBe("211–212 OF 212");
    expect(pageLabel(0, 30, 0, 0)).toBe("0 OF 0");
  });

  it("counts pages", () => {
    expect(pageCount(212, 30)).toBe(8);
    expect(pageCount(30, 30)).toBe(1);
    expect(pageCount(0, 30)).toBe(1);
  });
});

describe("padRoles", () => {
  it("marks roles already on the chart as added, keeps the host's order", () => {
    const page = fixture.roles;
    const taken = new Set(fixture.apps.map((a) => a.posting));
    const roles = padRoles(page, taken, Date.parse(fixture.now));
    expect(roles.map((r) => r.id)).toEqual(page.items.map((r) => r.posting.key));
    for (const r of roles) expect(r.added).toBe(taken.has(r.id));
    expect(padRoles(page, new Set(), Date.parse(fixture.now)).some((r) => r.added)).toBe(false);
  });
});

describe("bearings stay put across a restart of the window", () => {
  it("adding applications one by one gives the same bearings as loading them all at once", () => {
    const apps = [...fixture.apps].sort((a, b) => (a.created < b.created ? -1 : 1));
    let live: Readonly<Record<string, number>> = {};
    const seen: Application[] = [];
    for (const app of apps) {
      seen.push(app);
      live = assignBearings(seen, live);
    }
    const restarted = assignBearings([...fixture.apps].reverse(), {});
    expect(restarted).toEqual(live);
  });

  it("an update never moves a bearing", () => {
    const first = assignBearings(fixture.apps, {});
    const updated = fixture.apps.map((a) => ({ ...a, status: "submitted" as const, updated: "2026-11-21T00:00:00Z" }));
    expect(assignBearings(updated, first)).toBe(first);
  });
});

describe("See all", () => {
  it("grows the card for a short list, opens the Jobs page past 60 roles", () => {
    expect(seeAllOpensJobs(4)).toBe(false);
    expect(seeAllOpensJobs(60)).toBe(false);
    expect(seeAllOpensJobs(61)).toBe(true);
    expect(seeAllOpensJobs(6508)).toBe(true);
  });
});
