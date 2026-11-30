import { afterEach, describe, expect, it } from "vitest";
import { dispatchJobsQuery, getJobsQuery, jobsScrollFor, resetJobsPage, saveJobsScroll } from "./page-state";
import { EMPTY_QUERY, resultKey, toParams, toFilters } from "./query";

afterEach(() => resetJobsPage());

describe("the Jobs query outlives the page (round 4 correction)", () => {
  it("keeps the text, filters, sort and every quiet toggle after the view goes and comes back", () => {
    dispatchJobsQuery({ type: "text", text: "platform" });
    dispatchJobsQuery({ type: "toggle", dim: "workModes", value: "remote" });
    dispatchJobsQuery({ type: "sort", sort: "newest" });
    dispatchJobsQuery({ type: "flag", flag: "showRuledOut" });
    dispatchJobsQuery({ type: "flag", flag: "showClosed" });
    dispatchJobsQuery({ type: "flag", flag: "showHidden" });

    // A new view reads the same query (nothing was reset by leaving).
    const q = getJobsQuery();
    expect(q.text).toBe("platform");
    expect(q.workModes).toEqual(["remote"]);
    expect(q.sort).toBe("newest");
    expect([q.showRuledOut, q.showClosed, q.showHidden]).toEqual([true, true, true]);
    const f = toFilters(q);
    expect(f.eligibility).toBe("all");
    expect(f.includeClosed).toBe(true);
  });

  it("starts clean on a fresh window", () => {
    expect(getJobsQuery()).toBe(EMPTY_QUERY);
  });
});

describe("the list's scroll", () => {
  it("comes back for the same query, and the top for another", () => {
    const a = resultKey(toParams(getJobsQuery()));
    saveJobsScroll(a, 1920);
    expect(jobsScrollFor(a)).toBe(1920);

    dispatchJobsQuery({ type: "flag", flag: "showRuledOut" });
    const b = resultKey(toParams(getJobsQuery()));
    expect(b).not.toBe(a);
    expect(jobsScrollFor(b)).toBe(0);
  });

  it("never goes negative", () => {
    saveJobsScroll("k", -40);
    expect(jobsScrollFor("k")).toBe(0);
  });
});
