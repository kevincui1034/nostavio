import { describe, expect, it } from "vitest";
import demo from "../host/fixtures/demo.json";
import type { DemoFixture, MatchRules, ScoreWeights } from "../host/gen";
import {
  DEFAULT_WEIGHTS,
  KEYWORDS_MAX,
  WEIGHTS,
  addKeyword,
  checkAssembly,
  checkRules,
  checkWeights,
  parseWhole,
  removeKeyword,
  resetRules,
  rulesAtDefaults,
  sameWeights,
  shareWord,
  shares,
  step,
  toggleLevel,
} from "./rules.logic";

const fixture = demo as unknown as DemoFixture;
const sum = (r: Record<string, number>) => Object.values(r).reduce((a, b) => a + b, 0);

describe("weights", () => {
  it("match the host's defaults and order", () => {
    expect(DEFAULT_WEIGHTS).toEqual(fixture.settings.matchRules.weights);
    expect(WEIGHTS.map((w) => w.key)).toEqual(["title", "skills", "mode", "location", "level", "freshness", "base"]);
  });

  it("the defaults are their own shares (they add up to 100)", () => {
    expect(shares(DEFAULT_WEIGHTS)).toEqual(DEFAULT_WEIGHTS);
  });

  it("normalise to whole percents, equal weights reading the same", () => {
    const w: ScoreWeights = { ...DEFAULT_WEIGHTS, title: 45 }; // sum 105
    const s = shares(w);
    expect(s).toEqual({ title: 43, skills: 19, mode: 10, location: 10, level: 10, freshness: 5, base: 5 });
    expect(shareWord(w.title, s.title)).toBe("45 → 43%");
    const thirds = shares({ title: 1, skills: 1, mode: 1, location: 0, level: 0, freshness: 0, base: 0 });
    expect(thirds).toMatchObject({ title: 33, skills: 33, mode: 33, location: 0 });
    // Within a rounding of 100.
    expect(Math.abs(sum(s) - 100)).toBeLessThanOrEqual(3);
    expect(sum(shares({ title: 100, skills: 100, mode: 100, location: 100, level: 100, freshness: 100, base: 100 }))).toBe(98);
  });

  it("all zero shares nothing", () => {
    const zero: ScoreWeights = { title: 0, skills: 0, mode: 0, location: 0, level: 0, freshness: 0, base: 0 };
    expect(sum(shares(zero))).toBe(0);
  });

  it("never let invalid weights through", () => {
    expect(checkWeights(DEFAULT_WEIGHTS)).toBeNull();
    expect(checkWeights({ ...DEFAULT_WEIGHTS, title: 101 })).toBe("EACH 0 TO 100");
    expect(checkWeights({ ...DEFAULT_WEIGHTS, title: -1 })).toBe("EACH 0 TO 100");
    expect(checkWeights({ ...DEFAULT_WEIGHTS, title: 2.5 })).toBe("EACH 0 TO 100");
    expect(checkWeights({ title: 0, skills: 0, mode: 0, location: 0, level: 0, freshness: 0, base: 0 })).toBe("ONE WEIGHT ABOVE ZERO");
    expect(sameWeights(DEFAULT_WEIGHTS, { ...DEFAULT_WEIGHTS })).toBe(true);
    expect(sameWeights(DEFAULT_WEIGHTS, { ...DEFAULT_WEIGHTS, base: 6 })).toBe(false);
  });
});

describe("steppers", () => {
  it("read whole numbers within bounds", () => {
    expect(parseWhole("40", 0, 100)).toBe(40);
    expect(parseWhole(" 0 ", 0, 100)).toBe(0);
    for (const bad of ["101", "-1", "4.5", "", "forty", "1000"]) expect(parseWhole(bad, 0, 100)).toBeNull();
    expect(parseWhole("9", 1, 8)).toBeNull();
  });

  it("step within bounds", () => {
    expect(step(40, 1, 0, 100)).toBe(41);
    expect(step(100, 1, 0, 100)).toBe(100);
    expect(step(0, -1, 0, 100)).toBe(0);
    expect(step(1, -1, 1, 8)).toBe(1);
  });
});

describe("rules and assembly checks", () => {
  const rules = (): MatchRules => structuredClone(fixture.settings.matchRules);

  it("pass the defaults", () => {
    expect(checkRules(rules())).toBeNull();
    expect(checkAssembly(fixture.settings.assembly)).toBeNull();
  });

  it("refuse a margin or a bullet count out of range", () => {
    expect(checkRules({ ...rules(), experienceGapYears: 21 })).toBe("MARGIN 0 TO 20 YEARS");
    expect(checkRules({ ...rules(), experienceGapYears: null })).toBeNull();
    expect(checkAssembly({ ...fixture.settings.assembly, maxBulletsPerEntry: 0 })).toBe("1 TO 8 BULLETS");
    expect(checkAssembly({ ...fixture.settings.assembly, maxBulletsPerEntry: 9 })).toBe("1 TO 8 BULLETS");
    expect(checkAssembly({ ...fixture.settings.assembly, maxBulletsPerEntry: 8 })).toBeNull();
  });
});

describe("Reset weights and rules (round 4 correction)", () => {
  const changed = (): MatchRules => ({
    ...structuredClone(fixture.settings.matchRules),
    weights: { title: 10, skills: 60, mode: 0, location: 5, level: 25, freshness: 0, base: 0 },
    experienceGapYears: null,
    ruleOutLevels: false,
    ruleOutOtherCountries: false,
    extraKeywords: ["LLM", "Event sourcing"],
    ignoredKeywords: ["Code"],
  });

  it("puts the weights and the three rule-outs (with the margin) back to the host's defaults", () => {
    const r = resetRules(changed());
    expect(r.weights).toEqual(DEFAULT_WEIGHTS);
    expect(r.experienceGapYears).toBe(2);
    expect(r.ruleOutLevels).toBe(true);
    expect(r.ruleOutOtherCountries).toBe(true);
    expect(checkRules(r)).toBeNull();
  });

  it("leaves both word lists alone (they are the user's own words)", () => {
    const r = resetRules(changed());
    expect(r.extraKeywords).toEqual(["LLM", "Event sourcing"]);
    expect(r.ignoredKeywords).toEqual(["Code"]);
  });

  it("matches the fixture's defaults, so the button is off when there is nothing to reset", () => {
    const base = structuredClone(fixture.settings.matchRules);
    expect(rulesAtDefaults(base)).toBe(true);
    expect(resetRules(base)).toEqual(base);
    expect(rulesAtDefaults(changed())).toBe(false);
    expect(rulesAtDefaults({ ...base, experienceGapYears: 3 })).toBe(false);
    expect(rulesAtDefaults({ ...base, ruleOutOtherCountries: false })).toBe(false);
    // Only the word lists differ: nothing for the reset to do.
    expect(rulesAtDefaults({ ...base, extraKeywords: ["LLM"] })).toBe(true);
  });
});

describe("keyword chips", () => {
  it("trim, fold spaces, and add at the end", () => {
    expect(addKeyword(["LLM"], "  vector   databases ", [])).toEqual({ list: ["LLM", "vector databases"], other: [], refused: null });
  });

  it("refuse a duplicate (case blind), an over-long word, a full list", () => {
    expect(addKeyword(["PyTorch"], "pytorch", []).refused).toBe("ALREADY THERE");
    expect(addKeyword([], "x".repeat(41), []).refused).toBe("TOO LONG");
    expect(addKeyword([], "x".repeat(40), []).refused).toBeNull();
    const full = Array.from({ length: KEYWORDS_MAX }, (_, i) => `w${i}`);
    expect(addKeyword(full, "one more", []).refused).toBe("LIST IS FULL");
  });

  it("an empty word changes nothing", () => {
    expect(addKeyword(["a"], "   ", ["b"])).toEqual({ list: ["a"], other: ["b"], refused: null });
  });

  it("move a word out of the other list", () => {
    expect(addKeyword([], "Code", ["code", "UI"])).toEqual({ list: ["Code"], other: ["UI"], refused: null });
  });

  it("remove by the word itself", () => {
    expect(removeKeyword(["a", "b"], "a")).toEqual(["b"]);
  });
});

describe("levels", () => {
  it("toggle in the ladder's order; none is allowed", () => {
    expect(toggleLevel([], "senior")).toEqual(["senior"]);
    expect(toggleLevel(["senior"], "entry")).toEqual(["entry", "senior"]);
    expect(toggleLevel(["senior"], "senior")).toEqual([]);
  });
});
