// Round 5 mock: the import's rules and the AI switches (`plans/nostavio-round5-build.md` §2.2,
// §2.4). Round-trips in memory; the window areas build against it, area C builds the host.
//
// Without flags:
// - `rules.get` answers the stored differences (none at first), a small fictional built-in
//   set of every table (the dependency table at the host's size: ~700 rows, seeded), and the
//   rules in force (built-in minus `remove`, plus `add`; `scan` replaced when set). `rules.set` replaces the differences (`scan: null` keeps the scan
//   rules); `rules.reset` puts tables back (none named: every table); `rules.export` gives the
//   set as `nostavio-rules-<day>.json`; `rules.import` reads one back. On another PC
//   (`state=remote`) a scan change is refused, as the host's router refuses it.
// - `ai_use.get` answers `Settings.aiUse`, the answer mode `Follow` follows, and fictional counts
//   for today; `ai_use.set` saves the switches into the settings.
//
// Flags (also in ui/README.md):
//   rules=fail   rules.set, rules.reset and rules.import fail (the old rules stay)
//   aiuse=quiet  no AI calls today (`ai_use.get` answers zero runs for every use)

import { fromBase64, toBase64 } from "./bytes";
import type { AgentKind, AiUseKind, AiUseToday, AiUseView, AutomationSettings, DependencySkill, Ecosystem, EffectiveRules, RuleSet, RuleTable, RulesView, TableEdits, WillingnessTopic } from "./gen";
import { automationAgentName, capabilityFor, capabilityProblem, validAutomationModel } from "../settings/automation.logic";
import { detectedAgents, mockAgents } from "./mock-chat";
import { clone, type MockCtx, type MockHandlers } from "./mock-types";
import { HostError } from "./transport";

export const RULES_FLAGS: Record<string, string> = {
  rules: "fail: rules.set, rules.reset and rules.import fail (the old rules stay)",
  aiuse: "quiet: no AI calls today (AI USE reads 0 AI CALLS TODAY · RULES DID THE REST)",
  automation: "codex: Codex is the default agent · blocked: the written answers use reports a problem",
};

type Methods = "rules.get" | "rules.set" | "rules.reset" | "rules.export" | "rules.import" | "ai_use.get" | "ai_use.set" | "automation.set";

const edits = <T,>(): TableEdits<T> => ({ add: [], remove: [] });

/** No differences. */
export const EMPTY_SET = (): RuleSet => ({
  skillWords: edits(),
  aliases: edits(),
  topics: edits(),
  dependencySkills: edits(),
  markerSkills: edits(),
  levelWords: edits(),
  resumeHeadings: edits(),
  dateFormats: edits(),
  scan: null,
  answerKinds: edits(),
  willingnessTopics: edits(),
  answerSimilarity: undefined,
});

/** Round 7: the host's eight built-in willingness topics (`direct::builtin_topics`), wordings abridged. */
const topic = (id: string, name: string, words: string): WillingnessTopic => ({
  id,
  name,
  positive: [`willing * ${words}`, `open to * ${words}`, `able to * ${words}`],
  negative: [`restrict* * ${words}`, `unable * ${words}`],
  favourable: "Yes",
  favourableNegative: "No",
  optionSets: [["Yes", "No"]],
});

export const BUILTIN_TOPICS: WillingnessTopic[] = [
  topic("onCall", "On-call rotation", "on call"),
  topic("travel", "Travel for work", "travel*"),
  topic("overtime", "Overtime", "overtime"),
  topic("weekends", "Weekend work", "weekend*"),
  topic("shifts", "Shifts, nights and evenings", "shift*"),
  topic("office", "Working from the office some days", "office * days"),
  topic("backgroundCheck", "A background check", "background check*"),
  topic("drugTest", "A drug test", "drug test*"),
];

/**
 * The dependency table at the host's size (about 700 rows): a few well-known packages per
 * ecosystem, then plugin-style packages made up from a seeded generator (`tide-react-grid` →
 * React). Plausible, fictional where generated, the same on every load.
 */
const KNOWN_DEPS: Record<Ecosystem, [string, string][]> = {
  npm: [["react", "React"], ["vue", "Vue"], ["svelte", "Svelte"], ["express", "Express"], ["@nestjs/core", "NestJS"], ["prisma", "Prisma"], ["pg", "PostgreSQL"], ["mongodb", "MongoDB"], ["redis", "Redis"], ["graphql", "GraphQL"], ["jest", "Jest"], ["vitest", "Vitest"], ["tailwindcss", "Tailwind CSS"], ["three", "Three.js"], ["electron", "Electron"], ["@tauri-apps/*", "Tauri"]],
  pypi: [["django", "Django"], ["flask", "Flask"], ["fastapi", "FastAPI"], ["pandas", "pandas"], ["numpy", "NumPy"], ["scikit-learn", "scikit-learn"], ["tensorflow", "TensorFlow"], ["sqlalchemy", "SQLAlchemy"], ["celery", "Celery"], ["pytest", "pytest"], ["airflow", "Airflow"], ["pyspark", "Spark"]],
  crates: [["serde", "Serde"], ["axum", "Axum"], ["actix-web", "Actix"], ["sqlx", "SQLx"], ["diesel", "Diesel"], ["tauri", "Tauri"], ["wasm-bindgen", "WebAssembly"], ["clap", "Clap"]],
  go: [["github.com/gofiber/fiber*", "Fiber"], ["gorm.io/gorm", "GORM"], ["google.golang.org/grpc", "gRPC"], ["github.com/spf13/cobra", "Cobra"], ["k8s.io/client-go", "Kubernetes"]],
  maven: [["org.hibernate:*", "Hibernate"], ["org.apache.kafka:*", "Kafka"], ["junit:junit", "JUnit"], ["io.micronaut:*", "Micronaut"]],
  nuget: [["Microsoft.AspNetCore.*", "ASP.NET Core"], ["Newtonsoft.Json", "Json.NET"], ["xunit", "xUnit"], ["Dapper", "Dapper"]],
  rubygems: [["rails", "Ruby on Rails"], ["sinatra", "Sinatra"], ["rspec", "RSpec"], ["sidekiq", "Sidekiq"]],
  pub: [["flutter", "Flutter"], ["provider", "Provider"], ["riverpod", "Riverpod"]],
  composer: [["laravel/framework", "Laravel"], ["symfony/*", "Symfony"], ["phpunit/phpunit", "PHPUnit"]],
  hex: [["phoenix", "Phoenix"], ["ecto", "Ecto"], ["absinthe", "Absinthe"]],
};

const PREFIXES = ["tide", "harbor", "ferry", "kelp", "drift", "buoy", "reef", "gull", "pier", "dune", "cove", "marsh", "spruce", "cinder", "alder"];
const NOUNS = ["grid", "forms", "router", "cache", "charts", "auth", "queue", "client", "logger", "schema", "table", "store", "upload", "mailer", "tests"];

/** A tiny seeded generator (mulberry32), so the table is the same on every load. */
function seeded(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export const DEPENDENCY_ROWS = 700;

function dependencyTable(): DependencySkill[] {
  const rows: DependencySkill[] = [
    { ecosystem: "npm", pattern: "next", skill: "Next.js" },
    { ecosystem: "npm", pattern: "@aws-sdk/*", skill: "AWS" },
    { ecosystem: "pypi", pattern: "torch", skill: "PyTorch" },
    { ecosystem: "pypi", pattern: "psycopg2", skill: "PostgreSQL" },
    { ecosystem: "crates", pattern: "tokio", skill: "Tokio" },
    { ecosystem: "go", pattern: "github.com/gin-gonic/gin", skill: "Gin" },
    { ecosystem: "maven", pattern: "org.springframework.boot:*", skill: "Spring Boot" },
    { ecosystem: "nuget", pattern: "Microsoft.EntityFrameworkCore", skill: "Entity Framework" },
  ];
  const ecos = Object.keys(KNOWN_DEPS) as Ecosystem[];
  for (const eco of ecos) for (const [pattern, skill] of KNOWN_DEPS[eco]) rows.push({ ecosystem: eco, pattern, skill });
  const seen = new Set(rows.map((r) => `${r.ecosystem}:${r.pattern}`));
  const rand = seeded(20261125);
  const pick = <T,>(xs: readonly T[]): T => xs[Math.floor(rand() * xs.length)] as T;
  while (rows.length < DEPENDENCY_ROWS) {
    const eco = pick(ecos);
    const [base, skill] = pick(KNOWN_DEPS[eco]);
    const stem = base.replace(/[/*:].*$/, "").replace(/^@/, "").split(".").pop() ?? base;
    const name = `${pick(PREFIXES)}-${stem}-${pick(NOUNS)}`;
    const pattern = eco === "maven" ? `com.${pick(PREFIXES)}:${stem}-${pick(NOUNS)}` : eco === "go" ? `github.com/${pick(PREFIXES)}/${stem}-${pick(NOUNS)}` : eco === "nuget" ? `${pick(PREFIXES)}.${stem}.${pick(NOUNS)}` : name;
    const id = `${eco}:${pattern}`;
    if (seen.has(id)) continue;
    seen.add(id);
    rows.push({ ecosystem: eco, pattern, skill });
  }
  return rows;
}

/** A small fictional built-in set (the dependency table at the host's size, ~700 rows). */
export const BUILTIN: EffectiveRules = {
  skillWords: ["Go", "Rust", "TypeScript", "Python", "PostgreSQL", "Kubernetes", "Terraform", "Kafka", "Patient intake", "Lesson planning"],
  aliases: [
    { alias: "Postgres", skill: "PostgreSQL" },
    { alias: "k8s", skill: "Kubernetes" },
    { alias: "TS", skill: "TypeScript" },
  ],
  topics: ["Payments", "Grid data", "Observability"],
  dependencySkills: dependencyTable(),
  markerSkills: [
    { marker: "Dockerfile", skill: "Docker" },
    { marker: ".github/workflows/", skill: "GitHub Actions" },
    { marker: "*.tf", skill: "Terraform" },
    { marker: "*.ipynb", skill: "Jupyter" },
  ],
  levelWords: [
    { word: "Sr.", level: "senior" },
    { word: "Jr.", level: "entry" },
    { word: "Principal", level: "principal" },
  ],
  resumeHeadings: [
    { word: "Experience", section: "experience" },
    { word: "Work History", section: "experience" },
    { word: "Education", section: "education" },
    { word: "Skills", section: "skills" },
    { word: "Projects", section: "projects" },
    { word: "References", section: "other" },
  ],
  dateFormats: ["MMM YYYY", "MM/YYYY", "YYYY"],
  scan: { mode: "usualPlaces", folders: [], depth: 2, skip: [] },
  answerKinds: [
    { kind: "fact", topic: "rightToWork", pattern: "legally" },
    { kind: "fact", topic: "licences", pattern: "licen*" },
    { kind: "selfId", topic: "disability", pattern: "disabilit*" },
    { kind: "preference", topic: "start", pattern: "when * start" },
  ],
  willingnessTopics: BUILTIN_TOPICS,
  answerSimilarity: 85,
};

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

function applyEdits<T>(builtin: readonly T[], e: TableEdits<T>): T[] {
  const kept = builtin.filter((x) => !e.remove.some((r) => same(r, x)));
  return [...kept, ...e.add.filter((x) => !kept.some((k) => same(k, x)))];
}

/** The rules in force: as `RuleSet::effective` (area C) will compute them. */
export function effective(set: RuleSet, builtin: EffectiveRules = BUILTIN): EffectiveRules {
  return {
    skillWords: applyEdits(builtin.skillWords, set.skillWords),
    aliases: applyEdits(builtin.aliases, set.aliases),
    topics: applyEdits(builtin.topics, set.topics),
    dependencySkills: applyEdits(builtin.dependencySkills, set.dependencySkills),
    markerSkills: applyEdits(builtin.markerSkills, set.markerSkills),
    levelWords: applyEdits(builtin.levelWords, set.levelWords),
    resumeHeadings: applyEdits(builtin.resumeHeadings, set.resumeHeadings),
    dateFormats: applyEdits(builtin.dateFormats, set.dateFormats),
    scan: set.scan ?? builtin.scan,
    answerKinds: applyEdits(builtin.answerKinds ?? [], set.answerKinds ?? edits()),
    willingnessTopics: applyEdits(builtin.willingnessTopics ?? [], set.willingnessTopics ?? edits()),
    answerSimilarity: set.answerSimilarity ?? builtin.answerSimilarity,
  };
}

const TABLES: Exclude<RuleTable, "scan" | "answerKinds" | "willingnessTopics" | "answerSimilarity">[] = ["skillWords", "aliases", "topics", "dependencySkills", "markerSkills", "levelWords", "resumeHeadings", "dateFormats"];

/** `rules.reset`: these tables back to the built-in ones (none named: every table). */
export function resetTables(set: RuleSet, tables: readonly RuleTable[]): RuleSet {
  const all = tables.length === 0;
  const next = clone(set);
  for (const t of TABLES) if (all || tables.includes(t)) next[t] = edits() as never;
  if (all || tables.includes("scan")) next.scan = null;
  if (all || tables.includes("answerKinds")) next.answerKinds = edits();
  if (all || tables.includes("willingnessTopics")) next.willingnessTopics = edits();
  if (all || tables.includes("answerSimilarity")) next.answerSimilarity = undefined;
  return next;
}

/** Today's fictional use per switch. */
const TODAY: Record<AiUseKind, [number, number]> = {
  importFallback: [0, 0],
  draftBullets: [1, 2_140],
  gapFill: [2, 3_820],
  coverPolish: [0, 0],
  unknownFields: [3, 5_610],
  writtenAnswers: [1, 1_980],
  templateRebuild: [0, 0],
};

const KINDS = Object.keys(TODAY) as AiUseKind[];

function mockAutomationChoice(ctx: MockCtx, use: AiUseKind): Pick<AiUseToday, "agent" | "problem"> {
  const agents = mockAgents(ctx);
  const { perUse, defaultAgent } = ctx.db.settings.automation;
  const preferred = defaultAgent && (agents.find((a) => a.kind === defaultAgent) ?? detectedAgents([defaultAgent])[0]);
  const defaultForUse = preferred && capabilityFor(preferred, use).state === "ready" ? preferred.kind : null;
  const chosen = perUse[use] === "default" ? defaultForUse : perUse[use];
  const agent = chosen ?? agents.find((a) => a.kind === "claude")?.kind
    ?? agents.find((a) => a.canStart && a.signedIn !== "no" && capabilityFor(a, use).state === "ready")?.kind ?? null;
  const info = agents.find((a) => a.kind === agent);
  const name = automationAgentName(agent);
  let problem = null;
  if (chosen && !info) {
    problem = `${name} is not on this PC. Install it and check again, or choose another agent.`;
  } else if (info) {
    const why = capabilityProblem(capabilityFor(info, use));
    if (why) problem = `${name} cannot run this use yet. ${why}`;
    else if (chosen && info.signedIn === "no") problem = `${name} is signed out. Sign in, or choose another agent.`;
  }
  return { agent, problem };
}

function checkAutomation(ctx: MockCtx, next: AutomationSettings): void {
  const previous = ctx.db.settings.automation;
  const agents = mockAgents(ctx);
  const check = (kind: AgentKind, use: AiUseKind) => {
    const a = agents.find((info) => info.kind === kind);
    const name = automationAgentName(kind);
    if (!a) throw new HostError("conflict", `${name} is not on this PC.`);
    const why = capabilityProblem(capabilityFor(a, use)) ?? (!a.canStart ? (a.note ?? "Unavailable on this PC") : undefined);
    if (why) throw new HostError("conflict", `${name} cannot run this use yet (${why}).`);
  };
  if (next.defaultAgent && next.defaultAgent !== previous.defaultAgent) check(next.defaultAgent, "importFallback");
  for (const use of KINDS) {
    const choice = next.perUse[use];
    if (choice !== "default" && choice !== previous.perUse[use]) check(choice, use);
  }
  for (const { small, large } of Object.values(next.models)) {
    if (!validAutomationModel(small) || !validAutomationModel(large)) throw new HostError("conflict", "Invalid model name.");
  }
}

export function handlers(ctx: MockCtx): MockHandlers<Methods> {
  let set = EMPTY_SET();
  const remote = () => ctx.host().kind === "remote";
  const view = (): RulesView => ({ set: clone(set), builtin: clone(BUILTIN), effective: effective(set) });
  const failIfAsked = () => {
    if (ctx.flag("rules") === "fail") throw new HostError("unavailable", "The rules could not be saved");
  };
  const noScanFromRemote = (touches: boolean) => {
    if (remote() && touches) throw new HostError("forbidden", "Where projects are looked for is set on that PC only.");
  };
  /** A new set replaces the tables; `scan: null` keeps the stored scan rules. */
  const replace = (next: RuleSet) => {
    set = { ...clone(next), scan: next.scan === null ? set.scan : clone(next.scan) };
  };
  const aiView = (): AiUseView => ({
    aiUse: clone(ctx.db.settings.aiUse),
    answers: ctx.db.settings.answers,
    today: KINDS.map((kind) => {
      const [runs, tokens] = ctx.flag("aiuse") === "quiet" ? [0, 0] : TODAY[kind];
      const byAgent: AiUseToday["byAgent"] = runs === 0 ? [] : [{ agent: "claude", runs, tokens }];
      if (kind === "gapFill" && runs > 1) {
        byAgent[0] = { agent: "claude", runs: runs - 1, tokens: tokens - 1_680 };
        byAgent.push({ agent: "codex", runs: 1, tokens: 1_680 });
      }
      return { kind, runs, tokens, byAgent, ...mockAutomationChoice(ctx, kind) };
    }),
  });

  return {
    "rules.get": () => view(),
    "rules.set": ({ rules }) => {
      noScanFromRemote(rules.scan !== null);
      failIfAsked();
      replace(rules);
      return view();
    },
    "rules.reset": ({ tables }) => {
      noScanFromRemote(tables.length === 0 || tables.includes("scan"));
      failIfAsked();
      set = resetTables(set, tables);
      return view();
    },
    "rules.export": () => ({
      fileName: `nostavio-rules-${ctx.nowIso().slice(0, 10)}.json`,
      mime: "application/json",
      // The host's document (`RulesDocument`).
      data: toBase64(`${JSON.stringify({ nostavio: "rules", version: 1, rules: set }, null, 2)}\n`),
    }),
    "rules.import": ({ data }) => {
      let next: RuleSet;
      try {
        // As the host: only its rules document is a rules file.
        const parsed: unknown = JSON.parse(new TextDecoder().decode(fromBase64(data)));
        if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) throw new Error("not an object");
        const doc = parsed as { nostavio?: unknown; rules?: unknown };
        if (doc.nostavio !== "rules" || typeof doc.rules !== "object" || doc.rules === null) throw new Error("not a rules document");
        next = { ...EMPTY_SET(), ...(doc.rules as Partial<RuleSet>) };
      } catch {
        throw new HostError("bad_request", "That file is not a Nostavio rules file.");
      }
      noScanFromRemote(next.scan !== null);
      failIfAsked();
      replace(next);
      return view();
    },
    "ai_use.get": () => aiView(),
    "ai_use.set": ({ aiUse }) => {
      ctx.db.settings = { ...ctx.db.settings, aiUse: clone(aiUse) };
      return aiView();
    },
    "automation.set": ({ automation }) => {
      checkAutomation(ctx, automation);
      if (ctx.flag("settings") === "fail") throw new HostError("unavailable", "The settings file is locked");
      ctx.db.settings = { ...ctx.db.settings, automation: clone(automation) };
      return clone(ctx.db.settings);
    },
  };
}
