// The mock's jobs catalog (round 3): `jobs.*`, `boards.*`, `companies.*`. Owner: F (Jobs page)
// for `jobs.*` and `companies.icons`; the boards handlers are shared with G (Settings › BOARDS)
// and live here so `mock.ts` stays untouched.
//
// The catalog is the fixture's 45 jobs, all on boards the feed reads (Greenhouse, Lever, Ashby),
// plus, with `jobs=<n>`, a seeded generator up to n jobs
// (fictional companies, roles, places, pay, skills and questions). Everything the host does in
// SQL is done here in JS over a precomputed index, so the page behaves as it will against the
// host: filters, text search (every word, prefix-insensitive substring, relevance by where it
// hit), the five sorts, facet counts (each dimension with its own filter ignored), points,
// details, marks. Built once at load; a query at 20,000 jobs costs a few milliseconds, and the
// sorted result is kept for paging.
//
// Flags: `jobs=<n>`, `jobsfeed=loading|empty|failed|indexing`, `icons=none|slow`, `ruledout`.

import { toBase64 } from "./bytes";
import { DEFAULT_WEIGHTS, levelShare, skillsShare, weigh } from "./mock-r4b";
import { HostError } from "./transport";
import type {
  BoardCandidate,
  BoardStatus,
  CompanyIcon,
  CompanyInfo,
  Comp,
  DemoFixture,
  EmploymentType,
  FacetCount,
  FixtureJob,
  FormQuestion,
  JobCard,
  JobDetail,
  JobFacets,
  JobFilters,
  JobPoint,
  JobSection,
  JobSort,
  JobState,
  Portal,
  PostingFlag,
  QuestionCoverage,
  Seniority,
  Skill,
  SkillMark,
  WorkMode,
} from "./gen";
import { clone, type MockCtx, type MockHandlers } from "./mock-types";

/** Flags this module reads. */
export const JOBS_FLAGS: Record<string, string> = {
  jobs: "number of jobs in the catalog: the fixture's 45 plus a seeded generator up to n (6500, 20000)",
  jobsfeed: "loading (jobs.search never answers) · empty (nothing matches) · failed (jobs.search fails) · indexing (INDEXING n OF m, rows arrive every 1.5 s)",
  icons: "none (no company has an icon: letter tiles) · slow (companies.icons takes 2 s)",
  ruledout: "present: more jobs fail a hard rule (on-site far away, low pay)",
  boards: "failing (a board's sweep fails) · empty (no boards) (owner G reads it in Settings)",
};

type Methods =
  | "jobs.search"
  | "jobs.points"
  | "jobs.get"
  | "jobs.mark"
  | "jobs.seen"
  | "boards.list"
  | "boards.resolve"
  | "boards.add"
  | "boards.remove"
  | "companies.icons"
  | "companies.set_domain";

const DAY = 86_400_000;
/** The field drawing takes at most this many points. */
export const POINTS_MAX = 6000;

/* ------------------------------------------------------------------ */
/* Seeded randomness                                                  */
/* ------------------------------------------------------------------ */

/** mulberry32: a small, fast, seeded generator (0 <= x < 1). */
export function seeded(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function hash(s: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h;
}

const pick = <T,>(rng: () => number, list: readonly T[]): T => list[Math.floor(rng() * list.length)];

function weighted<T>(rng: () => number, list: readonly (readonly [T, number])[]): T {
  const total = list.reduce((s, [, w]) => s + w, 0);
  let r = rng() * total;
  for (const [v, w] of list) {
    r -= w;
    if (r < 0) return v;
  }
  return list[list.length - 1][0];
}

/* ------------------------------------------------------------------ */
/* The generator's vocabulary (all fictional)                         */
/* ------------------------------------------------------------------ */

const NAME_A = ["Ash", "Bram", "Cinder", "Dun", "Ember", "Fen", "Gale", "Heron", "Iver", "Juni", "Kestle", "Lark", "Moor", "Nettle", "Oriel", "Pell", "Quill", "Rook", "Sedge", "Tarn", "Umber", "Vell", "Wren", "Yarrow", "Thistle", "Cobble", "Marl", "Lumen"];
const NAME_B = ["field", "mere", "wick", "stone", "hollow", "brook", "gate", "line", "crest", "ford", "vale", "loft", "reach", "wharf"];
const NAME_C = ["", "", "", " Labs", " Health", " Pay", " Systems", " Freight", " Analytics", " Bio", " Energy", " Studio", " Robotics", " Grid"];

const ROLE_CORE: [string, "match" | "near" | "other"][] = [
  ["Platform Engineer", "match"],
  ["Backend Engineer", "match"],
  ["Site Reliability Engineer", "near"],
  ["Infrastructure Engineer", "near"],
  ["Cloud Engineer", "near"],
  ["DevOps Engineer", "near"],
  ["Developer Tools Engineer", "near"],
  ["Software Engineer", "near"],
  ["Data Engineer", "other"],
  ["Frontend Engineer", "other"],
  ["Full-Stack Engineer", "other"],
  ["Security Engineer", "other"],
  ["Machine Learning Engineer", "other"],
  ["Mobile Engineer", "other"],
  ["Product Engineer", "other"],
];
const ROLE_TEAM = ["", "", "", "", ", Payments", ", Billing", ", Data", ", Identity", ", Search", ", Core", ", Observability", ", Storage", ", Growth"];
const TEAMS = ["Platform", "Core", "Payments", "Data", "Infrastructure", "Developer Experience", "Reliability", "Identity", "Search", "Billing", "Storage", "Growth"];

/** Seniority prefix → level (null: the title is silent). */
const LEVELS: [string, Seniority | null, number][] = [
  ["", null, 20],
  ["", "mid", 18],
  ["Senior ", "senior", 26],
  ["Staff ", "staff", 9],
  ["Principal ", "principal", 3],
  ["Junior ", "entry", 6],
  ["Associate ", "entry", 3],
  ["Lead ", "manager", 3],
  ["Engineering Manager, ", "manager", 3],
  ["Director of ", "director", 1.2],
  ["", "intern", 1.2],
];

type Place = { location: string; country: string | null; region: string | null; near: boolean; remote: boolean; eu: boolean };
const PLACES: [Place, number][] = [
  [{ location: "Seattle, WA", country: "US", region: "WA", near: true, remote: false, eu: false }, 14],
  [{ location: "Tacoma, WA", country: "US", region: "WA", near: true, remote: false, eu: false }, 4],
  [{ location: "Bellevue, WA", country: "US", region: "WA", near: true, remote: false, eu: false }, 5],
  [{ location: "Portland, OR", country: "US", region: "OR", near: false, remote: false, eu: false }, 5],
  [{ location: "San Francisco, CA", country: "US", region: "CA", near: false, remote: false, eu: false }, 9],
  [{ location: "New York, NY", country: "US", region: "NY", near: false, remote: false, eu: false }, 8],
  [{ location: "Austin, TX", country: "US", region: "TX", near: false, remote: false, eu: false }, 4],
  [{ location: "Denver, CO", country: "US", region: "CO", near: false, remote: false, eu: false }, 3],
  [{ location: "Chicago, IL", country: "US", region: "IL", near: false, remote: false, eu: false }, 3],
  [{ location: "Boston, MA", country: "US", region: "MA", near: false, remote: false, eu: false }, 3],
  [{ location: "Toronto, ON", country: "CA", region: "ON", near: false, remote: false, eu: false }, 3],
  [{ location: "Vancouver, BC", country: "CA", region: "BC", near: false, remote: false, eu: false }, 3],
  [{ location: "London, UK", country: "GB", region: null, near: false, remote: false, eu: false }, 4],
  [{ location: "Berlin, Germany", country: "DE", region: null, near: false, remote: false, eu: true }, 3],
  [{ location: "Amsterdam, Netherlands", country: "NL", region: null, near: false, remote: false, eu: true }, 2],
  [{ location: "Dublin, Ireland", country: "IE", region: null, near: false, remote: false, eu: true }, 2],
  [{ location: "Remote (US)", country: "US", region: null, near: true, remote: true, eu: false }, 16],
  [{ location: "Remote (EU)", country: null, region: null, near: false, remote: true, eu: true }, 3],
  [{ location: "Remote", country: null, region: null, near: true, remote: true, eu: false }, 6],
];

/** The systems the host's feed reads (nv-host `feed_reads`); every other board is refused. */
export const FEED_PORTALS: readonly Portal[] = ["greenhouse", "lever", "ashby"];
export const feedReads = (portal: Portal): boolean => FEED_PORTALS.includes(portal);

// Generated companies' boards: only the systems the feed reads.
const PORTALS: [Portal, number][] = [
  ["greenhouse", 44],
  ["lever", 18],
  ["ashby", 15],
];

const SKILL_POOL = [
  "Go", "Rust", "Python", "TypeScript", "Kubernetes", "AWS", "GCP", "Terraform", "Postgres", "Kafka", "gRPC", "Prometheus",
  "Envoy", "Docker", "Linux", "React", "GraphQL", "Redis", "Datadog", "Pulumi", "Java", "Scala", "Spark", "Airflow",
  "Snowflake", "Swift", "Kotlin", "SQL", "Helm", "OpenTelemetry", "GitHub Actions", "Node.js", "Grafana", "Azure", "C++",
];

/** Pay by level (annual USD, low end range). */
const PAY: Record<Seniority, [number, number]> = {
  intern: [45, 70],
  entry: [95, 125],
  mid: [135, 165],
  senior: [160, 190],
  staff: [195, 230],
  principal: [225, 265],
  manager: [185, 220],
  director: [230, 280],
  executive: [260, 320],
};

const YEARS: Record<Seniority, number | null> = {
  intern: null,
  entry: 1,
  mid: 3,
  senior: 5,
  staff: 8,
  principal: 10,
  manager: 6,
  director: 10,
  executive: 12,
};

const LEVEL_WORD: Record<Seniority, string> = {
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

/* ------------------------------------------------------------------ */
/* Generation                                                         */
/* ------------------------------------------------------------------ */

export type GenOptions = {
  /** The demo clock now (ms). */
  now: number;
  /** The last `jobs.seen` (ms): jobs first seen after it are new. */
  seen: number;
  /** `ruledout`: far more on-site jobs far away and low pay. */
  ruledOut: boolean;
  /** The user's confirmed skills (the overlap). */
  skills: Skill[];
  seed?: number;
  /** Companies already in the catalog (the fixture's), kept and added to. */
  companies?: CompanyInfo[];
  /** Company ids that hire only through a system the feed does not read: no jobs for them. */
  gated?: readonly string[];
  /** The levels the level part is scored against (default the demo persona's, mid and senior). */
  levels?: readonly Seniority[];
};

const k = (n: number) => `$${Math.round(n / 1000)}K`;
const eur = (n: number) => `€${Math.round(n / 1000)}K`;

function skillIndex(skills: Skill[]): Map<string, Skill> {
  const by = new Map<string, Skill>();
  for (const s of skills) {
    if (!s.confirmed) continue;
    by.set(s.name.toLowerCase(), s);
    for (const a of s.aliases) by.set(a.toLowerCase(), s);
  }
  return by;
}

function slug(name: string): string {
  return name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
}

/** `count` fictional companies, stable for a seed. */
export function makeCompanies(count: number, seed = 7): CompanyInfo[] {
  const rng = seeded(seed);
  const names = new Set<string>();
  const out: CompanyInfo[] = [];
  let guard = 0;
  while (out.length < count && guard++ < count * 40) {
    const name = `${pick(rng, NAME_A)}${pick(rng, NAME_B)}${pick(rng, NAME_C)}`;
    if (names.has(name)) continue;
    names.add(name);
    const id = slug(name);
    out.push({ id, name, domain: `${id.split("-")[0]}.example`, domainSource: "board", iconState: "none", iconEtag: null });
  }
  return out;
}

const QUESTION_BANK: FormQuestion[] = [
  { id: "resume", label: "Resume/CV", required: true, type: "file" },
  { id: "first_name", label: "First name", required: true, type: "text" },
  { id: "last_name", label: "Last name", required: true, type: "text" },
  { id: "email", label: "Email", required: true, type: "text" },
  { id: "phone", label: "Phone", required: false, type: "text" },
  { id: "linkedin", label: "LinkedIn profile", required: false, type: "text" },
  { id: "work_auth", label: "Are you legally authorized to work in the United States?", required: true, type: "select", options: ["Yes", "No"] },
  { id: "sponsor", label: "Will you now or in the future require sponsorship?", required: true, type: "select", options: ["Yes", "No"] },
  { id: "start", label: "Earliest start date?", required: false, type: "text" },
  { id: "why", label: "Why do you want to work here?", required: true, type: "longtext" },
  { id: "hear", label: "How did you hear about us?", required: false, type: "select", options: ["Job board", "Referral", "Other"] },
  { id: "privacy", label: "I agree to the candidate privacy notice", required: true, type: "boolean" },
  { id: "pronouns", label: "Pronouns", required: false, type: "text" },
];

/** The generated catalog beyond the fixture: `count` jobs, keys unique, best effort realism. */
export function generateJobs(count: number, opts: GenOptions): { jobs: FixtureJob[]; companies: CompanyInfo[] } {
  const rng = seeded(opts.seed ?? 0x6a0b);
  const companies = [...(opts.companies ?? [])];
  const fresh = makeCompanies(Math.max(12, Math.min(420, Math.round(count / 48))), (opts.seed ?? 0x6a0b) ^ 0x51);
  const known = new Set(companies.map((c) => c.id));
  for (const c of fresh) if (!known.has(c.id)) companies.push(c);
  // Each company has one board on one portal, and a weight (some hire a lot).
  const gated = new Set(opts.gated ?? []);
  const homes = companies.filter((c) => !gated.has(c.id)).map((c) => ({
    company: c,
    portal: weighted(rng, PORTALS),
    weight: 0.3 + rng() * rng() * 6,
    team: pick(rng, TEAMS),
  }));
  const totalWeight = homes.reduce((s, h) => s + h.weight, 0);
  const chooseHome = () => {
    let r = rng() * totalWeight;
    for (const h of homes) {
      r -= h.weight;
      if (r < 0) return h;
    }
    return homes[homes.length - 1];
  };

  const mine = skillIndex(opts.skills);
  const jobs: FixtureJob[] = [];
  const onsiteShare = opts.ruledOut ? 0.58 : 0.4;

  for (let i = 0; i < count; i++) {
    const home = chooseHome();
    const c = home.company;
    const [core, coreKind] = pick(rng, ROLE_CORE);
    const [prefix, level] = weighted(
      rng,
      LEVELS.map((l) => [l, l[2]] as const),
    );
    // Managers and directors lead a team rather than hold the title.
    const leads = prefix === "Engineering Manager, " || prefix === "Director of ";
    const roleBase = level === "intern" ? `${core} Intern` : leads ? (prefix === "Director of " ? "Director of Engineering" : "Engineering Manager") : `${prefix}${core}`;
    const role = `${roleBase}${level === "intern" ? "" : pick(rng, ROLE_TEAM)}`;
    const kind = leads ? "other" : coreKind;
    const place = weighted(rng, PLACES);
    const mode: WorkMode | null = place.remote ? "remote" : rng() < 0.12 ? null : rng() < onsiteShare ? "onsite" : "hybrid";
    const employment: EmploymentType | null =
      level === "intern" ? "internship" : weighted<EmploymentType | null>(rng, [["fullTime", 85], ["contract", 7], ["partTime", 2], ["temporary", 1], [null, 5]]);

    // Age: most jobs are recent; a long tail past 30 days.
    const ageRaw = -Math.log(1 - rng()) * 9;
    const ageDays = rng() < 0.02 ? null : Math.min(46, ageRaw);
    const postedMs = ageDays === null ? null : opts.now - ageDays * DAY;
    const firstSeenMs = postedMs === null ? opts.now - 5 * DAY : Math.min(opts.now, postedMs + rng() * 4 * 3_600_000);

    // Pay (70% state it).
    let comp: Comp | null = null;
    const lvl: Seniority = level ?? "mid";
    if (rng() < 0.7) {
      const [lo, hi] = PAY[lvl];
      const shift = opts.ruledOut ? 0.82 : 1;
      const low = Math.round((lo + rng() * (hi - lo)) * shift) * 1000;
      const high = low + Math.round(15 + rng() * 40) * 1000;
      const euro = place.eu;
      comp = {
        display: euro ? `${eur(low)} – ${eur(high)}` : `${k(low)} – ${k(high)}`,
        low,
        high,
        currency: euro ? "EUR" : place.country === "GB" ? "GBP" : "USD",
      };
      if (comp.currency === "GBP") comp.display = comp.display.replace(/\$/g, "£");
    }

    // Skills: must and nice keywords; the overlap with the user's confirmed skills.
    const n = 5 + Math.floor(rng() * 6);
    const pool = [...SKILL_POOL];
    const tech: string[] = [];
    for (let s = 0; s < n && pool.length; s++) tech.push(pool.splice(Math.floor(rng() * pool.length), 1)[0]);
    const mustN = Math.max(2, Math.round(tech.length * 0.65));
    const must = tech.slice(0, mustN);
    const nice = tech.slice(mustN);
    const have: { skillId: string; spelled: string }[] = [];
    const missingMust: string[] = [];
    const missingNice: string[] = [];
    for (const t of must) {
      const s = mine.get(t.toLowerCase());
      if (s) have.push({ skillId: s.id, spelled: t });
      else missingMust.push(t);
    }
    for (const t of nice) {
      const s = mine.get(t.toLowerCase());
      if (s) have.push({ skillId: s.id, spelled: t });
      else missingNice.push(t);
    }
    const haveMust = must.length - missingMust.length;

    // The score, part by part, as the engine weighs it (round 4: title 40, skills 20, mode 10,
    // location 10, level 10, freshness 5, base 5, each part's share of its weight, the
    // engine's notes). The level part is against the demo persona's levels until mock-r4b
    // re-scores every job against the settings at start.
    const ageH = ageDays === null ? null : ageDays * 24;
    const breakdown = weigh(
      {
        title: kind === "match" ? [1, "Exact title"] : kind === "near" ? [0.7, "Close title"] : [0.2, "A few title words"],
        skills: skillsShare([haveMust, must.length], [nice.length - missingNice.length, nice.length]),
        mode:
          mode === null
            ? [0.4, "Mode not stated"]
            : mode === "onsite"
              ? [0.5, "On-site (not asked for)"]
              : [1, mode === "remote" ? "Remote" : "Hybrid"],
        location: place.near ? [1, place.location.split(",")[0]] : mode === "remote" ? [1, "Remote"] : [0.5, "Would relocate"],
        level: levelShare(level, opts.levels ?? ["mid", "senior"]),
        freshness:
          ageH === null ? [0.3, "Date not stated"] : [ageH <= 24 ? 1 : ageH <= 72 ? 0.7 : ageH <= 168 ? 0.4 : 0.1, ageDays !== null && ageDays < 1 ? "Posted today" : `Posted ${Math.floor(ageDays ?? 0)}d ago`],
      },
      DEFAULT_WEIGHTS,
      "",
    );
    const { total, fit } = breakdown;

    // Hard rules, as the engine words them under the demo persona's preferences (remote or
    // hybrid; $150K). Experience and level rule-outs are added by mock-r4b at start.
    let hardRule: JobCard["hardRule"] = null;
    let hardNote = "";
    if (mode === "onsite" && !place.near) {
      hardRule = "mode";
      hardNote = "On-site only";
    } else if (comp && comp.currency === "USD" && comp.high !== null && comp.high < 150_000) {
      hardRule = "salary";
      hardNote = "Top of range below your minimum";
    }
    const clearance = place.country === "US" && rng() < 0.03;
    const sponsorship = rng() < 0.1 ? ("offers" as const) : rng() < 0.05 ? ("refuses" as const) : null;
    const flags: PostingFlag[] = [];
    if (clearance) flags.push({ kind: "clearance", note: "Active security clearance", hard: true });
    const years = YEARS[lvl];
    if (years !== null && years >= 8) flags.push({ kind: "experience", note: `Asks for ${years}+ years of experience`, hard: false });

    const reasons: string[] = [];
    if (kind === "match") reasons.push("Title match");
    if (mode === "remote") reasons.push("Remote");
    else if (place.near) reasons.push(place.location.split(",")[0]);
    if (haveMust >= 3) reasons.push(`${haveMust} skills`);

    const id = String(100000 + Math.floor(rng() * 899999));
    const board = c.id.split("-")[0];
    const key = `${home.portal}:${board}:${id}-${i}`;
    // A fictional address (`.example`), never a real job board's.
    const host = `careers.${c.domain ?? `${c.id}.example`}`;

    const state: JobState = firstSeenMs > opts.seen && rng() < 0.9 ? "new" : rng() < 0.03 ? "saved" : rng() < 0.012 ? "hidden" : "viewed";
    const questionsKnown = home.portal === "greenhouse" || home.portal === "ashby" ? rng() < 0.75 : false;
    const questions = questionsKnown ? QUESTION_BANK.filter((q, qi) => qi < 6 || hash(`${key}${q.id}`) % 3 !== 0) : [];

    const dup = i > 40 && rng() < 0.01 ? jobs[jobs.length - 1 - Math.floor(rng() * 20)] : null;
    const closed = rng() < 0.03 ? opts.now - Math.floor(rng() * 9) * DAY : null;

    const card: JobCard = {
      key,
      company: c.name,
      companyId: c.id,
      iconEtag: null,
      role: dup ? dup.card.role : role,
      location: dup ? dup.card.location : place.location,
      facts: {
        seniority: level,
        employment,
        workMode: mode,
        country: place.country,
        comp: comp ? comp.display : null,
        yearsMin: level ? years : null,
      },
      posted: postedMs === null ? null : new Date(postedMs).toISOString().replace(/\.\d{3}Z$/, "Z"),
      fit,
      score: total,
      reasons: reasons.slice(0, 3),
      have: haveMust,
      missingMust: missingMust.length,
      hardRule,
      hardNote,
      closed: closed !== null,
      state,
      saved: state === "saved",
      applicationId: null,
      portal: home.portal,
      // Round 5: generated jobs were never applied to before.
      appliedBefore: null,
    };
    jobs.push({
      card,
      facts: {
        seniority: level,
        employment,
        yearsMin: level ? years : null,
        yearsMax: level && years !== null && rng() < 0.3 ? years + 4 : null,
        country: place.country,
        region: place.region,
        workMode: mode,
        department: "Engineering",
        team: rng() < 0.8 ? home.team : "",
        requisitionId: rng() < 0.4 ? `REQ-${id}` : "",
        comp,
        sponsorship,
        clearance,
        must,
        nice,
        tech,
        tools: [],
        domains: [],
        essayPrompts: [],
        flags,
        applyHost: host,
      },
      breakdown: {
        ...breakdown,
        scoredAt: new Date(opts.now - (2 + rng() * 40) * 3_600_000).toISOString().replace(/\.\d{3}Z$/, "Z"),
      },
      overlap: { have, missingMust, missingNice },
      url: `https://${host}/jobs/${id}`,
      applyUrl: `https://${host}/jobs/${id}/apply`,
      // Written on demand (jobs.get): 20,000 descriptions would be dead weight.
      description: "",
      questionsKnown,
      questions,
      firstSeen: new Date(firstSeenMs).toISOString().replace(/\.\d{3}Z$/, "Z"),
      closed: closed === null ? null : new Date(closed).toISOString().replace(/\.\d{3}Z$/, "Z"),
      dupOf: dup ? dup.card.key : null,
    });
  }
  return { jobs, companies };
}

/** A believable description for a generated job, in the fixture's plain format. */
export function describe(j: FixtureJob): string {
  const c = j.card;
  const f = j.facts;
  const team = f.team || "Engineering";
  const lines = [
    `${c.company} is hiring a ${c.role} (${c.location}).`,
    "",
    "About the team:",
    `The ${team} team builds and runs what the rest of ${c.company} ships on. You will join a small group that owns its services end to end, from design to on-call.`,
    "",
    "What you'll do:",
    "- Design, build and operate production services",
    "- Work closely with product and design",
    "- Improve reliability, cost and developer experience",
    "- Share on-call with your team",
    "",
    "What you'll need:",
    ...(f.yearsMin ? [`- ${f.yearsMin}+ years of professional experience`] : []),
    ...f.must.map((m) => `- ${m}`),
    "",
    ...(f.nice.length ? ["Nice to have:", ...f.nice.map((m) => `- ${m}`), ""] : []),
    "Benefits:",
    "- Health, dental and vision cover",
    "- A yearly learning budget",
    ...(f.comp ? [`- Pay range ${f.comp.display}`] : []),
  ];
  return lines.join("\n");
}

/* ------------------------------------------------------------------ */
/* The index: filter, search, sort, facets                            */
/* ------------------------------------------------------------------ */

type Entry = {
  job: FixtureJob;
  postedMs: number;
  compHigh: number;
  companyLower: string;
  roleLower: string;
  hay: string;
};

function entryOf(job: FixtureJob): Entry {
  const c = job.card;
  const f = job.facts;
  const posted = c.posted ? Date.parse(c.posted) : NaN;
  return {
    job,
    postedMs: Number.isFinite(posted) ? posted : -1,
    compHigh: f.comp?.high ?? -1,
    companyLower: c.company.toLowerCase(),
    roleLower: c.role.toLowerCase(),
    hay: `${c.role} ${c.company} ${c.location} ${f.team} ${f.department} ${f.tech.join(" ")} ${f.must.join(" ")}`.toLowerCase(),
  };
}

// Facet dimensions (bit i: the job fails that dimension's filter).
const D_MODE = 1;
const D_LEVEL = 2;
const D_TYPE = 4;
const D_COUNTRY = 8;
const D_COMPANY = 16;
const D_PORTAL = 32;
const D_STATE = 64;
const D_ELIG = 128;
const D_BASE = 256;

function words(query: string): string[] {
  return query.toLowerCase().split(/[^\p{L}\p{N}+#.]+/u).filter(Boolean);
}

/** Every filter on one job, as a mask of the dimensions it fails (0: it matches). */
function failures(e: Entry, w: string[], f: JobFilters, now: number): number {
  const c = e.job.card;
  const facts = e.job.facts;
  let m = 0;
  if (f.eligibility === "eligible" ? c.hardRule !== null : f.eligibility === "onlyRuledOut" ? c.hardRule === null : false) m |= D_ELIG;
  if (!f.includeClosed && e.job.closed) m |= D_BASE;
  if (!f.includeDuplicates && e.job.dupOf) m |= D_BASE;
  if (f.states.length === 0 ? c.state === "hidden" : !f.states.includes(c.state)) m |= D_STATE;
  if (f.savedOnly && !c.saved) m |= D_STATE;
  if (f.hideApplied && c.state === "applied") m |= D_STATE;
  if (f.workModes.length && !(c.facts.workMode && f.workModes.includes(c.facts.workMode))) m |= D_MODE;
  if (f.seniority.length && !(c.facts.seniority && f.seniority.includes(c.facts.seniority))) m |= D_LEVEL;
  if (f.employment.length && !(c.facts.employment && f.employment.includes(c.facts.employment))) m |= D_TYPE;
  if (f.countries.length && !(c.facts.country && f.countries.includes(c.facts.country))) m |= D_COUNTRY;
  if (f.companies.length && !f.companies.includes(c.companyId)) m |= D_COMPANY;
  if (f.portals.length && !f.portals.includes(c.portal)) m |= D_PORTAL;
  if (f.boards.length && !f.boards.includes(c.key.split(":")[1] ?? "")) m |= D_BASE;
  if (f.minFit !== null && c.fit < f.minFit) m |= D_BASE;
  if (f.excludeClearance && facts.clearance) m |= D_BASE;
  if (f.sponsorshipOk && facts.sponsorship !== "offers") m |= D_BASE;
  if (f.salaryMin !== null && !(e.compHigh >= f.salaryMin)) m |= D_BASE;
  if (f.postedWithinDays !== null && !(e.postedMs >= 0 && now - e.postedMs <= f.postedWithinDays * DAY)) m |= D_BASE;
  if (f.yearsMax !== null && facts.yearsMin !== null && facts.yearsMin > f.yearsMax) m |= D_BASE;
  if (w.length) {
    for (const x of w) {
      if (!e.hay.includes(x)) {
        m |= D_BASE;
        break;
      }
    }
  }
  return m;
}

/** Where the words hit: the role counts most, then the company, then the rest. */
function relevance(e: Entry, w: string[]): number {
  let r = 0;
  for (const x of w) {
    if (e.roleLower.includes(x)) r += e.roleLower.startsWith(x) || e.roleLower.includes(` ${x}`) ? 4 : 3;
    else if (e.companyLower.includes(x)) r += 2;
    else r += 1;
  }
  if (w.length > 1 && e.roleLower.includes(w.join(" "))) r += 3;
  return r;
}

function compare(sort: JobSort, rel: Map<Entry, number> | null) {
  const best = (a: Entry, b: Entry) =>
    b.job.card.fit - a.job.card.fit || b.job.card.score - a.job.card.score || b.postedMs - a.postedMs || (a.job.card.key < b.job.card.key ? -1 : a.job.card.key > b.job.card.key ? 1 : 0);
  switch (sort) {
    case "newest":
      return (a: Entry, b: Entry) => b.postedMs - a.postedMs || best(a, b);
    case "salary":
      return (a: Entry, b: Entry) => b.compHigh - a.compHigh || best(a, b);
    case "company":
      return (a: Entry, b: Entry) => (a.companyLower < b.companyLower ? -1 : a.companyLower > b.companyLower ? 1 : best(a, b));
    case "relevance":
      return rel ? (a: Entry, b: Entry) => (rel.get(b) ?? 0) - (rel.get(a) ?? 0) || best(a, b) : best;
    default:
      return best;
  }
}

const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
const MODE_LABEL: Record<string, string> = { remote: "Remote", hybrid: "Hybrid", onsite: "On-site" };
const TYPE_LABEL: Record<string, string> = { fullTime: "Full-time", partTime: "Part-time", contract: "Contract", internship: "Internship", temporary: "Temporary" };
const PORTAL_LABEL: Record<string, string> = { greenhouse: "Greenhouse", lever: "Lever", ashby: "Ashby", workable: "Workable", workday: "Workday", phenom: "Phenom", icims: "iCIMS", avature: "Avature", oracle: "Oracle", smartrecruiters: "SmartRecruiters", other: "Other" };

/** The catalog, indexed once; queries are pure reads. One query's filters are evaluated once
 * (a failure mask per job) and shared by the search, its sorts, the facets and the points. */
export class Catalog {
  entries: Entry[];
  private byKey: Map<string, FixtureJob>;
  /** Bumped by every mark (states change what matches). */
  private gen = 0;
  private evals: { key: string; masks: Uint16Array; hits: Entry[] }[] = [];
  private sorted: { key: string; hits: Entry[] }[] = [];

  constructor(jobs: FixtureJob[]) {
    this.entries = jobs.map(entryOf);
    this.byKey = new Map(jobs.map((j) => [j.card.key, j]));
  }

  touched(): void {
    this.gen++;
    this.evals = [];
    this.sorted = [];
  }

  /** The failure masks and the matching jobs (catalog order) for a query. */
  private evaluate(query: string, f: JobFilters, now: number, limit: number) {
    const key = `${this.gen}|${limit}|${query.toLowerCase()}|${JSON.stringify(f)}`;
    const held = this.evals.find((x) => x.key === key);
    if (held) return held;
    const w = words(query);
    const n = Math.min(limit, this.entries.length);
    const masks = new Uint16Array(n);
    const hits: Entry[] = [];
    for (let i = 0; i < n; i++) {
      const m = failures(this.entries[i], w, f, now);
      masks[i] = m;
      if (m === 0) hits.push(this.entries[i]);
    }
    const out = { key, masks, hits };
    this.evals = [out, ...this.evals].slice(0, 4);
    return out;
  }

  /** Matching jobs, sorted; `limit`: only the first n entries exist yet (indexing). */
  search(query: string, f: JobFilters, sort: JobSort, now: number, limit = Infinity): Entry[] {
    const ev = this.evaluate(query, f, now, limit);
    const key = `${ev.key}|${sort}`;
    const held = this.sorted.find((x) => x.key === key);
    if (held) return held.hits;
    const w = words(query);
    let rel: Map<Entry, number> | null = null;
    if (sort === "relevance" && w.length) {
      rel = new Map();
      for (const e of ev.hits) rel.set(e, relevance(e, w));
    }
    const hits = [...ev.hits].sort(compare(sort, rel));
    this.sorted = [{ key, hits }, ...this.sorted].slice(0, 6);
    return hits;
  }

  /** Matching jobs in catalog order (no sort: the field's points). */
  matching(query: string, f: JobFilters, now: number, limit = Infinity): Entry[] {
    return this.evaluate(query, f, now, limit).hits;
  }

  /** Counts per dimension, each with every other filter applied and its own ignored. */
  facets(query: string, f: JobFilters, now: number, limit = Infinity): JobFacets {
    const { masks } = this.evaluate(query, f, now, limit);
    const counts = {
      mode: new Map<string, number>(),
      level: new Map<string, number>(),
      type: new Map<string, number>(),
      country: new Map<string, number>(),
      company: new Map<string, number>(),
      portal: new Map<string, number>(),
      state: new Map<string, number>(),
    };
    const names = new Map<string, string>();
    const bump = (m: Map<string, number>, v: string | null) => {
      if (v) m.set(v, (m.get(v) ?? 0) + 1);
    };
    let ruledOut = 0;
    for (let i = 0; i < masks.length; i++) {
      const m = masks[i];
      if (m & D_BASE) continue;
      const e = this.entries[i];
      const c = e.job.card;
      const rest = m & ~D_ELIG;
      if (rest === 0 && c.hardRule !== null) ruledOut++;
      if (m & D_ELIG) continue;
      if ((m & ~D_MODE) === 0) bump(counts.mode, c.facts.workMode);
      if ((m & ~D_LEVEL) === 0) bump(counts.level, c.facts.seniority);
      if ((m & ~D_TYPE) === 0) bump(counts.type, c.facts.employment);
      if ((m & ~D_COUNTRY) === 0) bump(counts.country, c.facts.country);
      if ((m & ~D_COMPANY) === 0) {
        bump(counts.company, c.companyId);
        names.set(c.companyId, c.company);
      }
      if ((m & ~D_PORTAL) === 0) bump(counts.portal, c.portal);
      if ((m & ~D_STATE) === 0) bump(counts.state, c.state);
    }
    const list = (m: Map<string, number>, label: (v: string) => string): FacetCount[] =>
      [...m.entries()].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1)).map(([value, n]) => ({ value, label: label(value), n }));
    return {
      workMode: list(counts.mode, (v) => MODE_LABEL[v] ?? cap(v)),
      seniority: list(counts.level, (v) => LEVEL_WORD[v as Seniority] ?? cap(v)),
      employment: list(counts.type, (v) => TYPE_LABEL[v] ?? cap(v)),
      country: list(counts.country, (v) => v),
      company: list(counts.company, (v) => names.get(v) ?? v),
      portal: list(counts.portal, (v) => PORTAL_LABEL[v] ?? cap(v)),
      state: list(counts.state, cap),
      ruledOut,
    };
  }

  find(key: string): FixtureJob | undefined {
    return this.byKey.get(key);
  }
}

/* ------------------------------------------------------------------ */
/* Compatibility helpers (the foundation's exports)                   */
/* ------------------------------------------------------------------ */

/** Every job passing the filters, in catalog order. */
export function filterJobs(jobs: FixtureJob[], query: string, f: JobFilters, now = Date.now()): FixtureJob[] {
  const w = words(query);
  return jobs.map(entryOf).filter((e) => failures(e, w, f, now) === 0).map((e) => e.job);
}

export function sortJobs(jobs: FixtureJob[], sort: JobSort, query = ""): FixtureJob[] {
  const entries = jobs.map(entryOf);
  const w = words(query);
  const rel = sort === "relevance" && w.length ? new Map(entries.map((e) => [e, relevance(e, w)])) : null;
  return entries.sort(compare(sort, rel)).map((e) => e.job);
}

/** The description cut on heading lines (as the host's stub does), with section kinds. */
export function plainSections(description: string): JobSection[] {
  const out: JobSection[] = [{ heading: "", kind: "about", paragraphs: [], bullets: [] }];
  for (const raw of description.split("\n")) {
    const line = raw.trim();
    if (!line) continue;
    if (line.endsWith(":") && line.length < 60) {
      const heading = line.slice(0, -1);
      const h = heading.toLowerCase();
      const kind: JobSection["kind"] = /need|require|qualif|must/.test(h)
        ? "must"
        : /nice|bonus|plus|prefer/.test(h)
          ? "nice"
          : /do|responsib|role/.test(h)
            ? "do"
            : /benefit|perk|offer/.test(h)
              ? "benefits"
              : /about|team|who/.test(h)
                ? "about"
                : "other";
      out.push({ heading, kind, paragraphs: [], bullets: [] });
      continue;
    }
    const cur = out[out.length - 1];
    if (line.startsWith("- ")) cur.bullets.push(line.slice(2));
    else cur.paragraphs.push(line);
  }
  return out.filter((s) => s.paragraphs.length || s.bullets.length);
}

/** Labels and states only, never values (the host's `coverage::question_coverage` stand-in). */
export function coverageOf(questions: FormQuestion[]): QuestionCoverage[] {
  return questions.map((q) => {
    const l = q.label.toLowerCase();
    const row = (state: QuestionCoverage["state"], source: QuestionCoverage["source"]): QuestionCoverage => ({ label: q.label, required: q.required, kind: q.type, state, source });
    if (q.type === "file") return row("covered", "draft");
    if (/agree|consent|privacy|acknowledge/.test(l)) return row("consent", null);
    if (/first name|last name|^name|email|phone|linkedin|website|github/.test(l)) return row("covered", "identity");
    if (/authori[sz]ed|sponsor|start date|hear about|salary|relocat/.test(l)) return row("covered", "profile");
    return q.required ? row("needsYou", null) : row("optional", null);
  });
}

/* ------------------------------------------------------------------ */
/* Drawn icons (fictional marks, mock only)                           */
/* ------------------------------------------------------------------ */

// A fictional employer's own mark: its colours are its own, not the window's palette.
const MARK_COLOURS = ["#e4572e", "#2a9d8f", "#264653", "#8e5572", "#3d5a80", "#f4a259", "#5b8e7d", "#bc4b51", "#6c4ab6", "#1b998b"];

async function drawMark(id: string): Promise<string | null> {
  if (typeof OffscreenCanvas === "undefined") return null;
  const c = new OffscreenCanvas(96, 96);
  const g = c.getContext("2d");
  if (!g) return null;
  const h = hash(id);
  const bg = MARK_COLOURS[h % MARK_COLOURS.length];
  const shape = (h >>> 4) % 5;
  const light = (h >>> 8) % 3 === 0;
  g.fillStyle = light ? "#ffffff" : bg;
  g.fillRect(0, 0, 96, 96);
  g.fillStyle = light ? bg : "#ffffff";
  g.strokeStyle = light ? bg : "#ffffff";
  g.lineWidth = 9;
  g.beginPath();
  if (shape === 0) {
    g.arc(48, 48, 24, 0, Math.PI * 2);
    g.fill();
  } else if (shape === 1) {
    g.arc(48, 48, 22, 0, Math.PI * 2);
    g.stroke();
  } else if (shape === 2) {
    g.moveTo(48, 20);
    g.lineTo(76, 72);
    g.lineTo(20, 72);
    g.closePath();
    g.fill();
  } else if (shape === 3) {
    g.fillRect(24, 22, 14, 52);
    g.fillRect(44, 34, 14, 40);
    g.fillRect(64, 46, 10, 28);
  } else {
    g.moveTo(22, 70);
    g.quadraticCurveTo(48, 10, 74, 70);
    g.stroke();
  }
  const blob = await c.convertToBlob({ type: "image/png" });
  return toBase64(new Uint8Array(await blob.arrayBuffer()));
}

/* ------------------------------------------------------------------ */
/* Handlers                                                           */
/* ------------------------------------------------------------------ */

const BOARD_URL: [RegExp, Portal][] = [
  [/greenhouse\.io\/(?:embed\/job_board\?for=)?([a-z0-9_-]+)/i, "greenhouse"],
  [/jobs\.lever\.co\/([a-z0-9_-]+)/i, "lever"],
  [/jobs\.ashbyhq\.com\/([a-z0-9_.-]+)/i, "ashby"],
];

const later = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/**
 * The companies with no board the feed reads. The fixture's catalog holds only Greenhouse,
 * Lever and Ashby boards and jobs; it also carries companies that hire through Workday, iCIMS
 * and Avature (Tallowind, Cindervale, Brackenridge, for the gated-site sessions and notes), with
 * no board here and their applications as pasted links. The generator gives these no jobs.
 */
export function unreadCompanies(db: Pick<DemoFixture, "companies" | "boards">): string[] {
  const read = new Set(db.boards.filter((b) => feedReads(b.portal)).map((b) => b.companyId));
  return db.companies.filter((c) => !read.has(c.id)).map((c) => c.id);
}

export function handlers(ctx: MockCtx): MockHandlers<Methods> {
  const { db } = ctx;
  const start = ctx.nowMs();
  const feed = ctx.flag("jobsfeed");
  const iconsFlag = ctx.flag("icons");
  const ruledOut = ctx.flag("ruledout") !== undefined;
  // Companies on no board the feed reads (Greenhouse, Lever, Ashby) get no generated jobs.
  const gated = unreadCompanies(db);

  // `jobs=<n>`: the fixture's jobs first, then the generated ones up to n. Indexing alone asks
  // for a big catalog so the progress reads like the real thing.
  const wanted = Number(ctx.flag("jobs") ?? (feed === "indexing" ? 6500 : 0)) || 0;
  if (ruledOut) {
    // The fixture's hybrid jobs away from Seattle fail the mode rule too.
    for (const j of db.jobs) {
      const far = !/WA$/.test(j.card.location);
      if (j.card.facts.workMode === "hybrid" && far && !j.card.hardRule && !j.card.applicationId) {
        j.card.hardRule = "mode";
        j.card.hardNote = `Hybrid in ${j.card.location}`;
      }
    }
  }
  if (wanted > db.jobs.length) {
    const made = generateJobs(wanted - db.jobs.length, {
      now: start,
      seen: Date.parse(db.jobsSeen),
      ruledOut,
      skills: db.bank.view.skills,
      companies: db.companies,
      gated,
    });
    db.jobs = [...db.jobs, ...made.jobs];
    db.companies = made.companies;
  }

  // Icons: a drawn mark for about half the companies (`icons=none`: none at all).
  if (iconsFlag !== "none") {
    for (const c of db.companies) {
      if (hash(c.id) % 7 < 4) {
        c.iconState = "ready";
        c.iconEtag = `e${(hash(c.id) % 0xffff).toString(16)}`;
      }
    }
  }
  const etags = new Map(db.companies.map((c) => [c.id, c.iconEtag]));
  for (const j of db.jobs) j.card.iconEtag = etags.get(j.card.companyId) ?? null;

  const catalog = new Catalog(db.jobs);
  db.status.catalog = { ...db.status.catalog, done: db.jobs.length, total: db.jobs.length };

  // `boards=failing|empty` (read by Settings, owner G).
  if (ctx.flag("boards") === "empty") db.boards = [];
  if (ctx.flag("boards") === "failing" && db.boards[0]) {
    db.boards[0] = { ...db.boards[0], lastError: "Board not found (404)", lastErrorAt: ctx.nowIso(), failures: 3 };
  }

  // `jobsfeed=indexing`: rows arrive while the catalog is read (`INDEXING 3,200 OF 6,500`).
  let indexed = Infinity;
  if (feed === "indexing") {
    const total = db.jobs.length;
    indexed = Math.min(total, Math.max(45, Math.round(total * 0.49)));
    db.status.catalog = { ...db.status.catalog, state: "indexing", done: indexed, total };
    const step = Math.max(50, Math.round(total / 16));
    const timer = setInterval(() => {
      indexed = Math.min(total, indexed + step);
      const done = indexed >= total;
      db.status.catalog = { ...db.status.catalog, state: done ? "idle" : "indexing", done: indexed, total, rev: db.status.catalog.rev + 1 };
      catalog.touched();
      ctx.emit({ type: "sys.updated", data: ctx.status() });
      ctx.emit({ type: "jobs.updated", data: { total: indexed, new: 0, rev: db.status.catalog.rev, updatedAt: ctx.nowIso() } });
      if (done) clearInterval(timer);
    }, 1500);
  }

  const card = (j: FixtureJob): JobCard => clone(j.card);
  const job = (key: string) => {
    const j = catalog.find(key);
    if (!j) throw new HostError("not_found", `job ${key}`);
    return j;
  };
  const setState = (j: FixtureJob, state: JobState) => {
    if (j.card.state !== "added" && j.card.state !== "applied") j.card.state = state;
  };
  const skillsById = () => new Map(db.bank.view.skills.map((s) => [s.id, s]));
  const drawn = new Map<string, Promise<string | null>>();
  const markOf = (id: string) => {
    let p = drawn.get(id);
    if (!p) {
      p = drawMark(id).catch(() => null);
      drawn.set(id, p);
    }
    return p;
  };
  const NO_FACETS: JobFacets = { workMode: [], seniority: [], employment: [], country: [], company: [], portal: [], state: [], ruledOut: 0 };

  return {
    "jobs.search": async ({ query, filters, sort, offset, limit, facets: wantFacets }) => {
      if (feed === "loading") return new Promise<never>(() => {});
      if (feed === "failed") {
        await later(300);
        throw new HostError("unavailable", "The catalog could not be read");
      }
      const n = limit === 0 ? 50 : Math.min(limit, 100);
      const now = ctx.nowMs();
      const hits = feed === "empty" ? [] : catalog.search(query, filters, sort, now, indexed);
      return {
        items: hits.slice(offset, offset + n).map((e) => card(e.job)),
        total: hits.length,
        offset,
        limit: n,
        facets: wantFacets ? (feed === "empty" ? clone(NO_FACETS) : catalog.facets(query, filters, now, indexed)) : null,
        rev: db.status.catalog.rev,
        updatedAt: db.roles.updatedAt,
      };
    },
    "jobs.points": async ({ query, filters }) => {
      if (feed === "loading") return new Promise<never>(() => {});
      if (feed === "failed") throw new HostError("unavailable", "The catalog could not be read");
      if (feed === "empty") return [];
      const now = ctx.nowMs();
      const out: JobPoint[] = [];
      const hits = catalog.matching(query, filters, now, indexed);
      // Over the cap: an even sample across the whole result, not just its best.
      const stride = Math.max(1, hits.length / POINTS_MAX);
      for (let x = 0; x < hits.length && out.length < POINTS_MAX; x += stride) {
        const e = hits[Math.floor(x)];
        out.push({
          key: e.job.card.key,
          ageDays: e.postedMs >= 0 ? Math.max(0, (now - e.postedMs) / DAY) : 30,
          score: e.job.card.score,
          state: e.job.card.state,
        });
      }
      return out;
    },
    "jobs.get": ({ key }) => {
      const j = job(key);
      const app = db.apps.find((a) => a.posting === key);
      const byId = skillsById();
      const nice = new Set(j.facts.nice.map((s) => s.toLowerCase()));
      const isNice = (spelled: string) => [...nice].some((n) => n === spelled.toLowerCase() || n.includes(spelled.toLowerCase()));
      const mark = (spelled: string, skillId: string): SkillMark => {
        const mine = byId.get(skillId);
        return { name: spelled, have: true, via: mine && mine.name.toLowerCase() !== spelled.toLowerCase() ? mine.name : null };
      };
      const must = [
        ...j.overlap.have.filter((h) => !isNice(h.spelled)).map((h) => mark(h.spelled, h.skillId)),
        ...j.overlap.missingMust.map((m) => ({ name: m, have: false, via: null })),
      ];
      const niceMarks = [
        ...j.overlap.have.filter((h) => isNice(h.spelled)).map((h) => mark(h.spelled, h.skillId)),
        ...j.overlap.missingNice.map((m) => ({ name: m, have: false, via: null })),
      ];
      const detail: JobDetail = {
        card: card(j),
        url: j.url,
        applyUrl: j.applyUrl,
        sections: plainSections(j.description || describe(j)),
        facts: clone(j.facts),
        skills: { must, nice: niceMarks },
        breakdown: clone(j.breakdown),
        questionsKnown: j.questionsKnown,
        questions: j.questionsKnown ? coverageOf(j.questions) : [],
        siblings: catalog.entries
          .filter((e) => e.job.card.companyId === j.card.companyId && e.job.card.key !== key && !e.job.closed && !e.job.dupOf && e.job.card.state !== "hidden")
          .sort(compare("best", null))
          .slice(0, 8)
          .map((e) => card(e.job)),
        application: app ? { id: app.id, status: app.status } : null,
      };
      return detail;
    },
    "jobs.mark": ({ keys, mark }) => {
      if (keys.length > 200) throw new HostError("bad_request", "at most 200 keys");
      const cards = keys.map((k) => {
        const j = job(k);
        if (mark === "save") {
          j.card.saved = true;
          setState(j, "saved");
        }
        if (mark === "unsave") {
          j.card.saved = false;
          if (j.card.state === "saved") setState(j, "viewed");
        }
        if (mark === "hide") setState(j, "hidden");
        if (mark === "unhide") setState(j, j.card.saved ? "saved" : "viewed");
        if (mark === "viewed" && j.card.state === "new") setState(j, "viewed");
        return card(j);
      });
      catalog.touched();
      ctx.emit({ type: "jobs.marked", data: { cards } });
      return cards;
    },
    "jobs.seen": () => {
      db.jobsSeen = ctx.nowIso();
      return {};
    },
    "boards.list": () => clone(db.boards),
    "boards.resolve": ({ url }) => {
      for (const [re, portal] of BOARD_URL) {
        const m = re.exec(url);
        if (m) {
          const board = m[1].toLowerCase();
          const out: BoardCandidate = {
            board: { portal, board, company: board.charAt(0).toUpperCase() + board.slice(1), domain: null },
            alreadyAdded: db.boards.some((b) => b.portal === portal && b.board === board),
            reason: "",
          };
          return out;
        }
      }
      return { board: null, alreadyAdded: false, reason: "Not a board we read" };
    },
    "boards.add": ({ url, company, domain }) => {
      if (domain && ctx.host().kind === "remote") throw new HostError("forbidden", "boards.add with a company domain is only available on the host PC");
      const hit = BOARD_URL.map(([re, portal]) => [re.exec(url), portal] as const).find(([m]) => m);
      if (!hit || !hit[0]) throw new HostError("bad_request", "Not a board we read");
      const board = hit[0][1].toLowerCase();
      const name = company ?? board.charAt(0).toUpperCase() + board.slice(1);
      const row: BoardStatus = {
        portal: hit[1],
        board,
        companyId: board,
        company: name,
        domain: domain ?? null,
        source: "user",
        added: ctx.nowIso(),
        lastSweep: ctx.nowIso(),
        lastOk: ctx.nowIso(),
        lastError: null,
        lastErrorAt: null,
        openCount: 0,
        failures: 0,
      };
      db.boards = [...db.boards.filter((b) => !(b.portal === row.portal && b.board === row.board)), row];
      ctx.emit({ type: "boards.updated", data: clone(db.boards) });
      return clone(row);
    },
    "boards.remove": ({ portal, board }) => {
      db.boards = db.boards.filter((b) => !(b.portal === portal && b.board === board));
      ctx.emit({ type: "boards.updated", data: clone(db.boards) });
      return {};
    },
    "companies.icons": async ({ ids }) => {
      if (ids.length > 64) throw new HostError("bad_request", "at most 64 ids");
      if (iconsFlag === "slow") await later(2000);
      const out: CompanyIcon[] = [];
      for (const id of ids) {
        const c = db.companies.find((x) => x.id === id);
        const etag = c?.iconEtag ?? "";
        out.push({ companyId: id, etag, png: etag ? await markOf(id) : null });
      }
      return out;
    },
    "companies.set_domain": ({ companyId, domain }) => {
      if (ctx.host().kind === "remote") throw new HostError("forbidden", "companies.set_domain is only available on the host PC");
      const c = db.companies.find((x) => x.id === companyId);
      if (!c) throw new HostError("not_found", `company ${companyId}`);
      c.domain = domain;
      c.domainSource = "user";
      return {};
    },
  };
}
