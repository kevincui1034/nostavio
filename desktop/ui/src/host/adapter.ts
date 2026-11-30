// Host → deck (design spec section 5): `toDeck` turns a host `Application` into the deck's
// `DeckApp` (the website's flight Application, extended). Pure; unit-tested in adapter.test.ts.
// Shared file: other areas may add exports, not change these.

import type { DeckApp, DeckResume, LogEntry, Proof, StageId, Status, Blocker } from "../deck/model";
import { nextBearing } from "../deck/model";
import type { Application, BankSnapshot, LogEntry as HostLogEntry, Need, RankedPosting, ResumeVersion, Stage, Tracking } from "./gen";
import { secondsBetween } from "./time";

const STAGE_INDEX: Record<StageId, number> = { read: 0, tailor: 1, fill: 2, submit: 3 };

/** Host status → deck status, plus the `check` flag for `Uncertain`. */
export function deckStatus(app: Pick<Application, "status" | "needs">): { status: Status; check: boolean } {
  switch (app.status) {
    case "queued":
      return { status: "queued", check: false };
    case "working":
      return { status: "flying", check: false };
    case "submitting":
      return app.needs.some((n) => n.kind === "submitYourself")
        ? { status: "needs-you", check: false }
        : { status: "flying", check: false };
    case "needsYou":
    case "readyToSubmit":
      return { status: "needs-you", check: false };
    case "uncertain":
      return { status: "needs-you", check: true };
    case "submitted":
      return { status: "submitted", check: false };
    case "stopped":
      return { status: "stopped", check: false };
  }
}

/** Fields filled and fields known (answers plus open questions). */
export function fieldCounts(app: Application): { filled: number; total: number } {
  const filled = app.answers.length;
  const open = app.needs.filter((n) => n.kind === "question").length;
  return { filled, total: filled + open };
}

/**
 * Progress: read 0 → 0.25, tailor → 0.5, fill → 0.75 (by the share of fields filled), submit → 1.
 * Only `Submitted` reaches 1.
 */
export function progressOf(app: Application): number {
  if (app.status === "submitted") return 1;
  if (app.status === "queued") return 0;
  const stage = app.stage as StageId;
  const base = STAGE_INDEX[stage] * 0.25;
  let within: number;
  switch (stage) {
    case "read":
      within = app.coverage ? 0.8 : 0.4;
      break;
    case "tailor":
      within = app.versionId ? 0.8 : 0.4;
      break;
    case "fill": {
      const { filled, total } = fieldCounts(app);
      within = total > 0 ? filled / total : 0.1;
      break;
    }
    case "submit":
      within = app.status === "readyToSubmit" ? 0.2 : app.status === "submitting" ? 0.6 : app.status === "uncertain" ? 0.9 : 0.4;
      break;
  }
  return Math.min(0.99, base + Math.max(0, Math.min(1, within)) * 0.25);
}

/** Stage one-liners: `12 of 21 matched`, `Reused`, `8 of 9 fields`, `Confirmation captured`. */
export function stageNotes(app: Application, bank?: BankSnapshot | null): Partial<Record<StageId, string>> {
  const notes: Partial<Record<StageId, string>> = {};
  if (app.coverage) {
    const total = app.coverage.covered.length + app.coverage.missing.length;
    notes.read = `${app.coverage.covered.length} of ${total} matched`;
  }
  switch (app.tailorStep) {
    case "reuse":
      notes.tailor = "Reused";
      break;
    case "assemble":
      notes.tailor = "Assembled";
      break;
    case "gapFill": {
      const version = bank?.versions.find((v) => v.id === app.versionId);
      const n = version
        ? [...version.doc.experience, ...version.doc.projects].flatMap((e) => e.bullets).filter((b) => b.id.startsWith("gap")).length
        : 0;
      notes.tailor = n > 0 ? `${n} ${n === 1 ? "gap" : "gaps"} filled` : "Gaps filled";
      break;
    }
    case "rewrite":
      notes.tailor = "Rewritten";
      break;
    default:
      break;
  }
  const { filled, total } = fieldCounts(app);
  if (total > 0) notes.fill = `${filled} of ${total} fields`;
  if (app.proof) notes.submit = "Confirmation captured";
  else if (app.status === "readyToSubmit") notes.submit = "Ready to send";
  else if (app.status === "submitting") notes.submit = "Sending";
  else if (app.status === "uncertain") notes.submit = "Not confirmed";
  return notes;
}

/** When each finished stage finished: its last log line (the proof's time for Submit). */
export function stageTimes(app: Application): Partial<Record<StageId, string>> {
  const at: Partial<Record<StageId, string>> = {};
  const current = STAGE_INDEX[app.stage as StageId];
  const done = (s: StageId) => app.status === "submitted" || STAGE_INDEX[s] < current;
  for (const entry of app.log) {
    const s = entry.stage as StageId | null;
    if (s && done(s)) at[s] = entry.at;
  }
  if (app.proof) at.submit = app.proof.submittedAt;
  return at;
}

function jumpOf(entry: HostLogEntry, app: Application, last: boolean): LogEntry["jump"] {
  if (entry.op === "tailor" || entry.op === "render") return "resume";
  if (entry.op === "submit" && app.proof && last) return "proof";
  if ((entry.op === "fill" || entry.op === "agent") && app.answers.length > 0) return "answers";
  return undefined;
}

/** The host's log as the Log sheet shows it (oldest first). */
export function logOf(app: Application): LogEntry[] {
  const lastSubmit = app.log.map((e) => e.op).lastIndexOf("submit");
  return app.log.map((entry, i) => ({
    id: `${app.id}-${i}`,
    at: entry.at,
    stage: (entry.stage ?? app.stage) as StageId,
    text: entry.summary,
    ...(entry.bullets.length > 0 ? { detail: { kind: "lines" as const, items: entry.bullets } } : {}),
    ...(jumpOf(entry, app, i === lastSubmit) ? { jump: jumpOf(entry, app, i === lastSubmit) } : {}),
  }));
}

/** Open needs, newest first. */
export function needsOf(app: Application): Need[] {
  return [...app.needs].sort((a, b) => (a.created < b.created ? 1 : a.created > b.created ? -1 : 0));
}

const NEED_LABEL: Record<Need["kind"], string> = {
  question: "QUESTION",
  approveVersion: "NEW RESUME VERSION",
  approveSubmit: "READY TO SEND",
  captcha: "CAPTCHA",
  signIn: "SIGN IN",
  systemDialog: "ON THE PC",
  budget: "BUDGET",
  consent: "CONSENT",
  submitYourself: "SUBMIT YOURSELF",
  stepHelp: "FINISH THIS STEP",
};

/** The single needs-you card for a need (until the eight need cards replace it). */
export function blockerOf(need: Need): Blocker {
  // A field label that only repeats the prompt says nothing: name the kind instead.
  const label = need.fieldLabel && need.fieldLabel.trim().toLowerCase() !== need.prompt.trim().toLowerCase() ? need.fieldLabel : NEED_LABEL[need.kind];
  const choice = (options: string[]): Blocker => ({
    needId: need.id,
    needKind: need.kind,
    question: need.prompt,
    fieldLabel: label.toUpperCase(),
    kind: "choice",
    options,
  });
  switch (need.kind) {
    case "question":
      return need.options.length > 0
        ? choice(need.options)
        : { needId: need.id, needKind: need.kind, question: need.prompt, fieldLabel: label.toUpperCase(), kind: "text" };
    case "approveVersion":
      return choice(["Approve"]);
    case "approveSubmit":
      return choice(["Approve and submit"]);
    case "budget":
      return choice(["Continue", "Stop"]);
    case "consent":
      return choice(["Agree", "Skip"]);
    case "captcha":
    case "signIn":
    case "submitYourself":
    case "stepHelp":
      return choice(["Take over tab"]);
    case "systemDialog":
      return choice(["Answer this on the PC"]);
  }
}

/** The `Check it` card's shape for an uncertain submission. */
export function checkBlocker(app: Application): Blocker {
  return {
    needId: `${app.id}-check`,
    needKind: "question",
    question: "The site did not confirm.",
    fieldLabel: "CHECK IT",
    kind: "choice",
    options: ["It went through", "It did not"],
  };
}

function proofOf(app: Application): Proof | undefined {
  const p = app.proof;
  if (!p) return undefined;
  return {
    confirmationId: p.confirmationId ?? "—",
    submittedAt: p.submittedAt,
    host: p.host,
    resumeFile: p.resumeFile,
    answers: p.answers.length,
    fingerprint: p.fingerprint.slice(0, 16),
    headline: p.headline,
  };
}

function resumeOf(app: Application, bank?: BankSnapshot | null): DeckResume {
  const version = bank?.versions.find((v) => v.id === app.versionId) ?? null;
  return {
    versionId: app.versionId,
    step: app.tailorStep,
    covered: app.coverage?.covered.length ?? 0,
    total: app.coverage ? app.coverage.covered.length + app.coverage.missing.length : 0,
    missing: app.coverage?.missing ?? app.gaps,
    added: app.overlay.added,
    awaitingApproval: app.needs.some((n) => n.kind === "approveVersion"),
    doc: version?.doc ?? null,
    shortOfMaterial: ranOutOfMaterial(version),
  };
}

/**
 * The host ran out of confirmed material before the page was full (round 4 correction: the
 * version's `checks.fill.ranOutOfMaterial`; absent on versions stored before, and on a reused
 * one). Read without assuming the field, so it reads the same before and after the generated
 * types carry it.
 */
export function ranOutOfMaterial(version: Pick<ResumeVersion, "checks"> | null | undefined): boolean {
  const fill = (version?.checks as { fill?: { ranOutOfMaterial?: boolean } | null } | undefined)?.fill;
  return fill?.ranOutOfMaterial === true;
}

function hostName(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return "";
  }
}

export type DeckContext = {
  bank?: BankSnapshot | null;
  /** The application's stable chart angle (see `assignBearings`). */
  bearing: number;
  /** The window's clock (ms), for `elapsed`. */
  now: number;
  /** Round 3: the application's tracking row (outcome, source), when loaded. */
  tracking?: Tracking | null;
};

/** A host application as the deck draws it. */
export function toDeck(app: Application, ctx: DeckContext): DeckApp {
  const { status, check } = deckStatus(app);
  const needs = needsOf(app);
  const blocker = needs[0] ? blockerOf(needs[0]) : check ? checkBlocker(app) : undefined;
  const flying = status === "flying";
  const lastLine = app.log[app.log.length - 1]?.summary;
  return {
    id: app.id,
    company: app.company,
    role: app.role,
    location: app.location,
    url: app.url,
    host: hostName(app.url),
    status,
    check,
    hostStatus: app.status,
    stage: app.stage as StageId,
    progress: progressOf(app),
    bearing: ctx.bearing,
    elapsed: secondsBetween(app.runStarted ?? app.created, flying ? ctx.now : app.updated),
    createdAt: app.created,
    updatedAt: app.updated,
    ...(flying && lastLine ? { doing: lastLine } : {}),
    stageNote: stageNotes(app, ctx.bank),
    stageAt: stageTimes(app),
    log: logOf(app),
    needs,
    ...(blocker ? { blocker } : {}),
    ...(proofOf(app) ? { proof: proofOf(app) } : {}),
    ...(app.stopReason ? { stopReason: app.stopReason } : {}),
    resume: resumeOf(app, ctx.bank),
    answers: app.answers,
    queuePosition: app.queuePosition,
    grantName: app.grantName,
    tokens: app.usage.input + app.usage.output + app.usage.cacheRead + app.usage.cacheWrite,
    flags: [],
    source: app,
    outcome: ctx.tracking?.outcome ?? null,
    wizard: app.wizard,
    stopCode: app.stopCode,
    origin: ctx.tracking?.source ?? "link",
  };
}

/**
 * Stable chart bearings: ids already placed keep theirs; new ones (oldest first) take the
 * midpoint of the widest gap. Returns the same object when nothing is new.
 */
export function assignBearings(apps: Application[], known: Readonly<Record<string, number>>): Readonly<Record<string, number>> {
  const fresh = apps.filter((a) => known[a.id] === undefined);
  if (fresh.length === 0) return known;
  const next: Record<string, number> = { ...known };
  const placed = apps.filter((a) => known[a.id] !== undefined).map((a) => known[a.id]);
  for (const app of [...fresh].sort((a, b) => (a.created < b.created ? -1 : a.created > b.created ? 1 : a.id < b.id ? -1 : 1))) {
    const b = nextBearing(placed);
    next[app.id] = b;
    placed.push(b);
  }
  return next;
}

/* ------------------------------------------------------------------ */
/* Roles (the launch pad)                                             */
/* ------------------------------------------------------------------ */

/** A matched role as the launch pad lists it. */
export type DeckRole = {
  /** The posting key (`greenhouse:acme:123`), which `apps.add_posting` takes. */
  id: string;
  title: string;
  company: string;
  location: string;
  /** `2h`, `3d`; "" when the posting has no date. */
  postedAgo: string;
  url: string;
  /** `GREENHOUSE`, `LEVER`, `ASHBY`... */
  board: string;
  fit: 1 | 2 | 3 | 4;
  reasons: string[];
  missing: string[];
  /** Hard flags as mono tags (`WRONG COUNTRY`, `CLEARANCE`). */
  hardFlags: string[];
};

const FLAG_WORD: Record<string, string> = {
  clearance: "CLEARANCE",
  citizenship: "CITIZENSHIP",
  country: "WRONG COUNTRY",
  experience: "EXPERIENCE",
  onsite: "ON SITE",
  stale: "STALE",
  closed: "CLOSED",
};

export function toRole(r: RankedPosting, now: number): DeckRole {
  const p = r.posting;
  const portal = p.key.split(":")[0] ?? "other";
  const age = (() => {
    if (!p.posted) return "";
    const s = Math.max(0, Math.floor((now - Date.parse(p.posted)) / 1000));
    if (s < 3_600) return `${Math.max(1, Math.floor(s / 60))}m`;
    if (s < 86_400) return `${Math.floor(s / 3_600)}h`;
    if (s < 1_209_600) return `${Math.floor(s / 86_400)}d`;
    return `${Math.floor(s / 604_800)}w`;
  })();
  return {
    id: p.key,
    title: p.role,
    company: p.company,
    location: p.location,
    postedAgo: age,
    url: p.url,
    board: portal === "other" ? "DIRECT" : portal.toUpperCase(),
    fit: Math.max(1, Math.min(4, r.fit)) as DeckRole["fit"],
    reasons: r.reasons.slice(0, 3),
    missing: [...r.overlap.missingMust, ...r.overlap.missingNice],
    hardFlags: r.flags.filter((f) => f.hard).map((f) => FLAG_WORD[f.kind] ?? f.kind.toUpperCase()),
  };
}

/** Stages in the host's spelling, for code that maps back. */
export const HOST_STAGE: Record<StageId, Stage> = { read: "read", tailor: "tailor", fill: "fill", submit: "submit" };
