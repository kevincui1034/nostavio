// The Jobs page's data (spec §6.2), kept here, not in the global store.
//
// `JobsCache` holds the results of one page view: blocks of 50 cards per query (keyed by the
// query and stamped with the catalog revision), a small LRU of recent queries, the facets (asked
// for only when the text or a filter changes, never while paging), the field's points, job
// details, and optimistic marks. Every request carries a sequence number; an answer older than
// the newest one asked for the same thing is dropped. `jobs.updated` (a new revision) and marks
// that change who matches restamp everything: what is on screen stays until the fresh answer
// replaces it. Pure apart from the injected calls; tested in use-jobs.test.ts.
//
// `useJobs(query)` wires it to React: the text is debounced 180 ms (filters apply at once), host
// events go in, and the view re-renders on every change.

import { useEffect, useState, useSyncExternalStore } from "react";
import { getJob, jobPoints, markJobs, searchJobs } from "../host/actions";
import type { JobCard, JobDetail, JobFacets, JobFilters, JobMarkAction, JobPoint, JobsPage, JobsSearchParams } from "../host/gen";
import { onHostEvent, type Loadable } from "../host/store";
import { asHostError } from "../host/transport";
import { filterKey, pointsParams, resultKey, type QueryParams } from "./query";

export { DEFAULT_FILTERS } from "./query";

/** Cards per request (the host takes at most 100). */
export const BLOCK = 50;
/** Recent queries kept with their blocks. */
export const LRU_QUERIES = 6;
/** The text waits this long after the last keystroke. */
export const DEBOUNCE_MS = 180;
/** Blocks this many rows beyond the window are fetched ahead. */
export const PREFETCH_ROWS = 20;

export type JobsDeps = {
  search: (p: JobsSearchParams) => Promise<JobsPage>;
  points: (query: string, filters: JobFilters) => Promise<JobPoint[]>;
  get: (key: string) => Promise<JobDetail>;
  mark: (keys: string[], mark: JobMarkAction) => Promise<JobCard[]>;
};

type Block = { cards: JobCard[]; stamp: number };

type Entry = {
  params: QueryParams;
  total: number | null;
  /** The stamp the total was read at. */
  totalStamp: number;
  blocks: Map<number, Block>;
  /** Block → the sequence number of its newest request in flight. */
  pending: Map<number, number>;
  failed: string | null;
};

/** What a mark is expected to do to a card (the host's answer replaces it). */
export function predictMark(card: JobCard, mark: JobMarkAction): Partial<JobCard> {
  const acted = card.state === "added" || card.state === "applied";
  switch (mark) {
    case "save":
      return { saved: true, state: acted ? card.state : "saved" };
    case "unsave":
      return { saved: false, state: card.state === "saved" ? "viewed" : card.state };
    case "hide":
      return { state: acted ? card.state : "hidden" };
    case "unhide":
      return { state: card.state === "hidden" ? (card.saved ? "saved" : "viewed") : card.state };
    case "viewed":
      return { state: card.state === "new" ? "viewed" : card.state };
  }
}

export class JobsCache {
  private deps: JobsDeps;
  private entries = new Map<string, Entry>();
  private facetCache = new Map<string, { facets: JobFacets; stamp: number }>();
  private currentKey: string | null = null;
  /** The query on screen: the current one once it has answered, else the one before it. */
  private shownKey: string | null = null;
  private seq = 0;
  /** Bumped by a new catalog revision or a mark that changes who matches. */
  private stamp = 0;
  private rev = 0;
  private overrides = new Map<string, Partial<JobCard>>();
  private details = new Map<string, Loadable<JobDetail> & { seq?: number }>();
  private extra = new Map<string, JobCard>();
  private lookups = new Set<string>();
  private pointsState: { key: string; seq: number; value: JobPoint[] | null; stamp: number; failed: string | null } = {
    key: "",
    seq: 0,
    value: null,
    stamp: -1,
    failed: null,
  };
  private listeners = new Set<() => void>();
  /** Last range the view asked for (refetched after a restamp). */
  private range: [number, number] = [0, BLOCK - 1];
  version = 0;
  /** The newest `jobs.updated` timestamp heard. */
  updatedAt: string | null = null;

  constructor(deps: JobsDeps) {
    this.deps = deps;
  }

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => {
      this.listeners.delete(fn);
    };
  };

  private queued = false;

  /** Something changed: the view hears once per frame however many answers landed in it. */
  private changed() {
    this.version++;
    if (this.queued) return;
    this.queued = true;
    const flush = () => {
      this.queued = false;
      this.listeners.forEach((fn) => fn());
    };
    if (typeof requestAnimationFrame === "function" && typeof document !== "undefined" && document.visibilityState === "visible") requestAnimationFrame(flush);
    else queueMicrotask(flush);
  }

  /* ---------------- the query ---------------- */

  /** Show this query (fetches its first blocks and, when the filters changed, its facets). */
  setQuery(params: QueryParams): void {
    const key = resultKey(params);
    if (key === this.currentKey) return;
    this.currentKey = key;
    let entry = this.entries.get(key);
    if (entry) {
      // Most recently used goes last.
      this.entries.delete(key);
      this.entries.set(key, entry);
    } else {
      entry = { params, total: null, totalStamp: -1, blocks: new Map(), pending: new Map(), failed: null };
      this.entries.set(key, entry);
      while (this.entries.size > LRU_QUERIES) {
        const oldest = this.entries.keys().next().value as string;
        this.entries.delete(oldest);
      }
    }
    this.range = [0, BLOCK - 1];
    this.ensure(0, BLOCK - 1);
    this.loadPoints();
    this.changed();
  }

  get params(): QueryParams | null {
    return this.current()?.params ?? null;
  }

  /** The query whose rows are on screen (the last one to answer). */
  get shownParams(): QueryParams | null {
    return this.shown()?.params ?? null;
  }

  private current(): Entry | null {
    return this.currentKey ? (this.entries.get(this.currentKey) ?? null) : null;
  }

  /** While a new query has not answered, the previous one stays on screen. */
  private shown(): Entry | null {
    const cur = this.current();
    if (!cur || cur.total !== null || cur.failed) return cur;
    const prev = this.shownKey ? this.entries.get(this.shownKey) : undefined;
    return prev && prev.total !== null ? prev : cur;
  }

  /** The current query has not answered yet (its predecessor is on screen). */
  pending(): boolean {
    return this.shown() !== this.current();
  }

  /** Rows `first..last` are on screen (plus overscan): fetch the blocks they need. */
  ensure(first: number, last: number): void {
    const entry = this.current();
    if (!entry || entry.failed) return;
    this.range = [first, last];
    const from = Math.max(0, first - PREFETCH_ROWS);
    let to = last + PREFETCH_ROWS;
    if (entry.total !== null) to = Math.min(to, entry.total - 1);
    const b0 = Math.floor(from / BLOCK);
    const b1 = Math.max(b0, Math.floor(Math.max(from, to) / BLOCK));
    for (let b = b0; b <= b1; b++) {
      const block = entry.blocks.get(b);
      if (entry.pending.has(b)) continue;
      if (block && block.stamp === this.stamp) continue;
      if (entry.total !== null && entry.totalStamp === this.stamp && b * BLOCK >= entry.total && b > 0) continue;
      this.fetchBlock(entry, b);
    }
  }

  private fetchBlock(entry: Entry, b: number, forceFacets = false) {
    const fk = `${filterKey(entry.params)}|${this.stamp}`;
    const wantFacets = forceFacets || (!this.facetCache.has(fk) && ![...entry.pending.keys()].length);
    const mine = ++this.seq;
    const stamp = this.stamp;
    entry.pending.set(b, mine);
    this.deps
      .search({ ...entry.params, offset: b * BLOCK, limit: BLOCK, facets: wantFacets })
      .then(
        (page) => {
          if (entry.pending.get(b) !== mine) return; // a newer request for this block went out
          entry.pending.delete(b);
          if (page.rev > this.rev) this.rev = page.rev;
          // Asked before a restamp, or read at an older revision than one already heard: keep it
          // on screen, marked stale, and ask again.
          const fresh = stamp === this.stamp && page.rev >= this.rev ? stamp : stamp - 1;
          entry.blocks.set(b, { cards: page.items, stamp: fresh });
          if (stamp >= entry.totalStamp) {
            entry.total = page.total;
            entry.totalStamp = stamp;
          }
          if (page.facets) {
            const held = this.facetCache.get(fk);
            if (!held || held.stamp <= stamp) this.facetCache.set(fk, { facets: page.facets, stamp });
            while (this.facetCache.size > LRU_QUERIES * 2) this.facetCache.delete(this.facetCache.keys().next().value as string);
          }
          entry.failed = null;
          if (entry === this.current()) this.shownKey = this.currentKey;
          if (entry === this.current()) this.ensure(...this.range);
          this.changed();
        },
        (e) => {
          if (entry.pending.get(b) !== mine) return;
          entry.pending.delete(b);
          if (b === 0 || entry.total === null) entry.failed = asHostError(e).message;
          this.changed();
        },
      );
  }

  /** Try a failed query again. */
  retry(): void {
    const entry = this.current();
    if (!entry) return;
    entry.failed = null;
    this.ensure(...this.range);
    if (this.pointsState.failed) {
      this.pointsState.key = "";
      this.loadPoints();
    }
    this.changed();
  }

  /** Everything on screen is out of date: refetch it, keep showing it meanwhile. */
  restamp(): void {
    this.stamp++;
    this.ensure(...this.range);
    this.loadPoints();
    this.changed();
  }

  /** `jobs.updated`: a new catalog revision. */
  onUpdated(rev: number, updatedAt: string | null): void {
    if (updatedAt) this.updatedAt = updatedAt;
    if (rev <= this.rev && this.rev !== 0) return;
    this.rev = rev;
    this.restamp();
  }

  /* ---------------- reading ---------------- */

  status(): Loadable<null>["status"] {
    const entry = this.shown();
    if (!entry) return "loading";
    if (entry.failed && entry.total === null) return "failed";
    return entry.total === null ? "loading" : "ready";
  }

  error(): string | null {
    return this.shown()?.failed ?? null;
  }

  total(): number | null {
    return this.shown()?.total ?? null;
  }

  /** The card at row `i` (with any mark still on its way), or null while its block loads. */
  rowAt(i: number): JobCard | null {
    const entry = this.shown();
    const card = entry?.blocks.get(Math.floor(i / BLOCK))?.cards[i % BLOCK];
    return card ? this.patched(card) : null;
  }

  /** Whether row `i`'s block is out of date (being refetched). */
  isStale(i: number): boolean {
    if (this.pending()) return true;
    const block = this.shown()?.blocks.get(Math.floor(i / BLOCK));
    return !!block && block.stamp !== this.stamp;
  }

  /** The facets for the current text and filters (the last ones known while new ones load). */
  facets(): JobFacets | null {
    const entry = this.shown();
    if (!entry) return null;
    const base = filterKey(entry.params);
    for (let s = this.stamp; s >= 0; s--) {
      const hit = this.facetCache.get(`${base}|${s}`);
      if (hit) return hit.facets;
    }
    return null;
  }

  private patched(card: JobCard): JobCard {
    const o = this.overrides.get(card.key);
    return o ? { ...card, ...o } : card;
  }

  /** Any card this page has seen (list blocks, details, hover lookups). */
  findCard(key: string): JobCard | null {
    for (const entry of this.entries.values()) {
      for (const block of entry.blocks.values()) {
        const c = block.cards.find((x) => x.key === key);
        if (c) return this.patched(c);
      }
    }
    const d = this.details.get(key);
    if (d?.status === "ready") return this.patched(d.value.card);
    const x = this.extra.get(key);
    return x ? this.patched(x) : null;
  }

  /** The index of a key in the current query's loaded rows, or -1. */
  indexOf(key: string): number {
    const entry = this.shown();
    if (!entry) return -1;
    for (const [b, block] of entry.blocks) {
      const i = block.cards.findIndex((c) => c.key === key);
      if (i >= 0) return b * BLOCK + i;
    }
    return -1;
  }

  /** A card for the field's hover label: from what is loaded, else asked for once. */
  lookup(key: string): JobCard | null {
    const hit = this.findCard(key);
    if (hit || this.lookups.has(key)) return hit;
    this.lookups.add(key);
    this.deps.get(key).then(
      (d) => {
        this.extra.set(key, d.card);
        this.changed();
      },
      () => {},
    );
    return null;
  }

  /* ---------------- points ---------------- */

  private loadPoints() {
    const entry = this.current();
    if (!entry) return;
    const p = pointsParams(entry.params);
    const key = JSON.stringify([p.query.toLowerCase(), p.filters]);
    if (key === this.pointsState.key && this.pointsState.stamp === this.stamp) return;
    const mine = ++this.seq;
    const stamp = this.stamp;
    // The old dots stay until the new ones arrive (no empty field between two queries).
    const keep = this.pointsState.value;
    this.pointsState = { key, seq: mine, value: keep, stamp, failed: null };
    this.deps.points(p.query, p.filters).then(
      (value) => {
        if (this.pointsState.seq !== mine) return;
        this.pointsState = { ...this.pointsState, value };
        this.changed();
      },
      (e) => {
        if (this.pointsState.seq !== mine) return;
        this.pointsState = { ...this.pointsState, failed: asHostError(e).message };
        this.changed();
      },
    );
  }

  points(): JobPoint[] | null {
    return this.pointsState.value;
  }

  /* ---------------- details ---------------- */

  /** A job's detail as held (read-only; `loadDetail` asks for it). */
  detail(key: string): Loadable<JobDetail> {
    const held = this.details.get(key);
    if (held?.status === "ready") return { status: "ready", value: { ...held.value, card: this.patched(held.value.card) } };
    if (held?.status === "failed") return { status: "failed", error: held.error };
    return { status: "loading" };
  }

  /** Ask for a job's detail unless it is held or on its way. */
  loadDetail(key: string): void {
    const held = this.details.get(key);
    if (held && held.status !== "failed") return;
    const mine = ++this.seq;
    this.details.set(key, { status: "loading", seq: mine });
    this.deps.get(key).then(
      (value) => {
        if (this.details.get(key)?.seq !== mine) return;
        this.details.set(key, { status: "ready", value });
        this.changed();
      },
      (e) => {
        if (this.details.get(key)?.seq !== mine) return;
        this.details.set(key, { status: "failed", error: asHostError(e).code === "not_found" ? "not_found" : asHostError(e).message });
        this.changed();
      },
    );
    this.changed();
  }

  /** Ask for a detail again (after a launch: the application it now has). */
  refreshDetail(key: string): void {
    const held = this.details.get(key);
    const mine = ++this.seq;
    if (held) held.seq = mine;
    else this.details.set(key, { status: "loading", seq: mine });
    this.deps.get(key).then(
      (value) => {
        if (this.details.get(key)?.seq !== mine) return;
        this.details.set(key, { status: "ready", value });
        this.changed();
      },
      () => {},
    );
  }

  /* ---------------- marks ---------------- */

  /** Save, unsave, hide, unhide or mark viewed: shown at once, then what the host says. */
  async mark(keys: string[], mark: JobMarkAction): Promise<void> {
    const before = new Map<string, Partial<JobCard> | undefined>();
    for (const key of keys) {
      const card = this.findCard(key);
      if (!card) continue;
      before.set(key, this.overrides.get(key));
      this.overrides.set(key, { ...this.overrides.get(key), ...predictMark(card, mark) });
    }
    this.changed();
    try {
      const cards = await this.deps.mark(keys, mark);
      this.reconcile(cards);
    } catch (e) {
      for (const [key, o] of before) {
        if (o) this.overrides.set(key, o);
        else this.overrides.delete(key);
      }
      this.changed();
      throw e;
    }
  }

  /** The host's cards after a mark (`jobs.mark`'s answer or `jobs.marked`). */
  reconcile(cards: JobCard[]): void {
    if (cards.length === 0) return;
    const byKey = new Map(cards.map((c) => [c.key, c]));
    let membership = false;
    let counts = false;
    const tally = this.current()?.params.filters.states ?? [];
    for (const entry of this.entries.values()) {
      for (const block of entry.blocks.values()) {
        block.cards = block.cards.map((c) => {
          const next = byKey.get(c.key);
          if (!next) return c;
          if (c.saved !== next.saved || c.state !== next.state) counts = true;
          if ((c.state === "hidden") !== (next.state === "hidden")) membership = true;
          if (tally.length > 0 && tally.length < 6 && tally.includes(c.state) !== tally.includes(next.state) && entry === this.current()) membership = true;
          return next;
        });
      }
    }
    for (const [key, d] of this.details) {
      const next = byKey.get(key);
      if (next && d.status === "ready") this.details.set(key, { status: "ready", value: { ...d.value, card: next } });
    }
    for (const key of byKey.keys()) {
      this.overrides.delete(key);
      if (this.extra.has(key)) this.extra.set(key, byKey.get(key) as JobCard);
    }
    if (membership) this.restamp();
    else {
      // Who matches is unchanged, but the tally's counts (`SAVED`, `NEW`) are: ask for the
      // current query's facets again (the held ones stay on screen until they answer) and drop
      // the other queries' counts.
      if (counts) this.refreshCounts();
      this.changed();
    }
  }

  private refreshCounts(): void {
    const entry = this.current();
    if (!entry || entry.failed) return;
    const fk = `${filterKey(entry.params)}|${this.stamp}`;
    for (const k of [...this.facetCache.keys()]) if (k !== fk) this.facetCache.delete(k);
    this.fetchBlock(entry, 0, true);
  }
}

/* ------------------------------------------------------------------ */
/* React                                                              */
/* ------------------------------------------------------------------ */

const LIVE: JobsDeps = { search: searchJobs, points: jobPoints, get: getJob, mark: markJobs };

/** The page's cache for this query: debounced text, host events, re-render on change. */
export function useJobs(params: QueryParams): JobsCache {
  const [cache] = useState(() => new JobsCache(LIVE));
  useSyncExternalStore(cache.subscribe, () => cache.version);

  const key = resultKey(params);
  useEffect(() => {
    const was = cache.params;
    // Typing waits for a pause; a filter or the sort applies at once.
    const onlyText = was !== null && was.query !== params.query && was.sort === params.sort && JSON.stringify(was.filters) === JSON.stringify(params.filters);
    if (!onlyText) {
      cache.setQuery(params);
      return;
    }
    const timer = window.setTimeout(() => cache.setQuery(params), DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
    // `key` carries everything in `params`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cache, key]);

  useEffect(
    () =>
      onHostEvent((env) => {
        if (env.event.type === "jobs.updated") cache.onUpdated(env.event.data.rev, env.event.data.updatedAt);
        if (env.event.type === "jobs.marked") cache.reconcile(env.event.data.cards);
      }),
    [cache],
  );
  return cache;
}
