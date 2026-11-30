// Settings › Basic and Advanced, pure: the remembered choice (this browser's storage, read and
// written in try/catch, Basic when it cannot be read), the register of rows a page hides in
// Basic, and the quiet line that says so (`4 MORE IN ADVANCED · 1 CHANGED`). Hiding is display
// only; nothing here touches a setting. Tested in level.logic.test.ts.

import type { Level } from "./pages";

/** Where the choice is kept on this PC (the window's way: the chat's text size does the same). */
export const LEVEL_KEY = "nostavio.settings.level";

export const DEFAULT_LEVEL: Level = "basic";

export function parseLevel(raw: string | null | undefined): Level {
  return raw === "advanced" || raw === "basic" ? raw : DEFAULT_LEVEL;
}

type StorageLike = Pick<Storage, "getItem" | "setItem">;

/** The kept choice; Basic when nothing is kept or storage throws (a private window, blocked). */
export function readLevel(storage: () => StorageLike | null | undefined): Level {
  try {
    return parseLevel(storage()?.getItem(LEVEL_KEY));
  } catch {
    return DEFAULT_LEVEL;
  }
}

/** Keep the choice; when storage throws it lasts for this page only (the caller holds it too). */
export function writeLevel(storage: () => StorageLike | null | undefined, level: Level): boolean {
  try {
    const s = storage();
    if (!s) return false;
    s.setItem(LEVEL_KEY, level);
    return true;
  } catch {
    return false;
  }
}

/* ------------------------------------------------------------------ */
/* Rows hidden in Basic                                                */
/* ------------------------------------------------------------------ */

/** What one hidden part of a page stands for: its rows, and those that differ from their default. */
export type HiddenEntry = { rows: readonly string[]; changed: readonly string[] };
export type HiddenSummary = { hidden: number; changed: number };

/**
 * Count the rows a page hides. A row is counted once however many parts hide it (each agent's
 * default model chips are one row, `agent-models`). `changed` counts only rows a block knows the
 * default of; a block that does not know its defaults reports none.
 */
export function summarize(entries: Iterable<HiddenEntry>): HiddenSummary {
  const rows = new Set<string>();
  const changed = new Set<string>();
  for (const e of entries) {
    e.rows.forEach((r) => rows.add(r));
    e.changed.forEach((r) => {
      if (e.rows.includes(r)) changed.add(r);
    });
  }
  return { hidden: rows.size, changed: changed.size };
}

/** `4 MORE IN ADVANCED`, `· 1 CHANGED` when a hidden row is off its default; null when none is hidden. */
export function moreLine(s: HiddenSummary): string | null {
  if (s.hidden <= 0) return null;
  return s.changed > 0 ? `${s.hidden} MORE IN ADVANCED · ${s.changed} CHANGED` : `${s.hidden} MORE IN ADVANCED`;
}

/** A page's register of hidden parts: each part adds itself while it is hidden and leaves when shown. */
export function createHidden() {
  const entries = new Map<string, HiddenEntry>();
  const listeners = new Set<() => void>();
  let snap: HiddenSummary = { hidden: 0, changed: 0 };
  const update = () => {
    const next = summarize(entries.values());
    if (next.hidden === snap.hidden && next.changed === snap.changed) return;
    snap = next;
    listeners.forEach((fn) => fn());
  };
  return {
    /** Add a hidden part; the returned function takes it out again. */
    add(key: string, entry: HiddenEntry): () => void {
      entries.set(key, entry);
      update();
      return () => {
        if (entries.get(key) === entry) entries.delete(key);
        update();
      };
    },
    subscribe(fn: () => void): () => void {
      listeners.add(fn);
      return () => {
        listeners.delete(fn);
      };
    },
    snapshot: (): HiddenSummary => snap,
  };
}

export type Hidden = ReturnType<typeof createHidden>;
