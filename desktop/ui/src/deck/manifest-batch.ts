// Batch approval: who may be ticked, what is sent. Pure; unit-tested in manifest-batch.test.ts.
// Owned by area 1 (Deck live).
//
// Offered only when submission is Batch and two or more applications are ready to submit.
// Only ticked applications that are still ready are ever sent; an unticked one never is.

import type { SubmissionMode } from "../host/gen";
import type { DeckApp } from "./model";

/** Ids of the applications ready to submit, in list order (empty when batch is not on offer). */
export function batchReady(apps: Pick<DeckApp, "id" | "hostStatus">[], submission: SubmissionMode | null): string[] {
  if (submission !== "batch") return [];
  const ready = apps.filter((a) => a.hostStatus === "readyToSubmit").map((a) => a.id);
  return ready.length >= 2 ? ready : [];
}

/** Tick or untick one application. */
export function toggleTick(ticked: readonly string[], id: string): string[] {
  return ticked.includes(id) ? ticked.filter((t) => t !== id) : [...ticked, id];
}

/** What would be sent: the ticked ids still ready, in list order. */
export function batchIds(ticked: readonly string[], ready: readonly string[]): string[] {
  return ready.filter((id) => ticked.includes(id));
}

type Grant = { id: string };

/**
 * Names a batch over exactly `ids`, then approves it. Rejects before calling the host when the
 * name or the selection is empty.
 */
export async function approveAsBatch(
  name: string,
  ids: readonly string[],
  host: {
    create: (name: string, ids: string[]) => Promise<Grant>;
    approve: (grantId: string) => Promise<unknown>;
    /** Withdraws a batch that was named but could not be approved (best effort). */
    revoke?: (grantId: string) => Promise<unknown>;
  },
): Promise<void> {
  const clean = name.trim();
  if (!clean) throw new Error("NAME THE BATCH");
  if (ids.length === 0) throw new Error("NOTHING SELECTED");
  const grant = await host.create(clean, [...ids]);
  try {
    await host.approve(grant.id);
  } catch (e) {
    await host.revoke?.(grant.id).catch(() => undefined);
    throw e;
  }
}
