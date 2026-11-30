// The Jobs page's query and scroll for the life of the window (round 4 correction). The query
// used to live in the view's `useReducer`, so leaving Jobs for the deck or the Bank reset the
// search, the filters, the sort and the quiet toggles (`Show ruled out`, closed, hidden). It
// lives here instead, outside the view, with the list's scroll position for that query; a
// restart starts clean (nothing is stored). Tested in page-state.test.ts.

import { useSyncExternalStore } from "react";
import { EMPTY_QUERY, reduceQuery, type JobsQuery, type QueryAction } from "./query";

type PageState = {
  query: JobsQuery;
  /** Where the list was scrolled to, and for which query (`resultKey`). */
  scroll: { key: string; top: number } | null;
};

let current: PageState = { query: EMPTY_QUERY, scroll: null };
const listeners = new Set<() => void>();

function subscribe(fn: () => void): () => void {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

export function getJobsQuery(): JobsQuery {
  return current.query;
}

/** The page's `dispatch`: the same reducer, the state kept here. */
export function dispatchJobsQuery(action: QueryAction): void {
  const query = reduceQuery(current.query, action);
  if (query === current.query) return;
  current = { ...current, query };
  listeners.forEach((fn) => fn());
}

/** The query and its dispatch, as `useReducer` gave them. */
export function useJobsQuery(): [JobsQuery, (action: QueryAction) => void] {
  const query = useSyncExternalStore(subscribe, getJobsQuery, getJobsQuery);
  return [query, dispatchJobsQuery];
}

/** Remember the list's scroll for this query (no re-render: only the next mount reads it). */
export function saveJobsScroll(key: string, top: number): void {
  current = { ...current, scroll: { key, top: Math.max(0, Math.round(top)) } };
}

/** Where to start the list for this query: where it was left, else the top. */
export function jobsScrollFor(key: string): number {
  return current.scroll && current.scroll.key === key ? current.scroll.top : 0;
}

/** Back to a clean page (tests). */
export function resetJobsPage(): void {
  current = { query: EMPTY_QUERY, scroll: null };
  listeners.forEach((fn) => fn());
}
