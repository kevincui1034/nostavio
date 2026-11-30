// The chat rail's rules (round 5, area G): the search, each row's words, the recent folders and
// the model chips. Pure; tested in rail.logic.test.ts.

import type { Chat } from "../host/gen";

/** The folder's own name (`C:\Users\demo\code\tidewatch` → `tidewatch`). */
export function folderName(cwd: string): string {
  const parts = cwd.split(/[\\/]+/).filter(Boolean);
  return parts[parts.length - 1] ?? cwd;
}

/** A row's title: the first line of the title, or `New chat`. */
export function titleLine(chat: Pick<Chat, "title">): string {
  const first = chat.title.split(/\r?\n/).find((l) => l.trim() !== "")?.trim() ?? "";
  return first || "New chat";
}

/** Chats whose title or folder holds every word typed (any case), in the order given. */
export function filterChats<T extends Pick<Chat, "title" | "cwd">>(chats: readonly T[], query: string): T[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return chats.slice();
  return chats.filter((c) => {
    const hay = `${c.title}\n${c.cwd}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

/** Newest first (`updated`), as the host lists them. */
export function newestFirst<T extends Pick<Chat, "updated" | "id">>(chats: readonly T[]): T[] {
  return [...chats].sort((a, b) => (a.updated < b.updated ? 1 : a.updated > b.updated ? -1 : a.id < b.id ? -1 : 1));
}

export type RowState = "running" | "needs" | "locked" | "idle";

export function rowState(chat: Pick<Chat, "state">): RowState {
  switch (chat.state.kind) {
    case "running":
      return "running";
    case "needsYou":
      return "needs";
    case "inTerminal":
      return "locked";
    default:
      return "idle";
  }
}

/** The folders chats were held in, most recent first, each once (any case, either slash). */
export function recentFolders(chats: readonly Pick<Chat, "cwd" | "updated" | "id">[], max = 6): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const c of newestFirst(chats)) {
    const key = c.cwd.replace(/[\\/]+$/, "").replace(/\//g, "\\").toLowerCase();
    if (!c.cwd.trim() || seen.has(key)) continue;
    seen.add(key);
    out.push(c.cwd);
    if (out.length >= max) break;
  }
  return out;
}

export type ModelChoice = { value: string; label: string };

/** The model chips: the host's default, the three families, and Settings' small model if it is another. */
export function modelChoices(smallModel: string | null | undefined): ModelChoice[] {
  const out: ModelChoice[] = [
    { value: "", label: "DEFAULT" },
    { value: "sonnet", label: "SONNET" },
    { value: "opus", label: "OPUS" },
    { value: "haiku", label: "HAIKU" },
  ];
  const small = (smallModel ?? "").trim();
  if (small && !out.some((m) => m.value === small.toLowerCase())) out.push({ value: small, label: small.toUpperCase() });
  return out;
}

/** A model as its chip reads (`sonnet` → `SONNET`, empty → `DEFAULT`). */
export function modelWord(model: string): string {
  return model.trim() ? model.trim().toUpperCase() : "DEFAULT";
}

/** The next row for ↑/↓ (clamped), from `at` (-1: none yet). */
export function moveRow(at: number, key: "ArrowDown" | "ArrowUp" | "Home" | "End", total: number): number {
  if (total <= 0) return -1;
  if (key === "Home") return 0;
  if (key === "End") return total - 1;
  if (at < 0) return key === "ArrowDown" ? 0 : total - 1;
  return Math.max(0, Math.min(total - 1, at + (key === "ArrowDown" ? 1 : -1)));
}

/** `/` focuses the search when nothing else wants the key. */
export function isPlainKey(e: { defaultPrevented: boolean; altKey: boolean; ctrlKey: boolean; metaKey: boolean; target: EventTarget | null }): boolean {
  if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return false;
  const t = e.target as { closest?: (s: string) => unknown; isContentEditable?: boolean } | null;
  if (!t || typeof t.closest !== "function") return true;
  return !(t.closest("input, textarea, select, [contenteditable='true']") || t.isContentEditable);
}
