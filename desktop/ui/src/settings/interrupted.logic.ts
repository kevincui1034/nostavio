// Applications an update interrupts, pure. Installing an update closes the window and this
// PC's host, and with them the browser tabs of the applications waiting on the user: the deck's
// `NEEDS YOU` (`host/adapter.ts` `deckStatus`, the rule Home's count uses) without the ones not
// confirmed, whose tab was already closed when they became not confirmed (nv-core
// `enter_uncertain` releases it), so an update closes nothing of theirs. The shell's
// `waiting_in` (nv-shell updates.rs) is the same rule; both are tested on the demo data. They do
// not block the install (running ones do: `updates.logic.ts` `runningHere`); the page warns and
// names them (`waitingSentence`, `waitingNames`) and, when the user goes ahead, records them for
// this PC's host in this browser's storage (`nostavio.interrupted.<host>`, the host keys of
// Home's memory, `home/memory.ts` `hostKeyOf`) with the version being installed and the time.
// After the restart, each one carries a mark (`INTERRUPTED BY THE UPDATE` and one line saying
// what happens next) until it is back where it was, sent, stopped or retried, or seven days
// have passed. Tested in interrupted.logic.test.ts.
//
// What the host does with them after a restart (read in nv-host and nv-core):
// - `RunLoop::recover` (services/runloop.rs) resumes only working and submitting applications
//   (`Store::in_flight`) and open submit intents. An application that needs you, is ready to send
//   or is not confirmed is left exactly as stored, its needs open; its tab is gone and nothing
//   fills it by itself ("Nothing retries by itself").
// - Answering a question or a consent, `Continue` on a budget, approving a résumé version or
//   `Done` on a step returns it to the form (nv-core flow.rs "return"): `FillForm` opens the
//   application form again (`RunLoop::ensure_tab`) and fills it by code.
// - `Approve and submit` on a single-page form: `allow_submit` (run/submit.rs) finds no tab and
//   fills the form again by code (`refill`, log `Filled the form again after a restart.`); if
//   it does not fill exactly as approved, nothing is sent and it becomes not confirmed
//   (`The form could not be filled again as approved; nothing was sent. Settle it as not
//   submitted, then retry.`). On a multi-step site (`wizard_allow_submit`) it opens the site
//   again and sends only if the site is back on its final step with the same review.
// - A sign-in, a CAPTCHA or a dialog on the page is done in the tab (`Take over tab`), and the
//   takeover refuses an application with no tab (`this application has no open tab to take
//   over`). But `apps.answer` takes any value for these kinds (nv-host queue.rs `answer`, nv-core
//   flow.rs `need_answered`): the need clears and the application returns to the form, which
//   opens the page again and raises the sign-in again with a live tab. `Open the page again`
//   sends that answer (`deck/needs/reopen.logic.ts`).
// - Not confirmed: not in the warning and never marked (see above).

import { deckStatus } from "../host/adapter";
import type { AppStatus, Application, NeedKind } from "../host/gen";
import type { ConnView, HostView } from "../host/transport";
import { hostKeyOf } from "../home/memory";

/* ------------------------------------------------------------------ */
/* Waiting                                                             */
/* ------------------------------------------------------------------ */

/** What the page needs of an application to tell whether it waits and to name it. */
export type WaitingSource = Pick<Application, "id" | "company" | "role" | "status" | "needs">;

/** An application waiting on the user, as the warning names it and the record keeps it. */
export type WaitingApp = { id: string; company: string; role: string; status: AppStatus; needs: NeedKind[] };

/**
 * Waiting in the update's sense: the deck's `NEEDS YOU` (the rule of the deck's count and Home's)
 * without the not confirmed (their tab is already closed). The deck's count does not change.
 */
export function isWaiting(app: Pick<Application, "status" | "needs">): boolean {
  return app.status !== "uncertain" && deckStatus(app).status === "needs-you";
}

/**
 * Applications waiting on THIS PC's host, from what the page holds: the list when the window
 * shows this PC. On a paired PC's view the list is that PC's, so the page knows none here and
 * the shell names them when it refuses the install (`fromRefusal`).
 */
export function waitingHere(apps: readonly WaitingSource[] | null, host: HostView): WaitingApp[] {
  if (host.kind !== "local" || !apps) return [];
  return apps.filter(isWaiting).map((a) => ({ id: a.id, company: a.company, role: a.role, status: a.status, needs: a.needs.map((n) => n.kind) }));
}

const STATUSES: readonly AppStatus[] = ["queued", "working", "needsYou", "readyToSubmit", "submitting", "submitted", "uncertain", "stopped"];
const NEED_KINDS: readonly NeedKind[] = ["question", "approveVersion", "approveSubmit", "captcha", "signIn", "systemDialog", "budget", "consent", "submitYourself", "stepHelp"];

const isStr = (v: unknown): v is string => typeof v === "string";
const isStatus = (v: unknown): v is AppStatus => isStr(v) && (STATUSES as readonly string[]).includes(v);
const isNeedKind = (v: unknown): v is NeedKind => isStr(v) && (NEED_KINDS as readonly string[]).includes(v);

/** One waiting application read back (from storage or the shell), checked field by field. */
function parseWaiting(raw: unknown): WaitingApp | null {
  if (!raw || typeof raw !== "object") return null;
  const a = raw as Record<string, unknown>;
  if (!isStr(a.id) || a.id === "" || !isStatus(a.status)) return null;
  const needs = Array.isArray(a.needs) ? a.needs.filter(isNeedKind) : [];
  return { id: a.id, company: isStr(a.company) ? a.company : "", role: isStr(a.role) ? a.role : "", status: a.status, needs };
}

/**
 * The applications the shell named when it refused to install for waiting applications
 * (nv-shell `install_refusal`: `data.waiting`), or null when the refusal was for something else.
 */
export function fromRefusal(data: unknown): WaitingApp[] | null {
  if (!data || typeof data !== "object" || Array.isArray(data)) return null;
  const list = (data as Record<string, unknown>).waiting;
  if (!Array.isArray(list)) return null;
  const apps = list.map(parseWaiting).filter((a): a is WaitingApp => a !== null);
  return apps.length > 0 ? apps : null;
}

/* ------------------------------------------------------------------ */
/* The warning                                                         */
/* ------------------------------------------------------------------ */

/** `3 applications are waiting on you. Updating closes their browser tabs. ...` (the shell says the same). */
export function waitingSentence(n: number): string {
  return n === 1
    ? "1 application is waiting on you. Updating closes its browser tab. Nostavio fills its form again when you continue with it."
    : `${n} applications are waiting on you. Updating closes their browser tabs. Nostavio fills each form again when you continue with it.`;
}

/** How many the warning names before `and 2 more`. */
export const NAMES_SHOWN = 3;

/** `Fernway · Senior Platform Engineer` (the company alone without a role). */
export function nameOf(app: Pick<WaitingApp, "company" | "role">): string {
  const company = app.company.trim() || "An application";
  return app.role.trim() ? `${company} · ${app.role.trim()}` : company;
}

/** At most three names, then `and 2 more`. */
export function waitingNames(apps: readonly Pick<WaitingApp, "company" | "role">[]): { names: string[]; more: string | null } {
  const names = apps.slice(0, NAMES_SHOWN).map(nameOf);
  const rest = apps.length - names.length;
  return { names, more: rest > 0 ? `and ${rest} more` : null };
}

export type WarningWords = { sentence: string; names: string[]; more: string | null };

/** The warning for these applications, or null when none waits (no extra step). */
export function warningWords(apps: readonly WaitingApp[]): WarningWords | null {
  if (apps.length === 0) return null;
  return { sentence: waitingSentence(apps.length), ...waitingNames(apps) };
}

/** Which applications `Update anyway` covered, for which version. */
export type Acked = { version: string; ids: readonly string[] };

/**
 * Whether pressing `Download and install`, `Update` or `Restart to update` shows the warning
 * first: something waits that `Update anyway` has not covered for this version (so it comes
 * again at `Restart to update` when applications started waiting since).
 */
export function needsWarning(waiting: readonly Pick<WaitingApp, "id">[], acked: Acked | null, version: string): boolean {
  if (waiting.length === 0) return false;
  if (!acked || acked.version !== version) return true;
  return waiting.some((w) => !acked.ids.includes(w.id));
}

/* ------------------------------------------------------------------ */
/* The record (this browser's storage, per host)                       */
/* ------------------------------------------------------------------ */

export const INTERRUPTED_PREFIX = "nostavio.interrupted.";

/** A mark lasts at most this long. */
export const MARK_MS = 7 * 24 * 60 * 60 * 1000;

/** What is kept of one application: its id and how it was waiting. */
export type InterruptedApp = { id: string; status: AppStatus; needs: NeedKind[] };

/** The applications waiting when the installer was started, the version it installs, and when. */
export type Interrupted = { version: string; at: number; apps: InterruptedApp[] };

export type InterruptedStorage = () => Pick<Storage, "getItem" | "setItem" | "removeItem"> | null | undefined;

export const interruptedKey = (hostKey: string) => `${INTERRUPTED_PREFIX}${hostKey}`;

/** The record of these applications (null when none waits: nothing to keep). */
export function interruptedOf(apps: readonly WaitingApp[], version: string, at: number): Interrupted | null {
  if (apps.length === 0) return null;
  return { version, at, apps: apps.map((a) => ({ id: a.id, status: a.status, needs: [...a.needs] })) };
}

/** The record read from its stored text (anything unreadable: none). */
export function parseInterrupted(text: string | null | undefined): Interrupted | null {
  if (!text) return null;
  try {
    const raw = JSON.parse(text) as unknown;
    if (!raw || typeof raw !== "object") return null;
    const r = raw as Record<string, unknown>;
    if (!isStr(r.version) || r.version === "" || typeof r.at !== "number" || !Number.isFinite(r.at) || !Array.isArray(r.apps)) return null;
    const apps = r.apps
      .map(parseWaiting)
      .filter((a): a is WaitingApp => a !== null)
      .map((a) => ({ id: a.id, status: a.status, needs: a.needs }));
    return apps.length > 0 ? { version: r.version, at: r.at, apps } : null;
  } catch {
    return null;
  }
}

/** One host's record; none when storage is missing or throws. */
export function readInterrupted(storage: InterruptedStorage, hostKey: string): Interrupted | null {
  try {
    return parseInterrupted(storage()?.getItem(interruptedKey(hostKey)));
  } catch {
    return null;
  }
}

/** Keep (or, with null, remove) one host's record; `false`: not kept (storage missing or throwing). */
export function writeInterrupted(storage: InterruptedStorage, hostKey: string, record: Interrupted | null): boolean {
  try {
    const s = storage();
    if (!s) return false;
    if (record) s.setItem(interruptedKey(hostKey), JSON.stringify(record));
    else s.removeItem(interruptedKey(hostKey));
    return true;
  } catch {
    return false;
  }
}

/**
 * The key of THIS PC's host (the one an install interrupts), whatever PC the window shows: the
 * same keys as Home's memory (`local`, `local:sandbox`, `local:demo`); null while connecting.
 */
export function localHostKey(conn: ConnView, host: HostView, flags: { sandbox: boolean; demo: boolean }): string | null {
  return hostKeyOf(conn, { kind: "local" }, { sandbox: host.kind === "local" && flags.sandbox, demo: flags.demo });
}

/* ------------------------------------------------------------------ */
/* The marks after the restart                                         */
/* ------------------------------------------------------------------ */

export const MARK_TAG = "INTERRUPTED BY THE UPDATE";

/** Each mark's one line (what happens next), true to what the host does (see the top). */
export const MARK_LINE = {
  filling: "Its form is being filled again.",
  answer: "Its form will be filled again when you answer.",
  proceed: "Its form will be filled again when you continue.",
  version: "Its form will be filled when you approve the résumé.",
  step: "Press Done and its form will be filled again.",
  send: "Its form will be filled again when you approve it. If it does not fill the same way, nothing is sent.",
  batch: "Its form will be filled again before it is sent. If it does not fill the same way, nothing is sent.",
  wizard: "When you approve it, Nostavio opens the site again and sends nothing unless the site is back on its last step.",
  reopen: "Its tab closed with the update. Open the page again to carry on.",
} as const;

/** `reopen`: a step done in the tab (sign-in, CAPTCHA, a page dialog); its card offers `Open the page again`. */
export type MarkPhase = "filling" | "waiting" | "reopen";

export type Mark = { phase: MarkPhase; line: string };

/** What a mark is decided from: the live application. */
export type MarkSource = Pick<Application, "status" | "needs" | "wizard" | "grantId">;

/** Steps done in the tab: with the tab gone, the page is opened again first (`reopen.logic.ts`). */
const TAB_ONLY: readonly NeedKind[] = ["signIn", "captcha", "systemDialog"];

/** The order Home lists needs in (`needs.logic.ts` NEED_ORDER), for the one the line speaks of. */
const NEED_RANK: Record<NeedKind, number> = {
  approveSubmit: 0,
  submitYourself: 0,
  question: 1,
  consent: 1,
  signIn: 3,
  captcha: 3,
  stepHelp: 3,
  systemDialog: 3,
  approveVersion: 4,
  budget: 5,
};

/**
 * The mark of one application interrupted at `at` (window clock, ms), from its live state; null
 * once it is back where it was or dealt with:
 * - sent, stopped, or queued again (retried): dealt with;
 * - not confirmed: the user approved it and the host's check is showing (its log says why);
 * - sending with "submit it yourself": never interrupted (sending blocks the install);
 * - waiting on a need raised after the interruption: it ran again and waits again.
 * Otherwise working or sending again: `Its form is being filled again.`; still waiting on the
 * needs it had: the line for its most urgent one (a step done in the tab comes first: nothing
 * else moves until the page is open again).
 */
export function markFor(app: MarkSource, at: number): Mark | null {
  switch (app.status) {
    case "submitted":
    case "stopped":
    case "queued":
    case "uncertain":
      return null;
    case "working":
      return { phase: "filling", line: MARK_LINE.filling };
    case "submitting":
      if (app.needs.some((n) => n.kind === "submitYourself")) return null;
      return { phase: "filling", line: MARK_LINE.filling };
    case "needsYou":
    case "readyToSubmit":
      break;
  }
  if (app.needs.some((n) => Date.parse(n.created) > at)) return null;
  if (app.needs.some((n) => TAB_ONLY.includes(n.kind))) return { phase: "reopen", line: MARK_LINE.reopen };
  const top = [...app.needs].sort((a, b) => NEED_RANK[a.kind] - NEED_RANK[b.kind])[0];
  switch (top?.kind) {
    case "approveSubmit":
      if (app.wizard) return { phase: "waiting", line: MARK_LINE.wizard };
      return { phase: "waiting", line: app.grantId ? MARK_LINE.batch : MARK_LINE.send };
    case "question":
    case "consent":
      return { phase: "waiting", line: MARK_LINE.answer };
    case "approveVersion":
      return { phase: "waiting", line: MARK_LINE.version };
    case "stepHelp":
      return { phase: "waiting", line: MARK_LINE.step };
    default:
      return { phase: "waiting", line: MARK_LINE.proceed };
  }
}

export type MarksResult = {
  /** The marks to show, by application id. */
  marks: ReadonlyMap<string, Mark>;
  /** The record to keep: the same object when nothing changed, null to remove it. */
  keep: Interrupted | null;
};

const NO_MARKS: ReadonlyMap<string, Mark> = new Map();

/**
 * The marks of one host's record against its live applications, after the restart: only when
 * this window now runs the version the record was made for (the update went through), and for
 * seven days at most. An application whose mark has cleared leaves the record for good (it
 * never comes back); one not in the list (not loaded yet, another host's list still showing,
 * deleted) stays without a mark until the seven days are over.
 */
export function marksOf(record: Interrupted | null, current: string | null, apps: readonly (MarkSource & { id: string })[], now: number): MarksResult {
  if (!record) return { marks: NO_MARKS, keep: null };
  if (now - record.at > MARK_MS) return { marks: NO_MARKS, keep: null };
  if (!current || current !== record.version) return { marks: NO_MARKS, keep: record };
  const byId = new Map(apps.map((a) => [a.id, a] as const));
  const marks = new Map<string, Mark>();
  const left: InterruptedApp[] = [];
  for (const entry of record.apps) {
    const app = byId.get(entry.id);
    if (!app) {
      left.push(entry);
      continue;
    }
    const mark = markFor(app, record.at);
    if (mark) {
      marks.set(entry.id, mark);
      left.push(entry);
    }
  }
  const keep = left.length === record.apps.length ? record : left.length > 0 ? { ...record, apps: left } : null;
  return { marks, keep };
}
