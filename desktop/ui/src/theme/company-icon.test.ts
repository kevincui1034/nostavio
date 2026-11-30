import { describe, expect, it } from "vitest";
import { TONES, initialOf, toneOf } from "./company-icon";

describe("the company letter tile", () => {
  it("draws the first letter or digit, upper case", () => {
    expect(initialOf("Northcove Health")).toBe("N");
    expect(initialOf("  3M-ish")).toBe("3");
    expect(initialOf("élan")).toBe("É");
    expect(initialOf("—")).toBe("?");
  });

  it("picks a stable tone from the name, spread over every tone", () => {
    expect(toneOf("Fernway")).toBe(toneOf(" fernway "));
    const names = ["Fernway", "Halden", "Northcove Health", "Loomstack", "Pinecrest Logistics", "Saltmarsh Energy", "Kestrel Pay", "Ombra Studio", "Glasswing Analytics", "Tallowind", "Brackenridge", "Cindervale"];
    const tones = new Set(names.map(toneOf));
    for (const t of tones) expect(t >= 0 && t < TONES).toBe(true);
    expect(tones.size).toBeGreaterThan(2);
  });
});
