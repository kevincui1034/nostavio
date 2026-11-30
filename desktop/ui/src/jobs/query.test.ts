import { describe, expect, it } from "vitest";
import { EMPTY_QUERY, chipsOf, effectiveSort, filterKey, hasFilters, parsePay, payWord, pointsParams, reduceQuery, resultKey, toFilters, toParams, type QueryAction } from "./query";

const run = (...actions: QueryAction[]) => actions.reduce(reduceQuery, EMPTY_QUERY);

describe("the Jobs query", () => {
  it("brings RELEVANCE in with text and takes it away without", () => {
    const q = run({ type: "text", text: "rust" });
    expect(q.sort).toBe("relevance");
    expect(run({ type: "text", text: "rust" }, { type: "text", text: "" }).sort).toBe("best");
    // A sort the user chose survives typing.
    expect(run({ type: "sort", sort: "newest" }, { type: "text", text: "go" }).sort).toBe("newest");
    // RELEVANCE cannot be chosen without text, and never reaches the host without it.
    expect(run({ type: "sort", sort: "relevance" }).sort).toBe("best");
    expect(effectiveSort({ ...EMPTY_QUERY, sort: "relevance" })).toBe("best");
  });

  it("turns the tally and the quiet toggles into the host's filters", () => {
    expect(toFilters(EMPTY_QUERY).states).toEqual([]);
    expect(toFilters(run({ type: "tally", tally: "new" })).states).toEqual(["new"]);
    expect(toFilters(run({ type: "tally", tally: "saved" })).states).toEqual(["saved"]);
    // Pressing the active cell clears it.
    expect(run({ type: "tally", tally: "new" }, { type: "tally", tally: "new" }).tally).toBe("all");
    expect(toFilters(run({ type: "flag", flag: "showHidden" })).states).toContain("hidden");
    expect(toFilters(run({ type: "flag", flag: "showRuledOut" })).eligibility).toBe("all");
    expect(toFilters(run({ type: "flag", flag: "showClosed" })).includeClosed).toBe(true);
  });

  it("offers Applied in the tally (round 4)", () => {
    const q = run({ type: "tally", tally: "applied" });
    expect(toFilters(q).states).toEqual(["applied"]);
    expect(chipsOf(q)).toEqual([{ id: "tally", label: "APPLIED" }]);
    expect(run({ type: "tally", tally: "applied" }, { type: "remove", chip: "tally" }).tally).toBe("all");
  });

  it("toggles chips, the posted window and pay", () => {
    const q = run({ type: "toggle", dim: "workModes", value: "remote" }, { type: "toggle", dim: "seniority", value: "senior" }, { type: "posted", days: 7 }, { type: "salary", min: 150000 });
    const f = toFilters(q);
    expect(f.workModes).toEqual(["remote"]);
    expect(f.seniority).toEqual(["senior"]);
    expect(f.postedWithinDays).toBe(7);
    expect(f.salaryMin).toBe(150000);
    expect(toFilters(reduceQuery(q, { type: "toggle", dim: "workModes", value: "remote" })).workModes).toEqual([]);
    expect(reduceQuery(q, { type: "posted", days: 7 }).postedWithinDays).toBeNull();
  });

  it("lists active filters as chips and removes each one", () => {
    const q = run(
      { type: "tally", tally: "saved" },
      { type: "toggle", dim: "workModes", value: "remote" },
      { type: "toggle", dim: "countries", value: "US" },
      { type: "salary", min: 150000 },
      { type: "flag", flag: "excludeClearance" },
    );
    const chips = chipsOf(q);
    expect(chips.map((c) => c.label)).toEqual(["SAVED", "REMOTE", "US", "≥ 150K", "NO CLEARANCE"]);
    let left = q;
    for (const c of chips) left = reduceQuery(left, { type: "remove", chip: c.id });
    expect(chipsOf(left)).toEqual([]);
    expect(hasFilters(left)).toBe(false);
  });

  it("clears the filters and keeps the text", () => {
    const q = run({ type: "text", text: "go" }, { type: "toggle", dim: "portals", value: "lever" }, { type: "clear" });
    expect(q.text).toBe("go");
    expect(q.portals).toEqual([]);
  });

  it("keys results by sort, and facets and points without it", () => {
    const a = toParams(run({ type: "text", text: "Rust" }));
    const b = toParams(run({ type: "text", text: "rust" }, { type: "sort", sort: "newest" }));
    expect(filterKey(a)).toBe(filterKey(b));
    expect(resultKey(a)).not.toBe(resultKey(b));
    const p = pointsParams(toParams(run({ type: "posted", days: 3 })));
    expect(p.filters.postedWithinDays).toBeNull();
  });

  it("reads pay as people type it", () => {
    expect(parsePay("150k")).toBe(150000);
    expect(parsePay("$150,000")).toBe(150000);
    expect(parsePay("150")).toBe(150000);
    expect(parsePay("1.2m")).toBe(1200000);
    expect(parsePay("lots")).toBeNull();
    expect(parsePay("")).toBeNull();
    expect(payWord(150000)).toBe("150k");
  });
});
