// Round 4 (window B): what the bank looks like the moment the user confirms or dismisses
// proposals, before the host answers. The actions show this at once and put the old snapshot
// back when the host refuses (`optimistic`). Pure; tested in bank-preview.test.ts.

import type { BankSnapshot, NoteBullet } from "./gen";

/** Every proposed skill in `ids` (empty: every proposed one) confirmed, or dismissed. */
export function previewSkills(snap: BankSnapshot, ids: readonly string[], decision: "confirm" | "dismiss"): BankSnapshot {
  const pick = new Set(ids);
  const hit = (id: string, confirmed: boolean) => !confirmed && (pick.size === 0 || pick.has(id));
  const skills =
    decision === "confirm"
      ? snap.view.skills.map((s) => (hit(s.id, s.confirmed) ? { ...s, confirmed: true } : s))
      : snap.view.skills.filter((s) => !hit(s.id, s.confirmed));
  return { ...snap, view: { ...snap.view, skills } };
}

/** A bullet's text without its `(verify)` markers (any case), whitespace folded, as the host keeps it. */
export function stripVerify(text: string): string {
  return text.replace(/\(verify\)/gi, " ").split(/\s+/).filter(Boolean).join(" ");
}

/** A confirmed bullet, as `bank.confirm_bullets` leaves it: confirmed, checked, its `(verify)` marker gone. */
export const confirmedBullet = (b: NoteBullet): NoteBullet => ({ ...b, confirmed: true, verified: true, text: stripVerify(b.text) });

/** The note's proposed bullets in `ids` (empty: every proposed one) confirmed. */
export function previewConfirmBullets(snap: BankSnapshot, noteId: string, ids: readonly string[]): BankSnapshot {
  const pick = new Set(ids);
  const notes = snap.view.notes.map((n) =>
    n.id !== noteId ? n : { ...n, bullets: n.bullets.map((b) => (!b.confirmed && (pick.size === 0 || pick.has(b.id)) ? confirmedBullet(b) : b)) },
  );
  return { ...snap, view: { ...snap.view, notes } };
}

/** One bullet gone from one note. */
export function previewRemoveBullet(snap: BankSnapshot, noteId: string, bulletId: string): BankSnapshot {
  const notes = snap.view.notes.map((n) => (n.id !== noteId ? n : { ...n, bullets: n.bullets.filter((b) => b.id !== bulletId) }));
  return { ...snap, view: { ...snap.view, notes } };
}

/**
 * Show `apply(current)` at once, then the host's answer. When the host refuses, the value from
 * before comes back, unless something newer (an event) replaced the preview meanwhile; the
 * error is thrown on. Without a current value nothing is previewed.
 */
export async function optimistic<T>(opts: {
  read: () => T | null;
  write: (value: T) => void;
  apply: (value: T) => T;
  call: () => Promise<T>;
}): Promise<T> {
  const before = opts.read();
  const shown = before === null ? null : opts.apply(before);
  if (shown !== null) opts.write(shown);
  try {
    const answer = await opts.call();
    opts.write(answer);
    return answer;
  } catch (e) {
    if (before !== null && shown !== null && opts.read() === shown) opts.write(before);
    throw e;
  }
}
