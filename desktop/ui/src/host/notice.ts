// The window's notice: one line, bottom left, for something that went wrong where the page has
// no place of its own to say so (a link that could not be opened, a shortcut the host refused, a
// setting that was not saved). It stays until it is closed or replaced by the next one, so it
// can be read at any pace; a page that has its own error line keeps using that. Drawn by
// shell/notice.tsx (main window only).

import { useSyncExternalStore } from "react";
import { asHostError } from "./transport";

export type Notice = { id: number; text: string };

let current: Notice | null = null;
let nextId = 1;
const listeners = new Set<() => void>();

function emit() {
  listeners.forEach((fn) => fn());
}

/** Show `text` (a full sentence). The same sentence again keeps the notice that is showing. */
export function notice(text: string): void {
  const said = text.trim();
  if (!said || current?.text === said) return;
  current = { id: nextId++, text: said };
  emit();
}

/** For a `.catch`: the host's own sentence, after `lead` when given (`Not saved.`). */
export function noticeFailure(lead?: string): (e: unknown) => void {
  return (e) => notice(failureWords(asHostError(e).message, lead));
}

/** `Not saved. The host is not connected.` Both parts end with a full stop. */
export function failureWords(message: string, lead?: string): string {
  const stop = (s: string) => (/[.!?]$/.test(s) ? s : `${s}.`);
  const body = stop(message.trim() || "Something went wrong");
  return lead ? `${stop(lead.trim())} ${body}` : body;
}

export function dismissNotice(id?: number): void {
  if (!current || (id !== undefined && current.id !== id)) return;
  current = null;
  emit();
}

export function getNotice(): Notice | null {
  return current;
}

export function useNotice(): Notice | null {
  return useSyncExternalStore(
    (fn) => {
      listeners.add(fn);
      return () => {
        listeners.delete(fn);
      };
    },
    () => current,
    () => current,
  );
}
