// The browser demo's updates (and `nostavio --demo` without `--update live`): no network, no
// check by itself. Flag `update` puts the block in one state for screenshots; the buttons then
// play on believably (a download that fills in about 3 s, an install that "comes back" on the
// new version). Installing is refused while the demo's applications run, as the shell refuses
// it (the default demo has two: Northcove working, one submitting), and, as the shell does,
// while applications wait on the user unless `Update anyway` was pressed (the refusal names
// them in `data.waiting`). `update=waiting` / `waitingready` take the two running ones off so
// the warning can be seen; `update=interrupted` is the window come back on 0.3.2 after an
// update that closed the waiting applications' tabs (the marks).

import { flag } from "./boot";
import type { DemoFixture, Need } from "./gen";
import type { Handlers, MockCtx } from "./mock-types";
import { isTabStep } from "../deck/needs/reopen.logic";
import { getState } from "./store";
import { nowMs, toIso } from "./time";
import { HostError } from "./transport";
import type { UpdateDriver } from "./updates";
import { runningHere, runningSentence, type Offer, type UpdatePhase, type UpdateView } from "../settings/updates.logic";
import { interruptedKey, interruptedOf, waitingHere, waitingSentence } from "../settings/interrupted.logic";

export const UPDATE_FLAGS: Record<string, string> = {
  update:
    "available (0.3.2 offered, with notes; the bottom-right card) · downloading (frozen at 42%) · ready (downloaded: Restart to update; blocked while the demo's applications run, as in the default demo) · blocked (the same as ready: the default demo has 2 running) · failed (the download failed its signature check: Try again) · dismissed (available, the card already closed this session: only the chip and the dot) · none (No update information yet) · notInstalled (Updates are for the installed app) · waiting (available, nothing running, five applications waiting on you (Pinecrest, not confirmed, is not one): Update or Download and install shows the warning) · waitingready (the same, downloaded: Restart to update shows it) · interrupted (back on 0.3.2 after an update that closed the waiting applications' tabs: their marks; their takeover is refused for having no tab until Open the page again) · live (in the window only: the shell's real updater, even with --demo). The card shows in the demo only with available, downloading, ready, blocked, failed, waiting, waitingready (and live)",
};

/** `update=waiting`, `waitingready`: the demo's two running applications are made to wait or queue. */
const WAITING_FLAGS = ["waiting", "waitingready"];

/** `update=interrupted`: the update went through this long ago. */
const INTERRUPTED_AGO_MS = 2 * 60_000;

/** Applications with no open tab (their tab closed with the update, or `takeover=notab`). */
const tabless = new Set<string>();

const NO_TAB = "this application has no open tab to take over";

/**
 * As the host, for an application with no open tab: `tab.takeover_start` refuses
 * (`this application has no open tab to take over`), and answering its sign-in, CAPTCHA or page
 * dialog (`Open the page again`) clears the need and returns it to the form (working); a
 * sign-in or CAPTCHA is asked again 2.5 s later, now with a live tab (takeover works). Wraps the
 * table's own `apps.answer` and `tab.takeover_start` (`mock.ts` assigns these over them).
 */
export function handlers(ctx: MockCtx, base: Handlers): Partial<Handlers> {
  if (ctx.flag("takeover") === "notab") for (const a of ctx.db.apps) tabless.add(a.id);
  return {
    "tab.takeover_start": async (params) => {
      if (tabless.has(params.applicationId)) throw new HostError("conflict", NO_TAB);
      if (ctx.flag("takeover") !== "notab") return base["tab.takeover_start"](params);
      // `takeover=notab` after the page was opened again: control is taken as usual.
      const app = ctx.db.apps.find((a) => a.id === params.applicationId);
      if (app) app.takenOver = true;
      return { applicationId: params.applicationId, width: 1280, height: 800 };
    },
    "apps.answer": async (params) => {
      const app = ctx.db.apps.find((a) => a.id === params.applicationId);
      const need = app?.needs.find((n) => n.id === params.needId);
      const reopening = app !== undefined && need !== undefined && isTabStep(need.kind) && tabless.has(app.id);
      const out = await base["apps.answer"](params);
      if (reopening && app && need) {
        tabless.delete(app.id);
        if (need.kind !== "systemDialog") {
          window.setTimeout(() => {
            if (app.status !== "working") return;
            app.needs = [...app.needs, { ...need, id: ctx.newId("need"), created: ctx.nowIso() }];
            app.status = "needsYou";
            app.updated = ctx.nowIso();
            ctx.emit({ type: "app.updated", data: structuredClone(app) });
          }, 2500);
        }
      }
      return out;
    },
  };
}

/**
 * Shape the demo for the `update` flag (after the other flags, so `needs=sign-in` and the like
 * show in the marks): `waiting` and `waitingready` stop the two running applications (Northcove
 * waits its turn, Loomstack waits to be sent), so nothing blocks and five wait; `interrupted`
 * writes the record an update would have left for this PC's demo host (`local:demo`): every
 * application waiting at that moment, two minutes ago. Glasswing has since been approved and
 * waits on a new résumé version (its mark has cleared); Pinecrest, not confirmed, is not in the
 * record (its tab was already closed). Their tabs are gone until the page is opened again.
 */
export function applyUpdateFlags(db: DemoFixture, start: number): void {
  const mode = flag("update") ?? "";
  if (WAITING_FLAGS.includes(mode)) {
    for (const a of db.apps) {
      if (a.id === "app-northcove") {
        a.status = "queued";
        a.queuePosition = 1;
      } else if (a.id === "app-loomstack") {
        a.status = "readyToSubmit";
        const ready: Need = { id: "need-ready-loomstack", kind: "approveSubmit", prompt: `Submit to ${a.company}?`, fieldLabel: null, options: [], created: a.updated, versionId: null, required: false };
        a.needs = [ready];
      }
    }
    db.status.queue = { ...db.status.queue, active: null };
  }
  if (mode !== "interrupted") return;
  const at = start - INTERRUPTED_AGO_MS;
  const waiting = waitingHere(db.apps, { kind: "local" });
  const record = interruptedOf(waiting, OFFERED, at);
  // Their tabs closed with the update: no takeover until the page is opened again.
  for (const w of waiting) tabless.add(w.id);
  // They were waiting at that moment, so their needs were raised before it (the `needs=` flag
  // dates its needs a minute or so before the demo's start).
  for (const a of db.apps) {
    if (!waiting.some((w) => w.id === a.id)) continue;
    for (const n of a.needs) if (Date.parse(n.created) >= at) n.created = toIso(at - 60_000);
  }
  const glasswing = db.apps.find((a) => a.id === "app-glasswing");
  // Approved since and back on a version to approve: raised after the update, so no mark.
  for (const n of glasswing?.needs ?? []) n.created = toIso(start - 30_000);
  try {
    if (record) window.localStorage.setItem(interruptedKey("local:demo"), JSON.stringify(record));
  } catch {
    // The demo's storage is blocked: no marks, as it would be for real.
  }
}

const OFFERED = "0.3.2";
const SIZE = 18_400_000;

export const MOCK_NOTES = [
  "Applications pick up where they stopped after the PC restarts.",
  "The Jobs page opens faster on large catalogs.",
  "Fixes a sign-in step on some company sites that ask for the email first.",
  "",
  "All the changes: https://nostavio.example/releases/0.3.2.",
].join("\n");

const offer: Offer = { version: OFFERED, notes: MOCK_NOTES, date: "2026-11-24T10:00:00Z" };

function currentVersion(): string {
  const s = getState().status;
  return s.status === "ready" ? s.value.hostVersion : "0.1.0";
}

/** The state the flag asks for (the default: up to date, checked two minutes ago). */
function flagged(): UpdatePhase {
  switch (flag("update")) {
    case "available":
    case "dismissed":
    case "waiting":
      return { state: "available", offer };
    case "downloading":
      return { state: "downloading", offer, received: Math.round(SIZE * 0.42), total: SIZE };
    case "ready":
    case "blocked":
    case "waitingready":
      return { state: "ready", offer };
    case "failed":
      return { state: "failed", sentence: "The download did not pass the signature check, so nothing was installed.", retry: "download", offer };
    case "none":
      return { state: "noInfo" };
    case "notInstalled":
      return { state: "notInstalled" };
    default:
      return { state: "upToDate" };
  }
}

/** The demo's applications waiting on the user (this PC's: the mock has one list). */
function waitingIds(): string[] {
  const s = getState();
  return waitingHere(s.apps.status === "ready" ? s.apps.value : null, { kind: "local" }).map((a) => a.id);
}

export function mockUpdates(): UpdateDriver {
  const listeners = new Set<(v: UpdateView) => void>();
  // `update=interrupted`: the window came back on the new version.
  let current: string | null = flag("update") === "interrupted" ? OFFERED : null;
  let checkedAt: number | null = nowMs() - 2 * 60_000;
  let phase: UpdatePhase = flagged();
  let timer: number | undefined;
  const view = (): UpdateView => ({ current: current ?? currentVersion(), checkedAt, ...phase });
  const emit = (next: UpdatePhase) => {
    phase = next;
    const v = view();
    listeners.forEach((fn) => fn(v));
    return v;
  };
  const later = (ms: number) => new Promise<void>((r) => window.setTimeout(r, ms));

  /** As the shell: running applications refuse; waiting ones refuse unless acknowledged (`true`: all; a list: those). */
  async function install(acknowledged: boolean | readonly string[] = false): Promise<UpdateView> {
    if (phase.state !== "ready") throw new HostError("conflict", "The update is not downloaded yet.");
    const s = getState();
    const running = runningHere(s.apps.status === "ready" ? s.apps.value : null, s.host);
    if (running > 0) throw new HostError("conflict", runningSentence(running));
    const waiting = waitingHere(s.apps.status === "ready" ? s.apps.value : null, { kind: "local" });
    const covered = (id: string) => acknowledged === true || (Array.isArray(acknowledged) && acknowledged.includes(id));
    if (!waiting.every((w) => covered(w.id))) {
      throw new HostError("conflict", waitingSentence(waiting.length), { waiting: waiting.map((w) => ({ ...w, needs: [...w.needs] })) });
    }
    const v = emit({ state: "installing", offer: phase.offer });
    void later(1800).then(() => {
      current = OFFERED;
      checkedAt = nowMs();
      emit({ state: "upToDate" });
    });
    return v;
  }

  return {
    timed: false,
    state: async () => view(),
    async check() {
      if (phase.state === "notInstalled" || phase.state === "checking") return view();
      emit({ state: "checking" });
      await later(1200);
      const next = flag("update") === "none" ? { state: "noInfo" as const } : current === OFFERED ? { state: "upToDate" as const } : flagged();
      if (next.state !== "noInfo") checkedAt = nowMs();
      // A check never undoes a finished download of the same version.
      return emit(next.state === "available" && phase.state === "ready" ? phase : next);
    },
    async download(installAfter, acknowledgedWaiting) {
      const from = phase;
      const o = from.state === "available" ? from.offer : from.state === "failed" ? from.offer : null;
      if (from.state === "ready" && installAfter) return install(acknowledgedWaiting === true);
      if (!o) return view();
      // As the shell: `Update anyway` covers the applications waiting as the download starts.
      const acked = acknowledgedWaiting ? waitingIds() : [];
      window.clearInterval(timer);
      let received = 0;
      const v = emit({ state: "downloading", offer: o, received, total: SIZE });
      timer = window.setInterval(() => {
        received = Math.min(SIZE, received + SIZE / 20);
        if (received < SIZE) {
          emit({ state: "downloading", offer: o, received, total: SIZE });
          return;
        }
        window.clearInterval(timer);
        emit({ state: "ready", offer: o });
        if (installAfter) void install(acked).catch(() => {});
      }, 150);
      return v;
    },
    async cancel() {
      if (phase.state !== "downloading") return view();
      window.clearInterval(timer);
      return emit({ state: "available", offer: phase.offer });
    },
    install: (acknowledgedWaiting) => install(acknowledgedWaiting === true),
    onState(fn) {
      listeners.add(fn);
      return () => {
        listeners.delete(fn);
      };
    },
  };
}
