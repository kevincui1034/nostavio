// Home's mock states (`home/`), kept out of mock.ts so the shared file only gains one call and
// the flags. Flags (query string or `nostavio --demo --<flag> <value>`), in the README:
//
//   home=quiet     a quiet day: every application sent or stopped, no chat waiting (nothing needs
//                  you, nothing running, no follow-up due), last here an hour ago, nothing changed
//   home=busy      the window last here 2 days ago (things changed since: two sent, one listed
//                  by the employer's site, one stopped at Ombra Studio for an expired sign-in),
//                  the last place Glasswing's dossier on the Résumé (on Studio PC with
//                  `state=remote`: Kestrel Pay's, so each PC's own place shows), a follow-up
//                  overdue (Saltmarsh), a no-reply suggestion due (Halden · Data Engineer), and
//                  an import review waiting (a résumé read, then `Review what we found`)
//   home=first     the first visit on this PC: nothing remembered (no LAST HERE, no away block)
//   home=long      busy, with very long company and role names
//   home=nochrome  Chrome found, its profile not set up (with `agents=none`: no agent ready).
//                  Either sends a fresh start to boarding first; then press HOME. Combines with
//                  the others (`home=busy,nochrome`)
//   home=throw     busy, and the browser's storage throws on every read and write
//   home=paused    the host's queue is paused (`QUEUE PAUSED` in In flight); combines
//   home=slowload  the first reads Home waits on (status, applications, tracking, agents, chats)
//                  take 2.5 s: the skeleton, then the sheet widening; combines
//   home=chat      the Tidewatch chat waits on the user with a question (Ledgerline already waits
//                  on a permission card in the fixture); combines
//
// The memory is written for the demo's host keys before the page reads it (memory.ts
// `hostKeyOf`: `local:demo`, `remote:dev-studio:demo`).

import { flagList } from "./boot";
import type { DemoFixture } from "./gen";
import { toIso } from "./time";
import { memoryKey, type Memory } from "../home/memory";

export const HOME_FLAGS: Record<string, string> = {
  home:
    "quiet (nothing needs you, nothing running, last here an hour ago, nothing changed) · busy (last here 2 days ago with changes since, a remembered place, a follow-up overdue, a no-reply due, an import review waiting) · first (nothing remembered: first visit) · long (busy with long names) · nochrome (Chrome's profile not set up; add agents=none for no agent; combines: busy,nochrome) · throw (busy, and storage throws) · paused (the queue is paused; combines) · slowload (the first reads take 2.5 s; combines) · chat (Tidewatch also waits with a question; combines)",
};

const HOUR = 3_600_000;

/** Flags that add to another (`home=busy,chat`). */
const COMBINING = ["nochrome", "paused", "slowload", "chat"];

/** The reads Home's first paint waits on. */
const FIRST_READS = new Set(["sys.status", "apps.list", "tracking.list", "agents.list", "chat.list"]);

/** Extra latency for a call (`home=slowload`: the first reads take 2.5 s). */
export function homeLatency(method: string): number {
  return FIRST_READS.has(method) && flagList("home").includes("slowload") ? 2_500 : 0;
}

/** `home=chat`: the Tidewatch chat ends on the agent's question and waits for the user. */
function chatQuestion(db: DemoFixture, start: number): void {
  const entry = db.chats.find((c) => c.chat.id === "chat-tidewatch");
  if (!entry) return;
  const at = toIso(start - 40 * 60_000);
  const turn = entry.chat.turns;
  entry.chat.state = { kind: "needsYou" };
  entry.chat.updated = at;
  const seq = entry.items.length;
  entry.items.push({
    id: `chat-tidewatch-q${seq}`,
    chatId: entry.chat.id,
    seq,
    turn,
    at,
    body: { kind: "assistant", text: "Two folders changed this week. Should I compare them against last month's release too?", done: true },
  });
}
const DAY = 24 * HOUR;

const LONG_NAMES: Record<string, [string, string]> = {
  "app-fernway": ["Fernway Interplanetary Logistics and Freight Holdings", "Senior Staff Platform Engineer, Developer Infrastructure and Reliability"],
  "app-kestrel": ["Kestrel Pay Financial Services International", "Backend Engineer, Payments Ledger and Reconciliation Systems"],
  "app-glasswing": ["Glasswing Analytics and Observability Cooperative", "Platform Engineer, Data Infrastructure, Streaming and Storage"],
  "app-tallowind": ["Tallowind Renewable Energy Grid Operations", "Platform Engineer, Internal Tools and Developer Experience"],
  "app-northcove": ["Northcove Health Partners Regional Network", "Software Engineer, Infrastructure, Clinical Data Platform"],
};

function seed(hostKey: string, memory: Memory): void {
  try {
    window.localStorage.setItem(memoryKey(hostKey), JSON.stringify(memory));
  } catch {
    // The demo's storage is blocked: Home reads nothing remembered, as it would for real.
  }
}

function unseed(hostKey: string): void {
  try {
    window.localStorage.removeItem(memoryKey(hostKey));
  } catch {
    // As above.
  }
}

/** Every Storage method throws (`home=throw`): Home must still work for the page's life. */
function breakStorage(): void {
  const fail = () => {
    throw new DOMException("The storage is blocked.", "SecurityError");
  };
  for (const name of ["getItem", "setItem", "removeItem", "clear", "key"] as const) {
    try {
      Object.defineProperty(Storage.prototype, name, { configurable: true, value: fail });
    } catch {
      // Already frozen: nothing to break.
    }
  }
}

function busy(db: DemoFixture, start: number): void {
  // Changed while away (between two days ago and the start of this session).
  const sent = db.apps.find((a) => a.id === "app-northcove-data");
  if (sent?.proof) {
    sent.proof = { ...sent.proof, submittedAt: toIso(start - 17 * HOUR), signal: "candidateHome" };
    sent.updated = sent.proof.submittedAt;
    sent.created = toIso(start - 18 * HOUR);
  }
  const ombra = db.apps.find((a) => a.id === "app-ombra");
  if (ombra) {
    ombra.stopReason = "Sign-in expired.";
    ombra.stopCode = null;
    ombra.updated = toIso(start - 20 * HOUR);
  }
  for (const t of db.tracking) {
    if (t.applicationId === "app-northcove-data") t.noReplyAfter = null;
    if (t.applicationId === "app-saltmarsh") t.followUp = toIso(start - DAY).slice(0, 10);
    if (t.applicationId === "app-halden-data") {
      t.outcome = "waiting";
      t.outcomeAt = null;
      t.noReplyAfter = toIso(start - 2 * DAY);
    }
  }
}

function quiet(db: DemoFixture, start: number): void {
  db.apps = db.apps.map((a) => {
    if (a.status === "submitted" || a.status === "stopped") return a;
    const at = toIso(start - 30 * HOUR);
    return {
      ...a,
      status: "submitted",
      stage: "submit",
      needs: [],
      queuePosition: null,
      updated: at,
      proof: a.proof ?? {
        confirmationId: `${a.company.slice(0, 2).toUpperCase()}-20418`,
        submittedAt: at,
        host: new URL(a.url).hostname,
        resumeFile: "Juno_Marsh_Resume.pdf",
        answers: [],
        fingerprint: "7f3a".repeat(16),
        headline: `Thanks for applying to ${a.company}`,
        signal: "page",
      },
    };
  });
  db.status.queue = { ...db.status.queue, active: null, queued: 0, needsYou: 0 };
  // No chat waits either (the fixture's Ledgerline card is answered).
  for (const c of db.chats) {
    c.chat.state = { kind: "idle" };
    for (const i of c.items) if (i.body.kind === "permission" && i.body.decision === null) i.body = { ...i.body, decision: "allow" };
  }
  for (const t of db.tracking) {
    t.followUp = null;
    t.noReplyAfter = null;
  }
}

/** Shape the demo data and Home's memory for the `home` flag. */
export function applyHomeFlags(db: DemoFixture, start: number): void {
  const modes = flagList("home");
  if (modes.includes("nochrome")) db.status.chrome = { ...db.status.chrome, profileReady: false };
  if (modes.includes("paused")) db.status.queue = { ...db.status.queue, paused: true };
  if (modes.includes("chat")) chatQuestion(db, start);
  const mode = modes.find((m) => !COMBINING.includes(m));
  if (!mode) return;
  const local = "local:demo";
  const remote = "remote:dev-studio:demo";
  if (mode === "first") {
    unseed(local);
    unseed(remote);
    return;
  }
  if (mode === "quiet") {
    quiet(db, start);
    seed(local, { lastHere: start - HOUR, place: null });
    seed(remote, { lastHere: start - HOUR, place: null });
    return;
  }
  // busy, long, throw
  busy(db, start);
  if (mode === "long") {
    for (const a of db.apps) {
      const names = LONG_NAMES[a.id];
      if (names) [a.company, a.role] = names;
    }
  }
  seed(local, { lastHere: start - 2 * DAY, place: { kind: "app", id: "app-glasswing", sheet: "resume", at: start - 2 * DAY - 10 * 60_000 } });
  seed(remote, { lastHere: start - 2 * DAY, place: { kind: "app", id: "app-kestrel", sheet: null, at: start - 2 * DAY - 25 * 60_000 } });
  if (mode === "throw") breakStorage();
  void seedImportReview();
}

/** An import review waiting in this window (as after reading a résumé and asking to review it). */
async function seedImportReview(): Promise<void> {
  // After the store has started (the session's calls go through the transport).
  await new Promise((r) => window.setTimeout(r, 50));
  const session = await import("../import/session");
  if (session.getSession().phase === "review") return;
  session.addFiles([{ name: "Juno_Marsh_Resume.pdf", path: "C:\\Users\\demo\\Documents\\Juno_Marsh_Resume.pdf" }]);
  for (let i = 0; i < 100 && session.getSession().sources.some((s) => s.state === "reading"); i++) {
    await new Promise((r) => window.setTimeout(r, 100));
  }
  await session.startReview();
}
