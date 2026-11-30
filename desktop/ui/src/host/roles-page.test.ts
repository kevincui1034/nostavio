import { describe, expect, it } from "vitest";
import demo from "./fixtures/demo.json";
import type { DemoFixture, RolesPage } from "./gen";
import { agoWords } from "./time";
import { laterTime, mergeRolesPage, withRolesEvent } from "./roles-page";

const fixture = demo as unknown as DemoFixture;
const page = (updatedAt: string | null, patch: Partial<RolesPage> = {}): RolesPage => ({ ...structuredClone(fixture.roles), updatedAt, ...patch });

const THREE_H = "2026-11-20T06:00:00Z";
const NOW = Date.parse("2026-11-20T09:00:00Z");

describe("UPDATED … follows roles.updated (round 4 correction)", () => {
  it("the event's time goes in at once, before the re-read", () => {
    const held = page(THREE_H);
    expect(agoWords(held.updatedAt ?? "", NOW)).toBe("3H AGO");
    const next = withRolesEvent(held, { boards: 9, updatedAt: "2026-11-20T09:00:00Z" });
    expect(next?.updatedAt).toBe("2026-11-20T09:00:00Z");
    expect(agoWords(next?.updatedAt ?? "", NOW)).toBe("NOW");
    expect(next?.boards).toBe(9);
    // The rows wait for the re-read.
    expect(next?.items).toBe(held.items);
  });

  it("a re-read that started before the sweep ended cannot put the old time back", () => {
    const afterEvent = withRolesEvent(page(THREE_H), { boards: 9, updatedAt: "2026-11-20T09:00:00Z" });
    const staleRead = page(THREE_H, { total: 15 });
    const merged = mergeRolesPage(afterEvent, staleRead);
    expect(merged.updatedAt).toBe("2026-11-20T09:00:00Z");
    expect(merged.total).toBe(15);
  });

  it("a newer read wins as it is", () => {
    const fresh = page("2026-11-20T09:05:00Z");
    expect(mergeRolesPage(page(THREE_H), fresh)).toBe(fresh);
    expect(mergeRolesPage(null, fresh)).toBe(fresh);
  });

  it("an older event changes nothing", () => {
    const held = page("2026-11-20T09:00:00Z");
    expect(withRolesEvent(held, { boards: held.boards, updatedAt: THREE_H })).toBe(held);
    expect(withRolesEvent(null, { boards: 3, updatedAt: THREE_H })).toBeNull();
  });

  it("a time beats none", () => {
    expect(laterTime(null, THREE_H)).toBe(THREE_H);
    expect(laterTime(THREE_H, null)).toBe(THREE_H);
  });
});
