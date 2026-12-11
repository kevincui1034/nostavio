// Notes the host does not have yet (track.tsx `Notes`). A save that fails while the sheet is
// open keeps the text in the field; this keeps it past the sheet too: leaving the application,
// or closing the window, with a save still failing no longer loses what was typed. The text is
// held per application, in memory and in this window's storage, until a save goes through; the
// next time the notes are shown it comes back as the unsaved draft and is sent again.

const KEY = "nostavio.notes.unsent";
/** Older than this, a kept text is dropped: the host's notes have moved on. */
export const UNSENT_MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000;

type Kept = { text: string; at: number };
type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">;

let memory: Map<string, Kept> | null = null;

function storage(): Store | null {
  try {
    return typeof window !== "undefined" ? window.localStorage : null;
  } catch {
    return null;
  }
}

function load(store: Store | null): Map<string, Kept> {
  if (memory) return memory;
  memory = new Map();
  try {
    const raw = store?.getItem(KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : null;
    if (parsed && typeof parsed === "object") {
      for (const [id, v] of Object.entries(parsed as Record<string, unknown>)) {
        const k = v as Partial<Kept> | null;
        if (k && typeof k.text === "string" && typeof k.at === "number") memory.set(id, { text: k.text, at: k.at });
      }
    }
  } catch {
    // Storage that cannot be read: memory only.
  }
  return memory;
}

function persist(store: Store | null, all: Map<string, Kept>): void {
  try {
    if (all.size === 0) store?.removeItem(KEY);
    else store?.setItem(KEY, JSON.stringify(Object.fromEntries(all)));
  } catch {
    // Storage that cannot be written: memory only.
  }
}

/** The text was typed and the host does not have it yet. */
export function keepUnsent(appId: string, text: string, now = Date.now(), store: Store | null = storage()): void {
  const all = load(store);
  all.set(appId, { text, at: now });
  persist(store, all);
}

/** A save of `text` went through: forget it, unless newer text was kept since. */
export function clearUnsent(appId: string, text: string, store: Store | null = storage()): void {
  const all = load(store);
  if (all.get(appId)?.text !== text) return;
  all.delete(appId);
  persist(store, all);
}

/**
 * The text to bring back when the notes are shown: what was kept for this application, unless
 * the host already has exactly that, or it is too old (both forget it).
 */
export function unsentFor(appId: string, hostNotes: string, now = Date.now(), store: Store | null = storage()): string | null {
  const all = load(store);
  const kept = all.get(appId);
  if (!kept) return null;
  if (kept.text === hostNotes || now - kept.at > UNSENT_MAX_AGE_MS) {
    all.delete(appId);
    persist(store, all);
    return null;
  }
  return kept.text;
}

/** Tests: forget what is in memory (the storage is the test's own). */
export function __resetUnsentForTest(): void {
  memory = null;
}
