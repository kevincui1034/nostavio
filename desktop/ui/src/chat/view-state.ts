// The chat view's own state (round 5 addendum §9.1.5): the text size (three steps, remembered in
// `Settings.chat.textSize`, in this browser's storage when the host's settings cannot hold it)
// and the rail collapsed to a strip (remembered for the life of the window; `[` toggles; a
// narrow window starts collapsed while a chat is open). The rules are pure and tested in
// view-state.test.ts; the hooks hold the values.

import { useSyncExternalStore } from "react";
import type { ChatSettings, TextSize } from "../host/gen";

export const TEXT_SIZES: readonly TextSize[] = ["s", "m", "l"];

export const TEXT_SIZE_NAME: Record<TextSize, string> = { s: "Small text", m: "Medium text", l: "Large text" };

/** Where the text size is kept when the host's settings cannot hold it. */
export const TEXT_SIZE_KEY = "nostavio.chat.textSize";

function isSize(v: unknown): v is TextSize {
  return v === "s" || v === "m" || v === "l";
}

/** The size in force: the host's setting, else the one this browser kept, else medium. */
export function textSizeOf(chat: Pick<ChatSettings, "textSize"> | null | undefined, stored: string | null): TextSize {
  if (chat && isSize(chat.textSize)) return chat.textSize;
  return isSize(stored) ? stored : "m";
}

/** One step larger or smaller (clamped). */
export function stepSize(size: TextSize, by: 1 | -1): TextSize {
  const i = TEXT_SIZES.indexOf(size) + by;
  return TEXT_SIZES[Math.max(0, Math.min(TEXT_SIZES.length - 1, i))];
}

export function readStoredSize(): string | null {
  try {
    return window.localStorage.getItem(TEXT_SIZE_KEY);
  } catch {
    return null;
  }
}

export function storeSize(size: TextSize): void {
  try {
    window.localStorage.setItem(TEXT_SIZE_KEY, size);
  } catch {
    // Private window or storage blocked: the size lasts for this page only.
  }
  sizeLocal = size;
  emit();
}

/** Below this window width the rail starts collapsed while a chat is open. */
export const NARROW_PX = 1200;

/** The rail is a strip: the user's choice (this window's life), else narrow with a chat open. */
export function railCollapsed(choice: boolean | null, chatOpen: boolean, width: number): boolean {
  if (choice !== null) return choice;
  return chatOpen && width < NARROW_PX;
}

/* ------------------------------------------------------------------ */
/* Hooks                                                              */
/* ------------------------------------------------------------------ */

let railChoice: boolean | null = null;
let sizeLocal: string | null = null;
let sizeRead = false;
const listeners = new Set<() => void>();

function emit() {
  listeners.forEach((fn) => fn());
}

function subscribe(fn: () => void) {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}

/** The rail's remembered choice (null: not chosen yet this window). */
export function useRailChoice(): boolean | null {
  return useSyncExternalStore(subscribe, () => railChoice, () => railChoice);
}

export function setRailChoice(collapsed: boolean): void {
  railChoice = collapsed;
  emit();
}

/** The size this browser kept (read once). */
export function useStoredSize(): string | null {
  return useSyncExternalStore(subscribe, sizeSnapshot, sizeSnapshot);
}

function sizeSnapshot(): string | null {
  if (!sizeRead) {
    sizeRead = true;
    sizeLocal = readStoredSize();
  }
  return sizeLocal;
}

/** The window's width, as it changes. */
export function useWindowWidth(): number {
  return useSyncExternalStore(
    (fn) => {
      window.addEventListener("resize", fn);
      return () => window.removeEventListener("resize", fn);
    },
    () => window.innerWidth,
    () => 1440,
  );
}

/* ------------------------------------------------------------------ */
/* After a switch: the one-time note under the composer               */
/* ------------------------------------------------------------------ */

const fresh = new Set<string>();

/** The chat just continued on another agent: say once that it starts fresh. */
export function markFresh(chatId: string): void {
  fresh.add(chatId);
  emit();
}

/** Said: the next message was sent. */
export function clearFresh(chatId: string): void {
  if (fresh.delete(chatId)) emit();
}

export function useFresh(chatId: string): boolean {
  return useSyncExternalStore(subscribe, () => fresh.has(chatId), () => fresh.has(chatId));
}
