// The launch pad's data: the host's ranked roles, page by page, each marked `added` when it is
// already on the chart. Owned by area 1 (Deck live).

import { useEffect, useMemo, useState } from "react";
import { toRole, type DeckRole } from "../host/adapter";
import { loadRoles } from "../host/actions";
import type { RolesPage } from "../host/gen";
import { useApps, useRoles } from "../host/store";

export type PadRole = DeckRole & { added: boolean };

export const PAGE_SIZE = 30;

/** Past this many roles the pad's full list is no place to look: `See all` opens the Jobs page. */
export const SEE_ALL_MAX = 60;

/** `See all` goes to the Jobs page (search, filters) instead of growing the card. */
export function seeAllOpensJobs(total: number): boolean {
  return total > SEE_ALL_MAX;
}

/** `1–30 OF 212`; `0 OF 0` when empty. */
export function pageLabel(page: number, size: number, shown: number, total: number): string {
  if (shown === 0 || total === 0) return `0 OF ${total}`;
  const from = page * size + 1;
  return `${from}–${from + shown - 1} OF ${total}`;
}

/** Pages there are for `total` roles. */
export function pageCount(total: number, size: number): number {
  return Math.max(1, Math.ceil(total / size));
}

/** A page's roles for the pad, marked when their posting is already an application. */
export function padRoles(page: RolesPage | null, taken: ReadonlySet<string>, now: number): PadRole[] {
  if (!page) return [];
  return page.items.map((r) => ({ ...toRole(r, now), added: taken.has(r.posting.key) }));
}

/** Postings already on the chart. */
export function useTaken(): ReadonlySet<string> {
  const apps = useApps();
  return useMemo(() => new Set(apps.status === "ready" ? apps.value.map((a) => a.posting) : []), [apps]);
}

type Fetched = { page: number; key: string; status: "loading" | "ready" | "failed"; value: RolesPage | null };

/**
 * One page of the full list. Page 0 is the store's (it refreshes with `roles.updated`); later
 * pages are fetched with `loadRoles` and fetched again after a refresh. While a page loads, the
 * previous one stays on show (`stale`).
 */
export function useRolesPage(
  page: number,
  on: boolean,
  /** Bump to fetch the page again (`Try again`). */
  attempt = 0,
): { status: "loading" | "ready" | "failed"; value: RolesPage | null; stale: boolean } {
  const store = useRoles();
  const key = `${store.status === "ready" ? (store.value.updatedAt ?? "") : store.status}#${attempt}`;
  const [fetched, setFetched] = useState<Fetched | null>(null);
  const want = on && page > 0;

  useEffect(() => {
    if (!want) return;
    let live = true;
    loadRoles(page, PAGE_SIZE).then(
      (value) => {
        if (live) setFetched({ page, key, status: "ready", value });
      },
      () => {
        if (live) setFetched((f) => ({ page, key, status: "failed", value: f?.value ?? null }));
      },
    );
    return () => {
      live = false;
    };
  }, [want, page, key]);

  if (!want) {
    if (store.status === "ready") return { status: "ready", value: store.value, stale: false };
    return { status: store.status, value: null, stale: false };
  }
  if (fetched && fetched.page === page && fetched.key === key) return { status: fetched.status, value: fetched.value, stale: false };
  // Still on its way: keep what was there.
  const previous = fetched?.value ?? (store.status === "ready" ? store.value : null);
  return { status: "loading", value: previous, stale: previous !== null };
}
