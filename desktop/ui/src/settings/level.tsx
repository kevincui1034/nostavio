// Settings › Basic and Advanced in the blocks: `<Advanced>` around a row (or a block) that only
// Advanced shows. In Basic it draws nothing and tells the page it hid those rows, so the page can
// end with `4 MORE IN ADVANCED`; the setting behind it keeps its value and keeps working. Outside
// a page (a block drawn on its own) everything shows. The choice itself: `useLevel()`.

import { createContext, useContext, useEffect, useId, useSyncExternalStore, type ReactNode } from "react";
import { readLevel, writeLevel, type Hidden } from "./level.logic";
import type { Level } from "./pages";

type LevelState = { advanced: boolean; hidden: Hidden | null };

const LevelContext = createContext<LevelState>({ advanced: true, hidden: null });

export function LevelProvider({ advanced, hidden, children }: { advanced: boolean; hidden: Hidden; children: ReactNode }) {
  return <LevelContext.Provider value={{ advanced, hidden }}>{children}</LevelContext.Provider>;
}

/** Whether the page shows Advanced rows (true outside a page). */
export function useAdvanced(): boolean {
  return useContext(LevelContext).advanced;
}

/**
 * Children shown only in Advanced. `row` (or `rows`) names the index rows inside (`pages.ts`), so
 * Basic can count them; `changed` marks those the block knows to be off their default. Rows that
 * are not index rows (a reset button) pass `rows={[]}`.
 */
export function Advanced({ row, rows, changed, children }: { row?: string; rows?: readonly string[]; changed?: boolean | readonly string[]; children: ReactNode }) {
  const { advanced, hidden } = useContext(LevelContext);
  const key = useId();
  const ids = rows ?? (row ? [row] : []);
  const off = changed === true ? ids : changed === false || changed === undefined ? [] : changed;
  const idsKey = ids.join("|");
  const offKey = off.join("|");
  useEffect(() => {
    if (advanced || !hidden) return;
    return hidden.add(key, { rows: idsKey ? idsKey.split("|") : [], changed: offKey ? offKey.split("|") : [] });
  }, [advanced, hidden, key, idsKey, offKey]);
  return advanced ? <>{children}</> : null;
}

/** The page's hidden count, as it changes. */
export function useHiddenSummary(hidden: Hidden) {
  return useSyncExternalStore(hidden.subscribe, hidden.snapshot, hidden.snapshot);
}

/* ------------------------------------------------------------------ */
/* The choice, remembered on this PC                                   */
/* ------------------------------------------------------------------ */

const storage = () => (typeof window === "undefined" ? null : window.localStorage);

let level: Level | null = null;
const listeners = new Set<() => void>();

function current(): Level {
  if (level === null) level = readLevel(storage);
  return level;
}

function subscribe(fn: () => void) {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

export function setLevel(next: Level): void {
  if (next === current()) return;
  level = next;
  writeLevel(storage, next);
  listeners.forEach((fn) => fn());
}

/** Basic or Advanced: kept in this browser's storage, Basic by default or when it cannot be read. */
export function useLevel(): Level {
  return useSyncExternalStore(subscribe, current, current);
}
