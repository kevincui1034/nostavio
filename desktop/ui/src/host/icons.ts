// Company icons for the window (round 3, spec §6.2): the host's cached 96x96 PNGs
// (`companies.icons`, a cache read, never a fetch), asked for in batches and kept as data URLs.
// `theme/company-icon.tsx` reads it; a company with no icon draws its letter tile.
//
// Asking: views call `requestIcons` (the Jobs list once per block of 50 rows as it comes into
// range; each tile on mount). Wants are collected for one tick, deduplicated, and sent in calls
// of at most 64 ids. The cache is keyed by company id and etag: a company is asked for again only
// when its etag changes. `companies.icon_ready` (the host fetched a new icon) records the newer
// etag and asks for it, so every tile of that company updates in place. Failed calls are
// forgotten, so a later want asks again.

import { useEffect, useSyncExternalStore } from "react";
import { companyIcons } from "./actions";
import type { CompanyIcon } from "./gen";
import { onHostEvent } from "./store";

/** The most ids one `companies.icons` call takes on the host. */
export const ICON_BATCH_MAX = 64;
/** The Jobs list asks once per this many rows. */
export const ICON_BATCH_ROWS = 50;

/** One company whose icon a view wants: its id and the etag its card carries. */
export type IconWant = { id: string; etag: string | null };

/** The etag a probe is queued under: a view that has a company but no etag (a board row). */
const PROBE = "?";

type Held = { etag: string; url: string | null };

/** The cache itself, with the call injected (tested in icons.test.ts). */
export class IconCache {
  private held = new Map<string, Held>();
  /** Newest etag heard per company (cards may carry an older one). */
  private latest = new Map<string, string>();
  /** `id|etag` asked for and not answered yet. */
  private asked = new Set<string>();
  /** Companies asked for once without an etag (`request(.., true)`). */
  private probed = new Set<string>();
  private queue = new Map<string, string>();
  private scheduled = false;
  private listeners = new Set<() => void>();
  version = 0;
  /** Calls made (for tests and measurements). */
  calls = 0;

  constructor(
    private fetch: (ids: string[]) => Promise<CompanyIcon[]>,
    private defer: (fn: () => void) => void = (fn) => queueMicrotask(fn),
  ) {}

  subscribe = (fn: () => void): (() => void) => {
    this.listeners.add(fn);
    return () => {
      this.listeners.delete(fn);
    };
  };

  private changed() {
    this.version++;
    this.listeners.forEach((fn) => fn());
  }

  /** The etag to show for a company: the newest heard, else the card's. */
  etagFor(id: string, etag: string | null): string | null {
    return this.latest.get(id) ?? etag;
  }

  /** The data URL for this company and etag, or null (none, or not here yet). */
  url(id: string, etag: string | null): string | null {
    const e = this.etagFor(id, etag);
    if (!e) return null;
    const h = this.held.get(id);
    return h && h.etag === e ? h.url : null;
  }

  /**
   * Ask for these icons. A want with no etag is skipped, unless `probe`: then the company is
   * asked for once anyway (a board row knows the company, not its icon's etag), and the answer
   * records the etag it has.
   */
  request(wants: IconWant[], probe = false): void {
    for (const w of wants) {
      const etag = this.etagFor(w.id, w.etag);
      if (!etag) {
        if (probe && !this.probed.has(w.id)) {
          this.probed.add(w.id);
          this.queue.set(w.id, PROBE);
        }
        continue;
      }
      const h = this.held.get(w.id);
      if (h && h.etag === etag) continue;
      if (this.asked.has(`${w.id}|${etag}`)) continue;
      this.queue.set(w.id, etag);
    }
    if (this.queue.size === 0 || this.scheduled) return;
    this.scheduled = true;
    this.defer(() => this.flush());
  }

  private flush() {
    this.scheduled = false;
    const all = [...this.queue.entries()];
    this.queue.clear();
    for (let i = 0; i < all.length; i += ICON_BATCH_MAX) {
      const batch = all.slice(i, i + ICON_BATCH_MAX);
      batch.forEach(([id, etag]) => this.asked.add(`${id}|${etag}`));
      this.calls++;
      this.fetch(batch.map(([id]) => id)).then(
        (icons) => {
          for (const icon of icons) {
            this.held.set(icon.companyId, { etag: icon.etag, url: icon.png ? `data:image/png;base64,${icon.png}` : null });
            // A probe learns the etag the host holds.
            if (batch.some(([id, e]) => id === icon.companyId && e === PROBE) && !this.latest.has(icon.companyId)) {
              this.latest.set(icon.companyId, icon.etag);
            }
          }
          batch.forEach(([id, etag]) => this.asked.delete(`${id}|${etag}`));
          this.changed();
        },
        () => batch.forEach(([id, etag]) => this.asked.delete(`${id}|${etag}`)),
      );
    }
  }

  /** `companies.icon_ready`: a newer icon for this company. */
  ready(id: string, etag: string): void {
    if (this.latest.get(id) === etag) return;
    this.latest.set(id, etag);
    this.request([{ id, etag }]);
    this.changed();
  }

  clear(): void {
    this.held.clear();
    this.latest.clear();
    this.asked.clear();
    this.probed.clear();
    this.queue.clear();
    this.changed();
  }
}

const cache = new IconCache((ids) => companyIcons(ids));
let listening = false;

function listen() {
  if (listening) return;
  listening = true;
  try {
    onHostEvent((env) => {
      if (env.event.type === "companies.icon_ready") cache.ready(env.event.data.companyId, env.event.data.etag);
    });
  } catch {
    listening = false;
  }
}

/** The cached data URL (`data:image/png;base64,...`) for this company and etag, or null. */
export function iconUrl(companyId: string, etag: string | null): string | null {
  return cache.url(companyId, etag);
}

/** Ask for these companies' icons (batched, deduplicated, cached; never more than once per
 * `id + etag`). Returns at once; subscribers hear when any arrive. */
export function requestIcons(wants: IconWant[], probe = false): void {
  listen();
  cache.request(wants, probe);
}

/** Forget every cached icon (a host switch). */
export function clearIcons(): void {
  cache.clear();
}

/** Hear when the cache changes. */
export function subscribeIcons(fn: () => void): () => void {
  return cache.subscribe(fn);
}

/** `companies.icons` calls made so far (measurements). */
export function iconCalls(): number {
  return cache.calls;
}

/**
 * The icon for one company (asks for it when a non-null etag is not cached); null: letter tile.
 * `probe`: the view has no etag for it (a board row), so the company is asked for once anyway.
 */
export function useCompanyIcon(companyId: string, etag: string | null, probe = false): string | null {
  useSyncExternalStore(cache.subscribe, () => cache.version, () => cache.version);
  const want = cache.etagFor(companyId, etag);
  useEffect(() => {
    if (want) requestIcons([{ id: companyId, etag: want }]);
    else if (probe) requestIcons([{ id: companyId, etag: null }], true);
  }, [companyId, want, probe]);
  return cache.url(companyId, etag);
}
