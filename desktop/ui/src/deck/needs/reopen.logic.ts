// `Open the page again`, pure: a sign-in, a CAPTCHA or a page dialog is done in the
// application's tab (`Take over tab`). When the tab is gone (an update closed it, or
// `tab.takeover_start` refused with `this application has no open tab to take over`), taking
// over cannot work. The host takes `apps.answer` for these kinds with any value (nv-host
// queue.rs `answer` passes it through `well_known` unchanged; nv-core flow.rs `need_answered`
// clears the need and `return_after_need` goes back to the form, whose `FillForm` opens the
// page again with `RunLoop::ensure_tab` and raises the sign-in or CAPTCHA again with a live
// tab). The values are the ones the host's own tests send: `done` for a sign-in
// (nv-host tests/wizard_flows.rs) and a CAPTCHA (nv-core tests/flow_machine.rs), `Cancel` for a
// page dialog (nv-host tests/core_events.rs: the gone page's dialog is dismissed, never
// confirmed). Tested in reopen.logic.test.ts.

import type { Need, NeedKind } from "../../host/gen";
import { asHostError } from "../../host/transport";

export const REOPEN_LABEL = "Open the page again";

type TabStep = "signIn" | "captcha" | "systemDialog";

/** The answer each tab step takes to open the page again. */
export const REOPEN_VALUE: Record<TabStep, string> = { signIn: "done", captcha: "done", systemDialog: "Cancel" };

/** A step done in the tab (the ones `Open the page again` is for). */
export function isTabStep(kind: NeedKind): kind is TabStep {
  return kind === "signIn" || kind === "captcha" || kind === "systemDialog";
}

/** The answer that opens the page again for this need, or null for any other kind. */
export function reopenValue(kind: NeedKind): string | null {
  return isTabStep(kind) ? REOPEN_VALUE[kind] : null;
}

/**
 * Whether a need's card offers `Open the page again` (in place of `Take over tab`): a step done
 * in the tab, on an application an update interrupted (it carries the mark), or one whose
 * takeover was just refused for having no open tab (that need's id is in `noTab`).
 */
export function offersReopen(need: Pick<Need, "id" | "kind">, ctx: { interrupted: boolean; noTab: readonly string[] }): boolean {
  if (!isTabStep(need.kind)) return false;
  return ctx.interrupted || ctx.noTab.includes(need.id);
}

/** The open needs `Open the page again` answers from the takeover window (every tab step). */
export function reopenNeeds(needs: readonly Pick<Need, "id" | "kind">[]): { id: string; value: string }[] {
  return needs.filter((n) => isTabStep(n.kind)).map((n) => ({ id: n.id, value: REOPEN_VALUE[n.kind as TabStep] }));
}

/** `tab.takeover_start` refused because the application has no open tab. */
export function isNoTabRefusal(e: unknown): boolean {
  const err = asHostError(e);
  return err.code === "conflict" && /no open tab/i.test(err.message);
}

/* ------------------------------------------------------------------ */
/* The takeover window tells the main window (no-tab.ts)               */
/* ------------------------------------------------------------------ */

export const NO_TAB_CHANNEL = "nostavio.takeover";

export type NoTabMessage = { kind: "noTab"; appId: string; needIds: string[] };

/** A message on the channel, checked field by field (anything else: null). */
export function parseNoTab(raw: unknown): NoTabMessage | null {
  if (!raw || typeof raw !== "object") return null;
  const m = raw as Record<string, unknown>;
  if (m.kind !== "noTab" || typeof m.appId !== "string" || m.appId === "" || !Array.isArray(m.needIds)) return null;
  return { kind: "noTab", appId: m.appId, needIds: m.needIds.filter((x): x is string => typeof x === "string" && x !== "") };
}
