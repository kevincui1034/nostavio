// Basic and Advanced, pure: the kept choice (and a storage that throws), the hidden count, the
// changed count, and the line at a page's foot.

import { describe, expect, it } from "vitest";
import { DEFAULT_LEVEL, LEVEL_KEY, createHidden, moreLine, parseLevel, readLevel, summarize, writeLevel } from "./level.logic";

function memory(): Pick<Storage, "getItem" | "setItem"> & { data: Map<string, string> } {
  const data = new Map<string, string>();
  return { data, getItem: (k) => data.get(k) ?? null, setItem: (k, v) => void data.set(k, v) };
}

const throwing: Pick<Storage, "getItem" | "setItem"> = {
  getItem: () => {
    throw new Error("SecurityError");
  },
  setItem: () => {
    throw new Error("QuotaExceededError");
  },
};

describe("the kept choice", () => {
  it("is Basic by default and for anything it does not know", () => {
    expect(DEFAULT_LEVEL).toBe("basic");
    expect(parseLevel(null)).toBe("basic");
    expect(parseLevel("ADVANCED")).toBe("basic");
    expect(parseLevel("advanced")).toBe("advanced");
  });

  it("round-trips through storage under its own key", () => {
    const s = memory();
    expect(readLevel(() => s)).toBe("basic");
    expect(writeLevel(() => s, "advanced")).toBe(true);
    expect(s.data.get(LEVEL_KEY)).toBe("advanced");
    expect(readLevel(() => s)).toBe("advanced");
  });

  it("works when storage throws or is missing (Basic, nothing kept)", () => {
    expect(readLevel(() => throwing)).toBe("basic");
    expect(writeLevel(() => throwing, "advanced")).toBe(false);
    expect(
      readLevel(() => {
        throw new Error("no storage");
      }),
    ).toBe("basic");
    expect(readLevel(() => null)).toBe("basic");
    expect(writeLevel(() => undefined, "basic")).toBe(false);
  });
});

describe("rows hidden in Basic", () => {
  it("counts each row once, and only changed rows that are hidden", () => {
    expect(summarize([])).toEqual({ hidden: 0, changed: 0 });
    expect(
      summarize([
        { rows: ["weight-title"], changed: ["weight-title"] },
        { rows: ["weight-skills"], changed: [] },
        { rows: ["agent-models"], changed: [] },
        { rows: ["agent-models"], changed: [] },
        { rows: [], changed: ["not-a-hidden-row"] },
      ]),
    ).toEqual({ hidden: 3, changed: 1 });
  });

  it("writes the foot line with the changed count only when one differs", () => {
    expect(moreLine({ hidden: 0, changed: 0 })).toBeNull();
    expect(moreLine({ hidden: 4, changed: 0 })).toBe("4 MORE IN ADVANCED");
    expect(moreLine({ hidden: 10, changed: 1 })).toBe("10 MORE IN ADVANCED · 1 CHANGED");
  });

  it("keeps a page's register as parts hide and show", () => {
    const h = createHidden();
    let told = 0;
    const off = h.subscribe(() => told++);
    const a = h.add("a", { rows: ["per-employer", "per-day", "min-gap"], changed: [] });
    const b = h.add("b", { rows: ["weight-title"], changed: ["weight-title"] });
    expect(h.snapshot()).toEqual({ hidden: 4, changed: 1 });
    // A part re-added under its key (its value changed) replaces itself.
    h.add("b", { rows: ["weight-title"], changed: [] });
    expect(h.snapshot()).toEqual({ hidden: 4, changed: 0 });
    a();
    expect(h.snapshot()).toEqual({ hidden: 1, changed: 0 });
    // A stale remover does not take out the newer entry.
    b();
    expect(h.snapshot()).toEqual({ hidden: 1, changed: 0 });
    off();
    const before = told;
    h.add("c", { rows: ["x"], changed: [] });
    expect(told).toBe(before);
  });
});
