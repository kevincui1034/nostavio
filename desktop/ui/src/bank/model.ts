// The Bank's pure helpers (design spec section 8): counts, the skill category guess, source and
// scope marks, `**bold**` runs, the résumé stub's barcode. No React, no store; tested in
// model.test.ts.

import type {
  AnswerKind,
  AnswerScope,
  BankSnapshot,
  LibraryAnswer,
  ProjectNote,
  RepoKind,
  RepoSource,
  SkillCategory,
  SkillSource,
} from "../host/gen";

/* ------------------------------------------------------------------ */
/* Counts                                                             */
/* ------------------------------------------------------------------ */

export type BankCounts = { skills: number; bullets: number; answers: number; versions: number; proposals: number; unconfirmed: number };

/**
 * The counts line (`26 SKILLS · 16 BULLETS · 6 ANSWERS · 3 VERSIONS`). Skills and bullets
 * count confirmed ones only (round 4: a proposed bullet, like a proposed skill, is never used
 * until confirmed). `proposals` and `unconfirmed` are what waits for the user (proposed skills,
 * proposed bullets).
 */
export function counts(snap: BankSnapshot | null): BankCounts {
  if (!snap) return { skills: 0, bullets: 0, answers: 0, versions: 0, proposals: 0, unconfirmed: 0 };
  const v = snap.view;
  const bullets = v.notes.flatMap((n) => n.bullets);
  return {
    skills: v.skills.filter((s) => s.confirmed).length,
    bullets: bullets.filter((b) => b.confirmed).length,
    answers: v.library.length,
    versions: snap.versions.length,
    proposals: v.skills.filter((s) => !s.confirmed).length,
    unconfirmed: bullets.filter((b) => !b.confirmed).length,
  };
}

export function countsLine(c: BankCounts): string {
  const n = (k: number, one: string, many: string) => `${k} ${k === 1 ? one : many}`;
  return [
    n(c.skills, "SKILL", "SKILLS"),
    n(c.bullets, "BULLET", "BULLETS"),
    n(c.answers, "ANSWER", "ANSWERS"),
    n(c.versions, "VERSION", "VERSIONS"),
  ].join(" · ");
}

/* ------------------------------------------------------------------ */
/* Skill categories                                                   */
/* ------------------------------------------------------------------ */

export const CATEGORIES: readonly SkillCategory[] = ["Languages", "Frameworks/Libraries", "Database", "Tools/Platforms"];

/** The chip's short word. */
export const CATEGORY_SHORT: Record<SkillCategory, string> = {
  Languages: "Languages",
  "Frameworks/Libraries": "Frameworks",
  Database: "Database",
  "Tools/Platforms": "Tools",
};

/** A small local term list (lower case). Nothing is looked up anywhere. */
const TERMS: Record<SkillCategory, readonly string[]> = {
  Languages: [
    "rust", "go", "golang", "python", "typescript", "javascript", "java", "kotlin", "swift", "c", "c++",
    "c#", "ruby", "php", "scala", "elixir", "erlang", "haskell", "sql", "bash", "shell", "powershell",
    "lua", "r", "dart", "zig", "ocaml", "clojure", "perl", "html", "css", "solidity", "webassembly",
    "objective-c", "f#", "julia", "matlab",
  ],
  "Frameworks/Libraries": [
    "react", "react native", "next.js", "nextjs", "vue", "nuxt", "angular", "svelte", "sveltekit", "django",
    "flask", "fastapi", "rails", "ruby on rails", "spring", "spring boot", "express", "nestjs", "node.js",
    "node", "axum", "actix", "tokio", "rocket", "pytorch", "tensorflow", "pandas", "numpy", "scikit-learn",
    "graphql", "tailwind", "redux", ".net", "asp.net", "laravel", "jquery", "flutter", "swiftui", "electron",
    "tauri", "three.js", "d3",
  ],
  Database: [
    "postgresql", "postgres", "mysql", "sqlite", "mongodb", "redis", "dynamodb", "cassandra",
    "elasticsearch", "clickhouse", "snowflake", "bigquery", "mariadb", "oracle", "supabase",
    "cockroachdb", "kafka", "neo4j", "firestore", "memcached", "duckdb",
  ],
  "Tools/Platforms": [
    "docker", "kubernetes", "k8s", "terraform", "aws", "gcp", "google cloud", "azure", "git", "github",
    "github actions", "gitlab", "linux", "prometheus", "grafana", "jenkins", "ansible", "helm", "nginx",
    "vercel", "figma", "jira", "datadog", "opentelemetry", "grpc", "rest", "rest apis", "protocol buffers",
    "circleci", "cloudflare", "pulumi", "envoy", "istio", "rabbitmq", "airflow", "spark",
  ],
};

/**
 * The category to pre-select while a skill is typed: an exact term first, then the first term
 * that starts with what is typed (two characters or more). `null` when nothing fits.
 */
export function guessCategory(typed: string): SkillCategory | null {
  const q = typed.trim().toLowerCase().replace(/\s+/g, " ");
  if (!q) return null;
  for (const cat of CATEGORIES) if (TERMS[cat].includes(q)) return cat;
  if (q.length < 2) return null;
  for (const cat of CATEGORIES) if (TERMS[cat].some((t) => t.startsWith(q))) return cat;
  return null;
}

/* ------------------------------------------------------------------ */
/* Marks                                                              */
/* ------------------------------------------------------------------ */

/** A skill source's tiny mono mark. */
export function sourceMark(s: SkillSource): "RESUME" | "YOU" | "REPO" {
  return s.kind === "resume" ? "RESUME" : s.kind === "user" ? "YOU" : "REPO";
}

/** A skill source in words, for the selected chip (`REPO tidewatch`). */
export function sourceLong(s: SkillSource): string {
  return s.kind === "repo" ? `REPO ${s.noteId}` : s.kind === "user" ? "ADDED BY YOU" : "RESUME";
}

/** Where a job or project came from. */
export function noteMark(note: Pick<ProjectNote, "source">): "RESUME" | "REPO" | "YOU" {
  const k = note.source.kind;
  return k === "import" ? "RESUME" : k === "github" || k === "local" ? "REPO" : "YOU";
}

export function scopeLabel(scope: AnswerScope): string {
  return scope.kind === "global" ? "EVERYWHERE" : scope.value.toUpperCase();
}

export function kindLabel(kind: AnswerKind): "FACT" | "WRITTEN" {
  return kind === "fact" ? "FACT" : "WRITTEN";
}

/** The library rows a search keeps (question, answer or scope; case-insensitive). */
export function matchesAnswer(a: LibraryAnswer, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return [a.question, a.answer, scopeLabel(a.scope)].some((t) => t.toLowerCase().includes(q));
}

/* ------------------------------------------------------------------ */
/* Text                                                               */
/* ------------------------------------------------------------------ */

/** `**bold**` markers as runs. An unclosed `**` stays as typed. */
export function boldRuns(text: string): { text: string; bold: boolean }[] {
  const out: { text: string; bold: boolean }[] = [];
  const re = /\*\*([^*]+)\*\*/g;
  let last = 0;
  for (let m = re.exec(text); m; m = re.exec(text)) {
    if (m.index > last) out.push({ text: text.slice(last, m.index), bold: false });
    out.push({ text: m[1], bold: true });
    last = m.index + m[0].length;
  }
  if (last < text.length) out.push({ text: text.slice(last), bold: false });
  return out;
}

/** A clone URL or `https://` link is a GitHub source; anything else is a folder on the host. */
export function repoKindOf(source: string): RepoKind {
  const s = source.trim();
  return /^(https?:\/\/|git@|ssh:\/\/)/i.test(s) ? "github" : "local";
}

/** Only an `https://` link may be connected from another PC (its folders are on that PC). */
export function isHttpsLink(source: string): boolean {
  return /^https:\/\/\S+/i.test(source.trim());
}

/** A repository's source, short: `code.example/juno-marsh/tidewatch`, `…\code\ledgerline`. */
export function shortSource(source: string): string {
  const s = source.trim().replace(/^https?:\/\//i, "").replace(/\.git$/i, "");
  if (s.length <= 42) return s;
  const parts = s.split(/[\\/]/);
  const tail = parts.slice(-2).join(source.includes("\\") ? "\\" : "/");
  return `…${source.includes("\\") ? "\\" : "/"}${tail}`;
}

/**
 * A connected folder's or repository's row (round 4 correction): the project it feeds as the
 * host names it (a proper name, a one-line description and dates), with the path or link
 * beneath. Only when the note is not there yet does the row fall back to the path; nothing here
 * reads the note's id (a kebab slug) as a name.
 */
export function repoLine(repo: Pick<RepoSource, "source" | "noteId">, notes: readonly Pick<ProjectNote, "id" | "name" | "summary" | "role" | "dates">[]): { title: string; about: string; dates: string; path: string } {
  const note = notes.find((n) => n.id === repo.noteId);
  const path = shortSource(repo.source);
  const title = note?.name.trim() || path;
  const about = (note?.summary.trim() || note?.role.trim() || "").replace(/\s+/g, " ");
  return { title, about, dates: note?.dates.trim() ?? "", path };
}

/* ------------------------------------------------------------------ */
/* Barcode                                                            */
/* ------------------------------------------------------------------ */

/** FNV-1a, 32-bit. */
export function hash32(text: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return h >>> 0;
}

/**
 * The résumé stub's barcode, drawn from a hash of the file name: `[x, width]` bars over a run of
 * `length` units, guard bars at both ends. The same name always gives the same code.
 */
export function barcode(seed: string): { bars: [number, number][]; length: number } {
  const bars: [number, number][] = [];
  let x = 0;
  const put = (w: number, gap: number) => {
    bars.push([x, w]);
    x += w + gap;
  };
  put(1, 1);
  put(1, 2);
  let h = hash32(seed || "nostavio");
  for (let i = 0; i < 22; i++) {
    if (i % 8 === 0) h = hash32(`${seed}:${i}:${h}`);
    const d = (h >>> ((i % 8) * 4)) & 15;
    put(1 + (d & 3) * 0.75, 1 + ((d >> 2) & 3) * 0.6);
  }
  put(1, 1);
  put(1, 0);
  return { bars, length: x };
}

/* ------------------------------------------------------------------ */
/* Round 5: WORK's sources strip and a project's fact chips           */
/* ------------------------------------------------------------------ */

/**
 * Projects found on this PC (`Find my projects` through the import, or a folder added by hand):
 * notes of kind project whose source is a local folder and that no connected repository feeds
 * (those show as repositories, with `Sync`).
 */
export function foundProjects(snap: Pick<BankSnapshot, "view" | "repos">): ProjectNote[] {
  const fed = new Set(snap.repos.map((r) => r.noteId));
  return snap.view.notes.filter((n) => n.kind === "project" && n.source.kind === "local" && !fed.has(n.id));
}

/**
 * What a project's entry shows of its fact card: the stack as chips (the note's `tech`, else its
 * skills, at most `max`, the rest counted) and where it was read (`FOLDER · saltwater-sync`,
 * `GITHUB · user/repo`). The bank keeps no other part of the card.
 */
export function factChips(note: Pick<ProjectNote, "kind" | "tech" | "skills" | "source">, max = 6): { stack: string[]; more: number; where: string | null } {
  if (note.kind !== "project") return { stack: [], more: 0, where: null };
  const all = [...new Set((note.tech.length > 0 ? note.tech : note.skills).map((s) => s.trim()).filter(Boolean))];
  const ref = note.source.ref.trim();
  const last = ref.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? "";
  const where =
    note.source.kind === "local" && last
      ? `FOLDER · ${last}`
      : note.source.kind === "github" && ref
        ? `GITHUB · ${shortSource(ref).replace(/^github\.com\//i, "")}`
        : null;
  return { stack: all.slice(0, max), more: Math.max(0, all.length - max), where };
}
