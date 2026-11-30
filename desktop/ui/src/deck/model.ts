// The deck's data model: the website's flight types (src/lib/flight/types.ts), extended for the
// host, plus the selectors that survived the fork (STAGES, tally, sortApps, nextBearing,
// parseJobUrl). The simulation engine did not: the host is the engine now. Pure, no React.
// Shared file: other areas may add, not change.

import type {
  Answer,
  AppSource,
  AppStatus,
  Application,
  Need,
  NeedKind,
  Outcome,
  PostingFlag,
  ResumeDoc,
  StopCode,
  TailorStep,
  WizardProgress,
} from "../host/gen";

export type StageId = "read" | "tailor" | "fill" | "submit";
/** `queued` is new in the window: waiting for its turn, outside the rim. */
export type Status = "queued" | "flying" | "needs-you" | "submitted" | "stopped";
/** The dossier's sheets; round 3 adds `track` (outcome, notes, follow-up) and `posting` (the snapshot). */
export type SheetId = "proof" | "resume" | "answers" | "log" | "track" | "posting";

export type LogDetail =
  | { kind: "fields"; fields: { label: string; value: string; source: "profile" | "you" }[] }
  | { kind: "file"; name: string; size: string }
  | { kind: "link"; host: string }
  | { kind: "matches"; matched: number; total: number; items: string[] }
  /** The host's own bullet lines under a log entry. */
  | { kind: "lines"; items: string[] };

export type LogEntry = {
  id: string;
  /** Host timestamp (RFC 3339, UTC); shown in local time via host/time.ts. */
  at: string;
  stage: StageId;
  /** The host's one-sentence summary. */
  text: string;
  detail?: LogDetail;
  jump?: SheetId;
};

/** The single needs-you card's shape (the first open need, until the need cards land). */
export type Blocker = {
  needId: string;
  needKind: NeedKind;
  question: string;
  fieldLabel: string;
  kind: "choice" | "text";
  options?: string[];
};

export type Proof = {
  /** `—` when the site showed no number. */
  confirmationId: string;
  submittedAt: string;
  host: string;
  resumeFile: string;
  answers: number;
  /** First 16 hex characters of the host's sha256. */
  fingerprint: string;
  headline: string;
};

/** What the Résumé sheet shows. */
export type DeckResume = {
  versionId: string | null;
  step: TailorStep | null;
  /** Keywords this version covers, of `total` the posting asks for. */
  covered: number;
  total: number;
  missing: string[];
  /** Posting keywords added to the skills section (`All posting keywords`). */
  added: string[];
  /** A version waits for approval (an open `ApproveVersion` need). */
  awaitingApproval: boolean;
  doc: ResumeDoc | null;
  /**
   * Round 4 correction: the host filled the page with every confirmed bullet the rules allow and
   * still had room (`DraftChecks.fill.ranOutOfMaterial`): `SHORT OF MATERIAL` under the count.
   */
  shortOfMaterial: boolean;
};

/** One application on the deck: the website's flight `Application`, extended for the host. */
export type DeckApp = {
  id: string;
  company: string;
  role: string;
  location: string;
  url: string;
  /** The posting's host name, e.g. `careers.fernway.example`. */
  host: string;
  status: Status;
  /** `Uncertain` on the host: held like needs-you, with a `?` and `Check it`. */
  check: boolean;
  /** The host's own status, for anything the deck status flattens. */
  hostStatus: AppStatus;
  stage: StageId;
  /** 0..1 (read to 0.25, tailor to 0.5, fill to 0.75, submit to 1). */
  progress: number;
  /** 0..359, stable per id. */
  bearing: number;
  /** Seconds since it was created (ticks only while flying). */
  elapsed: number;
  createdAt: string;
  updatedAt: string;
  /** The latest log line while working. */
  doing?: string;
  stageNote: Partial<Record<StageId, string>>;
  /** When each finished stage finished (host timestamps). */
  stageAt: Partial<Record<StageId, string>>;
  log: LogEntry[];
  /** Open needs, newest first. */
  needs: Need[];
  blocker?: Blocker;
  proof?: Proof;
  stopReason?: string;
  resume: DeckResume;
  answers: Answer[];
  queuePosition: number | null;
  grantName: string | null;
  tokens: number;
  flags: PostingFlag[];
  /** The host's application, untouched. */
  source: Application;
  // Round 3.
  /** What the employer answered (the tracking row), `null` before anything. */
  outcome: Outcome | null;
  /** The wizard step it is on (`STEP 3 OF 7`), multi-step portals only. */
  wizard: WizardProgress | null;
  /** Why it stopped, when the window shows that reason its own way (`ALREADY APPLIED`). */
  stopCode: StopCode | null;
  /** Where it came from (`FROM JOBS`); `link` until the tracking row is known. Named `origin`
   * because `source` is the host application above. */
  origin: AppSource;
};

export type Tally = { flying: number; queued: number; needsYou: number; submitted: number; stopped: number };

export type ParsedUrl = { ok: true; url: string; host: string; company: string } | { ok: false };

export const STAGES: { id: StageId; label: string }[] = [
  { id: "read", label: "Read" },
  { id: "tailor", label: "Tailor" },
  { id: "fill", label: "Fill" },
  { id: "submit", label: "Submit" },
];

/* ------------------------------------------------------------------ */
/* Selectors                                                          */
/* ------------------------------------------------------------------ */

export function tally(apps: DeckApp[]): Tally {
  const t: Tally = { flying: 0, queued: 0, needsYou: 0, submitted: 0, stopped: 0 };
  for (const a of apps) {
    if (a.status === "flying") t.flying += 1;
    else if (a.status === "queued") t.queued += 1;
    else if (a.status === "needs-you") t.needsYou += 1;
    else if (a.status === "submitted") t.submitted += 1;
    else t.stopped += 1;
  }
  return t;
}

/** Whether an application passes a tally filter (`flying` covers queued: both are IN FLIGHT). */
export function matchesFilter(app: DeckApp, filter: Status | null): boolean {
  if (filter === null) return true;
  if (filter === "flying") return app.status === "flying" || app.status === "queued";
  return app.status === filter;
}

const RANK: Record<Status, number> = { "needs-you": 0, flying: 1, queued: 2, submitted: 3, stopped: 4 };

/**
 * needs-you → flying by progress desc → queued by place → submitted newest first → stopped.
 * Stable otherwise.
 */
export function sortApps(apps: DeckApp[]): DeckApp[] {
  return apps
    .map((app, index) => ({ app, index }))
    .sort((x, y) => {
      const a = x.app;
      const b = y.app;
      if (RANK[a.status] !== RANK[b.status]) return RANK[a.status] - RANK[b.status];
      if (a.status === "flying" && a.progress !== b.progress) return b.progress - a.progress;
      if (a.status === "queued") {
        const pa = a.queuePosition ?? Number.MAX_SAFE_INTEGER;
        const pb = b.queuePosition ?? Number.MAX_SAFE_INTEGER;
        if (pa !== pb) return pa - pb;
      }
      if (a.status === "submitted") {
        const ta = a.proof?.submittedAt ?? a.updatedAt;
        const tb = b.proof?.submittedAt ?? b.updatedAt;
        if (ta !== tb) return ta < tb ? 1 : -1;
      }
      return x.index - y.index;
    })
    .map((e) => e.app);
}

/** Midpoint of the widest gap between existing bearings, as an integer 0..359. */
export function nextBearing(existing: number[]): number {
  const norm = (b: number) => ((Math.round(b) % 360) + 360) % 360;
  const sorted = [...new Set(existing.map(norm))].sort((a, b) => a - b);
  if (sorted.length === 0) return 42;
  if (sorted.length === 1) return (sorted[0] + 180) % 360;
  let widest = -1;
  let at = 0;
  for (let i = 0; i < sorted.length; i++) {
    const a = sorted[i];
    const b = i + 1 < sorted.length ? sorted[i + 1] : sorted[0] + 360;
    if (b - a > widest) {
      widest = b - a;
      at = a + (b - a) / 2;
    }
  }
  return norm(at);
}

/* ------------------------------------------------------------------ */
/* A pasted job link (kept for the dock's NOT A LINK check)           */
/* ------------------------------------------------------------------ */

const ATS_HOSTS = ["greenhouse.io", "lever.co", "ashbyhq.com", "workable.com"];
const TWO_PART_SUFFIXES = ["co.uk", "org.uk", "ac.uk", "com.au", "co.nz", "co.jp", "com.br", "co.za", "com.sg"];
const DOMAIN = /^(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z][a-z0-9-]*[a-z0-9]$/i;
const BARE = /^(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z][a-z0-9-]*[a-z0-9](?::\d+)?(?:[/?#].*)?$/i;
const LOOPBACK = /^(?:127\.0\.0\.1|localhost)$/i;

/** Accepts `http(s)://` links (and bare domains); the host decides what it can apply to. */
export function parseJobUrl(input: string): ParsedUrl {
  const raw = input.trim();
  if (!raw || /\s/.test(raw)) return { ok: false };

  let candidate = raw;
  if (!/^https?:\/\//i.test(raw)) {
    if (!BARE.test(raw)) return { ok: false };
    candidate = `https://${raw}`;
  }

  let u: URL;
  try {
    u = new URL(candidate);
  } catch {
    return { ok: false };
  }
  if (u.protocol !== "http:" && u.protocol !== "https:") return { ok: false };
  const hostname = u.hostname.toLowerCase();
  // The sandbox serves its replica forms on loopback.
  if (!DOMAIN.test(hostname) && !LOOPBACK.test(hostname)) return { ok: false };

  const host = hostname.replace(/^www\./, "");
  const path = u.pathname.replace(/\/+$/, "");
  const url = `${u.protocol}//${u.host.toLowerCase()}${path}${u.search}`;

  let label: string;
  const ats = ATS_HOSTS.find((a) => host === a || host.endsWith(`.${a}`));
  if (ats) {
    const segment = u.pathname.split("/").find(Boolean);
    if (!segment) return { ok: false };
    try {
      label = decodeURIComponent(segment);
    } catch {
      label = segment;
    }
  } else {
    const parts = host.split(".");
    const lastTwo = parts.slice(-2).join(".");
    const index = TWO_PART_SUFFIXES.includes(lastTwo) ? parts.length - 3 : parts.length - 2;
    label = parts[Math.max(0, index)];
  }

  const company = label
    .split(/[-_.+\s]+/)
    .filter(Boolean)
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1).toLowerCase())
    .join(" ");
  if (!company) return { ok: false };
  return { ok: true, url, host, company };
}
