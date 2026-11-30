import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CatalogStatus } from "./gen";
import {
  NO_RANKING,
  RANK_QUIET_MS,
  REFRESH_GIVE_UP_MS,
  REFRESH_QUIET_MS,
  catalogLine,
  catalogWords,
  getRanking,
  hostRefreshing,
  rankAbandoned,
  rankCatalog,
  rankEvent,
  rankStarted,
  rankView,
  rankWords,
  refreshRunOf,
  resetRanking,
  setRankClock,
  watchCatalog,
  watchEvent,
  watchStart,
  watchTick,
} from "./ranking";

const cat = (state: CatalogStatus["state"], done = 0, total = 0): CatalogStatus => ({ state, done, total, rev: 3, refresh: { startedAt: null, finishedAt: null, ok: true } });
const IDLE = cat("idle", 45, 45);

describe("the watch (pure)", () => {
  it("a rules change shows RANKING with no count at once, before the host's pass begins", () => {
    const w = watchStart(null, "rules", 0);
    expect(rankView(w, IDLE)).toEqual({ ranking: { done: 0, total: 0 }, refreshing: false });
    expect(rankWords({ done: 0, total: 0 })).toBe("RANKING");
  });

  it("the host's count takes over, and idle after busy ends it", () => {
    let w = watchStart(null, "skills", 0);
    w = watchCatalog(w, cat("ranking", 1200, 6500));
    expect(w?.busy).toBe(true);
    expect(rankView(w, cat("ranking", 1200, 6500)).ranking).toEqual({ done: 1200, total: 6500 });
    expect(rankWords({ done: 1200, total: 6500 })).toBe("RANKING 1,200 OF 6,500");
    w = watchCatalog(w, IDLE);
    expect(w).toBeNull();
    expect(rankView(w, IDLE)).toBe(NO_RANKING);
  });

  it("idle before the host went busy does not end it (the debounce has not run yet)", () => {
    const w = watchCatalog(watchStart(null, "rules", 0), IDLE);
    expect(w).not.toBeNull();
  });

  it("the finished events end it: roles.updated always, jobs.updated for a re-rank only", () => {
    expect(watchEvent(watchStart(null, "rules", 0), "jobs.updated")).toBeNull();
    expect(watchEvent(watchStart(null, "rules", 0), "roles.updated")).toBeNull();
    expect(watchEvent(watchStart(null, "refresh", 0), "jobs.updated")).not.toBeNull();
    expect(watchEvent(watchStart(null, "refresh", 0), "roles.updated")).toBeNull();
    expect(watchEvent(watchStart(null, "rules", 0), "sys.updated")).not.toBeNull();
  });

  it("a re-rank the host never started is let go after the quiet wait", () => {
    const w = watchStart(null, "rules", 1000);
    expect(watchTick(w, 1000 + RANK_QUIET_MS - 1)).not.toBeNull();
    expect(watchTick(w, 1000 + RANK_QUIET_MS)).toBeNull();
    // Once the host is busy, only idle or the finished event ends it.
    expect(watchTick({ ...w!, busy: true }, 1000 + RANK_QUIET_MS * 10)).not.toBeNull();
  });

  it("a refresh lasts until its sweep is through, however long, with a long give-up", () => {
    let w = watchStart(null, "refresh", 0);
    expect(rankView(w, IDLE)).toEqual({ ranking: null, refreshing: true });
    expect(watchTick(w, REFRESH_QUIET_MS)).toBeNull();
    w = watchCatalog(w, cat("sweeping"));
    expect(watchTick(w, 5 * 60_000)).not.toBeNull();
    expect(watchTick(w, REFRESH_GIVE_UP_MS)).toBeNull();
    // Its ranking step shows the count beside REFRESHING.
    expect(rankView(w, cat("ranking", 10, 45))).toEqual({ ranking: { done: 10, total: 45 }, refreshing: true });
  });

  it("a refresh covers a rules change made while it runs", () => {
    const w = watchStart(watchStart(null, "refresh", 0), "rules", 10);
    expect(w?.cause).toBe("refresh");
  });

  it("the host's own work shows without any watch (the re-rank at start, the scheduled sweep)", () => {
    expect(rankView(null, cat("ranking", 3, 9)).ranking).toEqual({ done: 3, total: 9 });
    expect(rankView(null, cat("sweeping")).refreshing).toBe(true);
    expect(rankView(null, IDLE)).toBe(NO_RANKING);
  });
});

describe("the host's refresh run (catalog.refresh, host half of the correction)", () => {
  const withRun = (c: CatalogStatus, run: { startedAt: string | null; finishedAt: string | null; ok: boolean }): CatalogStatus => Object.assign({ ...c }, { refresh: run });

  it("reads it when the host sends it, and nothing when it does not", () => {
    // A host from before the correction sends no `refresh` at all.
    const older = { state: "idle", done: 45, total: 45, rev: 3 } as unknown as CatalogStatus;
    expect(refreshRunOf(older)).toBeNull();
    expect(hostRefreshing(older)).toBe(false);
    // The current host sends one that has not been asked for yet.
    expect(hostRefreshing(IDLE)).toBe(false);
    const running = withRun(IDLE, { startedAt: "2026-11-20T09:00:00Z", finishedAt: null, ok: false });
    expect(hostRefreshing(running)).toBe(true);
    expect(hostRefreshing(withRun(IDLE, { startedAt: "2026-11-20T09:00:00Z", finishedAt: "2026-11-20T09:03:00Z", ok: true }))).toBe(false);
    expect(hostRefreshing(withRun(IDLE, { startedAt: null, finishedAt: null, ok: false }))).toBe(false);
  });

  it("REFRESHING follows it, even while the catalog is idle (waiting on a sweep already running)", () => {
    const running = withRun(IDLE, { startedAt: "2026-11-20T09:00:00Z", finishedAt: null, ok: false });
    expect(rankView(null, running).refreshing).toBe(true);
    let w = watchCatalog(watchStart(null, "refresh", 0), running);
    expect(w?.busy).toBe(true);
    // The other sweep's ranking ends; the refresh has not.
    w = watchCatalog(w, cat("ranking", 45, 45));
    w = watchCatalog(w, running);
    expect(w).not.toBeNull();
    // Its end ends the watch.
    w = watchCatalog(w, withRun(IDLE, { startedAt: "2026-11-20T09:00:00Z", finishedAt: "2026-11-20T09:04:00Z", ok: true }));
    expect(w).toBeNull();
  });
});

describe("the Jobs rail's line", () => {
  it("reads a rank first, then other catalog work, else nothing", () => {
    expect(catalogLine(IDLE, { ranking: { done: 0, total: 0 }, refreshing: false })).toEqual({ words: "RANKING", share: null });
    expect(catalogLine(cat("ranking", 20, 40), { ranking: { done: 20, total: 40 }, refreshing: false })).toEqual({ words: "RANKING 20 OF 40", share: 0.5 });
    expect(catalogLine(cat("indexing", 3200, 6500), NO_RANKING)).toEqual({ words: "INDEXING 3,200 OF 6,500", share: 3200 / 6500 });
    expect(catalogLine(cat("sweeping"), { ranking: null, refreshing: true })).toEqual({ words: "SWEEPING", share: null });
    expect(catalogLine(IDLE, NO_RANKING)).toBeNull();
    expect(catalogLine(null, NO_RANKING)).toBeNull();
  });

  it("never says 0 OF 0", () => {
    expect(catalogWords("sweeping", 0, 0)).toBe("SWEEPING");
    expect(catalogWords("indexing", 9, 6)).toBe("INDEXING 6 OF 6");
  });
});

describe("the window's watch (store)", () => {
  let now = 0;
  beforeEach(() => {
    vi.useFakeTimers();
    now = 0;
    setRankClock(() => now);
  });
  afterEach(() => {
    resetRanking();
    vi.useRealTimers();
  });

  it("a saved rules change: RANKING, then the host's count, then nothing on the finished event", () => {
    rankCatalog(IDLE);
    rankStarted("rules");
    expect(getRanking().ranking).toEqual({ done: 0, total: 0 });
    rankCatalog(cat("ranking", 10, 45));
    expect(getRanking().ranking).toEqual({ done: 10, total: 45 });
    rankCatalog(cat("ranking", 45, 45));
    rankEvent("jobs.updated");
    rankCatalog(IDLE);
    expect(getRanking()).toEqual(NO_RANKING);
  });

  it("lets a re-rank the host had nothing for go on its own", () => {
    rankCatalog(IDLE);
    rankStarted("skills");
    now = RANK_QUIET_MS + 20;
    vi.advanceTimersByTime(RANK_QUIET_MS + 20);
    expect(getRanking()).toEqual(NO_RANKING);
  });

  it("a refresh that failed to start says nothing", () => {
    rankStarted("refresh");
    expect(getRanking().refreshing).toBe(true);
    rankAbandoned("refresh");
    expect(getRanking()).toEqual(NO_RANKING);
  });

  it("REFRESHING ends on roles.updated, not on a timer, however long the sweep took", () => {
    rankCatalog(IDLE);
    rankStarted("refresh");
    rankCatalog(cat("sweeping"));
    now = 4 * 60_000;
    vi.advanceTimersByTime(4 * 60_000);
    expect(getRanking().refreshing).toBe(true);
    rankCatalog(IDLE);
    rankEvent("roles.updated");
    expect(getRanking()).toEqual(NO_RANKING);
  });
});
