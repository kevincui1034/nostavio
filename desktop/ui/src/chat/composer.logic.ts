// The composer's rules (round 5, area G): which key sends, pasted text that becomes a chip, the
// message that goes out, and the drafts kept per chat for the life of the window. Pure but for
// the drafts table; tested in composer.logic.test.ts.

/** Pasted text longer than this collapses to a chip. */
export const PASTE_CHIP_AT = 2000;
/** The box grows to this many lines, then scrolls. */
export const MAX_LINES = 8;

export type Paste = { id: string; text: string };
/** `files`: files from the chat's folder added with `+`, as paths relative to it (absent: none). */
export type Draft = { text: string; pastes: Paste[]; files?: string[] };

export const EMPTY_DRAFT: Draft = { text: "", pastes: [], files: [] };

/** What a key press in the box does. */
export type KeyLike = { key: string; shiftKey: boolean; ctrlKey: boolean; altKey: boolean; metaKey: boolean; isComposing?: boolean };

export function keyAction(e: KeyLike): "send" | "newline" | null {
  if (e.key !== "Enter" || e.isComposing) return null;
  if (e.shiftKey) return "newline";
  if (e.altKey || e.metaKey) return null;
  return "send";
}

/** `PASTED · 3,412 CHARACTERS`. */
export function pasteLabel(text: string): string {
  const n = text.length;
  return `PASTED · ${n.toLocaleString("en-US")} ${n === 1 ? "CHARACTER" : "CHARACTERS"}`;
}

let pasteSeq = 0;

/** A paste: long text becomes a chip (the draft changes); short text is left to the box (null). */
export function pasteInto(draft: Draft, text: string): Draft | null {
  if (text.length <= PASTE_CHIP_AT) return null;
  return { ...draft, pastes: [...draft.pastes, { id: `paste-${++pasteSeq}`, text }] };
}

export function removePaste(draft: Draft, id: string): Draft {
  return { ...draft, pastes: draft.pastes.filter((p) => p.id !== id) };
}

/* ------------------------------------------------------------------ */
/* Files added with `+` (this PC only)                                */
/* ------------------------------------------------------------------ */

/** `+` is offered on this PC only (the dialog shows this PC's files), and where the shell has the dialog. */
export function offersFiles(host: "local" | "remote", shellCanPick: boolean): boolean {
  return host === "local" && shellCanPick;
}

/**
 * A picked file as the agent should see it: relative to the chat's folder with `/` between parts
 * (`notes/b.md`); a file outside the folder keeps its whole path. Windows paths compare without
 * case.
 */
export function relativeTo(cwd: string, path: string): string {
  const norm = (p: string) => p.replace(/\\/g, "/").replace(/\/+$/, "");
  const base = norm(cwd);
  const full = norm(path);
  const windows = /^[A-Za-z]:/.test(base);
  const head = full.slice(0, base.length);
  const same = windows ? head.toLowerCase() === base.toLowerCase() : head === base;
  if (base && full.length > base.length + 1 && full[base.length] === "/" && same) return full.slice(base.length + 1);
  return path;
}

/** The draft with these picked files added (relative to `cwd`; each once). */
export function addFiles(draft: Draft, cwd: string, paths: readonly string[]): Draft {
  const have = draft.files ?? [];
  const next = [...have];
  for (const p of paths) {
    const rel = relativeTo(cwd, p);
    if (rel.trim() && !next.includes(rel)) next.push(rel);
  }
  return next.length === have.length ? draft : { ...draft, files: next };
}

export function removeFile(draft: Draft, file: string): Draft {
  return { ...draft, files: (draft.files ?? []).filter((f) => f !== file) };
}

/** The line the files go out as: `Files: a.ts, notes/b.md` (empty for none). */
export function filesLine(files: readonly string[] | undefined): string {
  return files && files.length > 0 ? `Files: ${files.join(", ")}` : "";
}

/** The message sent: the typed text, then each pasted block, then the files line, a blank line between. */
export function messageOf(draft: Draft): string {
  return [draft.text.trim(), ...draft.pastes.map((p) => p.text), filesLine(draft.files)].filter((s) => s.trim() !== "").join("\n\n");
}

export function canSend(draft: Draft): boolean {
  return messageOf(draft).trim() !== "";
}

/** The box's height for its content: whole lines, one to `MAX_LINES`; past that it scrolls. */
export function boxHeight(scrollHeight: number, lineHeight: number, padding: number): { height: number; scrolls: boolean } {
  const lines = Math.max(1, Math.round((scrollHeight - padding) / lineHeight));
  const shown = Math.min(MAX_LINES, lines);
  return { height: shown * lineHeight + padding, scrolls: lines > MAX_LINES };
}

/* ------------------------------------------------------------------ */
/* Drafts, per chat, for the life of the window                       */
/* ------------------------------------------------------------------ */

/** The key of the new-chat composer. */
export const NEW_CHAT = "\u0000new";

const drafts = new Map<string, Draft>();

export function draftOf(key: string): Draft {
  return drafts.get(key) ?? EMPTY_DRAFT;
}

export function keepDraft(key: string, draft: Draft): void {
  if (draft.text === "" && draft.pastes.length === 0 && (draft.files ?? []).length === 0) drafts.delete(key);
  else drafts.set(key, draft);
}

/** Every kept draft (tests). */
export function draftKeys(): string[] {
  return [...drafts.keys()];
}
