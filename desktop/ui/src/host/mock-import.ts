// Round 5 mock: "Bring your work in" (`plans/nostavio-round5-build.md` §2.1, §2.3, §2.5). The
// window areas build against this; area C builds the real host. Everything is fictional.
//
// Without flags:
// - `import.read` answers a canned batch per source kind after 1.2 s: a résumé (a job the bank
//   holds with one new bullet, one with other dates, a new job, a degree, skills old and new,
//   the contact block with one changed phone number), a LinkedIn export, a tracker (its columns
//   and guesses; one row already in the history), a notes folder (the `resume-tailor` layout:
//   answers, cover points, voice, a project, one file not imported). `projects` and `github` are
//   refused there (their own methods). On another PC (`state=remote`) only an upload of a file
//   is taken, as the host's router does.
// - `import.read_with_ai`: the résumé batch read by the selected agent after 3 s; refused when
//   `AI USE` says `Never` for the import fallback.
// - `import.review` compares every batch with the mock bank and history: `new`, `same`, `adds`
//   (new bullets for a held job or project), `conflict` (another value for a held fact; both
//   shown); a skill or an entry found in two sources is one row naming both.
// - `import.apply` adds the selected rows to the bank (and application rows to the history),
//   keeps every unticked skill row as a proposed skill, answers the bank with the note each
//   applied job or project row landed in and whether anything changed, and raises
//   `bank.updated` only when something did (the host's `ImportApplied`).
// - As the host: a found value that differs from a held one is a `conflict` row (unticked; a
//   ticked one takes the found value); an entry that both adds bullets and conflicts is two
//   rows; a self-identification answer (gender, ethnicity, veteran status, disability, date of
//   birth) is a `sensitive` row in YOU, never ticked by default; every row names its sources
//   structured (`foundIn`); a reader's report says `poor` from the host's one threshold.
// - `import.find_projects` (host PC only): three fictional projects with fact cards, one of them
//   a project the bank holds. `import.github`: two public repositories for any user name.
// - `import.draft_bullets`: three proposed `(verify)` bullets per note after 2.5 s.
// - `history.list` / `history.remove` on the fixture's history.
//
// Area E's additions (round 5): a `.zip` whose name does not look like a LinkedIn export is
// refused with the reader's reason (the host's answer settles a file's kind); `projects=<n>`
// finds n fictional projects; `importread=many` makes the résumé hold 200 more jobs and 200 more
// skills (a review of about 400 rows); `github=nogh` refuses the signed-in `gh`.
//
// Flags (also in ui/README.md):
//   importread=fail    every read fails with the reader's reason
//   importread=poor    the résumé reader scores 38 with four lines it could not place
//   importread=slow    reads take 8 s (`READING 8s` can be seen)
//   importread=many    the résumé holds 200 more jobs and 200 more skills (a 400-row review)
//   projects=<n>       `Find my projects` finds n projects (30, 200)
//   github=limited     `import.github` is rate limited · github=none: the user has no public repos
//   github=nogh        the PC's `gh` is not signed in: private repositories are refused

import type {
  BankSnapshot,
  FactCard,
  ImportApplied,
  FoundApplication,
  FoundEntry,
  ImportBatch,
  ImportReview,
  ImportSource,
  NoteBullet,
  ProjectNote,
  ReviewConflict,
  ReviewItem,
  ReviewRow,
  ReviewState,
} from "./gen";
import { nameKey } from "./mock-r4b";
import { clone, type MockCtx, type MockHandlers } from "./mock-types";
import { HostError } from "./transport";

export const IMPORT_FLAGS: Record<string, string> = {
  importread: "comma list: fail (every import.read fails) · poor (the résumé reads with a low score: Read with AI) · slow (reads take 8 s) · many (a 400-row review)",
  projects: "a number: Find my projects finds that many projects (30, 200)",
  github: "limited (import.github is rate limited) · none (the user has no public repositories) · nogh (the signed-in gh is refused)",
};

type Methods =
  | "import.read"
  | "import.read_with_ai"
  | "import.review"
  | "import.apply"
  | "import.find_projects"
  | "import.stop_find"
  | "import.github"
  | "import.draft_bullets"
  | "history.list"
  | "history.remove";

const later = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
/** Ends the running `import.find_projects` early (`import.stop_find`); null: none is running. */
let stopFind: (() => void) | null = null;

const bullet = (text: string, file: string) => ({ text, origin: { kind: "resume" as const, file } });

const emptyCard = (): FactCard => ({
  languages: [],
  stack: [],
  files: 0,
  lines: 0,
  firstChange: null,
  lastChange: null,
  commits: null,
  yourShare: null,
  readmeTitle: null,
  readmeLine: null,
  manifests: [],
  remote: null,
  folder: null,
});

const entry = (e: Partial<FoundEntry> & Pick<FoundEntry, "kind" | "name">): FoundEntry => ({
  role: "",
  summary: "",
  dates: "",
  location: "",
  link: "",
  bullets: [],
  skills: [],
  facts: null,
  confidence: 90,
  ...e,
});

/** The host's poor-read threshold (`ReaderReport::POOR_BELOW`); the window reads `poor` only. */
const HOST_POOR_BELOW = 60;

/** A reader's report as the host gives it. */
const report = (reader: string, score: number, unplaced: string[]): ImportBatch["reader"] => ({ reader, score, unplaced, poor: score < HOST_POOR_BELOW });

const batch = (source: ImportSource, b: Partial<ImportBatch>): ImportBatch => ({
  source,
  identity: [],
  entries: [],
  skills: [],
  applications: [],
  answers: [],
  coverPoints: [],
  voice: null,
  notImported: [],
  reader: { reader: "", score: 0, unplaced: [], poor: false },
  columns: null,
  ...b,
});

/** The words a source goes by in the review (`junomarsh_resume.pdf`, `LinkedIn`). */
export function sourceLabel(s: ImportSource): string {
  switch (s.kind) {
    case "resume":
    case "applications":
      return s.file;
    case "linkedin":
      return "LinkedIn";
    case "projects":
      return "Projects on this PC";
    case "github":
      return `GitHub ${s.user}`;
    case "notesFolder":
      return s.path.split(/[\\/]/).filter(Boolean).pop() ?? s.path;
  }
}

/** A canned batch per source, partly built from the bank so every row state shows. */
/** `importread=many`: 200 more jobs and 200 more skills, all fictional. */
function manyMore(file: string): Pick<ImportBatch, "entries" | "skills"> {
  const places = ["Alder", "Brindle", "Cobble", "Dunmore", "Eastwick", "Fallow", "Gannet", "Heron", "Ivybridge", "Juniper"];
  const kinds = ["Works", "Labs", "Systems", "Freight", "Health", "Studio", "Data", "Logistics"];
  const titles = ["Engineer", "Analyst", "Developer", "Coordinator", "Specialist"];
  const entries: FoundEntry[] = [];
  for (let i = 0; i < 200; i++) {
    const year = 2000 + (i % 24);
    entries.push(
      entry({
        kind: "job",
        name: `${places[i % places.length]} ${kinds[Math.floor(i / places.length) % kinds.length]} ${Math.floor(i / 80) + 1}`,
        role: `${titles[i % titles.length]} ${["I", "II", "III"][i % 3]}`,
        dates: `Jan ${year} – Dec ${year}`,
        bullets: [bullet(`Ran the ${["weekly", "monthly", "nightly"][i % 3]} report for team ${i + 1}.`, file), bullet(`Cut review time by ${(i % 40) + 5}% on project ${i + 1}.`, file)],
        confidence: 60 + (i % 40),
      }),
    );
  }
  const skills = Array.from({ length: 200 }, (_, i) => ({ name: `Toolkit ${String.fromCharCode(65 + (i % 26))}${Math.floor(i / 26) + 1}`, category: null, seenIn: ["résumé"] }));
  return { entries, skills };
}

function resumeBatch(ctx: MockCtx, file: string, poor: boolean, many = false): ImportBatch {
  const notes = ctx.db.bank.view.notes;
  const jobs = notes.filter((n) => n.kind === "job");
  const [held, other] = jobs;
  const entries: FoundEntry[] = [];
  if (held) {
    entries.push(
      entry({
        kind: "job",
        name: held.name,
        role: held.role,
        dates: held.dates,
        bullets: [...held.bullets.slice(0, 1).map((b) => bullet(b.text, file)), bullet("Cut the nightly batch from **3 hours to 40 minutes** by moving it onto streaming jobs.", file)],
        skills: held.skills.slice(0, 2),
      }),
    );
  }
  if (other) entries.push(entry({ kind: "job", name: other.name, role: other.role, dates: "Mar 2019 – Dec 2021", bullets: other.bullets.slice(0, 1).map((b) => bullet(b.text, file)) }));
  entries.push(
    entry({
      kind: "job",
      name: "Brindle Labs",
      role: "Software Engineer Intern",
      dates: "Jun 2017 – Aug 2017",
      location: "Remote",
      bullets: [bullet("Wrote the first test harness for the billing service.", file)],
      confidence: 70,
    }),
  );
  entries.push(entry({ kind: "education", name: "Harbor State University", role: "B.S. Computer Science", dates: "2013 – 2017" }));
  const b = batch(
    { kind: "resume", file },
    {
      identity: [
        { field: "name", value: ctx.db.bank.view.identity.name || "Juno Marsh", from: "résumé, contact block" },
        { field: "email", value: ctx.db.bank.view.identity.email || "juno@marsh.example", from: "résumé, contact block" },
        { field: "phone", value: "555-0199", from: "résumé, contact block" },
      ],
      entries,
      skills: [
        { name: "Go", category: "Languages", seenIn: ["résumé"] },
        { name: "PostgreSQL", category: "Database", seenIn: ["résumé"] },
        { name: "Apache Flink", category: "Frameworks/Libraries", seenIn: ["résumé"] },
      ],
      reader: poor
        ? report("resume", 38, ["Selected talks", "Tide tables at scale (2024)", "Volunteering", "Harbour clean-up, 2022"])
        : report("resume", 91, []),
    },
  );
  if (!many) return b;
  const more = manyMore(file);
  return { ...b, entries: [...b.entries, ...more.entries], skills: [...b.skills, ...more.skills] };
}

function linkedinBatch(file: string): ImportBatch {
  return batch(
    { kind: "linkedin", file },
    {
      identity: [{ field: "linkedin", value: "linkedin.example/in/juno-marsh", from: "Profile.csv" }],
      entries: [
        entry({
          kind: "job",
          name: "Brindle Labs",
          role: "Software Engineer Intern",
          dates: "Jun 2017 – Aug 2017",
          bullets: [{ text: "Wrote the first test harness for the billing service.", origin: { kind: "user" } }],
        }),
      ],
      skills: [
        { name: "Apache Flink", category: null, seenIn: ["Skills.csv"] },
        { name: "Public speaking", category: null, seenIn: ["Skills.csv"] },
      ],
      notImported: [{ what: "Certifications.csv", why: "no dates to place them" }],
      reader: report("linkedin", 100, []),
    },
  );
}

function applicationsBatch(ctx: MockCtx, file: string): ImportBatch {
  const first = ctx.db.history[0];
  const apps: FoundApplication[] = [
    { company: "Alder Works", role: "Platform Engineer", date: "2026-10-02", status: "Phone screen", outcome: "interviewing", link: "https://jobs.alderworks.example/12", notes: "" },
    { company: "Marrow Bio", role: "Infrastructure Engineer", date: "2026-09-14", status: "Rejected", outcome: "rejected", link: "", notes: "Asked for on-call" },
    { company: "Tessel", role: "Backend Engineer, Ledger", date: null, status: "Applied", outcome: null, link: "", notes: "" },
  ];
  if (first) apps.push({ company: first.company, role: first.role, date: first.date, status: first.status, outcome: first.outcome, link: "", notes: "" });
  return batch(
    { kind: "applications", file },
    {
      applications: apps,
      draftsSkipped: 2,
      columns: {
        headers: ["Company", "Position", "Applied on", "Stage", "Posting URL", "Notes", "Recruiter"],
        map: { company: "Company", role: "Position", date: "Applied on", status: "Stage", link: "Posting URL", notes: "Notes", location: null, compensation: null, dayFirst: null },
        confidence: { company: 98, role: 90, date: 95, status: 62, link: 99, notes: 80, location: 0, compensation: 0 },
      },
      notImported: [{ what: "column Recruiter", why: "not a column we read" }],
      reader: report("applications", 96, []),
    },
  );
}

function notesBatch(path: string): ImportBatch {
  return batch(
    { kind: "notesFolder", path, layout: "resumeTailor" },
    {
      identity: [
        { field: "website", value: "https://juno.example", from: "identity.md" },
        // Self-identification: sensitive rows, never ticked by default (the host's rule).
        { field: "profile.gender", value: "Prefer not to say", from: "identity.md" },
      ],
      answers: [
        { question: "Are you a protected veteran?", answer: "I am not a protected veteran", kind: "fact", from: "identity.md" },
        { question: "Are you willing to relocate?", answer: "Yes, within the US.", kind: "fact", from: "identity.md" },
        { question: "Why do you want to work here?", answer: "I want my streaming work to cut emissions rather than shipping costs.", kind: "narrative", from: "identity.md" },
      ],
      coverPoints: ["Three years running streaming pipelines for live port data.", "I keep on-call quiet: most pages end in a runbook fix."],
      skills: ["HarborScript", "FerryGrid"].map((name) => ({ name, category: null, seenIn: ["Harbor Map"], proposed: true })),
      voice: "Plain and specific. No em dashes.",
      entries: [
        entry({
          kind: "project",
          name: "Harbor Map",
          summary: "Ferry times on one page.",
          bullets: [
            { text: "Served **40k** riders a month from one small VM.", origin: { kind: "user" } },
            { ...bullet("Compared overnight ferry delays across three routes.", "bank.md"), proposed: true },
            { ...bullet("Tried a smaller map tile for the island route.", "bank.md"), proposed: true },
          ],
          skills: ["TypeScript"],
        }),
      ],
      notImported: [
        { what: "notes/ideas.md", why: "not a file this layout has" },
        { what: "bank.md, block 3", why: "no project named" },
      ],
      reader: report("notes", 88, []),
    },
  );
}

/** `projects=<n>`: n fictional projects across ten ecosystems, seeded (the same every load). */
function manyProjects(n: number): FoundEntry[] {
  const words = ["tide", "buoy", "harbor", "ferry", "kelp", "gull", "reef", "dune", "pier", "lantern", "anchor", "drift", "estuary", "skiff", "mooring"];
  const ends = ["sync", "map", "feed", "tools", "lab", "board", "notes", "kit", "watch", "log"];
  const stacks: [string, string, string[], string][] = [
    ["TypeScript", "package.json", ["React", "Vite"], "A small web app"],
    ["Python", "pyproject.toml", ["pandas", "FastAPI"], "A data script"],
    ["Rust", "Cargo.toml", ["Tokio", "SQLite"], "A command-line tool"],
    ["Go", "go.mod", ["gRPC", "PostgreSQL"], "A small service"],
    ["Java", "pom.xml", ["Spring Boot"], "A backend sketch"],
    ["C#", "App.csproj", ["Entity Framework"], "A desktop helper"],
    ["Ruby", "Gemfile", ["Rails"], "A side project site"],
    ["Dart", "pubspec.yaml", ["Flutter"], "A phone app"],
    ["PHP", "composer.json", ["Laravel"], "A booking page"],
    ["Jupyter Notebook", "requirements.txt", ["Jupyter", "scikit-learn"], "A notebook study"],
  ];
  const out: FoundEntry[] = [];
  for (let i = 0; i < n; i++) {
    const [lang, manifest, stack, line] = stacks[i % stacks.length];
    const name = `${words[i % words.length]}-${ends[Math.floor(i / words.length) % ends.length]}${i >= words.length * ends.length ? `-${i}` : ""}`;
    const git = i % 4 !== 3;
    const year = 2019 + (i % 7);
    const what = `${line} for ${words[(i + 3) % words.length]} data.`;
    out.push(
      entry({
        kind: "project",
        name,
        summary: what,
        skills: [lang, ...stack],
        confidence: 50 + (i % 50),
        facts: {
          ...emptyCard(),
          languages: [{ language: lang, files: 6 + (i % 60) }],
          stack: [...stack, ...(i % 3 === 0 ? ["Docker"] : []), ...(i % 5 === 0 ? ["GitHub Actions"] : [])],
          files: 10 + (i % 200),
          lines: 400 + ((i * 131) % 20_000),
          firstChange: `${year}-0${(i % 9) + 1}-11T10:00:00Z`,
          lastChange: `${Math.min(2026, year + 1 + (i % 2))}-0${((i + 4) % 9) + 1}-02T10:00:00Z`,
          commits: git ? 12 + ((i * 37) % 400) : null,
          yourShare: git ? [100, 92, 64, 40, 18][i % 5] : null,
          readmeTitle: name,
          readmeLine: what,
          manifests: [manifest],
          remote: git && i % 2 === 0 ? `https://code.example/juno-marsh/${name}.git` : null,
          folder: `C:\\Users\\demo\\code\\${name}`,
        },
      }),
    );
  }
  return out;
}

function projectsBatch(ctx: MockCtx, many = 0): ImportBatch {
  const held = ctx.db.bank.view.notes.find((n) => n.kind === "project");
  const card = (c: Partial<FactCard>): FactCard => ({ ...emptyCard(), ...c });
  const entries: FoundEntry[] = [
    entry({
      kind: "project",
      name: "Saltwater Sync",
      summary: "Two-way sync for tide gauges over flaky links.",
      skills: ["Rust", "SQLite", "Docker"],
      facts: card({
        languages: [{ language: "Rust", files: 84 }, { language: "TOML", files: 3 }],
        stack: ["Tokio", "SQLite", "Docker", "GitHub Actions"],
        files: 112,
        lines: 9_480,
        firstChange: "2025-02-11T18:20:00Z",
        lastChange: "2026-11-02T21:05:00Z",
        commits: 345,
        yourShare: 92,
        readmeTitle: "Saltwater Sync",
        readmeLine: "Two-way sync for tide gauges over flaky links.",
        manifests: ["Cargo.toml"],
        remote: "https://code.example/juno-marsh/saltwater-sync.git",
        folder: "C:\\Users\\demo\\code\\saltwater-sync",
      }),
    }),
    entry({
      kind: "project",
      name: "Recipe Box",
      summary: "A notebook of recipes with a search box.",
      skills: ["Python", "Jupyter"],
      facts: card({
        languages: [{ language: "Python", files: 6 }, { language: "Jupyter Notebook", files: 4 }],
        stack: ["pandas", "Jupyter"],
        files: 14,
        lines: 1_210,
        firstChange: "2024-06-01T10:00:00Z",
        lastChange: "2024-07-19T16:30:00Z",
        manifests: ["requirements.txt"],
        folder: "C:\\Users\\demo\\Documents\\recipe-box",
      }),
      confidence: 60,
    }),
  ];
  if (held) {
    entries.push(
      entry({
        kind: "project",
        name: held.name,
        summary: held.summary,
        skills: held.skills,
        facts: card({
          languages: [{ language: "Go", files: 40 }],
          stack: ["PostgreSQL", "Docker"],
          files: 58,
          lines: 4_920,
          commits: 128,
          yourShare: 100,
          readmeTitle: held.name,
          manifests: ["go.mod"],
          folder: `C:\\Users\\demo\\code\\${nameKey(held.name)}`,
        }),
      }),
    );
  }
  if (many > entries.length) entries.push(...manyProjects(many - entries.length));
  return batch({ kind: "projects" }, { entries, skills: [{ name: "Rust", category: "Languages", seenIn: ["Saltwater Sync"] }, { name: "SQLite", category: "Database", seenIn: ["Saltwater Sync"] }], reader: report("projects", 100, []) });
}

export function githubBatch(user: string, none: boolean): ImportBatch {
  const repo = (name: string, line: string, lang: string, stack: string[]): FoundEntry =>
    entry({
      kind: "project",
      name,
      summary: line,
      link: `https://code.example/${user}/${nameKey(name)}`,
      skills: [lang, ...stack],
      facts: { ...emptyCard(), languages: [{ language: lang, files: 20 }], stack, readmeTitle: name, readmeLine: line, remote: `https://code.example/${user}/${nameKey(name)}.git` },
    });
  return batch(
    { kind: "github", user },
    {
      entries: none ? [] : [repo("Buoy Feed", "A feed of buoy readings as JSON.", "Go", ["gRPC"]), repo("Dotfiles", "My shell and editor setup.", "Shell", [])],
      notImported: none ? [] : [{ what: "Dotfiles", why: "no README line" }],
      reader: report("github", 100, []),
    },
  );
}

/* ------------------------------------------------------------------ */
/* The review                                                          */
/* ------------------------------------------------------------------ */

const norm = (s: string) => s.replace(/\*\*/g, "").replace(/\s+/g, " ").trim().toLowerCase();

const IDENTITY_FIELDS = ["name", "email", "phone", "website", "linkedin", "github", "location"] as const;
type IdentityField = (typeof IDENTITY_FIELDS)[number];
const isIdentityField = (f: string): f is IdentityField => (IDENTITY_FIELDS as readonly string[]).includes(f);

type Judged = { state: ReviewState; heldId: string | null; adds: string[]; conflicts: ReviewConflict[]; also?: Judged };

/** Self-identification, as the host reads it (`import_review::is_sensitive_field`, `answer_home`). */
const SENSITIVE_FIELDS = ["gender", "race", "veteran", "disability", "dateOfBirth"];
export function isSensitive(item: ReviewItem): boolean {
  if (item.kind === "fact") return SENSITIVE_FIELDS.includes(item.fact.field.replace(/^profile\./, ""));
  if (item.kind === "answer") return /date of birth|birth ?date|birthday|gender|ethnic|race|hispanic|latino|veteran|disabilit/i.test(item.answer.question);
  return false;
}

function heldNote(bank: BankSnapshot, e: FoundEntry): ProjectNote | undefined {
  if (e.kind === "education") return undefined;
  return bank.view.notes.find((n) => n.kind === e.kind && nameKey(n.name) === nameKey(e.name));
}

/** How one found item compares with the bank and history (the host's rules, simplified). */
export function judge(ctx: MockCtx, item: ReviewItem): Judged {
  const bank = ctx.db.bank;
  const none: Judged = { state: "new", heldId: null, adds: [], conflicts: [] };
  switch (item.kind) {
    case "fact": {
      const f = item.fact;
      if (!isIdentityField(f.field)) return none;
      const held = bank.view.identity[f.field];
      if (!held) return none;
      if (norm(held) === norm(f.value)) return { ...none, state: "same" };
      return { ...none, state: "conflict", heldId: f.field, conflicts: [{ field: f.field, held, found: f.value, takeFound: true }] };
    }
    case "entry": {
      const e = item.entry;
      if (e.kind === "education") {
        const school = bank.view.identity.education.find((ed) => nameKey(ed.school) === nameKey(e.name));
        return school ? { ...none, state: "same" } : none;
      }
      const note = heldNote(bank, e);
      if (!note) return none;
      const have = new Set(note.bullets.map((b) => norm(b.text)));
      const fresh = e.bullets.filter((b) => !have.has(norm(b.text))).map((b) => b.text);
      // As the host: `+n BULLETS`, then the bullets' texts.
      const adds = fresh.length > 0 ? [`+${fresh.length} BULLETS`, ...fresh] : [];
      const conflict: Judged | null =
        e.dates && note.dates && norm(e.dates) !== norm(note.dates) ? { state: "conflict", heldId: note.id, adds: [], conflicts: [{ field: "dates", held: note.dates, found: e.dates, takeFound: true }] } : null;
      // An entry that both adds bullets and conflicts is two rows (the host's `push_compare`).
      if (adds.length > 0) return { state: "adds", heldId: note.id, adds, conflicts: [], also: conflict ?? undefined };
      return conflict ?? { state: "same", heldId: note.id, adds: [], conflicts: [] };
    }
    case "skill": {
      const want = norm(item.skill.name);
      const held = bank.view.skills.find((s) => norm(s.name) === want || s.aliases.some((a) => norm(a) === want));
      if (!held) return none;
      return held.confirmed ? { ...none, state: "same", heldId: held.id } : { ...none, state: "adds", heldId: held.id, adds: ["confirm (proposed before)"] };
    }
    case "application": {
      const a = item.application;
      const held = ctx.db.history.find((h) => nameKey(h.company) === nameKey(a.company) && norm(h.role) === norm(a.role));
      return held ? { ...none, state: "same", heldId: held.id } : none;
    }
    case "answer": {
      const q = norm(item.answer.question);
      const held = bank.view.library.find((l) => norm(l.question) === q);
      if (!held) return none;
      if (norm(held.answer) === norm(item.answer.answer)) return { ...none, state: "same", heldId: held.id };
      return { state: "conflict", heldId: held.id, adds: [], conflicts: [{ field: "answer", held: held.answer, found: item.answer.answer, takeFound: true }] };
    }
    case "coverPoint":
      return bank.view.bank.cover.some((c) => norm(c.skeleton) === norm(item.text)) ? { ...none, state: "same" } : none;
    case "voice":
      return norm(bank.view.voice.notes) === norm(item.text) ? { ...none, state: "same" } : none;
  }
}

/** Items of a batch, each with the key that folds the same thing found in two sources. */
function itemsOf(b: ImportBatch): [string, ReviewItem][] {
  return [
    ...b.identity.map((fact): [string, ReviewItem] => [`fact:${fact.field}:${norm(fact.value)}`, { kind: "fact", fact }]),
    ...b.entries.map((e): [string, ReviewItem] => [`entry:${e.kind}:${nameKey(e.name)}`, { kind: "entry", entry: { ...e, bullets: e.bullets.filter((line) => !line.proposed) } }]),
    ...b.skills.map((skill): [string, ReviewItem] => [`skill:${norm(skill.name)}`, { kind: "skill", skill }]),
    ...b.applications.map((application): [string, ReviewItem] => [`app:${nameKey(application.company)}:${norm(application.role)}`, { kind: "application", application }]),
    ...b.answers.map((answer): [string, ReviewItem] => [`answer:${norm(answer.question)}`, { kind: "answer", answer }]),
    ...b.coverPoints.map((text): [string, ReviewItem] => [`cover:${norm(text)}`, { kind: "coverPoint", text }]),
    ...(b.voice ? [[`voice`, { kind: "voice", text: b.voice }] as [string, ReviewItem]] : []),
  ];
}

const GROUP_ORDER = { you: 0, work: 1, skills: 2, applications: 3 } as const;
const groupOf = (item: ReviewItem): ReviewRow["group"] =>
  item.kind === "fact" || item.kind === "answer" || item.kind === "voice" ? "you" : item.kind === "entry" || item.kind === "coverPoint" ? "work" : item.kind === "skill" ? "skills" : "applications";

/** The review list for some batches against the mock bank. */
export function reviewOf(ctx: MockCtx, batches: readonly ImportBatch[]): ImportReview {
  const rows = new Map<string, ReviewRow[]>();
  let n = 0;
  for (const b of batches) {
    const label = sourceLabel(b.source);
    for (const [key, item] of itemsOf(b)) {
      const held = rows.get(key);
      if (held) {
        for (const r of held) {
          if (!r.sources.includes(label)) {
            r.sources.push(label);
            r.foundIn.push(clone(b.source));
          }
          if (item.kind === "skill" && r.item.kind === "skill") r.item.skill.seenIn = [...new Set([...r.item.skill.seenIn, ...item.skill.seenIn])];
        }
        continue;
      }
      const j = judge(ctx, item);
      const sensitive = isSensitive(item);
      const row = (x: Judged): ReviewRow => ({
        id: `row-${++n}`,
        group: groupOf(item),
        state: x.state,
        proposed: item.kind === "skill" && !!item.skill.proposed,
        selected: !sensitive && !(item.kind === "skill" && item.skill.proposed) && (x.state === "new" || x.state === "adds"),
        item: clone(item),
        heldId: x.heldId,
        adds: x.adds,
        conflicts: x.conflicts,
        sources: [label],
        foundIn: [clone(b.source)],
        sensitive,
      });
      rows.set(key, j.also ? [row(j), row(j.also)] : [row(j)]);
    }
    for (const e of b.entries) {
      const key = `entry:${e.kind}:${nameKey(e.name)}`;
      const parent = rows.get(key)?.[0];
      const existing = heldNote(ctx.db.bank, e);
      const bullets = e.bullets.filter((line) => line.proposed && !existing?.bullets.some((old) => norm(old.text) === norm(line.text)));
      if (parent && bullets.length) {
        rows.set(`${key}:notes`, [{
          ...parent, id: `row-${++n}`, under: parent.id, selected: false, proposed: true, state: "adds",
          item: { kind: "entry", entry: { ...e, bullets } }, adds: bullets.map((line) => line.text), conflicts: [],
          sources: [label], foundIn: [clone(b.source)],
        }]);
      }
    }
  }
  return {
    draftsSkipped: batches.reduce((sum, b) => sum + (b.draftsSkipped ?? 0), 0),
    rows: [...rows.values()].flat().sort((a, b) => GROUP_ORDER[a.group] - GROUP_ORDER[b.group]),
    notImported: batches.flatMap((b) => b.notImported.map((s) => ({ what: `${sourceLabel(b.source)}: ${s.what}`, why: s.why }))),
    readers: batches.map((b) => b.reader),
    sources: batches.map((b) => b.source),
  };
}

/* ------------------------------------------------------------------ */
/* Apply                                                               */
/* ------------------------------------------------------------------ */

const slug = (s: string) => nameKey(s) || "note";

/** One applied row: whether it changed the bank, and the note an entry landed in. */
type Applied = { changed: boolean; noteId?: string; added?: boolean };

const PROFILE_FIELDS = ["gender", "race", "veteran", "disability", "dateOfBirth", "relocate", "clearance"] as const;
type ProfileField = (typeof PROFILE_FIELDS)[number];
const profileField = (f: string): ProfileField | null => {
  const k = f.replace(/^profile\./, "");
  return (PROFILE_FIELDS as readonly string[]).includes(k) ? (k as ProfileField) : null;
};

/** A skill row (ticked or not, as the host: ticked confirms, unticked keeps it proposed). */
function applySkill(ctx: MockCtx, row: ReviewRow): Applied {
  if (row.item.kind !== "skill" || row.state === "same") return { changed: false };
  const view = ctx.db.bank.view;
  const s = row.item.skill;
  const want = norm(s.name);
  const held = view.skills.find((x) => norm(x.name) === want || x.aliases.some((a) => norm(a) === want));
  if (held) {
    if (row.selected && !held.confirmed) {
      held.confirmed = true;
      return { changed: true };
    }
    return { changed: false };
  }
  view.skills.push({ id: slug(s.name), name: s.name, aliases: [], category: s.category ?? "Tools/Platforms", sources: [{ kind: "resume" }], confirmed: row.selected });
  return { changed: true };
}

function applyRow(ctx: MockCtx, row: ReviewRow, source: string): Applied {
  const view = ctx.db.bank.view;
  const takes = (field: string) => row.state !== "conflict" || row.conflicts.some((c) => c.field === field && c.takeFound);
  const item = row.item;
  switch (item.kind) {
    case "fact": {
      const f = item.fact.field;
      if (isIdentityField(f)) {
        if (!takes(f) || view.identity[f] === item.fact.value) return { changed: false };
        view.identity[f] = item.fact.value;
        return { changed: true };
      }
      const pf = profileField(f);
      if (pf && takes(f) && view.profile[pf] !== item.fact.value) {
        view.profile[pf] = item.fact.value;
        return { changed: true };
      }
      return { changed: false };
    }
    case "entry": {
      const e = item.entry;
      if (e.kind === "education") {
        if (row.state !== "new" || view.identity.education.some((ed) => nameKey(ed.school) === nameKey(e.name))) return { changed: false };
        view.identity.education.push({ school: e.name, degree: e.role, dates: e.dates, location: e.location, fieldOfStudy: [], country: "" });
        return { changed: true };
      }
      const toBullet = (b: FoundEntry["bullets"][number], noteId: string, i: number): NoteBullet => ({ id: `${noteId}-${row.id}-b${Date.now().toString(36)}${i}`, text: b.text, verified: !b.proposed, confirmed: !b.proposed, origin: b.origin });
      const held = (row.heldId ? view.notes.find((note) => note.id === row.heldId) : undefined) ?? heldNote(ctx.db.bank, e);
      if (held) {
        let changed = false;
        if (row.state === "conflict") {
          if (takes("dates") && held.dates !== e.dates) {
            held.dates = e.dates;
            changed = true;
          }
          return { changed, noteId: held.id, added: false };
        }
        const have = new Set(held.bullets.map((b) => norm(b.text)));
        const fresh = e.bullets.filter((b) => !have.has(norm(b.text))).map((b, i) => toBullet(b, held.id, i));
        held.bullets.push(...fresh);
        return { changed: changed || fresh.length > 0, noteId: held.id, added: false };
      }
      if (row.state === "conflict") return { changed: false };
      let id = slug(e.name);
      while (view.notes.some((note) => note.id === id)) id = `${id}-2`;
      view.notes.push({
        id,
        name: e.name,
        kind: e.kind,
        role: e.role,
        dates: e.dates,
        link: e.link,
        summary: e.summary,
        skills: e.skills,
        tech: e.facts?.stack ?? [],
        domains: [],
        bullets: e.bullets.map((b, i) => toBullet(b, id, i)),
        source: { kind: e.facts?.folder ? "local" : "import", ref: e.facts?.folder ?? source, lastSynced: null },
      });
      if (e.kind === "job") view.identity.experiences.push({ id, company: e.name, title: e.role, dates: e.dates, location: e.location, link: e.link });
      return { changed: true, noteId: id, added: true };
    }
    case "skill":
      return applySkill(ctx, row);
    case "application": {
      const a = item.application;
      if (row.state !== "new" || ctx.db.history.some((h) => nameKey(h.company) === nameKey(a.company) && norm(h.role) === norm(a.role))) return { changed: false };
      ctx.db.history.unshift({ id: ctx.newId("hist"), company: a.company, role: a.role, date: a.date, outcome: a.outcome, status: a.status, link: a.link, notes: a.notes, sourceFile: source, added: ctx.nowIso() });
      return { changed: true };
    }
    case "answer": {
      const pf = isSensitive(item) ? profileField(/birth/i.test(item.answer.question) ? "dateOfBirth" : /gender/i.test(item.answer.question) ? "gender" : /veteran/i.test(item.answer.question) ? "veteran" : /disabilit/i.test(item.answer.question) ? "disability" : "race") : null;
      if (pf) {
        if (view.profile[pf] === item.answer.answer) return { changed: false };
        view.profile[pf] = item.answer.answer;
        return { changed: true };
      }
      const held = (row.heldId ? view.library.find((l) => l.id === row.heldId) : undefined) ?? view.library.find((l) => norm(l.question) === norm(item.answer.question));
      if (held) {
        if (!takes("answer") || held.answer === item.answer.answer) return { changed: false };
        held.answer = item.answer.answer;
        return { changed: true };
      }
      view.library.push({ id: ctx.newId("ans"), questionNorm: norm(item.answer.question), question: item.answer.question, answer: item.answer.answer, scope: { kind: "global" }, kind: item.answer.kind, confirmed: true });
      return { changed: true };
    }
    case "coverPoint":
      if (row.state !== "new" || view.bank.cover.some((c) => norm(c.skeleton) === norm(item.text))) return { changed: false };
      view.bank.cover.push({ id: ctx.newId("cover"), themes: [], skeleton: item.text, source: "import" });
      return { changed: true };
    case "voice":
      if (row.state !== "new" || norm(view.voice.notes) === norm(item.text)) return { changed: false };
      view.voice = { ...view.voice, notes: item.text };
      return { changed: true };
  }
}

/* ------------------------------------------------------------------ */
/* Handlers                                                            */
/* ------------------------------------------------------------------ */

export function handlers(ctx: MockCtx): MockHandlers<Methods> {
  const reads = ctx.flagList("importread");
  const remote = () => ctx.host().kind === "remote";
  const wait = () => later(reads.includes("slow") ? 8000 : 1200);
  /** The host's gate: `ask`, or `follow` under "Ask me", needs the person's yes (`confirm`). */
  const asks = (kind: "importFallback" | "draftBullets") => {
    const p = ctx.db.settings.aiUse[kind];
    return p === "ask" || (p === "follow" && ctx.db.settings.answers === "semiManual");
  };
  const failIfAsked = () => {
    if (reads.includes("fail")) throw new HostError("unavailable", "That file could not be read: it has no text layer.");
  };

  return {
    "import.read": async ({ source, path, upload }) => {
      if (remote()) {
        if (path !== null || upload === null) throw new HostError("forbidden", "From another device, upload the file. Folders are read on their own PC.");
        if (source.kind !== "resume" && source.kind !== "linkedin" && source.kind !== "applications") throw new HostError("forbidden", "From another device, upload the file. Folders are read on their own PC.");
      }
      if (source.kind === "projects" || source.kind === "github") throw new HostError("bad_request", "Projects and GitHub have their own doors.");
      await wait();
      failIfAsked();
      switch (source.kind) {
        case "resume":
          return resumeBatch(ctx, source.file, reads.includes("poor"), reads.includes("many"));
        case "linkedin":
          if (!/linkedin|export|basic|complete/i.test(source.file)) throw new HostError("bad_request", "That zip is not a LinkedIn export: it has no Profile.csv.");
          return linkedinBatch(source.file);
        case "applications":
          return applicationsBatch(ctx, source.file);
        case "notesFolder":
          return notesBatch(source.path);
      }
    },
    "import.read_with_ai": async ({ file, path, upload, confirm }) => {
      if (remote() && (path !== null || upload === null)) throw new HostError("forbidden", "From another device, upload the file. Folders are read on their own PC.");
      if (ctx.db.settings.aiUse.importFallback === "never") throw new HostError("conflict", "Reading with AI is off in AI USE.", { aiUse: "importFallback", gate: "skip" });
      if (asks("importFallback") && !confirm) throw new HostError("conflict", "AI USE asks first for this.", { aiUse: "importFallback", gate: "ask" });
      await later(3000);
      // This tag still marks an AI fallback regardless of agent on the host.
      return { ...resumeBatch(ctx, file, false), reader: report("resume (Claude)", 100, []) };
    },
    "import.review": ({ batches }) => reviewOf(ctx, batches),
    "import.apply": ({ review }) => {
      const labels = review.sources.map(sourceLabel);
      let changed = false;
      const notes: ImportApplied["notes"] = [];
      for (const row of review.rows) {
        // Ticked rows apply; an unticked skill row is kept as a proposed skill (as the host).
        if (!row.selected && row.item.kind !== "skill") continue;
        const r = applyRow(ctx, row, row.sources[0] ?? labels[0] ?? "import");
        changed ||= r.changed;
        if (r.noteId && row.item.kind === "entry" && row.item.entry.kind !== "education") notes.push({ rowId: row.id, noteId: r.noteId, kind: row.item.entry.kind, added: r.added ?? false });
      }
      const bank = clone(ctx.db.bank);
      // An apply that changed nothing raises no event (the host's rule).
      if (changed) ctx.emit({ type: "bank.updated", data: bank });
      return { ...clone(bank), notes, changed };
    },
    "import.find_projects": async () => {
      if (remote()) throw new HostError("forbidden", "import.find_projects is only available on the host PC");
      // As the host: `import.stop_find` ends the scan early with what it found so far.
      const stopped = await Promise.race([later(reads.includes("slow") ? 8000 : 2000).then(() => false), new Promise<boolean>((r) => (stopFind = () => r(true)))]);
      stopFind = null;
      const batch = projectsBatch(ctx, Number(ctx.flag("projects") ?? 0) || 0);
      if (!stopped) return batch;
      const kept = batch.entries.slice(0, 1);
      const left = batch.entries.length - kept.length;
      return {
        ...batch,
        entries: kept,
        skills: batch.skills.filter((s) => s.seenIn.some((name) => kept.some((e) => e.name === name))),
        notImported: [
          ...batch.notImported,
          { what: "the rest of the scan", why: "stopped when you pressed Stop; C:\\Users\\demo\\Documents and what follows were not looked at" },
          ...(left > 0 ? [{ what: left === 1 ? "1 project that was found" : `${left} projects that were found`, why: "not read: the scan stopped when you pressed Stop" }] : []),
        ],
        reader: { ...batch.reader, score: Math.min(batch.reader.score, 70) },
      };
    },
    "import.stop_find": () => {
      if (remote()) throw new HostError("forbidden", "import.stop_find is only available on the host PC");
      stopFind?.();
      return {};
    },
    "import.github": async ({ user, private: includePrivate }) => {
      await later(1500);
      if (ctx.flag("github") === "limited") throw new HostError("rate_limited", "GitHub asked us to wait before reading more.");
      if (includePrivate && (ctx.flag("github") === "nogh" || remote())) throw new HostError("unavailable", "The gh tool is not signed in on that PC.");
      if (!user.trim()) throw new HostError("bad_request", "Type a GitHub user name.");
      return githubBatch(user.trim(), ctx.flag("github") === "none");
    },
    "import.draft_bullets": async ({ noteIds, confirm }) => {
      if (ctx.db.settings.aiUse.draftBullets === "never") throw new HostError("conflict", "Drafting with AI is off in AI USE.", { aiUse: "draftBullets", gate: "skip" });
      if (asks("draftBullets") && !confirm) throw new HostError("conflict", "AI USE asks first for this.", { aiUse: "draftBullets", gate: "ask" });
      await later(2500);
      for (const id of noteIds) {
        const note = ctx.db.bank.view.notes.find((n) => n.id === id);
        if (!note) continue;
        const texts = [`Built ${note.name} end to end (verify)`, `Kept ${note.name} running with a small test suite (verify)`, `Wrote the ${note.name} README and setup guide (verify)`];
        note.bullets.push(...texts.map((text, i): NoteBullet => ({ id: `${id}-draft-${Date.now().toString(36)}${i}`, text, verified: false, confirmed: false, origin: { kind: "user" } })));
      }
      const bank = clone(ctx.db.bank);
      ctx.emit({ type: "bank.updated", data: bank });
      return clone(bank);
    },
    "history.list": () => clone(ctx.db.history),
    "history.remove": ({ id }) => {
      const before = ctx.db.history.length;
      ctx.db.history = ctx.db.history.filter((h) => h.id !== id);
      if (ctx.db.history.length === before) throw new HostError("not_found", `history ${id}`);
      return {};
    },
  };
}
