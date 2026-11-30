// What the window knows about the host re-ranking the catalog (round 4 correction). After a rules
// change, a skills change or a refresh the host works for some seconds (the re-rank waits 2 s
// for more changes, then scores in chunks; a refresh sweeps the boards first) and every count on
// screen is stale meanwhile. Two sources say so:
//
// - the host: `sys.status.catalog` (`sweeping`, `indexing`, `ranking` with done of total), sent
//   as `sys.updated` at each step and back to `idle` when the pass ends; and (host half of the
//   correction) `catalog.refresh`, the latest `roles.refresh` with its start and its end;
// - the window: the change it just asked for (`watchStart`), shown at once as `RANKING` without
//   a count, before the host's debounce has let the pass begin. It ends on the finished event
//   (`roles.updated` / `jobs.updated`), when the host went busy and came back to idle, or, when
//   the host never went busy (nothing needed a new score, so it sends nothing), after a quiet
//   wait. A refresh waits for its sweep the same way, with a long give-up.
//
// The views read `useRanking()` (the Jobs rail's hairline bar, `RANKING n OF m` or `RANKING`; the
// launch pad's quiet `RANKING` beside `UPDATED …` and its `REFRESHING`). Pure apart from the
// small store at the bottom; tested in ranking.test.ts.

import { useSyncExternalStore } from "react";
import type { CatalogStatus } from "./gen";

export type RankCause = "rules" | "skills" | "refresh";

/** A change the window asked for, until the host's pass for it ends. */
export type RankWatch = { cause: RankCause; since: number; busy: boolean } | null;

/** A re-rank the host never started (nothing to rescore) is let go after this. */
export const RANK_QUIET_MS = 8_000;
/** A refresh whose sweep never showed (the host was not reachable, or refused) is let go after this. */
export const REFRESH_QUIET_MS = 15_000;
/** However long a sweep takes, the window stops saying `REFRESHING` after this. */
export const REFRESH_GIVE_UP_MS = 10 * 60_000;

/** The window asked for a change that re-ranks. A refresh covers a rules or skills change. */
export function watchStart(w: RankWatch, cause: RankCause, now: number): RankWatch {
  if (w?.cause === "refresh" && cause !== "refresh") return w;
  return { cause, since: now, busy: false };
}

/** The latest `roles.refresh` as the host reports it (`catalog.refresh`), when it does. */
export type RefreshRunView = { startedAt: string | null; finishedAt: string | null; ok: boolean };

/**
 * `catalog.refresh`, read without assuming the field: hosts from before the correction do not
 * send it (and the window then goes by the catalog's state alone).
 */
export function refreshRunOf(catalog: CatalogStatus | null): RefreshRunView | null {
  const run = (catalog as { refresh?: Partial<RefreshRunView> | null } | null)?.refresh;
  if (!run) return null;
  return { startedAt: run.startedAt ?? null, finishedAt: run.finishedAt ?? null, ok: run.ok ?? false };
}

/** The host says a refresh it was asked for is running (started, not finished). */
export function hostRefreshing(catalog: CatalogStatus | null): boolean {
  const run = refreshRunOf(catalog);
  return !!run?.startedAt && !run.finishedAt;
}

/** The host is at work on the catalog: a sweep, an index, a rank, or a refresh it was asked for. */
const hostBusy = (catalog: CatalogStatus): boolean => catalog.state !== "idle" || hostRefreshing(catalog);

/** `sys.updated`: busy marks the watch; idle (and no refresh running) after busy ends it. */
export function watchCatalog(w: RankWatch, catalog: CatalogStatus | null): RankWatch {
  if (!w || !catalog) return w;
  if (hostBusy(catalog)) return w.busy ? w : { ...w, busy: true };
  return w.busy ? null : w;
}

/**
 * A host event. `roles.updated` is the last thing a sweep and a re-rank send, so it ends any
 * watch; `jobs.updated` (sent just before it) ends a re-rank's, never a refresh's (the sweep
 * can announce new jobs before its ranking pass is through).
 */
export function watchEvent(w: RankWatch, type: string): RankWatch {
  if (!w) return w;
  if (type === "roles.updated") return null;
  if (type === "jobs.updated" && w.cause !== "refresh") return null;
  return w;
}

/** The quiet waits and the give-up. */
export function watchTick(w: RankWatch, now: number): RankWatch {
  if (!w) return w;
  const age = now - w.since;
  if (w.cause === "refresh") return (!w.busy && age >= REFRESH_QUIET_MS) || age >= REFRESH_GIVE_UP_MS ? null : w;
  return !w.busy && age >= RANK_QUIET_MS ? null : w;
}

/** When the watch needs looking at again (ms from `now`), or null. */
export function watchDue(w: RankWatch, now: number): number | null {
  if (!w) return null;
  const quiet = w.cause === "refresh" ? REFRESH_QUIET_MS : RANK_QUIET_MS;
  const at = w.since + (w.busy ? (w.cause === "refresh" ? REFRESH_GIVE_UP_MS : Infinity) : quiet);
  return Number.isFinite(at) ? Math.max(0, at - now) : null;
}

export type RankView = {
  /** A rank in progress: its count when the host gave one (`total` 0: no count known). */
  ranking: { done: number; total: number } | null;
  /** The feed is being read again (`roles.refresh`, or the host's own sweep). */
  refreshing: boolean;
};

export const NO_RANKING: RankView = { ranking: null, refreshing: false };

export function rankView(w: RankWatch, catalog: CatalogStatus | null): RankView {
  const state = catalog?.state ?? "idle";
  const ranking =
    state === "ranking" && catalog
      ? { done: Math.min(catalog.done, catalog.total), total: catalog.total }
      : w && w.cause !== "refresh" && state === "idle"
        ? { done: 0, total: 0 }
        : null;
  const refreshing = w?.cause === "refresh" || state === "sweeping" || state === "indexing" || hostRefreshing(catalog);
  if (!ranking && !refreshing) return NO_RANKING;
  return { ranking, refreshing };
}

/** `RANKING 1,200 OF 6,500`, or `RANKING` when no count is known. */
export function rankWords(r: { done: number; total: number }): string {
  return r.total > 0 ? `RANKING ${r.done.toLocaleString("en-US")} OF ${r.total.toLocaleString("en-US")}` : "RANKING";
}

/** The Jobs rail's line for any catalog work: `INDEXING 3,200 OF 6,500`, `SWEEPING`, `RANKING`. */
export function catalogWords(state: CatalogStatus["state"], done: number, total: number): string {
  const word = state.toUpperCase();
  return total > 0 ? `${word} ${Math.min(done, total).toLocaleString("en-US")} OF ${total.toLocaleString("en-US")}` : word;
}

/**
 * The catalog line's words and how far its hairline is filled (`null`: no count known, the bar
 * runs without one). A rank in progress wins; then any other catalog work; else nothing.
 */
export function catalogLine(catalog: CatalogStatus | null, rank: RankView): { words: string; share: number | null } | null {
  if (rank.ranking) return { words: rankWords(rank.ranking), share: rank.ranking.total > 0 ? Math.min(1, rank.ranking.done / rank.ranking.total) : null };
  if (!catalog || catalog.state === "idle") return null;
  return { words: catalogWords(catalog.state, catalog.done, catalog.total), share: catalog.total > 0 ? Math.min(1, catalog.done / catalog.total) : null };
}

/* ------------------------------------------------------------------ */
/* The window's watch (one for the window)                            */
/* ------------------------------------------------------------------ */

let watch: RankWatch = null;
let catalog: CatalogStatus | null = null;
let view: RankView = NO_RANKING;
let timer: ReturnType<typeof setTimeout> | undefined;
const listeners = new Set<() => void>();
let clock: () => number = () => Date.now();

function update(next: RankWatch) {
  watch = next;
  const v = rankView(watch, catalog);
  if (v.ranking?.done !== view.ranking?.done || v.ranking?.total !== view.ranking?.total || !v.ranking !== !view.ranking || v.refreshing !== view.refreshing) {
    view = v;
    listeners.forEach((fn) => fn());
  }
  clearTimeout(timer);
  const due = watchDue(watch, clock());
  if (due !== null) timer = setTimeout(() => update(watchTick(watch, clock())), due + 10);
}

/** Use the window's clock for the waits (the demo's runs from the fixture's now). */
export function setRankClock(now: () => number): void {
  clock = now;
}

/** The window just asked for a change that re-ranks (or a refresh). */
export function rankStarted(cause: RankCause): void {
  update(watchStart(watch, cause, clock()));
}

/** The call that would have started it failed: nothing is on its way. */
export function rankAbandoned(cause: RankCause): void {
  if (watch?.cause === cause) update(null);
}

/** The host's catalog status (`sys.status`, `sys.updated`). */
export function rankCatalog(next: CatalogStatus | null): void {
  catalog = next;
  update(watchCatalog(watch, next));
}

/** A host event went by (the finished events end the watch). */
export function rankEvent(type: string): void {
  update(watchEvent(watch, type));
}

export function getRanking(): RankView {
  return view;
}

function subscribe(fn: () => void): () => void {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

export function useRanking(): RankView {
  return useSyncExternalStore(subscribe, getRanking, getRanking);
}

/** Back to nothing (tests). */
export function resetRanking(): void {
  clearTimeout(timer);
  watch = null;
  catalog = null;
  view = NO_RANKING;
  listeners.forEach((fn) => fn());
}
