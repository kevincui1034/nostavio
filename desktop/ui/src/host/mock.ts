// The browser demo's host: every method answered locally from fixtures/demo.json (the same
// workspace the real host's `--demo` serves, exported from Rust so the shapes never drift).
// Mutations behave believably and raise the same events the host would: answering clears a
// need, approving moves the status on, adding a role queues an application, settings persist
// in memory, pairing shows a code, terminals echo, takeover yields a drawn frame.
//
// State flags (query string `?demo&state=sandbox&needs=budget,consent`, or `nostavio --demo
// --state sandbox`) force states for screenshots; the list is in desktop/ui/README.md and in
// `MOCK_FLAGS` below. Shared file: other areas may add handlers' behaviour, not change shapes.

import { boot, flag, flagList } from "./boot";
import { saveWithDialog, saveWithDownload } from "./save-file";
import { confirmedBullet } from "./bank-preview";
import { bytesOf, fromBase64, toBase64 } from "./bytes";
import demo from "./fixtures/demo.json";
import { DOSSIER_R7_FLAGS, applyDossierFlags, dossierFault, recordAnswer } from "./mock-dossier";
import { CHAT_FLAGS, handlers as chatHandlers } from "./mock-chat";
import { IMPORT_FLAGS, handlers as importHandlers } from "./mock-import";
import { JOBS_FLAGS, handlers as jobsHandlers } from "./mock-jobs";
import { PORTALS_FLAGS, handlers as portalsHandlers } from "./mock-portals";
import { R4A_FLAGS, handlers as r4aHandlers } from "./mock-r4a";
import { R4B_FLAGS, README_TITLES, nameKey, handlers as r4bHandlers } from "./mock-r4b";
import { R4FIX_FLAGS, handlers as r4fixHandlers } from "./mock-r4fix";
import { RULES_FLAGS, handlers as rulesHandlers } from "./mock-rules";
import { TRACKING_FLAGS, handlers as trackingHandlers } from "./mock-tracking";
import { UPDATE_FLAGS, applyUpdateFlags, handlers as updateHandlers } from "./mock-updates";
import { HOME_FLAGS, applyHomeFlags, homeLatency } from "./mock-home";
import { WEBVIEW_FLAGS, applyWebViewFlags, refuseSiteChange, handlers as webViewHandlers } from "./mock-webview";
import { SETUP_FLAGS, applySetupFlags, handlers as setupHandlers, type MockTerms } from "./mock-setup";
import type { Handlers, MockCtx } from "./mock-types";
import { BROWSER_AGENT_HOST_ONLY } from "../settings/model";
import { RICH_SCROLLBACK } from "../terminals/demo-screen";
import type {
  AddResult,
  AppSource,
  Answer,
  Application,
  DemoFixture,
  Device,
  Event,
  EventEnvelope,
  Grant,
  LogEntry as HostLogEntry,
  MethodName,
  Need,
  NeedKind,
  ParamsOf,
  RankedPosting,
  ResultOf,
  Stage,
  TermSession,
  Tracking,
} from "./gen";
import { nowIso, nowMs, setDemoClock, toIso } from "./time";
import {
  HostError,
  type ConnView,
  type HostEntry,
  type HostState,
  type HostView,
  type TabFrame,
  type TermChunk,
  type Transport,
} from "./transport";

/** Every flag the mock reads, with what it does (also in the README). */
export const MOCK_FLAGS: Record<string, string> = {
  state:
    "empty (no applications: first-run deck) · first-run (boarding: no résumé, empty bank) · sandbox (host chip THIS PC · SANDBOX) · remote (on Studio PC) · connecting · reconnecting · offline",
  needs:
    "comma list of open needs on Fernway, newest last: question,options,approve-version,approve-submit,captcha,sign-in,submit-yourself,system-dialog,budget,consent,step-help,uncertain; round 7: question-suggest,options-suggest (asked directly, with the app's suggestion)",
  live: "present: queued and working applications move on by themselves every few seconds",
  batch: "present: submission is Batch and three applications wait to be sent · fail: the same, and batch.approve fails",
  roles: "number of extra matched roles beyond the fixture's (default 16; 0 for none)",
  load: "failed: roles.list and bank.get fail (error states)",
  terms:
    "empty (no sessions) · ended (every session ended; the first recorded EXIT 0) · rich (the first session shows colour, a table, wide characters) · failed (term.attach fails)",
  takeover:
    "inuse (held by Juno's iPhone) · lost (connection drops after start) · failed · notab (no tab open) · closed (the host closes the tab 3 s in) · blip (the connection drops 2 s in and returns 3 s later)",
  pair: "code (a pairing code is live) · request (a device asks to pair at once) · expired (the first code is already expired)",
  hosts:
    "popover · connect · waiting · revoked (read by the host switcher) · declined · expired · unreachable (how pairing with another PC fails; a wrong code always fails)",
  devices: "many (a fresh, an older, a Mac and a revoked device) · none (no paired devices)",
  tailscale: "none (pair.start fails: Tailscale not installed) · down (no Tailscale address yet)",
  settings: "fail (settings.set and website.set_token fail; the old value comes back)",
  budget: "none (no usage budget)",
  // The macOS port (phase A2): read by host/boot.ts in a plain browser only.
  platform:
    "windows · macos · linux: lay the window's bars out as on that system (Windows and Linux: the drawn window controls, inert in a browser; macOS: room at the left for the traffic lights, no drawn controls), with its keys and shortcut labels (⌘ F)",
  bank: "the Bank sheet to open first (profile, experience, skills, sources, answers, template)",
  // Area 3 (Bank and boarding).
  boarding:
    "claude (Claude not found) · signin · chrome · resume · check · next · where · terms: first-run state where every step before that one is done and it and the rest are not (opens #/boarding). Round 5: tools (= signin) · work (= resume) · want (= next) · go (= terms)",
  longfail: "comma list of long calls that fail: import,repo,sync,template,chrome",
  slow: "present: long calls (import, repo connect and sync, template rebuild, Chrome set-up) take 90 s",
  apps: "number of extra fictional applications across every status (the deck at 40, 120)",
  feed: "loading (roles.list never answers) · empty (no roles) · failed (roles.list fails) · slow (roles.refresh takes 8 s)",
  drop: "ms after load (default 1500): the connection drops to reconnecting and stays there",
  resume: "comma list on Fernway: diff (gap-filled version, bold moved, a bullet written for the posting) · added (All posting keywords: four added) · stale",
  answers: "full: Fernway's form filled in every section, a low-confidence answer, two consents, the open question as a needs-you row",
  log: "empty: Halden's log is empty",
  proof: "noid: Saltmarsh's site showed no confirmation number",
  fail: "needs: answering, approving, reconciling, stopping and retrying fail (the card shakes)",
  // Round 7 (mock-dossier.ts): answers chosen for you in the submit review.
  ...DOSSIER_R7_FLAGS,
  // Round 3: each module's own flags (mock-jobs.ts: F; mock-tracking.ts, mock-portals.ts: G).
  ...JOBS_FLAGS,
  ...TRACKING_FLAGS,
  ...PORTALS_FLAGS,
  ...R4A_FLAGS,
  ...R4B_FLAGS,
  ...R4FIX_FLAGS,
  // Round 5 (foundation; the window areas change behaviour inside their module).
  ...IMPORT_FLAGS,
  ...RULES_FLAGS,
  ...CHAT_FLAGS,
  // This window's updates (host/mock-updates.ts).
  ...UPDATE_FLAGS,
  // Home (host/mock-home.ts).
  ...HOME_FLAGS,
  // Web view (host/mock-webview.ts).
  ...WEBVIEW_FLAGS,
  // Install Claude Code and its sign-in (host/mock-setup.ts).
  ...SETUP_FLAGS,
};

const later = (ms: number) => new Promise<void>((r) => window.setTimeout(r, ms));

/** Area 3: a long call's wait (`slow` stretches it to 90 s), then its forced failure (`longfail=`). */
/** Round 5: the jobs whose applied-before question was asked (each asks once, as on the host). */
const ASKED_BEFORE = new Set<string>();

async function longWait(task: "import" | "repo" | "sync" | "template" | "chrome", ms: number, reason: string): Promise<void> {
  await later(flag("slow") !== undefined ? 90_000 : ms);
  if (flagList("longfail").includes(task)) throw new HostError("unavailable", reason);
}
const clone = <T,>(v: T): T => structuredClone(v);
let idSeq = 1;
const newId = (prefix: string) => `${prefix}-${Date.now().toString(36)}${(idSeq++).toString(36)}`;

/* ------------------------------------------------------------------ */
/* Fixture extras: more matched roles, needs on demand                 */
/* ------------------------------------------------------------------ */

const EXTRA_ROLES: [string, string, string, "greenhouse" | "lever" | "ashby", string[]][] = [
  ["Tidewater Labs", "Platform Engineer", "Remote (US)", "greenhouse", ["Title match", "Remote", "Kubernetes"]],
  ["Copperline", "Senior Backend Engineer", "Seattle, WA", "lever", ["Title match", "Go", "Postgres"]],
  ["Marrow Bio", "Infrastructure Engineer", "Remote (US)", "ashby", ["Remote", "Terraform"]],
  ["Ferrule", "Site Reliability Engineer", "Portland, OR", "greenhouse", ["SRE", "Prometheus"]],
  ["Halyard Systems", "Backend Engineer, Billing", "Remote", "ashby", ["Title match", "Payments"]],
  ["Quayside", "Developer Platform Engineer", "Tacoma, WA", "lever", ["Close by", "Rust"]],
  ["Lumen Row", "Platform Engineer, Data", "Remote (US)", "greenhouse", ["Remote", "Kafka"]],
  ["Northwind Rail", "Software Engineer, Infra", "Seattle, WA", "greenhouse", ["Close by", "AWS"]],
  ["Sable & Finch", "Backend Engineer", "New York, NY", "ashby", ["Title match"]],
  ["Orbitline", "Cloud Engineer", "Remote (US)", "lever", ["Remote", "GCP"]],
  ["Kitefield", "Senior Platform Engineer", "Remote", "greenhouse", ["Title match", "Remote", "Go"]],
  ["Alderwick", "Reliability Engineer", "Denver, CO", "ashby", ["SRE"]],
  ["Tessel", "Backend Engineer, Ledger", "Remote (US)", "lever", ["Postgres", "Rust"]],
  ["Brightmoor", "Infrastructure Engineer II", "Austin, TX", "greenhouse", ["Terraform"]],
  ["Quillhouse", "DevOps Engineer", "Remote (EU)", "ashby", ["Kubernetes"]],
  ["Pellucid", "Platform Engineer", "Berlin, Germany", "lever", ["Title match"]],
];

/** Beyond the sixteen above (`roles=200`): the same boards, numbered openings. */
function moreRoles(count: number): typeof EXTRA_ROLES {
  return Array.from({ length: Math.max(0, count) }, (_, k) => {
    const [company, role, location, portal, reasons] = EXTRA_ROLES[(k * 7) % EXTRA_ROLES.length];
    const [, otherRole] = EXTRA_ROLES[(k * 5 + 3) % EXTRA_ROLES.length];
    return [company, k % 2 ? otherRole : role, location, portal, reasons.slice(0, 1 + (k % 3))];
  });
}

function extraRoles(count: number, now: number): RankedPosting[] {
  const list = [...EXTRA_ROLES.slice(0, Math.max(0, count)), ...moreRoles(count - EXTRA_ROLES.length)];
  return list.map(([company, role, location, portal, reasons], i) => {
    const board = company.toLowerCase().replace(/[^a-z0-9]+/g, "");
    const id = `${4100 + i * 37}`;
    const hard =
      i === 15
        ? [{ kind: "country" as const, note: "Work authorisation for Germany", hard: true }]
        : i >= 16 && i % 23 === 5
          ? [{ kind: "clearance" as const, note: "Active security clearance", hard: true }]
          : [];
    return {
      posting: {
        key: `${portal}:${board}:${id}`,
        company,
        role,
        location,
        workMode: /remote/i.test(location) ? "remote" : "onsite",
        posted: toIso(now - (i + 1) * 3_600_000 * (i < 4 ? 2 : 9)),
        comp: null,
        url: `https://careers.${board}.example/jobs/${id}`,
        applyUrl: `https://careers.${board}.example/jobs/${id}/apply`,
        description: "",
        questions: [],
        questionsKnown: false,
        fetchedAt: toIso(now - 7_200_000),
        updated: null,
        department: "",
        team: "",
        employmentRaw: "",
        countryRaw: "",
        requisitionId: "",
        language: "",
        offices: [],
        compTiers: [],
      },
      fit: Math.max(1, 4 - Math.floor(i / 4)),
      score: 88 - i * 3,
      reasons,
      overlap: { have: [], missingMust: i % 3 === 0 ? ["Kafka"] : [], missingNice: i % 4 === 0 ? ["Datadog"] : [] },
      flags: hard,
      ageDays: Math.floor(i / 3),
    };
  });
}

/* `apps=<n>`: a big search, every status, for density checks (fictional companies). */

const MORE_COMPANIES = [
  "Ashgrove", "Bellwether Labs", "Cinderpath", "Driftwood AI", "Emberly", "Foxglove Health", "Granary",
  "Hollowell", "Inkwell Data", "Juniper Rail", "Kelpie", "Larkspur", "Meridian Bay", "Nettle", "Oakhurst",
  "Pallas Grid", "Quarrystone", "Rookery", "Saffron Freight", "Thimble", "Umberline", "Vantage Moor",
  "Wren & Hale", "Yarrow", "Zephyr Works",
];
const MORE_ROLES = [
  "Platform Engineer", "Backend Engineer", "Site Reliability Engineer", "Infrastructure Engineer",
  "Senior Software Engineer", "Developer Tools Engineer", "Data Platform Engineer", "Cloud Engineer",
];
type Pose = Pick<Application, "status" | "stage"> & { fill?: number };
const POSES: Pose[] = [
  { status: "working", stage: "read" },
  { status: "submitted", stage: "submit" },
  { status: "working", stage: "tailor" },
  { status: "queued", stage: "read" },
  { status: "submitted", stage: "submit" },
  { status: "working", stage: "fill", fill: 0.5 },
  { status: "needsYou", stage: "fill" },
  { status: "submitted", stage: "submit" },
  { status: "working", stage: "read" },
  { status: "stopped", stage: "fill" },
  { status: "submitted", stage: "submit" },
  { status: "working", stage: "tailor" },
  { status: "readyToSubmit", stage: "submit" },
  { status: "queued", stage: "read" },
  { status: "working", stage: "fill", fill: 0.8 },
  { status: "uncertain", stage: "submit" },
];

function extraApps(count: number, now: number): Application[] {
  return Array.from({ length: Math.max(0, count) }, (_, i) => {
    const pose = POSES[i % POSES.length];
    const company = `${MORE_COMPANIES[i % MORE_COMPANIES.length]}${i >= MORE_COMPANIES.length ? ` ${Math.floor(i / MORE_COMPANIES.length) + 1}` : ""}`;
    const board = company.toLowerCase().replace(/[^a-z0-9]+/g, "");
    const created = toIso(now - (3 * 86_400_000 + i * 1_380_000));
    const updated = toIso(now - (2 * 86_400_000 + i * 600_000));
    const url = `https://careers.${board}.example/jobs/${7000 + i}`;
    // No answers yet: early in Fill; answers on file: late in Fill.
    const filled = pose.fill && pose.fill > 0.6 ? 8 : 0;
    const answers = Array.from({ length: filled }, (_, k) => answer(`Field ${k + 1}`, "Yes"));
    const needs: Need[] =
      pose.status === "needsYou"
        ? [need(`need-x${i}`, "question", "Earliest start date?", null, [], updated)]
        : pose.status === "readyToSubmit"
          ? [need(`need-r${i}`, "approveSubmit", `Submit to ${company}?`, null, [], updated)]
          : [];
    const app: Application = {
      id: `app-x${String(i).padStart(3, "0")}`,
      posting: `greenhouse:${board}:${7000 + i}`,
      company,
      role: MORE_ROLES[(i * 3) % MORE_ROLES.length],
      location: i % 3 ? "Remote (US)" : "Seattle, WA",
      url,
      status: pose.status,
      stage: pose.stage,
      versionId: pose.stage === "read" ? null : "v-platform",
      tailorStep: pose.stage === "read" ? null : "reuse",
      overlay: { added: [] },
      coverage: pose.stage === "read" && i % 2 ? null : { pct: 80, covered: ["Go", "Kubernetes", "Postgres", "Terraform"], missing: ["Envoy"] },
      gaps: [],
      needs,
      answers,
      coverLetter: null,
      log: [{ at: created, stage: "read", op: "queue", summary: "Added to the queue.", bullets: [] }],
      proof:
        pose.status === "submitted"
          ? {
              confirmationId: `${company.slice(0, 2).toUpperCase()}-${10000 + i * 17}`,
              submittedAt: updated,
              host: `careers.${board}.example`,
              resumeFile: "Juno_Marsh_Resume.pdf",
              answers: [],
              fingerprint: `${(i * 2654435761).toString(16).padStart(8, "0")}`.repeat(8).slice(0, 64),
              headline: `Thanks for applying to ${company}`,
              signal: "page",
            }
          : null,
      usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, costUsd: null, turns: 0, byStep: {} },
      stopReason: pose.status === "stopped" ? "Posting closed before submit." : null,
      grantId: null,
      created,
      updated,
      takenOver: false,
      intentWritten: false,
      held: [],
      budgetAck: false,
      grantName: null,
      queuePosition: null,
      stopCode: null,
      wizard: null,
    };
    return app;
  });
}

const NEED_FLAGS: Record<string, (created: string) => Need> = {
  question: (created) => need("need-q", "question", "Earliest start date?", "Earliest start date?", [], created),
  options: (created) =>
    need("need-o", "question", "Authorised to work in the United States?", "Work authorisation", ["Yes", "No", "Need sponsorship"], created),
  "approve-version": (created) => ({ ...need("need-v", "approveVersion", "Approve the new résumé version?", null, [], created), versionId: "v-platform" }),
  "approve-submit": (created) => need("need-s", "approveSubmit", "Submit to Fernway?", null, [], created),
  captcha: (created) => need("need-c", "captcha", "The site shows a CAPTCHA.", null, [], created),
  "sign-in": (created) => need("need-i", "signIn", "The site wants you to sign in.", null, [], created),
  "submit-yourself": (created) => need("need-y", "submitYourself", "Check the form and submit it.", null, [], created),
  "system-dialog": (created) => need("need-d", "systemDialog", "A system dialog is open on the PC.", null, [], created),
  budget: (created) => need("need-b", "budget", "This application passed its token budget.", null, ["continue", "stop"], created),
  consent: (created) => ({
    ...need("need-k", "consent", "I agree to Fernway storing my data for future roles.", "Data consent", ["agree", "skip"], created),
    required: false,
  }),
  "step-help": (created) => need("need-h", "stepHelp", "Finish this step", null, [], created),
};

function need(id: string, kind: NeedKind, prompt: string, fieldLabel: string | null, options: string[], created: string): Need {
  return { id, kind, prompt, fieldLabel, options, created, versionId: null, required: false };
}

function log(stage: Stage | null, op: string, summary: string, bullets: string[] = []): HostLogEntry {
  return { at: nowIso(), stage, op, summary, bullets };
}

function answer(question: string, value: string): Answer {
  return {
    question,
    answer: value,
    words: value.split(/\s+/).filter(Boolean).length,
    confidence: "ok",
    submitted: false,
    fieldRef: null,
    libraryId: null,
    source: "user",
    section: "questions",
  };
}

/* ------------------------------------------------------------------ */
/* The mock                                                           */
/* ------------------------------------------------------------------ */

export function mockTransport(): Transport {
  const fixture = demo as unknown as DemoFixture;
  setDemoClock(fixture.now);
  const db = clone(fixture);
  if (flag("automation") === "codex") db.settings.automation.defaultAgent = "codex";
  if (flag("automation") === "blocked") db.settings.automation.perUse.writtenAnswers = "codex";
  const start = Date.parse(fixture.now);
  db.roles.items = [...db.roles.items, ...extraRoles(Number(flag("roles") ?? 16), start)];
  db.roles.total = db.roles.items.length;
  db.roles.boards = Math.max(db.roles.boards, 24);

  const state = flag("state");
  const fernway = () => db.apps.find((a) => a.id === "app-fernway");

  if (state === "empty" || state === "first-run") {
    db.apps = [];
    db.grants = [];
  }
  if (state === "first-run") {
    db.status.resumeImported = false;
    // Signed out: no method to report (the host knows one only after a sign-in).
    db.status.claude = { ...db.status.claude, signedIn: false, method: null, chromeCapable: null };
    db.bank.view.identity = { ...db.bank.view.identity, name: "", email: "", phone: "", experiences: [], education: [] };
    db.bank.view.notes = [];
    db.bank.view.skills = [];
    db.bank.view.library = [];
    db.bank.view.resumeImports = [];
    db.bank.versions = [];
    db.bank.repos = [];
  }
  // Area 3: `boarding=<step>` — every step before it is done, it and the rest are not.
  const BOARD_AT = ["claude", "signin", "chrome", "resume", "check", "next", "where", "terms"];
  // Round 5 (area E): the four steps' names open on the same states.
  const BOARD_ALIAS: Record<string, string> = { tools: "signin", work: "resume", want: "next", go: "terms" };
  const boardFlag = flag("boarding") ?? "";
  const boardAt = BOARD_AT.indexOf(BOARD_ALIAS[boardFlag] ?? boardFlag);
  if (boardAt >= 0) {
    db.apps = [];
    db.grants = [];
    if (boardAt === 0) db.status.claude = { found: false, version: null, signedIn: null, method: null, chromeCapable: null };
    if (boardAt === 1) db.status.claude = { ...db.status.claude, signedIn: false, method: null, chromeCapable: null };
    if (boardAt <= 2) db.status.chrome = { ...db.status.chrome, profileReady: false };
    if (boardAt <= 3) {
      db.status.resumeImported = false;
      db.bank.view.identity = { ...db.bank.view.identity, name: "", email: "", phone: "", experiences: [], education: [] };
      db.bank.view.notes = [];
      db.bank.view.skills = [];
      db.bank.view.library = [];
      db.bank.view.resumeImports = [];
      db.bank.versions = [];
      db.bank.repos = [];
    }
    const p = db.settings.preferences;
    db.settings.preferences = {
      direction: "same",
      roles: boardAt > 5 ? p.roles : [],
      locations: boardAt > 6 ? p.locations : [],
      workModes: boardAt > 6 ? p.workModes : [],
      relocate: boardAt > 6 ? p.relocate : false,
      salaryMin: null,
      currency: "USD",
      authorizedIn: [],
      needsSponsorship: false,
      levels: boardAt > 5 ? p.levels : [],
    };
  }
  const wanted = flagList("needs");
  if (wanted.length > 0) {
    const app = fernway();
    if (app) {
      app.needs = [];
      wanted.forEach((name, i) => {
        if (name === "uncertain") {
          app.status = "uncertain";
          app.stage = "submit";
          return;
        }
        const make = NEED_FLAGS[name];
        if (make) app.needs.push(make(toIso(start - (wanted.length - i) * 60_000)));
      });
      if (app.needs.length > 0) app.status = "needsYou";
    }
  }
  // The dossier's states (area 2): resume, answers, log, proof, fail; see mock-dossier.ts.
  applyDossierFlags(db, start);
  // Home's states and its memory (host/mock-home.ts).
  applyHomeFlags(db, start);
  if (flag("batch") !== undefined) {
    db.settings.submission = "batch";
    for (const id of ["app-kestrel", "app-glasswing", "app-fernway"]) {
      const a = db.apps.find((x) => x.id === id);
      if (!a) continue;
      a.status = "readyToSubmit";
      a.stage = "submit";
      a.needs = [need(`need-ready-${id}`, "approveSubmit", `Submit to ${a.company}?`, null, [], a.updated)];
    }
  }
  if (flag("terms") === "empty") db.terminals = [];
  // The first recorded its exit code; the rest ended while the host was down (`ENDED`).
  if (flag("terms") === "ended") db.terminals = db.terminals.map((t, i) => ({ ...t, alive: false, exitCode: i === 0 ? 0 : null }));
  if (flag("apps") !== undefined && state !== "empty" && state !== "first-run") {
    db.apps = [...db.apps, ...extraApps(Number(flag("apps")) || 0, start)];
    db.apps.sort((a, b) => (a.updated < b.updated ? 1 : -1));
    db.apps.filter((a) => a.status === "queued").sort((a, b) => (a.created < b.created ? -1 : 1)).forEach((a, i) => (a.queuePosition = i + 1));
  }
  // Devices (area 4): `devices=many|none`, `tailscale=none|down`, `budget=none`.
  if (flag("devices") === "none") db.devices = [];
  if (flag("devices") === "many") {
    const key = (n: number) => toBase64(`fictional-demo-key-${n}`);
    db.devices = [
      ...db.devices.map((d) => ({ ...d, lastSeen: toIso(start - 2 * 60_000) })),
      { id: "dev-den", name: "Den laptop", kind: "windows", publicKey: key(2), pairedAt: "2026-11-04T18:20:00Z", lastSeen: toIso(start - 3 * 3_600_000), revoked: false },
      { id: "dev-loft", name: "Loft MacBook", kind: "mac", publicKey: key(4), pairedAt: "2026-11-12T09:15:00Z", lastSeen: toIso(start - 26 * 3_600_000), revoked: false },
      { id: "dev-ipad", name: "Old iPad", kind: "other", publicKey: key(3), pairedAt: "2026-10-28T12:00:00Z", lastSeen: "2026-11-02T16:40:00Z", revoked: true },
    ];
  }
  if (flag("tailscale") !== undefined) db.status.tailscaleAddr = null;
  if (flag("budget") === "none") {
    db.settings.usageBudgetTokens = null;
    db.usage.budgetTokens = null;
  }
  // The update's waiting applications and the marks after it (host/mock-updates.ts), last.
  applyUpdateFlags(db, start);
  // Web view's state and the website's address (host/mock-webview.ts).
  applyWebViewFlags(db, flag, start);
  applySetupFlags(db, flag);
  let pairCodes = 0;

  const sandbox = state === "sandbox";
  if (sandbox) {
    db.status.sandbox = true;
    db.status.demo = false;
  }
  let conn: ConnView =
    state === "connecting"
      ? { state: "connecting" }
      : state === "reconnecting"
        ? { state: "reconnecting", attempt: 3, error: "cannot reach the host" }
        : state === "offline"
          ? { state: "offline", error: "The host did not start", code: null }
          : sandbox
            ? { state: "connected", hostName: db.status.hostName, demo: false, sandbox: true }
            : { state: "demo" };
  // Fictional addresses only (screenshots must never show a real one).
  /** Bumped by every pairing and by `pairCancel` (a cancelled pairing never switches). */
  let pairAttempt = 0;
  let host: HostView = state === "remote" ? { kind: "remote", id: "dev-studio", name: "Studio PC", addr: "100.64.0.7:7420" } : { kind: "local" };
  let saved: HostEntry[] = [
    { id: "dev-studio", name: "Studio PC", addr: "100.64.0.7:7420", revoked: flag("hosts") === "revoked", active: host.kind === "remote" },
    { id: "dev-attic", name: "Attic laptop", addr: "100.64.0.9:7420", revoked: false, active: false },
  ];

  /* ---------------- events ---------------- */

  let seq = 1000;
  const eventFns = new Set<(env: EventEnvelope) => void>();
  const connFns = new Set<(c: ConnView) => void>();
  const refetchFns = new Set<() => void>();
  const emit = (event: Event) => {
    const ephemeral = event.type === "pair.requested" || event.type === "sys.updated"
      || event.type === "automation.check_progress" || event.type === "automation.check_finished" || event.type === "import.found";
    const env: EventEnvelope = { seq: ephemeral ? 0 : ++seq, at: nowIso(), event };
    window.setTimeout(() => eventFns.forEach((fn) => fn(env)), 0);
  };
  const setConn = (next: ConnView) => {
    conn = next;
    connFns.forEach((fn) => fn(next));
  };

  const find = (id: string) => {
    const app = db.apps.find((a) => a.id === id);
    if (!app) throw new HostError("not_found", `no application ${id}`);
    return app;
  };
  const touch = (app: Application) => {
    app.updated = nowIso();
    db.apps.sort((a, b) => (a.updated < b.updated ? 1 : -1));
    renumberQueue();
    emit({ type: "app.updated", data: clone(app) });
    emit({ type: "sys.updated", data: status() });
    return clone(app);
  };
  const renumberQueue = () => {
    const queued = db.apps.filter((a) => a.status === "queued").sort((a, b) => (a.created < b.created ? -1 : 1));
    queued.forEach((a, i) => (a.queuePosition = i + 1));
    db.apps.filter((a) => a.status !== "queued").forEach((a) => (a.queuePosition = null));
  };
  const status = () => {
    const s = clone(db.status);
    s.now = nowIso();
    s.queue.queued = db.apps.filter((a) => a.status === "queued").length;
    s.queue.needsYou = db.apps.filter((a) => ["needsYou", "readyToSubmit", "uncertain"].includes(a.status)).length;
    s.queue.active = db.apps.find((a) => a.status === "working")?.id ?? null;
    return s;
  };
  const offline = () => {
    if (conn.state === "offline" || conn.state === "reconnecting" || conn.state === "connecting") {
      throw new HostError("unavailable", "Not connected to the host");
    }
  };

  /* ---------------- moving applications on ---------------- */

  const submit = (app: Application) => {
    app.status = "submitted";
    app.stage = "submit";
    app.needs = [];
    const host = (() => {
      try {
        return new URL(app.url).hostname;
      } catch {
        return "careers.example";
      }
    })();
    const fp = Array.from(bytesOf(app.id + app.url))
      .map((b) => (b * 7 + 13).toString(16).padStart(2, "0"))
      .join("")
      .padEnd(64, "0")
      .slice(0, 64);
    app.proof = {
      confirmationId: `${app.company.slice(0, 2).toUpperCase()}-${Math.floor(10000 + (app.id.length * 7919) % 89999)}`,
      submittedAt: nowIso(),
      host,
      resumeFile: db.bank.view.identity.name ? `${db.bank.view.identity.name.replace(/\s+/g, "_")}_Resume.pdf` : "Resume.pdf",
      answers: app.answers.map((a) => ({ ...a, submitted: true })),
      fingerprint: fp,
      headline: `Thanks for applying to ${app.company}`,
      signal: "page",
    };
    app.log.push(log("submit", "submit", `Confirmed by the site: application ${app.proof.confirmationId}.`));
    // Round 3: sent, nothing heard yet (the host's proof hook).
    const t = db.tracking.find((x) => x.applicationId === app.id);
    if (t && t.outcome === null) {
      t.outcome = "waiting";
      t.outcomeAt = app.proof.submittedAt;
      t.history = [...t.history, { outcome: "waiting", at: app.proof.submittedAt }];
      emit({ type: "tracking.updated", data: clone(t) });
    }
  };

  /** One step forward for an application that is not waiting on anyone. */
  const advance = (app: Application) => {
    if (app.status === "queued") {
      if (db.apps.some((a) => a.status === "working")) return;
      app.status = "working";
      app.stage = "read";
      app.log.push(log("read", "read", "Opened the posting."));
    } else if (app.status === "working") {
      if (app.stage === "read") {
        app.stage = "tailor";
        app.log.push(log("read", "read", "Read 14 requirements; matched 11.", ["Go", "Kubernetes", "Postgres"]));
        app.coverage = app.coverage ?? { pct: 79, covered: ["Go", "Kubernetes", "Postgres", "Terraform", "AWS", "gRPC", "Linux", "CI/CD", "Docker", "Prometheus", "Kafka"], missing: ["Datadog", "Envoy", "Pulumi"] };
      } else if (app.stage === "tailor") {
        app.stage = "fill";
        app.versionId = app.versionId ?? "v-platform";
        app.tailorStep = app.tailorStep ?? "reuse";
        app.log.push(log("tailor", "tailor", "Reused an approved version; no AI."));
      } else if (app.stage === "fill") {
        app.answers = app.answers.length ? app.answers : [answer("Resume/CV", "junomarsh_platform.pdf"), answer("LinkedIn", "linkedin.example/in/juno-marsh")];
        app.log.push(log("fill", "fill", `Filled ${app.answers.length + 9} fields by code.`));
        app.stage = "submit";
        app.status = "readyToSubmit";
        app.needs.push(need(newId("need"), "approveSubmit", `Submit to ${app.company}?`, null, [], nowIso()));
      }
    } else if (app.status === "submitting") {
      submit(app);
    } else return;
    touch(app);
  };

  if (flag("live") !== undefined) {
    window.setInterval(() => {
      if (document.visibilityState !== "visible") return;
      const working = db.apps.find((a) => a.status === "working" || a.status === "submitting");
      const next = working ?? db.apps.find((a) => a.status === "queued");
      if (next) advance(next);
    }, 4000);
  }

  // `drop=<ms>`: loaded first, then the line goes down and stays down (the deck keeps its data).
  if (flag("drop") !== undefined) {
    window.setTimeout(() => setConn({ state: "reconnecting", attempt: 2, error: "cannot reach the host" }), Number(flag("drop")) || 1500);
  }

  /* ---------------- terminals ---------------- */

  const SCROLLBACK: Record<string, string> = {
    "term-1": "PS C:\\Users\\demo> git -C code\\ledgerline status --short\r\n M src/ledger.go\r\n?? notes/next.md\r\nPS C:\\Users\\demo> ",
    "term-2": "PS C:\\Users\\demo\\code\\tidewatch> cargo test --quiet\r\nrunning 48 tests\r\ntest result: ok. 48 passed; 0 failed\r\nPS C:\\Users\\demo\\code\\tidewatch> ",
  };
  // Area 5: `terms=rich`; `takeover=blip` drops the connection once.
  if (flag("terms") === "rich") SCROLLBACK["term-1"] = RICH_SCROLLBACK;
  let blipped = false;
  const output = new Map<string, string>(db.terminals.map((t) => [t.id, SCROLLBACK[t.id] ?? "PS C:\\Users\\demo> "]));
  const screens = new Map<string, (chunk: TermChunk) => void>();
  const lineBuf = new Map<string, string>();
  const write = (id: string, text: string) => {
    output.set(id, (output.get(id) ?? "") + text);
    screens.get(id)?.({ kind: "data", bytes: bytesOf(text) });
  };
  const prompt = (id: string) => (id === "term-2" ? "PS C:\\Users\\demo\\code\\tidewatch> " : "PS C:\\Users\\demo> ");
  // A terminal a mock module starts itself (mock-setup.ts), and what it asked to hear at its end.
  const endHooks = new Map<string, () => void>();
  const ended = (id: string) => {
    const hook = endHooks.get(id);
    endHooks.delete(id);
    hook?.();
  };
  const hostTerms: MockTerms = {
    open: (title, text) => {
      const session: TermSession = { id: newId("term"), title, cols: 100, rows: 30, created: nowIso(), alive: true, exitCode: null };
      db.terminals.push(session);
      output.set(session.id, text);
      return clone(session);
    },
    write,
    end: (id, exitCode) => {
      const session = db.terminals.find((t) => t.id === id);
      if (!session?.alive) return;
      session.alive = false;
      session.exitCode = exitCode;
      emit({ type: "term.closed", data: { sessionId: id, exitCode } });
      ended(id);
    },
    alive: (id) => db.terminals.find((t) => t.id === id)?.alive === true,
    onEnd: (id, fn) => void endHooks.set(id, fn),
  };

  /* ---------------- pairing ---------------- */

  const requestPair = () =>
    emit({ type: "pair.requested", data: { pairingId: newId("pairing"), deviceName: "Juno's iPad", kind: "other" } });
  if (flag("pair") === "request") window.setTimeout(requestPair, 400);

  /* ---------------- handlers: every method ---------------- */

  // Round 3: the modules' handlers share the mock's state through one context.
  const ctx: MockCtx = {
    db,
    emit,
    status,
    host: () => host,
    flag,
    flagList,
    nowMs,
    nowIso,
    newId,
  };

  const handlers: Handlers = {
    ...jobsHandlers(ctx),
    ...trackingHandlers(ctx),
    ...portalsHandlers(ctx),
    ...r4aHandlers(ctx),
    // Round 5: mock-import.ts (area E's screen), mock-rules.ts (RULES, AI USE), mock-chat.ts (G).
    ...importHandlers(ctx),
    ...rulesHandlers(ctx),
    ...chatHandlers(ctx),
    // Web view: mock-webview.ts.
    ...webViewHandlers(ctx),
    // Install Claude Code and its sign-in: mock-setup.ts.
    ...setupHandlers(ctx, hostTerms),
    hello: () => {
      throw new HostError("forbidden", "hello belongs to the connection");
    },
    prove: () => {
      throw new HostError("forbidden", "prove belongs to the connection");
    },
    "pair.begin": () => {
      throw new HostError("forbidden", "pair.begin belongs to the connection");
    },
    subscribe: () => {
      throw new HostError("forbidden", "subscribe belongs to the connection");
    },
    "sys.status": () => status(),
    "settings.get": () => clone(db.settings),
    "settings.set": ({ settings }) => {
      if (flag("settings") === "fail") throw new HostError("unavailable", "The settings file is locked");
      // Where status is sent is the host PC's to set (as the host's `settings.set`).
      if (host.kind === "remote") refuseSiteChange(db.settings, settings);
      // Security round (H2): the browser agent is the real window's on the host PC to change.
      if (host.kind === "remote" && settings.browserAgent !== db.settings.browserAgent) throw new HostError("forbidden", BROWSER_AGENT_HOST_ONLY);
      db.settings = clone(settings);
      return clone(db.settings);
    },
    "setup.chrome_profile": async () => {
      if (host.kind === "remote") throw new HostError("forbidden", "Chrome set-up is on that PC only");
      await longWait("chrome", 900, "Chrome did not start");
      db.status.chrome = { ...db.status.chrome, profileReady: true };
      emit({ type: "sys.updated", data: status() });
      return clone(db.status.chrome);
    },
    "apps.list": ({ filter, page, size }) => {
      const all = db.apps.filter((a) =>
        filter === "all"
          ? true
          : filter === "needsYou"
            ? ["needsYou", "readyToSubmit", "uncertain"].includes(a.status)
            : ["submitting", "submitted"].includes(a.status),
      );
      const n = size || 100;
      return { items: clone(all.slice(page * n, page * n + n)), total: all.length, page, size: n };
    },
    "apps.add_links": ({ links, source }) => {
      const out: AddResult = { added: [], existing: [], rejected: [] };
      for (const raw of links) {
        let u: URL;
        try {
          u = new URL(/^https?:\/\//i.test(raw) ? raw : `https://${raw}`);
        } catch {
          out.rejected.push({ link: raw, reason: "Not a link", appliedBefore: false });
          continue;
        }
        if (!/\./.test(u.hostname) || !/\/jobs?\//i.test(u.pathname + "/")) {
          out.rejected.push({ link: raw, reason: "Not a job posting this PC can read", appliedBefore: false });
          continue;
        }
        const existing = db.apps.find((a) => a.url === u.href);
        if (existing) {
          out.existing.push(clone(existing));
          continue;
        }
        const board = u.hostname.replace(/^(www|careers|jobs|boards)\./, "").split(".")[0];
        const company = board.charAt(0).toUpperCase() + board.slice(1);
        const app = newApp(`other:${board}:${u.pathname.split("/").filter(Boolean).pop() ?? "1"}`, company, "", "", u.href, source);
        out.added.push(touch(app));
      }
      return out;
    },
    "apps.add_posting": ({ keys, source }) => {
      const out: AddResult = { added: [], existing: [], rejected: [] };
      for (const key of keys) {
        const existing = db.apps.find((a) => a.posting === key);
        if (existing) {
          out.existing.push(clone(existing));
          continue;
        }
        const role = db.roles.items.find((r) => r.posting.key === key);
        // Round 3: the Jobs page launches catalog jobs too.
        const job = db.jobs.find((j) => j.card.key === key);
        if (role) {
          const p = role.posting;
          out.added.push(touch(newApp(p.key, p.company, p.role, p.location, p.url, source)));
        } else if (job) {
          const c = job.card;
          // Round 5, as the host: a job applied to before is refused once with the sentence
          // and `appliedBefore`; launching it again applies.
          if (c.appliedBefore && !ASKED_BEFORE.has(c.key)) {
            ASKED_BEFORE.add(c.key);
            const when = c.appliedBefore.date ? ` on ${c.appliedBefore.date}` : "";
            out.rejected.push({ link: key, reason: `Already applied${when} as ${c.appliedBefore.role}. Launch it again to apply anyway.`, appliedBefore: true });
            continue;
          }
          const app = newApp(c.key, c.company, c.role, c.location, job.url, source);
          c.state = "added";
          c.applicationId = app.id;
          out.added.push(touch(app));
        } else {
          out.rejected.push({ link: key, reason: "No such role", appliedBefore: false });
        }
      }
      return out;
    },
    // Round 7: change an answer in the submit review (the host sets it on the open form).
    "apps.edit_answer": ({ applicationId, question, value }) => {
      const app = find(applicationId);
      const key = question.trim().toLowerCase();
      const a = app.answers.find((x) => x.question.trim().toLowerCase() === key);
      if (!a) throw new HostError("not_found", "That answer is not on the form");
      if (app.status !== "readyToSubmit") throw new HostError("conflict", "An answer can be changed while the application waits for your approval.");
      if (app.wizard) throw new HostError("conflict", "On this site the answer sits on an earlier step. Take over the tab to change it there.");
      const options = a.options ?? [];
      if (options.length > 0 && !options.some((o) => o.toLowerCase() === value.trim().toLowerCase())) throw new HostError("conflict", "That is not one of the form's options.");
      dossierFault("apps.edit_answer");
      a.answer = options.find((o) => o.toLowerCase() === value.trim().toLowerCase()) ?? value.trim();
      a.source = "user";
      a.rule = undefined;
      a.ruleNote = undefined;
      a.libraryId = null;
      app.log.push(log(app.stage, "answer", `You changed the answer to "${a.question}" before approving; saved as yours.`));
      return touch(app);
    },
    "apps.answer": ({ applicationId, needId, value, save }) => {
      const app = find(applicationId);
      const n = app.needs.find((x) => x.id === needId);
      if (!n) throw new HostError("not_found", "That need is already answered");
      app.needs = app.needs.filter((x) => x.id !== needId);
      emit({ type: "need.cleared", data: { applicationId, needId } });
      if (n.kind === "budget" && value === "stop") {
        app.status = "stopped";
        app.stopReason = "Stopped at the usage budget";
        return touch(app);
      }
      recordAnswer(app, n, value);
      if (save && n.kind === "question") {
        db.bank.view.library.push({
          id: newId("ans"),
          questionNorm: (n.fieldLabel ?? n.prompt).toLowerCase(),
          question: n.fieldLabel ?? n.prompt,
          answer: value,
          scope: { kind: "global" },
          kind: "fact",
          confirmed: true,
        });
        emit({ type: "bank.updated", data: clone(db.bank) });
      }
      app.log.push(log(app.stage, "user", n.kind === "question" ? `Answered by you: ${n.fieldLabel ?? n.prompt}` : "Handled by you."));
      if (app.needs.length === 0) app.status = app.status === "uncertain" ? app.status : "working";
      return touch(app);
    },
    "apps.approve_version": ({ applicationId, versionId }) => {
      const app = find(applicationId);
      const v = db.bank.versions.find((x) => x.id === versionId);
      if (v) v.approvedAt = nowIso();
      const cleared = app.needs.filter((n) => n.kind === "approveVersion");
      app.needs = app.needs.filter((n) => n.kind !== "approveVersion");
      cleared.forEach((n) => emit({ type: "need.cleared", data: { applicationId, needId: n.id } }));
      app.versionId = versionId;
      app.stage = "fill";
      app.status = app.needs.length ? "needsYou" : "working";
      app.log.push(log("tailor", "user", "Version approved by you."));
      emit({ type: "bank.updated", data: clone(db.bank) });
      return touch(app);
    },
    "apps.approve_submit": ({ applicationId }) => {
      const app = find(applicationId);
      if (!["readyToSubmit", "needsYou"].includes(app.status)) throw new HostError("conflict", "Nothing to approve");
      const cleared = app.needs.filter((n) => n.kind === "approveSubmit");
      app.needs = app.needs.filter((n) => n.kind !== "approveSubmit");
      cleared.forEach((n) => emit({ type: "need.cleared", data: { applicationId, needId: n.id } }));
      app.status = "submitting";
      app.stage = "submit";
      app.log.push(log("submit", "submit", "Submit approved by you; sending."));
      window.setTimeout(() => {
        if (app.status !== "submitting") return;
        submit(app);
        touch(app);
      }, 2500);
      return touch(app);
    },
    "apps.stop": ({ applicationId, reason }) => {
      const app = find(applicationId);
      app.status = "stopped";
      app.stopReason = reason ?? "Stopped by you";
      app.needs = [];
      app.log.push(log(app.stage, "user", "Stopped by you."));
      return touch(app);
    },
    "apps.retry": ({ applicationId }) => {
      const app = find(applicationId);
      app.status = "queued";
      app.stopReason = null;
      app.log.push(log(app.stage, "user", "Retry asked by you."));
      return touch(app);
    },
    "apps.reconcile": ({ applicationId, submitted, confirmationId }) => {
      const app = find(applicationId);
      if (submitted) {
        submit(app);
        if (confirmationId && app.proof) app.proof.confirmationId = confirmationId;
      } else {
        app.status = "stopped";
        app.stopReason = "The site did not take it";
      }
      return touch(app);
    },
    "apps.resume_pdf": ({ applicationId }) => {
      const app = find(applicationId);
      return { fileName: `${app.company.replace(/\W+/g, "_")}_Resume.pdf`, pdf: toBase64(samplePdf()) };
    },
    "batch.create": ({ name, applicationIds, expires }) => {
      const grant: Grant = { id: newId("grant"), name, applicationIds, created: nowIso(), expires, revoked: false };
      db.grants.unshift(grant);
      return clone(grant);
    },
    "batch.approve": ({ grantId }) => {
      const grant = db.grants.find((g) => g.id === grantId);
      if (!grant) throw new HostError("not_found", "No such batch");
      if (flag("batch") === "fail") throw new HostError("conflict", "The batch could not be approved");
      for (const id of grant.applicationIds) {
        const app = db.apps.find((a) => a.id === id);
        if (!app || app.status !== "readyToSubmit") continue;
        app.needs = app.needs.filter((n) => n.kind !== "approveSubmit");
        app.grantId = grant.id;
        app.grantName = grant.name;
        app.status = "submitting";
        touch(app);
        window.setTimeout(() => {
          submit(app);
          touch(app);
        }, 1500 + Math.random() * 2000);
      }
      return clone(grant);
    },
    "batch.revoke": ({ grantId }) => {
      const grant = db.grants.find((g) => g.id === grantId);
      if (!grant) throw new HostError("not_found", "No such batch");
      grant.revoked = true;
      return clone(grant);
    },
    "grants.list": () => clone(db.grants),
    "roles.list": ({ page, size }) => {
      if (flag("load") === "failed" || flag("feed") === "failed") throw new HostError("unavailable", "The feed is down");
      if (flag("feed") === "loading") return new Promise<never>(() => {});
      const n = size || 30;
      if (flag("feed") === "empty") return { ...clone(db.roles), items: [], total: 0, page, size: n };
      return { ...clone(db.roles), items: clone(db.roles.items.slice(page * n, page * n + n)), page, size: n };
    },
    "roles.refresh": () => {
      window.setTimeout(
        () => {
          db.roles.updatedAt = nowIso();
          emit({ type: "roles.updated", data: { total: db.roles.total, boards: db.roles.boards, updatedAt: db.roles.updatedAt } });
        },
        flag("feed") === "slow" ? 8000 : 1200,
      );
      return {};
    },
    "bank.get": () => {
      if (flag("load") === "failed") throw new HostError("unavailable", "The bank could not be read");
      return clone(db.bank);
    },
    "bank.import_resume": async ({ path }) => {
      if (host.kind === "remote") throw new HostError("forbidden", "Import is on that PC only");
      await longWait("import", 2600, "The agent could not read the file");
      const file = path.split(/[\\/]/).pop() ?? "resume.pdf";
      // Round 4: the history grows, newest first; an import adds, it never replaces.
      const added = db.bank.view.notes.length === 0 ? clone(fixture.bank.view.notes) : [];
      db.bank.view.resumeImports = [
        { fileName: file, importedAt: nowIso(), notesAdded: added.length, bulletsAdded: added.reduce((n, note) => n + note.bullets.length, 0) },
        ...db.bank.view.resumeImports,
      ];
      if (!db.bank.view.identity.name) db.bank.view.identity = clone(fixture.bank.view.identity);
      if (db.bank.view.skills.length === 0) db.bank.view.skills = clone(fixture.bank.view.skills);
      if (added.length > 0) db.bank.view.notes = added;
      db.status.resumeImported = true;
      emit({ type: "bank.updated", data: clone(db.bank) });
      emit({ type: "sys.updated", data: status() });
      return {};
    },
    "bank.update": ({ patch }) => {
      const v = db.bank.view;
      switch (patch.kind) {
        case "identity":
          v.identity = clone(patch.identity);
          break;
        case "profile":
          v.profile = clone(patch.profile);
          break;
        case "voice":
          v.voice = clone(patch.voice);
          break;
        case "upsertNote": {
          const i = v.notes.findIndex((n) => n.id === patch.note.id);
          if (i >= 0) v.notes[i] = clone(patch.note);
          else v.notes.push(clone(patch.note));
          break;
        }
        case "removeNote":
          v.notes = v.notes.filter((n) => n.id !== patch.noteId);
          break;
        case "upsertCoverPoint": {
          const i = v.bank.cover.findIndex((c) => c.id === patch.point.id);
          if (i >= 0) v.bank.cover[i] = clone(patch.point);
          else v.bank.cover.push(clone(patch.point));
          break;
        }
        case "removeCoverPoint":
          v.bank.cover = v.bank.cover.filter((c) => c.id !== patch.pointId);
          break;
      }
      emit({ type: "bank.updated", data: clone(db.bank) });
      return clone(db.bank);
    },
    "bank.rebuild_template": async ({ path, confirm }) => {
      if (host.kind === "remote") throw new HostError("forbidden", "Template files are on that PC only");
      // Round 5, as the host's gate: `Follow` keeps round 4 (runs); `Ask` needs the yes.
      const pos = db.settings.aiUse.templateRebuild;
      if (pos === "never") throw new HostError("conflict", "Rebuilding a template is off in AI USE.", { aiUse: "templateRebuild", gate: "skip" });
      if (pos === "ask" && !confirm) throw new HostError("conflict", "AI USE asks first for this.", { aiUse: "templateRebuild", gate: "ask" });
      await longWait("template", 3200, "The layout could not be rebuilt");
      return {
        templateId: newId("tpl"),
        originalPng: toBase64(pagePng("Original")),
        rebuiltPng: toBase64(pagePng("Rebuilt")),
        originalPath: path,
        previewPath: null,
      };
    },
    "bank.approve_template": ({ templateId }) => {
      db.settings.template = templateId;
      return clone(db.settings);
    },
    "skills.add": ({ name, category, aliases }) => {
      const skill = {
        id: name.toLowerCase().replace(/[^a-z0-9]+/g, "-"),
        name,
        aliases,
        category: category ?? "Tools/Platforms",
        sources: [{ kind: "user" as const }],
        confirmed: true,
      };
      db.bank.view.skills = [...db.bank.view.skills.filter((s) => s.id !== skill.id), skill];
      emit({ type: "bank.updated", data: clone(db.bank) });
      return clone(skill);
    },
    "skills.remove": ({ skillId }) => {
      db.bank.view.skills = db.bank.view.skills.filter((s) => s.id !== skillId);
      emit({ type: "bank.updated", data: clone(db.bank) });
      return {};
    },
    "skills.confirm": ({ skillId, confirmed }) => {
      const skill = db.bank.view.skills.find((s) => s.id === skillId);
      if (!skill) throw new HostError("not_found", "No such skill");
      skill.confirmed = confirmed;
      emit({ type: "bank.updated", data: clone(db.bank) });
      return clone(skill);
    },
    "skills.dismiss": ({ skillId }) => {
      db.bank.view.skills = db.bank.view.skills.filter((s) => s.id !== skillId);
      emit({ type: "bank.updated", data: clone(db.bank) });
      return {};
    },
    "repos.connect": async ({ source, kind }) => {
      if (host.kind === "remote" && kind === "local") throw new HostError("forbidden", "Local folders are on that PC only");
      await longWait("repo", 2200, "That repository could not be cloned");
      // Round 4: a repository whose folder or link name, or whose README's first heading,
      // names an existing project attaches to it (`mergedInto`), as the host matches them.
      const folder = (source.split(/[\\/:]/).filter(Boolean).pop() ?? "").replace(/\.git$/i, "");
      const names = [folder, README_TITLES[folder.toLowerCase()] ?? ""].filter((x) => nameKey(x) !== "");
      const match = names.map((x) => db.bank.view.notes.find((n) => n.kind === "project" && nameKey(n.name) === nameKey(x))).find(Boolean);
      const repo = { id: newId("repo"), source, kind, noteId: match?.id ?? "tidewatch", added: nowIso(), lastSynced: nowIso(), head: "9a0c3e1" };
      db.bank.repos.push(repo);
      emit({ type: "bank.updated", data: clone(db.bank) });
      return { ...clone(repo), mergedInto: match?.id ?? null };
    },
    "repos.sync": async ({ repoId }) => {
      await longWait("sync", 1600, "The folder is no longer there");
      const repo = db.bank.repos.find((r) => r.id === repoId);
      if (!repo) throw new HostError("not_found", "No such repository");
      repo.lastSynced = nowIso();
      emit({ type: "bank.updated", data: clone(db.bank) });
      return clone(repo);
    },
    "repos.remove": ({ repoId }) => {
      db.bank.repos = db.bank.repos.filter((r) => r.id !== repoId);
      emit({ type: "bank.updated", data: clone(db.bank) });
      return {};
    },
    // Round 4: bulk confirm and dismiss, bullet edits. Empty id lists mean every proposed one.
    "bank.confirm_skills": ({ ids }) => {
      const pick = new Set(ids);
      for (const s of db.bank.view.skills) if (!s.confirmed && (pick.size === 0 || pick.has(s.id))) s.confirmed = true;
      emit({ type: "bank.updated", data: clone(db.bank) });
      return clone(db.bank);
    },
    "bank.dismiss_skills": ({ ids }) => {
      const pick = new Set(ids);
      db.bank.view.skills = db.bank.view.skills.filter((s) => s.confirmed || (pick.size > 0 && !pick.has(s.id)));
      emit({ type: "bank.updated", data: clone(db.bank) });
      return clone(db.bank);
    },
    "bank.confirm_bullets": ({ noteId, bulletIds }) => {
      const note = db.bank.view.notes.find((n) => n.id === noteId);
      if (!note) throw new HostError("not_found", "No such job or project");
      const pick = new Set(bulletIds);
      // As the host: a confirmed bullet is checked and loses its `(verify)` marker.
      note.bullets = note.bullets.map((b) => (!b.confirmed && (pick.size === 0 || pick.has(b.id)) ? confirmedBullet(b) : b));
      emit({ type: "bank.updated", data: clone(db.bank) });
      return clone(db.bank);
    },
    "bank.remove_bullet": ({ noteId, bulletId }) => {
      const note = db.bank.view.notes.find((n) => n.id === noteId);
      if (!note) throw new HostError("not_found", "No such job or project");
      if (!note.bullets.some((b) => b.id === bulletId)) throw new HostError("not_found", "No such bullet");
      note.bullets = note.bullets.filter((b) => b.id !== bulletId);
      emit({ type: "bank.updated", data: clone(db.bank) });
      return clone(db.bank);
    },
    "answers.set": ({ answer: a, remove }) => {
      const lib = db.bank.view.library;
      const i = lib.findIndex((x) => x.id === a.id);
      if (remove) db.bank.view.library = lib.filter((x) => x.id !== a.id);
      else if (i >= 0) lib[i] = clone(a);
      else lib.push(clone({ ...a, id: a.id || newId("ans") }));
      emit({ type: "bank.updated", data: clone(db.bank) });
      return clone(a);
    },
    "versions.pdf": ({ versionId }) => ({ fileName: `${versionId}.pdf`, pdf: toBase64(samplePdf()) }),
    "usage.get": () => clone(db.usage),
    "website.set_token": ({ token }) => {
      if (flag("settings") === "fail") throw new HostError("unavailable", "The token store is locked");
      if (host.kind === "remote") throw new HostError("forbidden", "The website token is on that PC only");
      db.status.statusUpload = token ? "ready" : "off";
      emit({ type: "sys.updated", data: status() });
      return {};
    },
    "term.list": () => clone(db.terminals),
    "term.open": ({ cols, rows, title }) => {
      const session: TermSession = { id: newId("term"), title: title ?? "PowerShell", cols, rows, created: nowIso(), alive: true, exitCode: null };
      db.terminals.push(session);
      output.set(session.id, "PowerShell 7.6.0\r\nPS C:\\Users\\demo> ");
      return clone(session);
    },
    "term.attach": ({ sessionId }) => {
      const session = db.terminals.find((t) => t.id === sessionId);
      if (!session) throw new HostError("not_found", "No such session");
      if (flag("terms") === "failed") throw new HostError("unavailable", "The host could not attach this terminal");
      const text = output.get(sessionId) ?? "";
      return { session: clone(session), scrollback: toBase64(text), offset: bytesOf(text).length };
    },
    "term.input": ({ sessionId, data }) => {
      const session = db.terminals.find((t) => t.id === sessionId);
      if (!session?.alive) throw new HostError("conflict", "The session has ended");
      const text = new TextDecoder().decode(fromBase64(data));
      for (const ch of text) {
        if (ch === "\r") {
          const line = (lineBuf.get(sessionId) ?? "").trim();
          lineBuf.set(sessionId, "");
          write(sessionId, "\r\n");
          if (line === "exit") {
            session.alive = false;
            session.exitCode = 0;
            emit({ type: "term.closed", data: { sessionId, exitCode: 0 } });
            ended(sessionId);
            return {};
          }
          if (line) write(sessionId, line === "ls" || line === "dir" ? "code  notes  resume.pdf\r\n" : `${line}: demo terminal\r\n`);
          write(sessionId, prompt(sessionId));
        } else if (ch === "\u007f") {
          const buf = lineBuf.get(sessionId) ?? "";
          if (buf) {
            lineBuf.set(sessionId, buf.slice(0, -1));
            write(sessionId, "\b \b");
          }
        } else if (ch >= " ") {
          lineBuf.set(sessionId, (lineBuf.get(sessionId) ?? "") + ch);
          write(sessionId, ch);
        }
      }
      return {};
    },
    "term.resize": ({ sessionId, cols, rows }) => {
      const session = db.terminals.find((t) => t.id === sessionId);
      if (session) Object.assign(session, { cols, rows });
      return {};
    },
    "term.close": ({ sessionId }) => {
      const session = db.terminals.find((t) => t.id === sessionId);
      if (session) session.alive = false;
      emit({ type: "term.closed", data: { sessionId, exitCode: 0 } });
      ended(sessionId);
      // Area 5: like the host, a closed session is forgotten.
      db.terminals = db.terminals.filter((t) => t.id !== sessionId);
      return {};
    },
    "tab.takeover_start": ({ applicationId }) => {
      const t = flag("takeover");
      if (t === "inuse") throw new HostError("in_use", "The tab is in use on Juno's iPhone", { device: "Juno's iPhone" });
      if (t === "failed") throw new HostError("unavailable", "Chrome is not running");
      if (t === "lost") window.setTimeout(() => setConn({ state: "reconnecting", attempt: 1, error: "the host closed the connection" }), 1500);
      // Area 5: the states the takeover window must reach.
      if (t === "notab") throw new HostError("conflict", "this application has no open tab to take over");
      if (t === "closed") {
        window.setTimeout(() => {
          const app = find(applicationId);
          app.status = "stopped";
          app.stopReason = "The application's tab was closed.";
          touch(app);
        }, 3000);
      }
      if (t === "blip" && !blipped) {
        blipped = true;
        window.setTimeout(() => setConn({ state: "reconnecting", attempt: 1, error: "the host closed the connection" }), 2000);
        window.setTimeout(() => setConn({ state: "demo" }), 5000);
      }
      find(applicationId).takenOver = true;
      return { applicationId, width: 1280, height: 800 };
    },
    "tab.input": () => ({}),
    "tab.takeover_end": ({ applicationId }) => {
      const app = db.apps.find((a) => a.id === applicationId);
      if (app) app.takenOver = false;
      return {};
    },
    "pair.start": () => {
      if (host.kind === "remote") throw new HostError("forbidden", "Pairing is on that PC only");
      if (flag("tailscale") === "none") {
        throw new HostError("unavailable", "Tailscale is not installed on this PC. Install Tailscale and sign in to pair a device");
      }
      pairCodes += 1;
      // `pair=expired`: the first code is already out of time (`New code` gets a live one).
      if (flag("pair") === "expired" && pairCodes === 1) return { code: "48213907", expires: toIso(nowMs() - 1000) };
      window.setTimeout(requestPair, 4000);
      return { code: "48213907", expires: toIso(nowMs() + 10 * 60_000) };
    },
    "pair.confirm": ({ pairingId, accept }) => {
      if (!accept) return { device: null };
      const device: Device = {
        id: newId("dev"),
        name: "Juno's iPad",
        kind: "other",
        publicKey: toBase64(pairingId),
        pairedAt: nowIso(),
        lastSeen: nowIso(),
        revoked: false,
      };
      db.devices.push(device);
      emit({ type: "device.updated", data: clone(device) });
      return { device: clone(device) };
    },
    "devices.list": () => clone(db.devices),
    "devices.revoke": ({ deviceId }) => {
      const device = db.devices.find((d) => d.id === deviceId);
      if (!device) throw new HostError("not_found", "No such device");
      device.revoked = true;
      emit({ type: "device.updated", data: clone(device) });
      return clone(device);
    },
  };
  // Round 4 (window B): mock-r4b.ts wraps some of the handlers above (Bank, Settings, Jobs).
  Object.assign(handlers, r4bHandlers(ctx, { ...handlers }));
  // Round 4 correction: the re-rank and the refresh run like the host's (mock-r4fix.ts).
  Object.assign(handlers, r4fixHandlers(ctx, { ...handlers }));
  // An application with no open tab (an update closed it; `takeover=notab`): the takeover is
  // refused and `Open the page again` answers its sign-in (host/mock-updates.ts).
  Object.assign(handlers, updateHandlers(ctx, { ...handlers }));

  function newApp(posting: string, company: string, role: string, location: string, url: string, source: AppSource = "link"): Application {
    const now = nowIso();
    const app: Application = {
      id: newId("app"),
      posting,
      company,
      role,
      location,
      url,
      status: "queued",
      stage: "read",
      versionId: null,
      tailorStep: null,
      overlay: { added: [] },
      coverage: null,
      gaps: [],
      needs: [],
      answers: [],
      coverLetter: null,
      log: [log("read", "queue", "Added to the queue.")],
      proof: null,
      usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, costUsd: null, turns: 0, byStep: {} },
      stopReason: null,
      grantId: null,
      created: now,
      updated: now,
      takenOver: false,
      intentWritten: false,
      held: [],
      budgetAck: false,
      grantName: null,
      queuePosition: null,
      stopCode: null,
      wizard: null,
    };
    db.apps.unshift(app);
    // Round 3: its tracking row, with where it came from (the host's creation hook).
    const row: Tracking = { applicationId: app.id, outcome: null, outcomeAt: null, history: [], notes: "", followUp: null, source, noReplyDismissedAt: null, noReplyAfter: null };
    db.tracking.unshift(row);
    emit({ type: "tracking.updated", data: clone(row) });
    return app;
  }

  return {
    kind: "mock",
    async call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>> {
      offline();
      dossierFault(method);
      const handler = handlers[method] as (p: ParamsOf<M>) => ResultOf<M> | Promise<ResultOf<M>>;
      // A beat of latency, so loading states are real.
      await later(40 + homeLatency(method));
      return handler(params);
    },
    async state(): Promise<HostState> {
      return { conn, host, sandbox, demo: !sandbox, revokedBy: flag("hosts") === "revoked" ? "Studio PC" : null };
    },
    async hosts() {
      return clone(saved);
    },
    async switchHost(id) {
      host = id === "local" ? { kind: "local" } : (() => {
        const h = saved.find((x) => x.id === id);
        if (!h) throw new HostError("not_found", "No saved PC with that id");
        return { kind: "remote" as const, id: h.id, name: h.name, addr: h.addr };
      })();
      saved = saved.map((h) => ({ ...h, active: host.kind === "remote" && h.id === host.id }));
      setConn({ state: "connecting" });
      window.setTimeout(() => {
        setConn(sandbox ? { state: "connected", hostName: db.status.hostName, demo: false, sandbox: true } : { state: "demo" });
        refetchFns.forEach((fn) => fn());
      }, 600);
      return clone(saved);
    },
    async forgetHost(id) {
      saved = saved.filter((h) => h.id !== id);
      if (host.kind === "remote" && host.id === id) host = { kind: "local" };
      return clone(saved);
    },
    async pair(addr, code) {
      const mine = ++pairAttempt;
      await later(2400);
      // Cancelled while waiting: like the bridge, never switch to that PC.
      if (mine !== pairAttempt) throw new HostError("pair_rejected", "Pairing cancelled on this PC");
      // `hosts=declined|expired|unreachable`: how the bridge rejects (it wraps the host's words).
      const fail = flag("hosts");
      if (fail === "unreachable") throw new HostError("pair_rejected", `cannot reach the host at ${addr}: connection refused`);
      if (fail === "declined") throw new HostError("pair_rejected", "the host declined the pairing");
      if (fail === "expired") throw new HostError("pair_rejected", "the code expired; show a new code on the host");
      if (code.trim() !== "48213907") throw new HostError("pair_rejected", "The code was wrong or has expired");
      const entry: HostEntry = { id: newId("dev"), name: "Workshop PC", addr, revoked: false, active: true };
      saved = [...saved.map((h) => ({ ...h, active: false })), entry];
      host = { kind: "remote", id: entry.id, name: entry.name, addr };
      // As the window's bridge does: the new PC's connection comes up and everything reloads.
      setConn({ state: "connecting" });
      window.setTimeout(() => {
        setConn(sandbox ? { state: "connected", hostName: db.status.hostName, demo: false, sandbox: true } : { state: "demo" });
        refetchFns.forEach((fn) => fn());
      }, 600);
      return entry;
    },
    async pairCancel() {
      pairAttempt++;
    },
    async pickFile(kind) {
      return kind === "folder" ? "C:\\Users\\demo\\code\\tidewatch" : kind === "template" ? "C:\\Users\\demo\\Documents\\layout.pdf" : "C:\\Users\\demo\\Documents\\junomarsh_resume.pdf";
    },
    // `pick_files` (fictional): the chat's `+` gives two files in the chat's folder; the import
    // screen the demo résumé; a rules file the empty set (a fresh export).
    async pickFiles(req) {
      if (req.kinds.includes("any")) {
        const base = (req.dir ?? "C:\\Users\\demo\\code\\tidewatch").replace(/[\\/]+$/, "");
        return [`${base}\\src\\parse.ts`, `${base}\\notes\\zoom.md`].map((path) => ({ path, text: null }));
      }
      if (req.kinds.includes("json")) {
        return [{ path: "C:\\Users\\demo\\Documents\\nostavio-rules.json", text: JSON.stringify({ nostavio: "rules", version: 1, rules: {} }) }];
      }
      return [{ path: "C:\\Users\\demo\\Documents\\junomarsh_resume.pdf", text: null }];
    },
    async openPdf() {
      return "demo.pdf";
    },
    async openPath() {},
    async openUrl(url) {
      if (!/^https?:\/\/[^/\s@]+/i.test(url)) throw new HostError("forbidden", "Only web links open");
      window.open(url, "_blank", "noopener,noreferrer");
    },
    // Inside the window (`nostavio --demo`) the shell's Save dialog needs no host; a plain
    // browser keeps its own download.
    async saveFile(file) {
      return boot.tauri ? saveWithDialog(file) : saveWithDownload(file);
    },
    async termAttach(sessionId, onData) {
      const attach = (await this.call("term.attach", { sessionId })) as ResultOf<"term.attach">;
      onData({ kind: "reset" });
      onData({ kind: "data", bytes: fromBase64(attach.scrollback) });
      screens.set(sessionId, onData);
      return { attach: { ...attach, scrollback: "" }, detach: () => screens.delete(sessionId) };
    },
    async takeoverOpen(applicationId) {
      // No second window in a browser: the same page at the takeover route, in a new tab, with
      // the same flags (so `takeover=notab` and `needs=` reach it as they would the real window).
      const search = window.location.search.includes("demo") ? window.location.search : "?demo";
      window.open(`${window.location.pathname}${search}#/takeover/${encodeURIComponent(applicationId)}`, "_blank", "noopener");
    },
    async takeoverFrames(applicationId: string, onFrame: (frame: TabFrame) => void) {
      let frameSeq = 0;
      let stopped = false;
      const app = db.apps.find((a) => a.id === applicationId);
      const send = async () => {
        if (stopped) return;
        const jpeg = await sampleFrame(app?.company ?? "Fernway", app?.role ?? "Senior Platform Engineer", ++frameSeq);
        if (!stopped && jpeg) onFrame({ width: 1280, height: 800, seq: frameSeq, jpeg });
      };
      void send();
      const timer = window.setInterval(() => void send(), 2000);
      return () => {
        stopped = true;
        window.clearInterval(timer);
      };
    },
    onEvent(fn) {
      eventFns.add(fn);
      return () => eventFns.delete(fn);
    },
    onConn(fn) {
      connFns.add(fn);
      return () => connFns.delete(fn);
    },
    onRefetch(fn) {
      refetchFns.add(fn);
      return () => refetchFns.delete(fn);
    },
  } satisfies Transport as Transport;
}

/* ------------------------------------------------------------------ */
/* Drawn samples                                                      */
/* ------------------------------------------------------------------ */

/** A tiny valid one-page PDF (what `Open PDF ↗` fetches in the demo). */
function samplePdf(): Uint8Array {
  return bytesOf(
    "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n",
  );
}

/** A drawn page, as PNG bytes (template previews). Empty outside a browser. */
function pagePng(label: string): Uint8Array {
  if (typeof document === "undefined") return new Uint8Array();
  const c = document.createElement("canvas");
  c.width = 425;
  c.height = 550;
  const g = c.getContext("2d");
  if (!g) return new Uint8Array();
  g.fillStyle = "#ffffff";
  g.fillRect(0, 0, c.width, c.height);
  g.fillStyle = "#152d3b";
  g.font = "600 18px Geist, sans-serif";
  g.fillText("Juno Marsh", 40, 56);
  g.font = "11px Geist, sans-serif";
  g.fillText(`${label} layout`, 40, 76);
  g.fillStyle = "rgba(21,45,59,0.18)";
  for (let y = 110; y < 510; y += 18) g.fillRect(40, y, 300 + ((y * 7) % 45), 6);
  const data = c.toDataURL("image/png").split(",")[1] ?? "";
  return fromBase64(data);
}

/** A drawn sample of the application's form tab, as JPEG bytes (takeover). */
async function sampleFrame(company: string, role: string, n: number): Promise<Uint8Array | null> {
  if (typeof OffscreenCanvas === "undefined") return null;
  const c = new OffscreenCanvas(1280, 800);
  const g = c.getContext("2d");
  if (!g) return null;
  g.fillStyle = "#f4f6f8";
  g.fillRect(0, 0, 1280, 800);
  g.fillStyle = "#1f2a33";
  g.fillRect(0, 0, 1280, 64);
  g.fillStyle = "#ffffff";
  g.font = "600 20px Geist, sans-serif";
  g.fillText(company, 40, 40);
  g.fillStyle = "#ffffff";
  g.fillRect(240, 110, 800, 640);
  g.fillStyle = "#1f2a33";
  g.font = "600 26px Geist, sans-serif";
  g.fillText(`Apply: ${role}`, 290, 170);
  g.font = "15px Geist, sans-serif";
  const fields = ["First name", "Last name", "Email", "Phone", "Résumé", "Earliest start date"];
  fields.forEach((f, i) => {
    const y = 220 + i * 78;
    g.fillStyle = "#5d7280";
    g.fillText(f, 290, y);
    g.strokeStyle = i === fields.length - 1 && n % 2 ? "#345bf3" : "#c8d1d8";
    g.lineWidth = i === fields.length - 1 && n % 2 ? 2 : 1;
    g.strokeRect(290, y + 10, 700, 40);
  });
  g.fillStyle = "#345bf3";
  g.fillRect(290, 700, 180, 36);
  g.fillStyle = "#ffffff";
  g.fillText("Submit application", 312, 723);
  const blob = await c.convertToBlob({ type: "image/jpeg", quality: 0.82 });
  return new Uint8Array(await blob.arrayBuffer());
}
