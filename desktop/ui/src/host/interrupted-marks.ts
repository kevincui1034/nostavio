// The marks the deck's manifest, the dossier and Home's Needs you show after an update closed the
// tabs of applications waiting on the user (`settings/interrupted.logic.ts` `marksOf`), for the
// host the window shows; and the shell's keeper, which drops an application from the record once
// its mark has cleared (so it never comes back) and the whole record once it expires. The keeper
// writes only in an effect, never on render.

import { useEffect, useMemo, useSyncExternalStore } from "react";
import { MARK_MS, marksOf, type Mark } from "../settings/interrupted.logic";
import { hostKeyOf } from "../home/memory";
import { getInterrupted, putInterrupted, subscribeInterrupted } from "./interrupted";
import { useApps, useConn } from "./store";
import { nowMs, useNow } from "./time";
import { useUpdates } from "./updates";

const NONE: ReadonlyMap<string, Mark> = new Map();

/** The host the window shows (its marks), or null while connecting. */
function useShownHostKey(): string | null {
  const { conn, host, sandbox, demo } = useConn();
  return hostKeyOf(conn, host, { sandbox, demo });
}

function useRecord(hostKey: string | null) {
  return useSyncExternalStore(
    subscribeInterrupted,
    () => getInterrupted(hostKey),
    () => getInterrupted(hostKey),
  );
}

/** Every mark for the applications the window shows, by application id. */
export function useInterruptedMarks(): ReadonlyMap<string, Mark> {
  const hostKey = useShownHostKey();
  const record = useRecord(hostKey);
  const apps = useApps();
  const { view } = useUpdates();
  // The seven days run out while the window is open too (checked every ten minutes).
  const now = useNow(10 * 60_000, record !== null);
  const current = view?.current ?? null;
  return useMemo(() => {
    if (!record || apps.status !== "ready") return NONE;
    return marksOf(record, current, apps.value, now).marks;
  }, [record, apps, current, now]);
}

/** One application's mark, or null. */
export function useInterruptedMark(appId: string | null): Mark | null {
  const marks = useInterruptedMarks();
  return appId ? (marks.get(appId) ?? null) : null;
}

/** The shell's keeper: prune the shown host's record as its marks clear or expire. */
export function useKeepInterrupted(): void {
  const hostKey = useShownHostKey();
  const record = useRecord(hostKey);
  const apps = useApps();
  const { view } = useUpdates();
  const current = view?.current ?? null;
  const now = useNow(10 * 60_000, record !== null);
  useEffect(() => {
    if (!hostKey || !record) return;
    const list = apps.status === "ready" ? apps.value : [];
    // Without a list only the expiry can be judged (no application is treated as gone).
    const at = nowMs();
    const { keep } = apps.status === "ready" ? marksOf(record, current, list, at) : { keep: at - record.at > MARK_MS ? null : record };
    if (keep !== record) putInterrupted(hostKey, keep);
  }, [hostKey, record, apps, current, now]);
}
