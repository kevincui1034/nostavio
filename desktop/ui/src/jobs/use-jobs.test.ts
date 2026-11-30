import { describe, expect, it } from "vitest";
import type { JobCard, JobDetail, JobFacets, JobsPage, JobsSearchParams } from "../host/gen";
import { EMPTY_QUERY, reduceQuery, toParams } from "./query";
import { BLOCK, JobsCache, LRU_QUERIES, predictMark, type JobsDeps } from "./use-jobs";

const FACETS: JobFacets = { workMode: [], seniority: [], employment: [], country: [], company: [], portal: [], state: [], ruledOut: 0 };

function card(i: number, over: Partial<JobCard> = {}): JobCard {
  return {
    key: `greenhouse:acme:${i}`,
    company: "Acme",
    companyId: "acme",
    iconEtag: null,
    role: `Role ${i}`,
    location: "Remote",
    facts: { seniority: null, employment: null, workMode: null, country: null, comp: null, yearsMin: null },
    posted: null,
    fit: 3,
    score: 60,
    reasons: [],
    have: 0,
    missingMust: 0,
    hardRule: null,
    hardNote: "",
    closed: false,
    state: "viewed",
    saved: false,
    applicationId: null,
    portal: "greenhouse",
    appliedBefore: null,
    ...over,
  };
}

type Call = { params: JobsSearchParams; resolve: (rev?: number) => void; reject: (e: unknown) => void };

/** A fake host: every search waits until the test answers it. */
function fakeHost(total = 500) {
  const calls: Call[] = [];
  const marks: { keys: string[]; mark: string }[] = [];
  let failMark = false;
  const deps: JobsDeps = {
    search: (params) =>
      new Promise<JobsPage>((ok, fail) => {
        calls.push({
          params,
          resolve: (rev = 1) =>
            ok({
              items: Array.from({ length: Math.max(0, Math.min(params.limit, total - params.offset)) }, (_, k) => card(params.offset + k, { role: `${params.query} ${params.offset + k}` })),
              total,
              offset: params.offset,
              limit: params.limit,
              facets: params.facets ? FACETS : null,
              rev,
              updatedAt: null,
            }),
          reject: fail,
        });
      }),
    points: async () => [],
    get: async (key) => ({ card: card(0, { key }) }) as unknown as JobDetail,
    mark: async (keys, mark) => {
      marks.push({ keys, mark });
      if (failMark) throw new Error("no");
      return keys.map((k) => card(Number(k.split(":")[2]), { saved: mark === "save", state: mark === "save" ? "saved" : mark === "hide" ? "hidden" : "viewed" }));
    },
  };
  return { deps, calls, marks, failNext: () => (failMark = true) };
}

const flush = () => new Promise((r) => setTimeout(r, 0));
const params = (text = "", sort?: "newest") => toParams([{ type: "text" as const, text }, ...(sort ? [{ type: "sort" as const, sort }] : [])].reduce(reduceQuery, EMPTY_QUERY));

describe("the Jobs page's cache", () => {
  it("asks for the first blocks, with facets once, and pages without them", async () => {
    const host = fakeHost();
    const cache = new JobsCache(host.deps);
    cache.setQuery(params());
    expect(host.calls.map((c) => [c.params.offset, c.params.facets])).toEqual([
      [0, true],
      [BLOCK, false],
    ]);
    host.calls.forEach((c) => c.resolve());
    await flush();
    expect(cache.status()).toBe("ready");
    expect(cache.total()).toBe(500);
    expect(cache.rowAt(0)?.key).toBe("greenhouse:acme:0");
    expect(cache.facets()).not.toBeNull();
    // Scrolling on: more blocks, never facets.
    const before = host.calls.length;
    cache.ensure(300, 320);
    const paged = host.calls.slice(before);
    expect(paged.length).toBeGreaterThan(0);
    expect(paged.every((c) => !c.params.facets)).toBe(true);
    expect(cache.rowAt(310)).toBeNull(); // a skeleton until it lands
  });

  it("asks for facets again only when the text or a filter changes, not the sort", async () => {
    const host = fakeHost();
    const cache = new JobsCache(host.deps);
    cache.setQuery(params("go"));
    host.calls.forEach((c) => c.resolve());
    await flush();
    const n = host.calls.length;
    cache.setQuery(params("go", "newest"));
    expect(host.calls.slice(n).some((c) => c.params.facets)).toBe(false);
    const m = host.calls.length;
    cache.setQuery(params("rust"));
    expect(host.calls.slice(m)[0].params.facets).toBe(true);
  });

  it("keeps an answer asked before a restamp as stale, then replaces it", async () => {
    const host = fakeHost();
    const cache = new JobsCache(host.deps);
    cache.setQuery(params("a"));
    const [first] = host.calls;
    cache.restamp(); // block 0 is in flight: it is not asked twice
    first.resolve(1);
    await flush();
    // The old answer was kept (marked stale) and a fresh one requested.
    expect(cache.isStale(0)).toBe(true);
    const fresh = host.calls.filter((c) => c.params.offset === 0);
    expect(fresh.length).toBe(2);
    fresh[1].resolve(2);
    await flush();
    expect(cache.isStale(0)).toBe(false);
  });

  it("never takes an answer from an older catalog revision as fresh", async () => {
    const host = fakeHost();
    const cache = new JobsCache(host.deps);
    cache.onUpdated(5, null);
    cache.setQuery(params("b"));
    host.calls.filter((c) => c.params.offset === 0).forEach((c) => c.resolve(4));
    await flush();
    expect(cache.rowAt(0)).not.toBeNull();
    expect(cache.isStale(0)).toBe(true);
    const again = host.calls.filter((c) => c.params.offset === 0);
    expect(again.length).toBe(2);
    again[1].resolve(5);
    await flush();
    expect(cache.isStale(0)).toBe(false);
  });

  it("keeps the previous rows on screen until a new query answers", async () => {
    const host = fakeHost();
    const cache = new JobsCache(host.deps);
    cache.setQuery(params("one"));
    host.calls.forEach((c) => c.resolve());
    await flush();
    cache.setQuery(params("two"));
    expect(cache.pending()).toBe(true);
    expect(cache.rowAt(0)?.role).toBe("one 0");
    expect(cache.isStale(0)).toBe(true);
    host.calls.filter((c) => c.params.query === "two").forEach((c) => c.resolve());
    await flush();
    expect(cache.pending()).toBe(false);
    expect(cache.rowAt(0)?.role).toBe("two 0");
  });

  it("keeps a few recent queries and reuses them", async () => {
    const host = fakeHost();
    const cache = new JobsCache(host.deps);
    cache.setQuery(params("q0"));
    host.calls.forEach((c) => c.resolve());
    await flush();
    const n = host.calls.length;
    cache.setQuery(params("q1"));
    cache.setQuery(params("q0"));
    // q0's blocks are held: asking again costs nothing.
    expect(host.calls.slice(n).filter((c) => c.params.query === "q0").length).toBe(0);
    for (let i = 2; i < LRU_QUERIES + 3; i++) cache.setQuery(params(`q${i}`));
    const m = host.calls.length;
    cache.setQuery(params("q0"));
    expect(host.calls.slice(m).filter((c) => c.params.query === "q0").length).toBeGreaterThan(0);
  });

  it("refetches what is on screen on jobs.updated, keeping it meanwhile", async () => {
    const host = fakeHost();
    const cache = new JobsCache(host.deps);
    cache.setQuery(params());
    host.calls.forEach((c) => c.resolve(1));
    await flush();
    const n = host.calls.length;
    cache.onUpdated(2, "2026-11-20T09:00:00Z");
    expect(host.calls.length).toBeGreaterThan(n);
    expect(cache.rowAt(0)).not.toBeNull();
    expect(cache.isStale(0)).toBe(true);
    // An older revision changes nothing.
    const m = host.calls.length;
    cache.onUpdated(1, null);
    expect(host.calls.length).toBe(m);
  });

  it("shows a mark at once, then the host's card; a failed mark comes back", async () => {
    const host = fakeHost();
    const cache = new JobsCache(host.deps);
    cache.setQuery(params());
    host.calls.forEach((c) => c.resolve());
    await flush();
    const key = cache.rowAt(3)!.key;
    const p = cache.mark([key], "save");
    expect(cache.rowAt(3)?.saved).toBe(true);
    await p;
    expect(cache.rowAt(3)?.state).toBe("saved");
    host.failNext();
    await expect(cache.mark([cache.rowAt(4)!.key], "save")).rejects.toThrow();
    expect(cache.rowAt(4)?.saved).toBe(false);
  });

  it("refetches when a mark changes who matches (hide)", async () => {
    const host = fakeHost();
    const cache = new JobsCache(host.deps);
    cache.setQuery(params());
    host.calls.forEach((c) => c.resolve());
    await flush();
    const n = host.calls.length;
    await cache.mark([cache.rowAt(1)!.key], "hide");
    expect(host.calls.length).toBeGreaterThan(n);
  });

  it("asks for the tally's counts again after a save, without dimming the rows", async () => {
    const host = fakeHost();
    const cache = new JobsCache(host.deps);
    cache.setQuery(params());
    host.calls.forEach((c) => c.resolve());
    await flush();
    const n = host.calls.length;
    await cache.mark([cache.rowAt(2)!.key], "save");
    const after = host.calls.slice(n);
    expect(after.map((c) => [c.params.offset, c.params.facets])).toEqual([[0, true]]);
    expect(cache.isStale(2)).toBe(false);
    expect(cache.facets()).not.toBeNull(); // the held counts stay until the new ones land
  });

  it("predicts marks without touching jobs already on the deck", () => {
    expect(predictMark(card(1), "save")).toEqual({ saved: true, state: "saved" });
    expect(predictMark(card(1, { state: "added" }), "save")).toEqual({ saved: true, state: "added" });
    expect(predictMark(card(1, { state: "new" }), "viewed")).toEqual({ state: "viewed" });
    expect(predictMark(card(1, { state: "applied" }), "hide")).toEqual({ state: "applied" });
    expect(predictMark(card(1, { state: "hidden", saved: true }), "unhide")).toEqual({ state: "saved" });
  });

  it("reports a failed first page, and tries again", async () => {
    const host = fakeHost();
    const cache = new JobsCache(host.deps);
    cache.setQuery(params());
    host.calls.forEach((c) => c.reject(new Error("The catalog could not be read")));
    await flush();
    expect(cache.status()).toBe("failed");
    expect(cache.error()).toBe("The catalog could not be read");
    const n = host.calls.length;
    cache.retry();
    expect(host.calls.length).toBeGreaterThan(n);
  });
});
