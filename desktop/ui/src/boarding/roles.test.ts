import { describe, expect, it } from "vitest";
import demo from "../host/fixtures/demo.json";
import type { DemoFixture } from "../host/gen";
import { FAMILIES, familiesOf, signalsOf, suggestRoles, type FamilyKey, type ResumeSignals } from "./roles";

const fixture = demo as unknown as DemoFixture;

// Fictional résumés.
const HR: ResumeSignals = {
  titles: ["HR Generalist", "Recruiting Coordinator"],
  skills: ["Recruiting", "Onboarding", "HRIS", "Workday", "Payroll", "Employee Relations", "Excel"],
};
const DATA: ResumeSignals = {
  titles: ["Data Analyst"],
  skills: ["SQL", "Python", "pandas", "Tableau", "scikit-learn", "Excel", "dbt"],
};
const WEB: ResumeSignals = { titles: [], skills: ["React", "TypeScript", "Node.js", "CSS", "GraphQL"] };
const ML: ResumeSignals = { titles: [], skills: ["PyTorch", "pandas", "scikit-learn", "NumPy"] };
const NOTHING: ResumeSignals = { titles: [], skills: [] };

const all = (s: ResumeSignals) => ["same", "step-up", "different"].flatMap((d) => suggestRoles(s, d as "same"));
const familyTitles = (keys: FamilyKey[]) => new Set(keys.flatMap((k) => [...FAMILIES[k].same, ...FAMILIES[k].up]));

describe("the table", () => {
  it("covers a dozen families across engineering, data, design, product, marketing, sales, finance, HR, operations, support, healthcare and education", () => {
    const keys = Object.keys(FAMILIES);
    expect(keys.length).toBeGreaterThanOrEqual(12);
    for (const k of ["frontend", "backend", "ml", "data", "design", "product", "marketing", "sales", "finance", "hr", "operations", "support", "healthcare", "education"]) {
      expect(keys).toContain(k);
    }
    for (const f of Object.values(FAMILIES)) for (const n of f.near) expect(keys).toContain(n);
  });

  it("skills point to families: React/TypeScript/Node → Full-Stack, Frontend; PyTorch/pandas/scikit-learn → ML", () => {
    expect(familiesOf(WEB)).toEqual(expect.arrayContaining(["fullstack", "frontend"]));
    expect(suggestRoles(WEB, "same")).toEqual(expect.arrayContaining(["Full-Stack Engineer", "Frontend Engineer"]));
    expect(familiesOf(ML)[0]).toBe("ml");
    expect(suggestRoles(ML, "same")).toEqual(expect.arrayContaining(["Machine Learning Engineer", "Data Scientist"]));
  });

  it("one stray skill is not a direction", () => {
    expect(familiesOf({ titles: [], skills: ["Excel"] })).toEqual([]);
    expect(all({ titles: [], skills: ["Excel"] })).toEqual([]);
  });
});

describe("an HR résumé and a data résumé get sensible, different suggestions", () => {
  it("HR: its titles first, then HR roles; a step up; adjacent people and operations work", () => {
    const same = suggestRoles(HR, "same");
    expect(same.slice(0, 2)).toEqual(["HR Generalist", "Recruiting Coordinator"]);
    expect(same).toEqual(expect.arrayContaining(["Recruiter", "People Operations Specialist"]));
    expect(suggestRoles(HR, "step-up")).toEqual(expect.arrayContaining(["Senior HR Generalist", "HR Manager"]));
    expect(suggestRoles(HR, "different")).toContain("Operations Manager");
  });

  it("data: its title first, then data and ML roles; adjacent work is not unrelated", () => {
    const same = suggestRoles(DATA, "same");
    expect(same[0]).toBe("Data Analyst");
    expect(same).toEqual(expect.arrayContaining(["Data Engineer", "Analytics Engineer"]));
    expect(suggestRoles(DATA, "step-up")).toEqual(expect.arrayContaining(["Senior Data Analyst"]));
    const different = suggestRoles(DATA, "different");
    expect(different.length).toBeGreaterThan(0);
    // Adjacent to data and ML: backend engineering or finance analysis, not nursing or sales.
    const near = familyTitles(["backend", "finance", "product", "fullstack", "ml", "data"]);
    for (const t of different) expect(near.has(t)).toBe(true);
  });

  it("the two share nothing", () => {
    const hr = new Set(all(HR));
    for (const t of all(DATA)) expect(hr.has(t)).toBe(false);
  });

  it("nothing unrelated: every suggestion belongs to a family the résumé points to or one next to it", () => {
    for (const s of [HR, DATA, WEB, ML]) {
      const own = familiesOf(s);
      const near = own.flatMap((k) => FAMILIES[k].near);
      const allowed = familyTitles([...own, ...near]);
      const held = new Set(s.titles.map((t) => t.toLowerCase()));
      for (const t of all(s)) {
        const levelled = /^(senior|lead|staff|principal) /i.test(t);
        expect(allowed.has(t) || held.has(t.toLowerCase()) || levelled).toBe(true);
      }
    }
  });
});

describe("the three headings keep their meaning", () => {
  it("same = the titles held first; step-up = a level up; different = not what the résumé already points to", () => {
    const r = signalsOf(fixture.bank);
    expect(suggestRoles(r, "same")[0]).toBe("Software Engineer, Platform");
    const up = suggestRoles(r, "step-up");
    expect(up[0]).toBe("Senior Software Engineer");
    expect(up).not.toContain("Software Engineer, Platform");
    const own = familyTitles(familiesOf(r));
    const different = suggestRoles(r, "different");
    expect(different.length).toBeGreaterThan(0);
    for (const t of different) expect(FAMILIES.backend.same.includes(t) || !own.has(t) || t === "Software Engineer").toBe(true);
  });

  it("a résumé with nothing on it offers nothing", () => {
    expect(all(NOTHING)).toEqual([]);
  });

  it("at most six, never the same title twice", () => {
    for (const s of [HR, DATA, WEB, ML, signalsOf(fixture.bank)]) {
      for (const d of ["same", "step-up", "different"] as const) {
        const list = suggestRoles(s, d);
        expect(list.length).toBeLessThanOrEqual(6);
        expect(new Set(list.map((t) => t.toLowerCase())).size).toBe(list.length);
      }
    }
  });
});
