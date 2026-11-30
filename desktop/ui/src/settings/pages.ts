// Settings › the pages down the rail and what each holds, as data: groups, pages (id, title, one
// plain sentence, level) and rows (id, name as the page shows it, block heading, level, a few
// synonyms for search). The pages render from their own block components; `pages.test.ts`
// renders each page in Advanced on the demo data and checks every row here is on its page and
// every row on a page is here, so this list cannot drift from what is drawn.
//
// Levels: `basic` is a choice a person makes about what they want or how careful the app should
// be, plus anything they must act on (a sign-in, a set-up button, a check). `advanced` is a
// number that tunes behaviour, a word list, a model or agent override, a diagnostic, an address
// or token, anything experimental. Hiding is display only: a hidden setting keeps working.

import { AGENT_KINDS, AGENT_NAME } from "../chat/agents.logic";
import type { SettingsPageId } from "../shell/router";
import { DENIED_WORDS } from "./agent-perms.logic";
import { USES } from "./ai-use.logic";
import { TABLE_KEYS, TABLE_SPECS } from "./import-rules.logic";
import { WEIGHTS } from "./rules.logic";

export type Level = "basic" | "advanced";

export type IndexRow = {
  /** Unique on its page; `data-row` on the rendered row, and the route's `row`. */
  id: string;
  /** As the page shows it. */
  name: string;
  /** The block heading it sits under. */
  block: string;
  level: Level;
  synonyms?: readonly string[];
  /** Round 7: drawn only while this holds (`automatic`: while Answers is Automatic). */
  when?: "automatic";
};

export type PageDef = {
  id: SettingsPageId;
  title: string;
  sentence: string;
  level: Level;
  rows: readonly IndexRow[];
};

export type GroupDef = { heading: string; pages: readonly PageDef[] };

const B = "basic" as const;
const A = "advanced" as const;

const row = (id: string, name: string, block: string, level: Level, synonyms: readonly string[] = []): IndexRow => ({ id, name, block, level, synonyms });
/** A row drawn only while Answers is Automatic (round 7's ANSWERED FOR YOU). */
const auto = (r: IndexRow): IndexRow => ({ ...r, when: "automatic" });

/* ------------------------------------------------------------------ */
/* The pages                                                           */
/* ------------------------------------------------------------------ */

const looking: PageDef = {
  id: "looking",
  title: "Looking for",
  sentence: "The roles you want and the terms you would take.",
  level: B,
  rows: [
    row("roles", "Roles", "LOOKING FOR", B, ["job title", "position"]),
    row("places", "Places", "LOOKING FOR", B, ["location", "city"]),
    row("level", "Level", "LOOKING FOR", B, ["seniority", "senior"]),
    row("work-mode", "Work mode", "LOOKING FOR", B, ["remote", "hybrid", "on-site", "office"]),
    row("salary", "Minimum salary", "LOOKING FOR", B, ["salary", "pay", "currency", "compensation"]),
    row("relocate", "Open to relocating", "LOOKING FOR", B, ["move", "relocation"]),
    row("sponsorship", "Need sponsorship", "LOOKING FOR", B, ["visa", "work permit"]),
  ],
};

const boards: PageDef = {
  id: "boards",
  title: "Job boards",
  sentence: "The company job boards your search reads.",
  level: B,
  rows: [
    row("board-link", "Careers page link", "BOARDS", B, ["add a board", "greenhouse", "lever", "ashby", "url"]),
    row("board-list", "Boards", "BOARDS", B, ["remove a board", "sweep", "open postings", "domain", "failing"]),
  ],
};

const matching: PageDef = {
  id: "matching",
  title: "Matching",
  sentence: "How jobs are scored, and which ones are ruled out.",
  level: B,
  rows: [
    row("skill-matching", "Skill matching", "MATCHING", B, ["posting keywords", "my skills"]),
    row("gap-filling", "Gap filling", "MATCHING", B, ["gap fill", "must-haves"]),
    ...WEIGHTS.map((w) => row(`weight-${w.key}`, w.label, "MATCHING RULES", A, ["weight", "score", "ranking"])),
    row("rule-experience", "Rule out roles asking more experience than you have", "MATCHING RULES", B, ["years", "rule-out"]),
    row("experience-margin", "Margin in years", "MATCHING RULES", A, ["experience gap", "years"]),
    row("rule-level", "Rule out roles above your level", "MATCHING RULES", B, ["seniority", "rule-out"]),
    row("rule-countries", "Rule out roles outside your work countries", "MATCHING RULES", B, ["country", "abroad", "rule-out"]),
    row("extra-keywords", "Also treat as skills", "MATCHING RULES", A, ["keywords", "extra keywords", "word list"]),
    row("ignored-keywords", "Never treat as skills", "MATCHING RULES", A, ["keywords", "ignored keywords", "word list"]),
  ],
};

const resume: PageDef = {
  id: "resume",
  title: "Résumé",
  sentence: "How each résumé is put together.",
  level: B,
  rows: [
    row("fill-page", "Fill the page", "ASSEMBLY", B, ["one page", "length", "resume"]),
    row("keep-current", "Always keep current jobs", "ASSEMBLY", B, ["current job", "resume"]),
    row("bullets", "Bullets per entry", "ASSEMBLY", A, ["bullet points", "resume"]),
    row("skill-lines", "Fill the skills lines", "ASSEMBLY", A, ["skills section", "resume"]),
  ],
};

const applying: PageDef = {
  id: "applying",
  title: "Applying",
  sentence: "How applications are checked and sent.",
  level: B,
  rows: [
    row("submission", "Submission", "SUBMISSION", B, ["review each", "batch", "send", "submit"]),
    row("answers", "Answers", "SUBMISSION", B, ["ask me", "automatic", "questions"]),
    auto(row("afy-willingness", "Willingness questions", "ANSWERED FOR YOU", B, ["say yes", "answered for you", "on call", "travel", "overtime", "favourable", "automatic"])),
    auto(row("afy-self-id", "Self-identification", "ANSWERED FOR YOU", A, ["decline", "gender", "ethnicity", "veteran", "disability", "eeo", "answered for you"])),
    auto(row("afy-topics", "Topics", "ANSWERED FOR YOU", A, ["willingness topics", "on call", "travel", "weekends", "background check", "drug test", "answered for you"])),
    row("per-employer", "Per employer a day", "PACING", A, ["pacing", "limit", "company"]),
    row("per-day", "Per day", "PACING", A, ["pacing", "limit"]),
    row("min-gap", "Minimum gap", "PACING", A, ["pacing", "minutes", "wait"]),
  ],
};

const sites: PageDef = {
  id: "sites",
  title: "Company sites",
  sentence: "Company sites that need an account, and what each may do by itself.",
  level: B,
  rows: [
    row("sites", "Company sites", "PORTALS", B, ["sign in", "session", "portal", "workday", "continue by itself", "submit on approval", "supervised", "automatic"]),
    row("requests", "Requests seen", "PORTALS", A, ["diagnostic", "network"]),
    row("notes", "Notes", "PORTALS", A, ["learned notes", "proposed", "accept", "portal notes"]),
  ],
};

const importing: PageDef = {
  id: "importing",
  title: "Importing",
  sentence: "The rules an import reads your work with.",
  level: A,
  rows: [
    row("rules-file", "Export rules", "RULES", A, ["import rules", "reset all", "rules file"]),
    ...TABLE_KEYS.map((k) => row(`table-${k}`, TABLE_SPECS[k].title, "RULES", A, [TABLE_SPECS[k].decides, "rule set"])),
    row("scan-look-in", "Look in", "RULES", A, ["where to look", "find my projects", "usual places", "picked folders"]),
    row("scan-folders", "Add a folder", "RULES", A, ["where to look", "folders"]),
    row("scan-depth", "Levels deep", "RULES", A, ["where to look", "depth"]),
    row("scan-skip", "Also skip", "RULES", A, ["where to look", "skip folders"]),
  ],
};

const agents: PageDef = {
  id: "agents",
  title: "Agents",
  sentence: "The AI agents found on the PC, and whether each is ready.",
  level: B,
  rows: [
    row("find-agents", "Find agents", "AGENTS", B, ["detect", "install", "look again"]),
    ...AGENT_KINDS.map((k) => row(`agent-${k}`, AGENT_NAME[k], "AGENTS", B, [k, "sign in", "signed in", "version", "form fields", "check"])),
    row("agent-models", "Default model", "AGENTS", A, ["model", "chat model"]),
    row("chat-default", "New chats start on", "AGENTS", B, ["chat", "default agent"]),
    row("sign-in-method", "Sign-in method", "CLAUDE CODE", A, ["claude", "subscription", "api key"]),
    row("small-model", "Small model", "CLAUDE CODE", A, ["claude", "model", "haiku"]),
  ],
};

const aiUse: PageDef = {
  id: "ai-use",
  title: "AI use",
  sentence: "When the app may ask an agent for help, and how much it used today.",
  level: B,
  rows: [
    ...USES.map((u) => row(`use-${u.kind}`, u.name, "AI USE", B, ["ai", "follow", "ask", "automatic", "never"])),
    row("budget", "Budget per application", "USAGE", B, ["token", "tokens", "budget", "cost", "limit"]),
    row("usage", "Usage", "USAGE", B, ["tokens today", "no ai", "median"]),
  ],
};

const automation: PageDef = {
  id: "automation",
  title: "Automation",
  sentence: "Which agent does the app's own work.",
  level: B,
  rows: [
    row("default-agent", "Default agent", "AUTOMATION RUNS ON", B, ["automatic", "agent", "codex", "claude"]),
    ...USES.map((u) => row(`auto-${u.kind}`, u.name, "AUTOMATION RUNS ON", A, ["agent for", "per use"])),
    row("models", "Models", "AUTOMATION RUNS ON", A, ["model override", "small model", "large model"]),
  ],
};

const permissions: PageDef = {
  id: "permissions",
  title: "Permissions",
  sentence: "What agents may do in a chat without asking.",
  level: B,
  rows: [
    row("preset", "For each chat", "WHAT AGENTS MAY DO HERE", B, ["permissions", "preset", "ask", "usual", "everything"]),
    row("per-agent", "Per agent", "WHAT AGENTS MAY DO HERE", B, ["flags", "permissions"]),
    row("allowed-commands", "Allowed commands", "WHAT AGENTS MAY DO HERE", A, ["allow list", "commands", "claude"]),
    row("always-denied", DENIED_WORDS.title, "WHAT AGENTS MAY DO HERE", A, ["deny list", "always denied", "file tools", "sign-in files", "data folder", "claude"]),
  ],
};

const chrome: PageDef = {
  id: "chrome",
  title: "Chrome",
  sentence: "The browser that fills in your applications.",
  level: B,
  rows: [
    row("chrome", "Chrome", "CHROME", B, ["browser", "version"]),
    row("profile", "Profile", "CHROME", B, ["set up", "chrome profile"]),
    row("browser-agent", "Browser agent", "CHROME", A, ["experimental", "nostavio tools", "claude in chrome"]),
  ],
};

const webView: PageDef = {
  id: "web-view",
  title: "Web view",
  sentence: "Your status page on the Nostavio website. Off until you turn it on and sign in there.",
  level: B,
  rows: [
    row("web-view", "Web view", "WEB VIEW", B, ["website", "status page", "dashboard", "status upload", "sign in", "connect", "disconnect"]),
    row("github-on-connect", "Look up my GitHub projects when I connect", "WEB VIEW", B, ["github", "projects", "import", "repositories"]),
    row("site-address", "Website address", "WEB VIEW", A, ["url", "website address", "site"]),
    row("address", "Status address", "CONNECT BY HAND", A, ["url", "status upload address", "connect by hand"]),
    row("token", "Token", "CONNECT BY HAND", A, ["website token", "connect by hand", "connection code"]),
  ],
};

const about: PageDef = {
  id: "about",
  title: "About",
  sentence: "This copy of Nostavio.",
  level: B,
  rows: [
    row("version", "Nostavio", "ABOUT", B, ["version", "about"]),
    row("updates", "Updates", "UPDATES", B, ["update", "check for updates", "new version", "upgrade", "what's new", "release notes", "restart to update"]),
    row("automatic-updates", "Automatic updates", "UPDATES", B, ["auto update", "background download", "update"]),
  ],
};

export const GROUPS: readonly GroupDef[] = [
  { heading: "YOUR SEARCH", pages: [looking, boards, matching] },
  { heading: "RÉSUMÉ AND APPLYING", pages: [resume, applying, sites, importing] },
  { heading: "AI", pages: [agents, aiUse, automation, permissions] },
  { heading: "THIS PC", pages: [chrome, webView, about] },
];

export const PAGES: readonly PageDef[] = GROUPS.flatMap((g) => g.pages);

/** The first page (the bare route's fallback, and where Basic lands from an Advanced page). */
export const FIRST_PAGE: SettingsPageId = PAGES[0].id;

const BY_ID = new Map(PAGES.map((p) => [p.id, p]));

export function pageDef(id: SettingsPageId): PageDef {
  const p = BY_ID.get(id);
  if (!p) throw new Error(`no settings page ${id}`);
  return p;
}

/** A row on a page, or undefined. */
export function rowDef(page: SettingsPageId, rowId: string | null | undefined): IndexRow | undefined {
  return rowId ? BY_ID.get(page)?.rows.find((r) => r.id === rowId) : undefined;
}

/* ------------------------------------------------------------------ */
/* Levels                                                              */
/* ------------------------------------------------------------------ */

export const shown = (level: Level, at: Level): boolean => at === "basic" || level === "advanced";

/** The rail's groups at a level (Advanced pages are absent from Basic; an empty group goes). */
export function railGroups(level: Level): GroupDef[] {
  return GROUPS.map((g) => ({ heading: g.heading, pages: g.pages.filter((p) => shown(level, p.level)) })).filter((g) => g.pages.length > 0);
}

/** The rows a page shows at a level. */
export function rowsAt(page: SettingsPageId, level: Level): IndexRow[] {
  const p = pageDef(page);
  if (!shown(level, p.level)) return [];
  return p.rows.filter((r) => shown(level, r.level));
}

/** Opening this page (and row) needs Advanced. */
export function needsAdvanced(page: SettingsPageId, rowId?: string | null): boolean {
  return pageDef(page).level === "advanced" || rowDef(page, rowId)?.level === "advanced";
}

/** Where the window is when the switch goes to `level`: an Advanced page in Basic goes to the first page. */
export function pageAfterSwitch(page: SettingsPageId, level: Level): SettingsPageId {
  return shown(level, pageDef(page).level) ? page : FIRST_PAGE;
}

/* ------------------------------------------------------------------ */
/* Search                                                              */
/* ------------------------------------------------------------------ */

/** Lower case, accents off (`Résumé` → `resume`), runs of space folded. */
export function fold(text: string): string {
  return text.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase().replace(/\s+/g, " ").trim();
}

export type Hit = { page: PageDef; row: IndexRow };
export type HitGroup = { page: PageDef; hits: Hit[] };

/**
 * The rows matching a query, in page order, grouped by page. Every word of the query must be in
 * the row's name, its page's title, its block heading or one of its synonyms (case and accents
 * ignored). Advanced rows and pages are found in Basic too (the result says so). Empty query: none.
 */
export function searchSettings(query: string): HitGroup[] {
  const words = fold(query).split(" ").filter(Boolean);
  if (words.length === 0) return [];
  const out: HitGroup[] = [];
  for (const page of PAGES) {
    const hits = page.rows
      .filter((r) => {
        const hay = fold([r.name, page.title, r.block, ...(r.synonyms ?? [])].join(" | "));
        return words.every((w) => hay.includes(w));
      })
      .map((r) => ({ page, row: r }));
    if (hits.length > 0) out.push({ page, hits });
  }
  return out;
}

/** A hit is Advanced when its row or its page is. */
export const hitLevel = (h: Hit): Level => (h.page.level === "advanced" || h.row.level === "advanced" ? "advanced" : "basic");
