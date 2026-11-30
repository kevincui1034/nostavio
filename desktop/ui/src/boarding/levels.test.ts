import { describe, expect, it } from "vitest";
import { levelAside, levelsFor, sortLevels, spanOf, toggleLevel, yearsOf } from "./levels";

const NOW = Date.parse("2026-11-20T09:00:00Z");
const job = (title: string, dates: string) => ({ title, dates });

describe("dates on a résumé", () => {
  it("reads the usual forms", () => {
    expect(spanOf("Mar 2023 – Present", NOW)).toEqual([2023 * 12 + 2, 2026 * 12 + 11]);
    expect(spanOf("Jul 2021 – Feb 2023", NOW)).toEqual([2021 * 12 + 6, 2023 * 12 + 2]);
    expect(spanOf("2020 - 2024", NOW)).toEqual([2020 * 12, 2024 * 12 + 12]);
    expect(spanOf("2020-2024", NOW)).toEqual([2020 * 12, 2024 * 12 + 12]);
    expect(spanOf("03/2021 – 05/2022", NOW)).toEqual([2021 * 12 + 2, 2022 * 12 + 5]);
    expect(spanOf("September 2019 to Now", NOW)?.[0]).toBe(2019 * 12 + 8);
    expect(spanOf("", NOW)).toBeNull();
    expect(spanOf("someday", NOW)).toBeNull();
  });
});

describe("years and levels (port-fixes §3.2)", () => {
  it("counts overlaps once and internships at half", () => {
    const y = yearsOf([job("Engineer", "Jan 2022 – Dec 2023"), job("Engineer", "Jan 2023 – Dec 2023"), job("Software Intern", "Jan 2021 – Dec 2021")], NOW);
    expect(y).toBeCloseTo(2.5, 5);
  });

  it("under 2 → Intern, Entry, Mid; 2 to 5 → Entry, Mid, Senior; 5 to 9 → Mid, Senior, Staff; more → Senior and above", () => {
    expect(levelsFor([job("Engineer", "Jan 2026 – Present")], NOW)).toEqual(["intern", "entry", "mid"]);
    expect(levelsFor([job("Engineer", "Jan 2023 – Present")], NOW)).toEqual(["entry", "mid", "senior"]);
    expect(levelsFor([job("Engineer", "Mar 2023 – Present"), job("Engineer", "Jul 2021 – Feb 2023")], NOW)).toEqual(["mid", "senior", "staff"]);
    expect(levelsFor([job("Engineer", "2010 – Present")], NOW)).toEqual(["senior", "staff", "principal"]);
  });

  it("no dated job: nothing preselected (the line says it is worked out from experience)", () => {
    expect(levelsFor([], NOW)).toEqual([]);
    expect(levelsFor([job("Engineer", "")], NOW)).toEqual([]);
  });
});

describe("the chips", () => {
  it("toggle in their own order", () => {
    expect(toggleLevel(["senior"], "entry")).toEqual(["entry", "senior"]);
    expect(toggleLevel(["entry", "senior"], "entry")).toEqual(["senior"]);
    expect(sortLevels(["director", "intern", "intern"])).toEqual(["intern", "director"]);
  });
});

describe("the line beside Level (round 4 correction)", () => {
  it("says NONE only while no chip is on; with a choice it offers Clear", () => {
    expect(levelAside([])).toBe("none");
    expect(levelAside(["mid"])).toBe("clear");
    expect(levelAside(["entry", "mid", "senior"])).toBe("clear");
  });

  it("turning the last chip off brings the NONE line back", () => {
    const off = toggleLevel(["senior"], "senior");
    expect(off).toEqual([]);
    expect(levelAside(off)).toBe("none");
  });
});
