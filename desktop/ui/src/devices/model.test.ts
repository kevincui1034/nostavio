import { describe, expect, it } from "vitest";
import type { Device } from "../host/gen";
import {
  FRESH_MS,
  GHOST_EXIT_MS,
  addressLabel,
  countdown,
  detailLabel,
  deviceBearings,
  freshness,
  ghostBearing,
  ghostPhase,
  groupCode,
  isTailscaleMissing,
  kindLabel,
  lastSeenLabel,
  moveIndex,
  seenToday,
} from "./model";

const NOW = Date.parse("2026-11-20T09:00:00Z");
const iso = (ms: number) => new Date(ms).toISOString().replace(/\.\d{3}Z$/, "Z");

function device(id: string, pairedAt: string, patch: Partial<Device> = {}): Device {
  return { id, name: id, kind: "iphone", publicKey: "", pairedAt, lastSeen: null, revoked: false, ...patch };
}

describe("freshness", () => {
  it("is fresh within five minutes, older after", () => {
    expect(freshness({ lastSeen: iso(NOW - 60_000), revoked: false }, NOW)).toBe("fresh");
    expect(freshness({ lastSeen: iso(NOW - FRESH_MS), revoked: false }, NOW)).toBe("fresh");
    expect(freshness({ lastSeen: iso(NOW - FRESH_MS - 1000), revoked: false }, NOW)).toBe("older");
  });

  it("knows never-seen and revoked", () => {
    expect(freshness({ lastSeen: null, revoked: false }, NOW)).toBe("never");
    expect(freshness({ lastSeen: iso(NOW), revoked: true }, NOW)).toBe("revoked");
    expect(freshness({ lastSeen: "garbage", revoked: false }, NOW)).toBe("never");
  });

  it("counts seen today on this PC's calendar, never revoked ones", () => {
    const d = new Date(NOW);
    const startOfDay = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
    expect(seenToday({ lastSeen: iso(startOfDay + 1000), revoked: false }, NOW)).toBe(true);
    expect(seenToday({ lastSeen: iso(startOfDay - 1000), revoked: false }, NOW)).toBe(false);
    expect(seenToday({ lastSeen: iso(NOW), revoked: true }, NOW)).toBe(false);
  });

  it("labels last seen in mono caps", () => {
    expect(lastSeenLabel({ lastSeen: iso(NOW - 14 * 60_000), revoked: false }, NOW)).toBe("14M");
    expect(lastSeenLabel({ lastSeen: iso(NOW - 10_000), revoked: false }, NOW)).toBe("NOW");
    expect(lastSeenLabel({ lastSeen: null, revoked: false }, NOW)).toBe("NEVER");
    expect(lastSeenLabel({ lastSeen: iso(NOW), revoked: true }, NOW)).toBe("REVOKED");
  });
});

describe("bearings", () => {
  const a = device("dev-a", "2026-11-01T10:00:00Z");
  const b = device("dev-b", "2026-11-04T10:00:00Z");
  const c = device("dev-c", "2026-11-11T10:00:00Z", { revoked: true });

  it("spreads devices around the ring in pairing order", () => {
    const got = deviceBearings([c, a, b]);
    expect(got["dev-a"]).toBe(42);
    expect(got["dev-b"]).toBe(222);
    expect(new Set(Object.values(got)).size).toBe(3);
  });

  it("does not depend on the list's order", () => {
    expect(deviceBearings([a, b, c])).toEqual(deviceBearings([c, b, a]));
  });

  it("never moves a parked device when another pairs", () => {
    const before = deviceBearings([a, b, c]);
    const d = device("dev-d", "2026-11-20T09:00:00Z");
    const after = deviceBearings([a, b, c, d]);
    for (const id of ["dev-a", "dev-b", "dev-c"]) expect(after[id]).toBe(before[id]);
    // The ghost aims exactly where the new device then parks.
    expect(ghostBearing([a, b, c])).toBe(after["dev-d"]);
  });

  it("starts an empty orbit at a fixed bearing", () => {
    expect(ghostBearing([])).toBe(42);
  });
});

describe("pairing code", () => {
  it("groups the code", () => {
    expect(groupCode("26625510")).toBe("2662 5510");
    expect(groupCode("731284")).toBe("731 284");
    expect(groupCode("2662 5510")).toBe("2662 5510");
  });

  it("counts down from issue to expiry", () => {
    const issued = NOW;
    const expires = iso(NOW + 10 * 60_000);
    const start = countdown(expires, issued, NOW);
    expect(start).toMatchObject({ left: 600, label: "10:00", expired: false });
    expect(start.fraction).toBeCloseTo(1);
    const mid = countdown(expires, issued, NOW + 5 * 60_000 + 1500);
    expect(mid.label).toBe("4:59");
    expect(mid.fraction).toBeCloseTo(0.4975, 3);
    const end = countdown(expires, issued, NOW + 11 * 60_000);
    expect(end).toMatchObject({ left: 0, label: "0:00", fraction: 0, expired: true });
  });

  it("treats a bad timestamp as expired", () => {
    expect(countdown("soon", NOW, NOW).expired).toBe(true);
  });

  it("names the address, or why there is none", () => {
    expect(addressLabel("100.64.0.7:7420", false)).toEqual({ text: "100.64.0.7:7420", known: true });
    expect(addressLabel(null, true).text).toBe("TAILSCALE NOT FOUND");
    expect(addressLabel(null, false).text).toBe("NOT REACHABLE YET");
    expect(isTailscaleMissing("Tailscale is not installed on this PC. Install Tailscale")).toBe(true);
    expect(isTailscaleMissing("Not connected to the host")).toBe(false);
  });
});

describe("ghost dart", () => {
  it("waits while a code is live and approaches while a device asks", () => {
    expect(ghostPhase({ codeLive: false, requested: false, outcome: null, now: NOW })).toBe("none");
    expect(ghostPhase({ codeLive: true, requested: false, outcome: null, now: NOW })).toBe("waiting");
    expect(ghostPhase({ codeLive: true, requested: true, outcome: null, now: NOW })).toBe("approaching");
  });

  it("arrives when accepted and turns away when rejected or expired, for a moment", () => {
    const at = NOW;
    expect(ghostPhase({ codeLive: false, requested: false, outcome: { kind: "accepted", at }, now: at + 100 })).toBe("arriving");
    expect(ghostPhase({ codeLive: false, requested: false, outcome: { kind: "rejected", at }, now: at + 100 })).toBe("leaving");
    expect(ghostPhase({ codeLive: false, requested: false, outcome: { kind: "expired", at }, now: at + 100 })).toBe("leaving");
    expect(ghostPhase({ codeLive: false, requested: false, outcome: { kind: "accepted", at }, now: at + GHOST_EXIT_MS })).toBe("none");
  });
});

describe("rail keys", () => {
  it("moves within bounds", () => {
    expect(moveIndex("ArrowDown", 0, 3)).toBe(1);
    expect(moveIndex("ArrowDown", 2, 3)).toBe(2);
    expect(moveIndex("ArrowUp", 0, 3)).toBe(0);
    expect(moveIndex("End", 0, 3)).toBe(2);
    expect(moveIndex("a", 0, 3)).toBeNull();
  });
});

describe("device kinds", () => {
  it("names each kind, and a kind this window does not know as a device", () => {
    expect(kindLabel("windows")).toBe("WINDOWS");
    expect(kindLabel("mac")).toBe("MAC");
    expect(kindLabel("iphone")).toBe("IPHONE");
    expect(kindLabel("other")).toBe("DEVICE");
    expect(kindLabel("visionPro")).toBe("DEVICE");
    expect(kindLabel("toString")).toBe("DEVICE");
    expect(detailLabel({ kind: "mac", pairedAt: "2026-11-12T09:15:00Z" })).toMatch(/^MAC · PAIRED /);
  });
});
