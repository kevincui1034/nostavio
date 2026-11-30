// The takeover window tells the main window that `tab.takeover_start` refused an application
// for having no open tab (`NO TAB OPEN`), naming the needs that wanted the tab, so the need cards
// there offer `Open the page again` in place of a `Take over tab` that cannot work
// (`deck/needs/reopen.logic.ts`). One `BroadcastChannel` between the windows of this page's
// origin (the takeover window is its own window in the shell, a new tab in the browser demo);
// where it is missing or throws, only this window knows (the card notes its own refusals too).
// Kept for the page's life: an entry only matters while that need is still open.

import { useSyncExternalStore } from "react";
import { NO_TAB_CHANNEL, parseNoTab } from "../deck/needs/reopen.logic";

const refused = new Map<string, readonly string[]>();
const listeners = new Set<() => void>();
const NONE: readonly string[] = [];
let channel: BroadcastChannel | null | undefined;

function note(appId: string, needIds: readonly string[]): void {
  const before = refused.get(appId) ?? NONE;
  const next = [...new Set([...before, ...needIds])];
  if (next.length === before.length) return;
  refused.set(appId, next);
  listeners.forEach((fn) => fn());
}

function open(): BroadcastChannel | null {
  if (channel !== undefined) return channel;
  try {
    channel = typeof BroadcastChannel === "undefined" ? null : new BroadcastChannel(NO_TAB_CHANNEL);
    channel?.addEventListener("message", (e: MessageEvent) => {
      const m = parseNoTab(e.data);
      if (m) note(m.appId, m.needIds);
    });
  } catch {
    channel = null;
  }
  return channel;
}

/** The takeover was refused for having no open tab: these needs wanted it. Told to every window. */
export function noteNoTab(appId: string, needIds: readonly string[]): void {
  note(appId, needIds);
  try {
    open()?.postMessage({ kind: "noTab", appId, needIds: [...needIds] });
  } catch {
    // Only this window knows.
  }
}

/** The needs of this application whose takeover was refused for having no open tab. */
export function useNoTab(appId: string): readonly string[] {
  return useSyncExternalStore(
    (fn) => {
      open();
      listeners.add(fn);
      return () => {
        listeners.delete(fn);
      };
    },
    () => refused.get(appId) ?? NONE,
    () => refused.get(appId) ?? NONE,
  );
}
