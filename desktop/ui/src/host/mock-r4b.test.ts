import { describe, expect, it } from "vitest";
import demo from "./fixtures/demo.json";
import type { DemoFixture, JobCard, MatchBreakdown, Seniority } from "./gen";
import { levelShare, nameKey, rescore, ruleOut, skillsShare, wantedLevels, yearsOfWork } from "./mock-r4b";

const fixture = demo as unknown as DemoFixture;
const rules = fixture.settings.matchRules;
const prefs = fixture.settings.preferences;
const NOW = Date.parse("2026-11-20T09:00:00Z");
type Job = { card: JobCard; facts: { seniority: Seniority | null; yearsMin: number | null }; breakdown: MatchBreakdown };
const jobs = fixture.jobs as unknown as Job[];

describe("the mock's round-4 scores", () => {
  it("counts years from the bank's jobs, months held at once only once, internships at half", () => {
    // Jul 2021 – Feb 2023 and Mar 2023 – Nov 2026: 65 months.
    expect(yearsOfWork(fixture.bank.view.notes, NOW)).toBeCloseTo(65 / 12, 5);
    expect(yearsOfWork([{ kind: "job", dates: "Jan 2025 – Jan 2026", role: "Software Engineering Intern" }], NOW)).toBeCloseTo(13 / 24, 5);
    expect(yearsOfWork([{ kind: "project", dates: "2020 – Present", role: "" }], NOW)).toBe(0);
    expect(yearsOfWork([], NOW)).toBeNull();
  });

  it("works the levels out from years when none are chosen", () => {
    expect(wantedLevels({ levels: [] }, 1)).toEqual(["intern", "entry", "mid"]);
    expect(wantedLevels({ levels: [] }, 5.3)).toEqual(["mid", "senior", "staff"]);
    expect(wantedLevels({ levels: ["senior"] }, 1)).toEqual(["senior"]);
    expect(wantedLevels({ levels: [] }, null)).toEqual([]);
  });

  it("writes the engine's level and skills notes", () => {
    expect(levelShare("mid", ["mid", "senior"])).toEqual([1, "Mid, a level you want"]);
    expect(levelShare("staff", ["mid", "senior"])).toEqual([0.5, "Staff, one level from yours"]);
    expect(levelShare("principal", ["mid", "senior"])).toEqual([0, "Principal, beyond your levels"]);
    expect(levelShare(null, ["mid"])).toEqual([0.5, "Level not stated"]);
    expect(levelShare(null, [])).toEqual([1, "Any level"]);
    expect(skillsShare([4, 6], [1, 2])[1]).toBe("4 of 6 required, 1 of 2 preferred");
    expect(skillsShare([0, 0], [1, 2])).toEqual([0.5, "None required; 1 of 2 preferred"]);
    expect(skillsShare([0, 0], [0, 0])).toEqual([0.5, "No skills stated"]);
  });

  it("re-scores the engine's fixture to exactly what the engine gave, under the same rules", () => {
    const years = yearsOfWork(fixture.bank.view.notes, NOW);
    const wanted = wantedLevels(prefs, years);
    for (const j of jobs) {
      expect(rescore(j.breakdown, j.facts.seniority, rules, wanted), j.card.key).toEqual(j.breakdown);
      const was = j.card.hardRule ? { rule: j.card.hardRule, note: j.card.hardNote } : null;
      expect(ruleOut(j.facts, was, rules, prefs, years), j.card.key).toEqual(was);
    }
  });

  it("re-weighs every part when the weights change, and the parts still sum to the total", () => {
    const b = jobs[0].breakdown;
    const heavy = rescore(b, "mid", { weights: { ...rules.weights, title: 80 } }, ["mid"]);
    expect(heavy.title.max).toBeCloseTo(57.14, 2);
    const sum = heavy.title.points + heavy.skills.points + heavy.mode.points + heavy.location.points + heavy.level.points + heavy.freshness.points + heavy.base;
    expect(heavy.total).toBeCloseTo(sum, 6);
    // One level away: half the level part.
    expect(rescore(b, "staff", rules, ["mid", "senior"]).level.points).toBe(5);
  });

  it("rules out by experience, then by level, with the engine's kinds and notes", () => {
    const chosen = { levels: ["mid", "senior"] as Seniority[] };
    // Chosen Senior stands for 7 years: 10 > 7 + 2, 8 is not.
    expect(ruleOut({ seniority: "staff", yearsMin: 10 }, null, rules, chosen, 5.4)).toEqual({ rule: "experience", note: "Asks 10+ years" });
    expect(ruleOut({ seniority: "staff", yearsMin: 8 }, null, rules, chosen, 5.4)).toBeNull();
    expect(ruleOut({ seniority: "principal", yearsMin: null }, null, rules, chosen, 5.4)).toEqual({ rule: "level", note: "Principal role, above your level" });
    expect(ruleOut({ seniority: "staff", yearsMin: 10 }, null, { ...rules, experienceGapYears: null }, chosen, 5.4)).toBeNull();
    // Worked out from years when no level is chosen: 3.2 years → up to Senior, so Principal is out.
    expect(ruleOut({ seniority: "staff", yearsMin: 8 }, null, rules, { levels: [] }, 3.2)).toEqual({ rule: "experience", note: "Asks 8+ years" });
    // The engine's country rule follows its switch; the older three stay as given.
    const country = { rule: "country" as const, note: "In Germany, where you are not authorised" };
    expect(ruleOut({ seniority: "mid", yearsMin: null }, country, rules, chosen, 5.4)).toEqual(country);
    expect(ruleOut({ seniority: "mid", yearsMin: null }, country, { ...rules, ruleOutOtherCountries: false }, chosen, 5.4)).toBeNull();
    const mode = { rule: "mode" as const, note: "On-site only" };
    expect(ruleOut({ seniority: "mid", yearsMin: null }, mode, { ...rules, ruleOutLevels: false }, chosen, 5.4)).toEqual(mode);
  });

  it("compares project names the way the host does", () => {
    expect(nameKey("Ledger-Line")).toBe(nameKey("ledger_line"));
    expect(nameKey("Harbor Map")).toBe("harbormap");
    expect(nameKey("Acme Inc.")).toBe("acme");
    expect(nameKey("Inc")).toBe("inc");
  });
});
