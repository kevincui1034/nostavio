// The mock's portals (round 3): `portal_notes.*` and `sessions.*`, answered from the fixture's
// `portalNotes` and `sessions`, plus the boards the Settings sheet manages. Owner: G (Settings ›
// BOARDS and PORTALS).
//
// `boards.*` and `companies.set_domain` first live in mock-jobs.ts (owner F); this module's
// handlers are spread after that module's in mock.ts, so the versions here answer: the same
// rows, plus a resolver that reads Greenhouse, Lever and Ashby boards and says why anything else
// is not one (Workday, iCIMS and the like: apply to such a posting by its job link), an add
// that sweeps for about three seconds (`ADDING 3s`), and a domain change the board rows see.
// The flags are applied once, when the mock starts.

import { HostError } from "./transport";
import type { BoardCandidate, BoardStatus, Portal, PortalNote, PortalSession } from "./gen";
import { clone, type MockCtx, type MockHandlers } from "./mock-types";

/** Flags this module reads (`boards` is also listed by mock-jobs.ts; this text wins). */
export const PORTALS_FLAGS: Record<string, string> = {
  notes: "proposed (several proposed notes) · none (no notes)",
  sessions: "comma list: signedout (every site signed out) · stale (Tallowind's session went stale) · shared (Cindervale, never seen, flagged SHARED ENDPOINT) · watched (every site has had a watched run, so its switches can be turned on) · none (no sites)",
  boards: "failing (two boards fail their sweeps) · empty (no boards) · addfail (adding a board fails after its sweep)",
};

type Methods =
  | "portal_notes.list"
  | "portal_notes.decide"
  | "portal_notes.add"
  | "portal_notes.remove"
  | "sessions.list"
  | "sessions.set_trust"
  | "boards.list"
  | "boards.resolve"
  | "boards.add"
  | "boards.remove"
  | "companies.set_domain";

const later = (ms: number) => new Promise<void>((r) => window.setTimeout(r, ms));

/* ------------------------------------------------------------------ */
/* Board links                                                        */
/* ------------------------------------------------------------------ */

type Shape = { portal: Portal; re: RegExp; board: (m: RegExpExecArray) => string };

/** Careers page links the feed reads (Greenhouse, Lever, Ashby). Fictional hosts in tests and demos. */
const SHAPES: Shape[] = [
  { portal: "greenhouse", re: /^(?:boards|job-boards)\.greenhouse\.io\/(?:embed\/job_board\?for=)?([a-z0-9_-]+)\/?(?:$|\?)/i, board: (m) => m[1] },
  { portal: "lever", re: /^jobs\.lever\.co\/([a-z0-9_-]+)\/?$/i, board: (m) => m[1] },
  { portal: "ashby", re: /^jobs\.ashbyhq\.com\/([a-z0-9_.-]+)\/?$/i, board: (m) => m[1] },
];

/**
 * Careers sites of systems the feed does not read, recognised so the answer can say so (the
 * host's `boards.resolve` refuses them the same way). Their job pages included: such a posting
 * is applied to by pasting its job link on the deck, not through a board.
 */
const UNREAD: { name: string; re: RegExp }[] = [
  { name: "Workday", re: /\.wd\d+\.myworkdayjobs\.[a-z.]+(?:\/|$)/i },
  { name: "iCIMS", re: /^careers-[a-z0-9-]+\.icims\.[a-z.]+(?:\/|$)/i },
  { name: "SmartRecruiters", re: /^(?:careers|jobs)\.smartrecruiters\.[a-z.]+(?:\/|$)/i },
  { name: "Workable", re: /^apply\.workable\.[a-z.]+(?:\/|$)/i },
  { name: "Avature", re: /\.avature\.[a-z.]+(?:\/|$)/i },
];

/** Why a careers site of a system the feed does not read is not a board. */
export function notReadReason(system: string): string {
  return `${system} careers sites are not read by the jobs feed. A posting there can still be applied to: paste its job link on the deck.`;
}

/** One job's page on a system we read (a board's link has no job id). */
const ONE_JOB = /(?:greenhouse\.io\/[^/]+\/jobs\/\d+|jobs\.lever\.co\/[^/]+\/[0-9a-f-]{8,}|ashbyhq\.com\/[^/]+\/[0-9a-f-]{8,})/i;

function nameOf(board: string): string {
  const base = board.split(".")[0].replace(/^careers-/, "");
  return base
    .split(/[-_]+/)
    .filter(Boolean)
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
    .join(" ");
}

/** What a careers page link is, as the host's resolver answers it. */
export function resolveLink(raw: string, boards: readonly BoardStatus[]): BoardCandidate {
  const text = raw.trim();
  let url: URL;
  try {
    url = new URL(/^https?:\/\//i.test(text) ? text : `https://${text}`);
  } catch {
    return { board: null, alreadyAdded: false, reason: "Not a link" };
  }
  if (!/\./.test(url.hostname)) return { board: null, alreadyAdded: false, reason: "Not a link" };
  const bare = `${url.hostname}${url.pathname}${url.search}`.replace(/^www\./i, "");
  const unread = UNREAD.find((u) => u.re.test(bare));
  if (unread) return { board: null, alreadyAdded: false, reason: notReadReason(unread.name) };
  if (ONE_JOB.test(bare)) return { board: null, alreadyAdded: false, reason: "That is one job, not a board" };
  for (const s of SHAPES) {
    const m = s.re.exec(bare);
    if (!m) continue;
    const board = s.board(m).toLowerCase();
    return {
      board: { portal: s.portal, board, company: nameOf(board), domain: null },
      alreadyAdded: boards.some((b) => b.portal === s.portal && b.board === board),
      reason: "",
    };
  }
  return { board: null, alreadyAdded: false, reason: "No job board found at that address" };
}

/** A stable small number for a board (its open count). */
function openCountOf(board: string): number {
  let h = 7;
  for (const ch of board) h = (h * 31 + ch.charCodeAt(0)) % 997;
  return 3 + (h % 38);
}

/* ------------------------------------------------------------------ */
/* Flags                                                              */
/* ------------------------------------------------------------------ */

function proposed(ctx: MockCtx): PortalNote[] {
  const at = (minutes: number) => new Date(ctx.nowMs() - minutes * 60_000).toISOString().replace(/\.\d{3}Z$/, "Z");
  const note = (id: string, portal: Portal, tenant: string, kind: PortalNote["kind"], field: string, text: string, seen: number, minutes: number): PortalNote => ({
    id,
    portal,
    tenant,
    kind,
    state: "proposed",
    source: kind === "endpoint" ? "host" : "agent",
    applicationId: null,
    field,
    text,
    seen,
    created: at(minutes),
    decided: null,
  });
  return [
    note("note-p-tallowind-degree", "workday", "tallowind.wd5", "optionName", "Degree", "Bachelor's is listed as Bachelors Degree.", 3, 40),
    note("note-p-tallowind-save", "workday", "tallowind.wd5", "stepOrder", "", "Voluntary Disclosures comes before Self Identify.", 2, 95),
    note("note-p-brackenridge-upload", "avature", "careers.brackenridge.example", "widget", "Resume", "The upload box needs a second click after the file.", 1, 180),
    note("note-p-brackenridge-endpoint", "avature", "careers.brackenridge.example", "endpoint", "POST", "Step save · POST /careers/step", 4, 220),
    note("note-p-brackenridge-signin", "avature", "careers.brackenridge.example", "endpoint", "POST", "Sign-in · POST /careers/Login", 1, 230),
    note("note-p-brackenridge-form", "avature", "careers.brackenridge.example", "endpoint", "POST", "POST /careers/ApplicationForm", 2, 240),
  ];
}

function applyFlags(ctx: MockCtx): void {
  const { db } = ctx;
  const now = ctx.nowMs();
  const ago = (ms: number) => new Date(now - ms).toISOString().replace(/\.\d{3}Z$/, "Z");

  const notes = ctx.flag("notes");
  if (notes === "none") db.portalNotes = [];
  if (notes === "proposed") db.portalNotes = [...proposed(ctx), ...db.portalNotes];

  const sessions = ctx.flagList("sessions");
  if (sessions.includes("signedout")) db.sessions = db.sessions.map((s) => ({ ...s, state: "signedOut" }));
  if (sessions.includes("stale")) {
    db.sessions = db.sessions.map((s) => (s.tenant === "tallowind.wd5" ? { ...s, state: "stale", lastChecked: ago(4 * 60_000) } : s));
  }
  if (sessions.includes("shared")) {
    const shared: PortalSession = {
      portal: "icims",
      tenant: "careers-cindervale.icims.example",
      company: "Cindervale",
      state: "unknown",
      lastSignedIn: null,
      lastChecked: null,
      trust: { autoAdvance: false, autoSubmit: false },
      sharedEndpoint: true,
      watchedRun: false,
    };
    db.sessions = [...db.sessions, shared];
  }
  if (sessions.includes("watched")) db.sessions = db.sessions.map((s) => ({ ...s, watchedRun: true }));
  if (sessions.includes("none")) db.sessions = [];

  const boards = ctx.flag("boards");
  if (boards === "empty") db.boards = [];
  if (boards === "failing") {
    db.boards = db.boards.map((b) => {
      if (b.board === "ombra") return { ...b, failures: 3, lastError: "Board not found (404)", lastErrorAt: ago(2 * 3_600_000), lastOk: "2026-11-17T07:00:00Z" };
      if (b.board === "kestrelpay") return { ...b, failures: 5, lastError: "Timed out after 8 s", lastErrorAt: ago(2 * 3_600_000), lastOk: "2026-11-14T07:00:00Z" };
      return b;
    });
  }
}

/* ------------------------------------------------------------------ */
/* Handlers                                                           */
/* ------------------------------------------------------------------ */

export function handlers(ctx: MockCtx): MockHandlers<Methods> {
  const { db } = ctx;
  applyFlags(ctx);
  const notesChanged = () => ctx.emit({ type: "portal_notes.updated", data: clone(db.portalNotes) });
  const boardsChanged = () => ctx.emit({ type: "boards.updated", data: clone(db.boards) });
  return {
    "portal_notes.list": () => clone(db.portalNotes),
    "portal_notes.decide": ({ id, accept }) => {
      const n = db.portalNotes.find((x) => x.id === id);
      if (!n) throw new HostError("not_found", `note ${id}`);
      n.state = accept ? "accepted" : "rejected";
      n.decided = ctx.nowIso();
      notesChanged();
      return clone(n);
    },
    "portal_notes.add": ({ portal, tenant, kind, field, text }) => {
      const clean = text.replace(/https?:\/\/\S+/g, "").replace(/\s+/g, " ").trim().slice(0, 160);
      if (!clean) throw new HostError("bad_request", "The note is empty");
      const n: PortalNote = {
        id: ctx.newId("note"),
        portal,
        tenant,
        kind,
        state: "accepted",
        source: "user",
        applicationId: null,
        field,
        text: clean,
        seen: 0,
        created: ctx.nowIso(),
        decided: ctx.nowIso(),
      };
      db.portalNotes.unshift(n);
      notesChanged();
      return clone(n);
    },
    "portal_notes.remove": ({ id }) => {
      db.portalNotes = db.portalNotes.filter((n) => n.id !== id);
      notesChanged();
      return {};
    },
    "sessions.list": () => clone(db.sessions),
    "sessions.set_trust": ({ portal, tenant, trust }) => {
      if (ctx.host().kind === "remote") throw new HostError("forbidden", "sessions.set_trust is only available on the host PC");
      const s = db.sessions.find((x) => x.portal === portal && x.tenant === tenant);
      if (!s) throw new HostError("not_found", `no session for ${tenant}`);
      if (trust.autoAdvance && s.sharedEndpoint) throw new HostError("conflict", "This site saves and submits through one endpoint");
      // Supervised first run (as the host): a switch turns on only after one watched run there.
      const turningOn = (trust.autoAdvance && !s.trust.autoAdvance) || (trust.autoSubmit && !s.trust.autoSubmit);
      if (turningOn && !s.watchedRun) throw new HostError("conflict", "Watch one run on this company site first");
      s.trust = trust;
      ctx.emit({ type: "sessions.updated", data: clone(db.sessions) });
      return clone(s);
    },
    "boards.list": () => clone(db.boards),
    "boards.resolve": async ({ url }) => {
      await later(140);
      return resolveLink(url, db.boards);
    },
    "boards.add": async ({ url, company, domain }) => {
      if (domain && ctx.host().kind === "remote") throw new HostError("forbidden", "boards.add with a company domain is only available on the host PC");
      const c = resolveLink(url, db.boards);
      if (!c.board) throw new HostError("bad_request", c.reason || "Not a board we read");
      if (c.alreadyAdded) throw new HostError("conflict", "Already added");
      // The host sweeps the new board once before it answers.
      await later(3200);
      if (ctx.flag("boards") === "addfail") throw new HostError("unavailable", "Board not found (404)");
      const ref = c.board;
      const companyId = ref.board.split(".")[0].replace(/^careers-/, "");
      const now = ctx.nowIso();
      const row: BoardStatus = {
        portal: ref.portal,
        board: ref.board,
        companyId,
        company: company?.trim() || ref.company,
        domain: domain ?? null,
        source: "user",
        added: now,
        lastSweep: now,
        lastOk: now,
        lastError: null,
        lastErrorAt: null,
        openCount: openCountOf(ref.board),
        failures: 0,
      };
      db.boards = [...db.boards, row];
      if (!db.companies.some((x) => x.id === companyId)) {
        db.companies.push({ id: companyId, name: row.company, domain: row.domain, domainSource: row.domain ? "user" : null, iconState: "none", iconEtag: null });
      }
      boardsChanged();
      return clone(row);
    },
    "boards.remove": ({ portal, board }) => {
      db.boards = db.boards.filter((b) => !(b.portal === portal && b.board === board));
      boardsChanged();
      return {};
    },
    "companies.set_domain": async ({ companyId, domain }) => {
      if (ctx.host().kind === "remote") throw new HostError("forbidden", "companies.set_domain is only available on the host PC");
      await later(120);
      const clean = domain?.trim().toLowerCase().replace(/^https?:\/\//, "").replace(/\/.*$/, "") || null;
      if (clean && !/^(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z][a-z0-9-]*$/.test(clean)) throw new HostError("bad_request", "Not a web domain");
      const c = db.companies.find((x) => x.id === companyId);
      if (c) {
        c.domain = clean;
        c.domainSource = clean ? "user" : null;
      }
      db.boards = db.boards.map((b) => (b.companyId === companyId ? { ...b, domain: clean } : b));
      boardsChanged();
      return {};
    },
  };
}
