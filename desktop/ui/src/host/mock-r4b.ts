// Round 4, window B's mock additions (Bank, Settings, Jobs). `mock.ts` lays these over its own
// table with one line (`Object.assign(handlers, r4bHandlers(ctx, { ...handlers }))`), so each
// may wrap the handler it replaces (`base`). The flags are in `R4B_FLAGS` (and ui/README.md).
//
// Without flags:
// - `repos.connect`: a local folder named `missing` fails with `That folder does not exist on
//   this PC.`, one named `empty` with `That folder has no project files we can read.`; a folder
//   whose name has `sketch` or `draft` in it has no history (`head: ""`). A repository that
//   matches no project gets its own project with two proposed bullets; one that matches gets a
//   proposed bullet on that project (`mergedInto`).
// - Scores: the fixture's jobs arrive scored by the engine (seven parts, `HardRule` kinds
//   `experience`, `level`, `country` with the engine's notes). The browser demo has no host, so
//   when the weights, a rule-out or the wanted levels change the mock re-scores every job with
//   the engine's rules (ported below) and announces it (`jobs.updated`): each part keeps the
//   share it earned and takes its new weight, the level part and the experience and level
//   rule-outs (`Asks 10+ years`, `Staff role, above your level`) are worked out again, and the
//   engine's mode, sponsorship, salary and country rule-outs stay (the last follows its switch).

import type { DemoFixture, JobCard, MatchBreakdown, MatchPart, MatchRules, NoteBullet, Preferences, ProjectNote, RepoSource, Seniority } from "./gen";
import type { Handlers, MockCtx } from "./mock-types";
import { clone } from "./mock-types";
import { rankPass } from "./mock-r4fix";
import { HostError } from "./transport";

export const R4B_FLAGS: Record<string, string> = {
  bankfail: "present: bank edits (bank.update, confirm and dismiss skills, confirm and remove bullets) fail after 0.6 s with a reason; what the window showed at once goes back",
  oldanswers: "present: the profile keeps old one-line pay, start, how-you-heard and self-rating answers with no rule (FORMS shows Use it)",
  looking: "comma list: ten (ten roles and ten places) · nolevels (no level chosen: worked out from experience)",
  repos: "r4: also a repository attached to Harbor Map (ADDED TO HARBOR MAP) and a folder without history (Sketches, NO HISTORY · FILES ONLY)",
};

const later = (ms: number) => new Promise<void>((r) => window.setTimeout(r, ms));

/** Company suffixes a name key drops while more than one word is left (`merge::COMPANY_SUFFIXES`). */
const SUFFIXES = new Set(["inc", "incorporated", "llc", "llp", "lp", "pllc", "ltd", "limited", "co", "corp", "corporation", "company", "gmbh", "plc", "pty", "ag", "bv", "sa", "srl"]);

/**
 * The key two employer or project names are compared on (`merge::name_key`): dots and
 * apostrophes dropped, lower case, split on anything else, trailing company suffixes dropped,
 * joined. `Ledger-Line`, `ledger_line` and `Ledger Line` are the same name.
 */
export function nameKey(name: string): string {
  const words = name
    .replace(/[.'’]/g, "")
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean);
  while (words.length > 1 && SUFFIXES.has(words[words.length - 1])) words.pop();
  return words.join("");
}

/**
 * What the demo's fictional folders say in their README's first heading (the host reads the
 * real file; the browser has none). Connecting `tw-core` attaches to Tidewatch by its README,
 * though its folder name matches no project.
 */
export const README_TITLES: Record<string, string> = {
  "tw-core": "Tidewatch",
  "ferry-times": "Harbor Map",
  ledger: "Ledgerline",
};

const slug = (s: string) =>
  s
    .toLowerCase()
    .replace(/\.git$/, "")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
const titleOf = (s: string) =>
  s
    .replace(/\.git$/i, "")
    .split(/[-_\s]+/)
    .filter(Boolean)
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
    .join(" ");

/* ------------------------------------------------------------------ */
/* Scores (spec §3.2, §3.3): the engine's rules (nv-core rank.rs,      */
/* experience.rs), so a live re-score in the browser demo reads as the */
/* host would. The fixture arrives scored by the engine itself.        */
/* ------------------------------------------------------------------ */

/** `Seniority`'s order (the Rust enum's declaration order, which `wanted_levels` sorts by). */
const ORDER: Seniority[] = ["intern", "entry", "mid", "senior", "staff", "principal", "manager", "director", "executive"];
/** The one ladder "one level away" is measured on (`experience::rung`). */
const RUNG: Record<Seniority, number> = { intern: 0, entry: 1, mid: 2, senior: 3, staff: 4, manager: 4, principal: 5, director: 5, executive: 6 };
/** The years a chosen level stands for (`experience::level_years`). */
const LEVEL_YEARS: Record<Seniority, number> = { intern: 0, entry: 1, mid: 4, senior: 7, manager: 7, staff: 10, principal: 12, director: 12, executive: 15 };
export const LEVEL_WORD: Record<Seniority, string> = {
  intern: "Intern",
  entry: "Entry",
  mid: "Mid",
  senior: "Senior",
  staff: "Staff",
  principal: "Principal",
  manager: "Manager",
  director: "Director",
  executive: "Executive",
};
const MONTHS = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/** `merge::date_range`: (first month, last month) as `year * 12 + month`, `Infinity` for an open end. */
function dateRange(dates: string): [number, number] | null {
  const words = dates
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean);
  const points: ({ y: number; m: number | null } | "open")[] = [];
  let month: number | null = null;
  for (const w of words) {
    // `merge::month_of`: `mar` and `march` are months, `marketing` is not.
    const mi = w.length >= 3 ? MONTHS.findIndex((m) => m.startsWith(w.slice(0, 3)) && (m.startsWith(w) || w === "sept")) : -1;
    if (mi >= 0) month = mi;
    else if (/^\d{4}$/.test(w) && Number(w) >= 1950 && Number(w) <= 2100) {
      points.push({ y: Number(w), m: month });
      month = null;
    } else if (/^\d{1,2}$/.test(w) && Number(w) >= 1 && Number(w) <= 12) month = Number(w) - 1;
    else if (["present", "current", "now", "today", "ongoing"].includes(w)) {
      points.push("open");
      month = null;
    } else month = null;
  }
  const first = points[0];
  const last = points[points.length - 1];
  if (first === undefined || first === "open" || last === undefined) return null;
  const start = first.y * 12 + (first.m ?? 0);
  const end = last === "open" ? Infinity : last.y * 12 + (last.m ?? 11);
  return [start, Math.max(start, end)];
}

/**
 * The user's years of experience from the bank's jobs (`experience::years_of_experience`):
 * months held at once count once, an internship at half; `null` while the bank is empty.
 */
export function yearsOfWork(notes: readonly Pick<ProjectNote, "kind" | "dates" | "role">[], nowMs: number): number | null {
  if (notes.length === 0) return null;
  const d = new Date(nowMs);
  const thisMonth = d.getUTCFullYear() * 12 + d.getUTCMonth();
  const months = new Map<number, number>();
  for (const n of notes) {
    if (n.kind !== "job") continue;
    const r = dateRange(n.dates);
    if (!r) continue;
    const end = Math.min(r[1], thisMonth);
    const weight = /\b(intern|internship|coop|co[\s-]op)\b/i.test(n.role) ? 0.5 : 1;
    for (let m = Math.max(r[0], end - 720); m <= end; m++) months.set(m, Math.max(months.get(m) ?? 0, weight));
  }
  let sum = 0;
  for (const w of months.values()) sum += w;
  return sum / 12;
}

/** The levels wanted (`experience::wanted_levels`): the user's, else worked out from years; empty: every level. */
export function wantedLevels(prefs: Pick<Preferences, "levels">, years: number | null): Seniority[] {
  if (prefs.levels.length > 0) return ORDER.filter((l) => prefs.levels.includes(l));
  if (years === null) return [];
  if (years < 2) return ["intern", "entry", "mid"];
  if (years < 5) return ["entry", "mid", "senior"];
  if (years < 9) return ["mid", "senior", "staff"];
  return ["senior", "staff", "principal", "manager", "director", "executive"];
}

/** The years the experience rule compares against (`experience::effective_years`). */
export function effectiveYears(prefs: Pick<Preferences, "levels">, years: number | null): number | null {
  const floor = prefs.levels.length > 0 ? Math.max(...prefs.levels.map((l) => LEVEL_YEARS[l])) : null;
  if (years !== null && floor !== null) return Math.max(years, floor);
  return years ?? floor;
}

/** The level part (`rank::level_share`): its share and its note. */
export function levelShare(level: Seniority | null, wanted: readonly Seniority[]): [number, string] {
  if (wanted.length === 0) return [1, level ? `${LEVEL_WORD[level]}; any level` : "Any level"];
  if (level === null) return [0.5, "Level not stated"];
  if (wanted.includes(level)) return [1, `${LEVEL_WORD[level]}, a level you want`];
  const away = Math.min(...wanted.map((w) => Math.abs(RUNG[w] - RUNG[level])));
  return away <= 1 ? [0.5, `${LEVEL_WORD[level]}, one level from yours`] : [0, `${LEVEL_WORD[level]}, beyond your levels`];
}

/** The skills part (`rank::skills_share`) from (had, of) required and preferred: its share and note. */
export function skillsShare(must: [number, number], nice: [number, number]): [number, string] {
  const [hm, nm] = must;
  const [hn, nn] = nice;
  if (nm > 0) {
    const bonus = nn > 0 ? (0.1 * hn) / nn : 0;
    return [Math.min(1, hm / nm + bonus), nn > 0 ? `${hm} of ${nm} required, ${hn} of ${nn} preferred` : `${hm} of ${nm} required`];
  }
  if (nn > 0) return [hn / nn, `None required; ${hn} of ${nn} preferred`];
  return [0.5, "No skills stated"];
}

type Weights = MatchRules["weights"];
export const DEFAULT_WEIGHTS: Weights = { title: 40, skills: 20, mode: 10, location: 10, level: 10, freshness: 5, base: 5 };

/** The weights scaled to sum to 100 (`rank::normalised`; all zero: the defaults). */
export function normalised(w: Weights): Weights {
  const parts = [w.title, w.skills, w.mode, w.location, w.level, w.freshness, w.base];
  const use = parts.every((v) => v === 0) ? DEFAULT_WEIGHTS : w;
  const sum = use.title + use.skills + use.mode + use.location + use.level + use.freshness + use.base;
  const k = (v: number) => (v * 100) / sum;
  return { title: k(use.title), skills: k(use.skills), mode: k(use.mode), location: k(use.location), level: k(use.level), freshness: k(use.freshness), base: k(use.base) };
}

const round2 = (n: number) => Math.round(n * 100) / 100;
const ratio = (p: MatchPart) => (p.max > 0 ? Math.max(0, Math.min(1, p.points / p.max)) : 0);
export const fitOf = (total: number) => (total >= 75 ? 4 : total >= 55 ? 3 : total >= 35 ? 2 : 1);

/** A breakdown from each part's share (0 to 1) and note, weighed like the engine: parts and total to cents. */
export function weigh(
  shares: Record<"title" | "skills" | "mode" | "location" | "level" | "freshness", [number, string]>,
  weights: Weights,
  scoredAt: string,
): MatchBreakdown {
  const w = normalised(weights);
  const part = (k: keyof typeof shares): MatchPart => ({ points: round2(shares[k][0] * w[k]), max: round2(w[k]), note: shares[k][1] });
  const b = { title: part("title"), skills: part("skills"), mode: part("mode"), location: part("location"), level: part("level"), freshness: part("freshness"), base: round2(w.base) };
  const total = round2(b.title.points + b.skills.points + b.mode.points + b.location.points + b.level.points + b.freshness.points + b.base);
  return { ...b, total, fit: fitOf(total), scoredAt };
}

/**
 * One job's breakdown with these weights and wanted levels: every part keeps how much of it the
 * job earned (its share) and its note; the level part is worked out again.
 */
export function rescore(b: MatchBreakdown, level: Seniority | null, rules: Pick<MatchRules, "weights">, wanted: readonly Seniority[]): MatchBreakdown {
  const keep = (p: MatchPart): [number, string] => [ratio(p), p.note];
  return weigh(
    { title: keep(b.title), skills: keep(b.skills), mode: keep(b.mode), location: keep(b.location), level: levelShare(level, wanted), freshness: keep(b.freshness) },
    rules.weights,
    b.scoredAt,
  );
}

type Ruled = { rule: NonNullable<JobCard["hardRule"]>; note: string };

/**
 * The rule-out a job has under these rules (`rank::rule_of`, in its order). Mode, sponsorship
 * and salary are the engine's and stay as it gave them (`was`); the country rule is the engine's
 * too and only follows its switch; experience and level are worked out here.
 */
export function ruleOut(
  facts: { seniority: Seniority | null; yearsMin: number | null },
  was: Ruled | null,
  rules: Pick<MatchRules, "experienceGapYears" | "ruleOutLevels" | "ruleOutOtherCountries">,
  prefs: Pick<Preferences, "levels">,
  years: number | null,
): Ruled | null {
  if (was && (was.rule === "mode" || was.rule === "sponsorship" || was.rule === "salary")) return was;
  if (was?.rule === "country" && rules.ruleOutOtherCountries) return was;
  const gap = rules.experienceGapYears;
  const have = effectiveYears(prefs, years);
  if (gap !== null && have !== null && facts.yearsMin !== null && facts.yearsMin > have + gap) return { rule: "experience", note: `Asks ${facts.yearsMin}+ years` };
  const wanted = wantedLevels(prefs, years);
  if (rules.ruleOutLevels && facts.seniority !== null && wanted.length > 0 && RUNG[facts.seniority] > Math.max(...wanted.map((l) => RUNG[l])) + 1) {
    return { rule: "level", note: `${LEVEL_WORD[facts.seniority]} role, above your level` };
  }
  return null;
}

type ScoredJob = { card: JobCard; facts: { seniority: Seniority | null; yearsMin: number | null }; breakdown: MatchBreakdown };

/* ------------------------------------------------------------------ */
/* Handlers                                                           */
/* ------------------------------------------------------------------ */

export function handlers(ctx: MockCtx, base: Handlers): Partial<Handlers> {
  const { db } = ctx;
  const flags = ctx.flagList("looking");

  /* ---------------- flags applied once ---------------- */

  if (ctx.flag("oldanswers") !== undefined) {
    const p = db.bank.view.profile;
    db.bank.view.profile = {
      ...p,
      salary: "$170,000 a year",
      salaryRule: null,
      startDate: "One month after an offer",
      startRule: null,
      hearAbout: "A friend at the company",
      hearAboutOrder: [],
      selfRatings: "Advanced",
      ratingRule: null,
    };
  }
  if (flags.includes("ten")) {
    db.settings.preferences.roles = [
      "Platform Engineer",
      "Backend Engineer",
      "Site Reliability Engineer",
      "Infrastructure Engineer",
      "Developer Platform Engineer",
      "Software Engineer, Infrastructure",
      "Cloud Engineer",
      "Backend Engineer, Payments",
      "Production Engineer",
      "Systems Engineer",
    ];
    db.settings.preferences.locations = ["Seattle, WA", "Tacoma, WA", "Portland, OR", "Bellevue, WA", "Redmond, WA", "Vancouver, BC", "Remote (US)", "Spokane, WA", "Olympia, WA", "Boise, ID"];
  }
  if (flags.includes("nolevels")) db.settings.preferences.levels = [];
  if (ctx.flag("repos") === "r4") seedRepos(db, ctx.nowIso());

  /* ---------------- scores and rule-outs ---------------- */

  // The rule each job had from the engine (or the generator) when the mock started: the
  // engine's mode, sponsorship, salary and country rule-outs are kept; the rest follow the rules.
  const jobs = db.jobs as unknown as ScoredJob[];
  const was = new Map<string, Ruled | null>(jobs.map((j) => [j.card.key, j.card.hardRule ? { rule: j.card.hardRule, note: j.card.hardNote } : null]));
  const score = () => {
    const rules = db.settings.matchRules;
    const prefs = db.settings.preferences;
    const years = yearsOfWork(db.bank.view.notes, ctx.nowMs());
    const wanted = wantedLevels(prefs, years);
    for (const j of jobs) {
      j.breakdown = rescore(j.breakdown, j.facts.seniority, rules, wanted);
      j.card.score = j.breakdown.total;
      j.card.fit = j.breakdown.fit;
      const r = ruleOut(j.facts, was.get(j.card.key) ?? null, rules, prefs, years);
      j.card.hardRule = r?.rule ?? null;
      j.card.hardNote = r?.note ?? "";
    }
  };
  // Every job once at start, so generated ones (`jobs=<n>`) follow the same rules; the
  // fixture's, scored by the engine, come out as they went in (mock-r4b.test.ts).
  score();

  /**
   * Rescore after a change of rules: the catalog's cache is dropped (an empty mark) and a new
   * revision announced. Round 4 correction: as the host runs it (mock-r4fix.ts `rankPass`), after
   * its 2 s debounce and with `ranking` progress, so the window's `RANKING` can be seen.
   */
  const rerank = () =>
    rankPass(ctx, async () => {
      score();
      await base["jobs.mark"]({ keys: [], mark: "viewed" });
    });

  /* ---------------- bank failures ---------------- */

  const failing = ctx.flag("bankfail") !== undefined;
  const refuse = async () => {
    await later(600);
    throw new HostError("unavailable", "The bank file is locked by another program");
  };
  const failable = <M extends "bank.update" | "bank.confirm_skills" | "bank.dismiss_skills" | "bank.confirm_bullets" | "bank.remove_bullet">(m: M): Partial<Handlers> =>
    failing ? ({ [m]: refuse } as Partial<Handlers>) : {};

  return {
    ...failable("bank.update"),
    ...failable("bank.confirm_skills"),
    ...failable("bank.dismiss_skills"),
    ...failable("bank.confirm_bullets"),
    ...failable("bank.remove_bullet"),

    "settings.set": async (params) => {
      const before = clone(db.settings);
      const out = await base["settings.set"](params);
      const moved =
        JSON.stringify(before.matchRules) !== JSON.stringify(db.settings.matchRules) ||
        JSON.stringify(before.preferences.levels) !== JSON.stringify(db.settings.preferences.levels);
      if (moved) void rerank();
      return out;
    },

    "repos.connect": async (params) => {
      const { source, kind } = params;
      const name = source.split(/[\\/]/).filter(Boolean).pop() ?? "";
      if (kind === "local" && ctx.host().kind !== "remote") {
        if (/^missing$/i.test(name)) {
          await later(ctx.flag("slow") !== undefined ? 90_000 : 900);
          throw new HostError("not_found", "That folder does not exist on this PC.");
        }
        if (/^empty$/i.test(name)) {
          await later(ctx.flag("slow") !== undefined ? 90_000 : 1400);
          throw new HostError("bad_request", "That folder has no project files we can read.");
        }
      }
      const r = await base["repos.connect"](params);
      const repo = db.bank.repos.find((x) => x.id === r.id);
      if (!repo) return r;
      const filesOnly = kind === "local" && /sketch|draft/i.test(name);
      if (filesOnly) repo.head = "";
      if (r.mergedInto) {
        // Attached: its bullets are proposed on that project.
        const note = db.bank.view.notes.find((n) => n.id === r.mergedInto);
        if (note) note.bullets.push(proposed(`${note.id}-repo-${note.bullets.length}`, `Wrote the test suite that runs on every change to ${note.name}.`, repo.id));
      } else {
        // Nothing matched: a project of its own, every bullet proposed.
        // Round 4 correction: as the host names it now, a proper name (the README's first
        // heading, else the folder's name in words), a one-line description and the dates of
        // its history (a folder without history: none). The id stays a slug; nothing shows it.
        const id = slug(name) || "repository";
        const taken = new Set(db.bank.view.notes.map((n) => n.id));
        let nid = id;
        for (let i = 2; taken.has(nid); i++) nid = `${id}-${i}`;
        const title = README_TITLES[name.toLowerCase()] ?? (titleOf(name) || "Repository");
        db.bank.view.notes.push({
          id: nid,
          name: title,
          kind: "project",
          role: "",
          dates: filesOnly ? "" : "2024 – 2026",
          link: kind === "github" ? source.replace(/^https?:\/\//, "").replace(/\.git$/, "") : "",
          summary: filesOnly ? "Notes and scripts, read from the files alone." : "Command-line tool with tests and a setup guide.",
          skills: [],
          tech: [],
          domains: [],
          bullets: [proposed(`${nid}-core`, `Built ${title} from its first commit.`, repo.id), proposed(`${nid}-docs`, "Wrote its setup guide and the examples it ships with.", repo.id)],
          source: { kind, ref: source, lastSynced: ctx.nowIso() },
        });
        repo.noteId = nid;
      }
      ctx.emit({ type: "bank.updated", data: clone(db.bank) });
      return { ...clone(repo), mergedInto: r.mergedInto };
    },
  };
}

function proposed(id: string, text: string, sourceId: string): NoteBullet {
  // As the host writes a repository's proposal: not confirmed (never used until it is), checked
  // unless its text carries `(verify)`.
  return { id, text, verified: !/\(verify\)/i.test(text), confirmed: false, origin: { kind: "repo", sourceId } };
}

/** `repos=r4`: a repository attached to the hand-made Harbor Map, and a folder without history. */
function seedRepos(db: DemoFixture, now: string) {
  const harbor: RepoSource = { id: "repo-harbor-map", source: "C:\\Users\\demo\\code\\harbor-map", kind: "local", noteId: "harbor-map", added: now, lastSynced: now, head: "c41d9e0" };
  const sketches: RepoSource = { id: "repo-sketches", source: "C:\\Users\\demo\\code\\sketches", kind: "local", noteId: "sketches", added: now, lastSynced: now, head: "" };
  db.bank.repos.push(harbor, sketches);
  const hm = db.bank.view.notes.find((n) => n.id === "harbor-map");
  if (hm) hm.bullets.push(proposed("hm-repo-offline", "Cached the ferry timetable so the app works without signal.", harbor.id));
  db.bank.view.notes.push({
    id: "sketches",
    name: "Sketches",
    kind: "project",
    role: "",
    dates: "2026",
    link: "",
    summary: "Small tools written to try ideas out.",
    skills: [],
    tech: [],
    domains: [],
    bullets: [proposed("sk-cli", "Wrote a small command-line tool that turns tide tables into calendar files.", sketches.id)],
    source: { kind: "local", ref: sketches.source, lastSynced: now },
  });
}
