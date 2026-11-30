// The applications filter (round 4, D15) lives for the page, not the deck view: leaving the
// deck for the Bank and coming back keeps the search and the chips; a restart starts clean
// (nothing is stored).

import { useSyncExternalStore } from "react";
import { NO_FILTER, type AppFilter } from "./manifest-filter.logic";

let current: AppFilter = NO_FILTER;
const listeners = new Set<() => void>();

export function setAppFilter(next: AppFilter | ((f: AppFilter) => AppFilter)): void {
  const value = typeof next === "function" ? next(current) : next;
  if (value === current) return;
  current = value;
  listeners.forEach((fn) => fn());
}

export function useAppFilter(): AppFilter {
  return useSyncExternalStore(
    (fn) => {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    () => current,
  );
}
