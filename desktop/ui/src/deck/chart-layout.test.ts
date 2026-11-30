import { describe, expect, it } from "vitest";
import { AMBIENT_LIMIT, PAD, RIM, TAG_LIMIT, WAIT, densityOf, keepsAmbient, keepsTagAmbient, layoutChart, namedNeeds, packSent, ringCapacity, showsText, spreadOnCircle } from "./chart-layout";
import type { Status } from "./model";

/** Smallest circular distance between neighbours, degrees. */
function minSeparation(angles: number[]): number {
  const s = [...angles].sort((a, b) => a - b);
  let min = Infinity;
  for (let i = 0; i < s.length; i++) {
    const next = i + 1 < s.length ? s[i + 1] : s[0] + 360;
    min = Math.min(min, next - s[i]);
  }
  return min;
}

describe("showsText: the tag thinning rule", () => {
  const ctx = (count: number, hoverId: string | null = null, selectedId: string | null = null) => ({ count, hoverId, selectedId });
  const app = (status: Status, id = "a") => ({ id, status });

  it("names every plane in flight up to the limit", () => {
    for (const s of ["queued", "flying", "needs-you", "stopped"] as Status[]) {
      expect(showsText(app(s), ctx(TAG_LIMIT))).toBe(true);
    }
  });

  it("keeps parked planes glyph-only at any count", () => {
    expect(showsText(app("submitted"), ctx(3))).toBe(false);
    expect(showsText(app("submitted"), ctx(120))).toBe(false);
  });

  it("beyond the limit only needs-you planes keep their name", () => {
    expect(showsText(app("needs-you"), ctx(TAG_LIMIT + 1))).toBe(true);
    for (const s of ["queued", "flying", "stopped", "submitted"] as Status[]) {
      expect(showsText(app(s), ctx(TAG_LIMIT + 1))).toBe(false);
    }
  });

  it("hover and selection always show the name", () => {
    expect(showsText(app("flying", "x"), ctx(120, "x"))).toBe(true);
    expect(showsText(app("submitted", "x"), ctx(120, null, "x"))).toBe(true);
    expect(showsText(app("flying", "x"), ctx(120, "y", "z"))).toBe(false);
  });

  it("on a busy chart only the longest-waiting needs-you planes keep a name", () => {
    const apps = Array.from({ length: 14 }, (_, i) => ({ id: `n${i}`, status: "needs-you" as Status, updatedAt: `2026-11-20T09:${String(59 - i).padStart(2, "0")}:00Z` }));
    const named = namedNeeds(apps, 10);
    expect(named.size).toBe(10);
    expect(named.has("n13")).toBe(true); // waited longest
    expect(named.has("n0")).toBe(false);
    expect(showsText(app("needs-you", "n0"), { ...ctx(120), named })).toBe(false);
    expect(showsText(app("needs-you", "n13"), { ...ctx(120), named })).toBe(true);
    expect(showsText(app("needs-you", "n0"), { ...ctx(120, "n0"), named })).toBe(true);
  });

  it("density steps with the count", () => {
    expect(densityOf(9)).toBe("normal");
    expect(densityOf(40)).toBe("dense");
    expect(densityOf(120)).toBe("crowded");
  });
});

describe("spreadOnCircle", () => {
  it("leaves well-spaced angles where they are", () => {
    expect(spreadOnCircle([10, 100, 200, 300], 20)).toEqual([10, 100, 200, 300]);
  });

  it("parts two coincident angles evenly around their wish", () => {
    const [a, b] = spreadOnCircle([50, 50], 20);
    expect(a).toBeCloseTo(40);
    expect(b).toBeCloseTo(60);
  });

  it("keeps order and the minimum gap across the wrap", () => {
    const wish = [355, 2, 5, 358, 180];
    const out = spreadOnCircle(wish, 15);
    expect(minSeparation(out)).toBeGreaterThanOrEqual(15 - 1e-6);
    // 180 was alone: it does not move.
    expect(out[4]).toBeCloseTo(180);
  });

  it("falls back to an even ring when there is no room", () => {
    const out = spreadOnCircle([0, 1, 2, 3], 120);
    expect(minSeparation(out)).toBeCloseTo(90);
  });

  it("is deterministic", () => {
    const wish = Array.from({ length: 30 }, (_, i) => (i * 37) % 360);
    expect(spreadOnCircle(wish, 11)).toEqual(spreadOnCircle(wish, 11));
  });
});

describe("packSent: sent planes park in rings around the pad", () => {
  const planes = (n: number, bearing = (i: number) => i * 3) =>
    Array.from({ length: n }, (_, i) => ({ id: `s${String(i).padStart(3, "0")}`, bearing: bearing(i), at: `2026-11-20T09:${String(i % 60).padStart(2, "0")}:00Z` }));

  it("a few sent planes stay on the pad edge at their own bearings", () => {
    const slots = packSent(
      [
        { id: "a", bearing: 10, at: "1" },
        { id: "b", bearing: 120, at: "2" },
      ],
      { spacing: 46, ringGap: 44 },
    );
    expect(slots.get("a")).toEqual({ r: PAD, bearing: 10 });
    expect(slots.get("b")).toEqual({ r: PAD, bearing: 120 });
  });

  it("never overlaps: on every ring neighbours keep the spacing", () => {
    const spacing = 30;
    const slots = packSent(planes(60, () => 90), { spacing, ringGap: 30 });
    expect(slots.size).toBe(60);
    const rings = new Map<number, number[]>();
    for (const s of slots.values()) rings.set(s.r, [...(rings.get(s.r) ?? []), s.bearing]);
    expect(rings.size).toBeGreaterThan(1);
    for (const [r, angles] of rings) {
      expect(angles.length).toBeLessThanOrEqual(ringCapacity(r, spacing));
      const arc = (minSeparation(angles) * Math.PI * r) / 180;
      expect(arc).toBeGreaterThanOrEqual(spacing - 0.5);
    }
  });

  it("earliest landings take the inner ring", () => {
    const slots = packSent(planes(40), { spacing: 40, ringGap: 40 });
    const inner = ringCapacity(PAD, 40);
    expect(slots.get("s000")?.r).toBe(PAD);
    expect(slots.get(`s${String(inner - 1).padStart(3, "0")}`)?.r).toBe(PAD);
    expect(slots.get(`s${String(inner).padStart(3, "0")}`)?.r).toBe(PAD + 40);
  });
});

describe("layoutChart", () => {
  const app = (id: string, status: Status, progress: number, bearing: number) => ({ id, status, progress, bearing, updatedAt: "2026-11-20T09:00:00Z" });

  it("queued wait outside the rim, flying by progress, sent on the pad", () => {
    const slots = layoutChart([app("q", "queued", 0, 10), app("f", "flying", 0.5, 90), app("s", "submitted", 1, 200)]);
    expect(slots.get("q")).toEqual({ r: WAIT, bearing: 10 });
    expect(slots.get("f")).toEqual({ r: RIM - 180, bearing: 90 });
    expect(slots.get("s")).toEqual({ r: PAD, bearing: 200 });
  });
});

describe("keepsAmbient", () => {
  const ctx = (count: number, extra: Partial<{ hoverId: string; selectedId: string; dim: boolean }> = {}) => ({
    count,
    hoverId: extra.hoverId ?? null,
    selectedId: extra.selectedId ?? null,
    dim: extra.dim ?? false,
  });
  const flying = { id: "f", status: "flying" as Status };
  const needs = { id: "n", status: "needs-you" as Status };

  it("every plane moves on a normal chart, none that the filter dims", () => {
    expect(keepsAmbient(flying, ctx(9))).toBe(true);
    expect(keepsAmbient(flying, ctx(AMBIENT_LIMIT))).toBe(true);
    expect(keepsAmbient(needs, ctx(9, { dim: true }))).toBe(false);
    expect(keepsAmbient(flying, ctx(9, { dim: true, hoverId: "f" }))).toBe(false);
  });

  it("past the limit only needs-you, hovered and selected planes move", () => {
    const n = AMBIENT_LIMIT + 1;
    expect(keepsAmbient(flying, ctx(n))).toBe(false);
    expect(keepsAmbient(needs, ctx(n))).toBe(true);
    expect(keepsAmbient(flying, ctx(n, { hoverId: "f" }))).toBe(true);
    expect(keepsAmbient(flying, ctx(n, { selectedId: "f" }))).toBe(true);
  });

  it("past the limit only named tags keep their halo; still planes never do", () => {
    const n = AMBIENT_LIMIT + 1;
    expect(keepsTagAmbient(needs, { ...ctx(9), text: false })).toBe(true);
    expect(keepsTagAmbient(needs, { ...ctx(n), text: true })).toBe(true);
    expect(keepsTagAmbient(needs, { ...ctx(n), text: false })).toBe(false);
    expect(keepsTagAmbient(flying, { ...ctx(n), text: true })).toBe(false);
    expect(keepsTagAmbient(needs, { ...ctx(9, { dim: true }), text: true })).toBe(false);
  });
});
