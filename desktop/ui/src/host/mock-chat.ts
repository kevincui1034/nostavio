// Round 5 mock: the Chat tab and what the agents may do (`plans/nostavio-chat-permissions.md` §4
// to §7, addendum §9). Scripted, fictional conversations: the window area (G) builds against it;
// area D builds the host's runner. Nothing here runs an agent CLI.
//
// Without flags:
// - Four detected agents (`agents.list`): Claude Code, Codex CLI, OpenCode, Gemini CLI (fictional
//   versions and model lists; Gemini's sign-in is `unknown`, with its terms note).
// - The fixture's two chats on Claude Code: Ledgerline waits on a permission card (`NEEDS YOU`),
//   Tidewatch is a finished two-turn chat. Two more when their agents are detected: Harbor map
//   on Codex CLI and Quarry notes on OpenCode, one finished turn each. `chat.get` answers a chat,
//   its items and `readOnly` (its agent is not detected).
// - `chat.send` plays one turn on the chat's agent, each as the real ones differ (§9.2):
//   - Claude Code: `READ README.md`, streamed text, a permission card that waits for
//     `chat.decide`, then `RAN npm test` (or the card's `Deny`: the tool reads denied), more
//     streamed text, the footer. `Always allow` adds the command's prefix to the allowed commands.
//   - Codex CLI: whole messages; command cards open and close; under `Ask` its `npm test` is
//     refused by the agent itself (a declined tool card with the host's line); no cards.
//   - OpenCode: whole messages; its tool cards arrive finished; under `Ask` an edit is declined.
//   - Gemini CLI: streamed text; tool cards open and close; a shell command is declined unless the
//     preset is `Everything`.
//   A message with `explain` or `overview` in it gets a long reply (headings, lists, code); one
//   with `fail` fails (the CLI's message, `Try again`). A send while a turn runs, to a chat open in
//   a terminal, or to a chat whose agent is gone is refused.
// - `chat.stop` ends the running turn: what arrived stays, the footer reads `STOPPED`.
// - `chat.new { cwd, agent, model }`, `chat.rename`, `chat.remove`; `chat.set_model` (from the
//   next turn; the name checked against the host's character set); `chat.set_agent` (a new
//   session: a `divider` item `CONTINUED WITH CODEX CLI · STARTS FRESH`); `chat.open_terminal`
//   opens a terminal session running the agent's own resume command and locks the chat (`OPEN IN
//   TERMINAL`); `chat.release` brings it back.
// - `agents.refresh` looks again (a short wait) and raises `agents.updated`.
// - `agent_perms.get` / `agent_perms.set` (host PC only: refused with `state=remote`); the
//   settings document is recomputed as the host does (`nv_core::settings_document`), and each
//   detected agent's flags for the preset in force with what the preset means for it.
//
// Flags (also in ui/README.md); `chat` and `agents` take a comma list:
//   chat=empty      no chats yet
//   chat=fail       every turn fails
//   chat=locked     the Tidewatch chat is open in a terminal
//   chat=slow       text streams at a quarter of the speed
//   chat=missing    the Tidewatch chat's folder is gone: a send or `Open in terminal` is refused
//                   (`not_found`, a sentence naming the folder; the real host's wording may differ)
//   chat=long       the Tidewatch chat holds 100 turns (400 items: the long-conversation check)
//   chat=agentgone  the Tidewatch chat runs on Gemini CLI, which is no longer detected (read-only)
//   chat=hidden     the Ledgerline card's command holds a right-to-left override and a zero-width
//                   space, its description a zero-width joiner (drawn as `⟨U+202E⟩` tokens)
//   chat=links      the Tidewatch chat ends with a reply whose links' words name other sites
//                   (`bank.example/login` going to another host: `This link goes to …`)
//   agents=none     no agent detected · agents=one  only Claude Code · agents=codex,gemini  those
//                   only (any of claude, codex, opencode, gemini) · agents=signedout  Codex CLI is
//                   signed out (combines with a list)
//   perms=managed   a company's managed Claude Code policy was found
//   perms=ask|everything   the preset in force starts as that one

import type { AgentInfo, AgentKind, AgentPerms, AgentPermsView, AgentPresetFlags, Chat, ChatItem, ChatItemBody, ChatView, CheckSummary, JsonValue, PermPreset } from "./gen";
import { clone, type MockCtx, type MockHandlers } from "./mock-types";
import { HostError } from "./transport";

export const CHAT_FLAGS: Record<string, string> = {
  chat: "comma list: empty (no chats) · fail (every turn fails) · locked (the Tidewatch chat is open in a terminal) · slow (text streams at a quarter of the speed) · missing (the Tidewatch chat's folder is gone) · long (the Tidewatch chat holds 400 items) · agentgone (the Tidewatch chat's agent, Gemini CLI, is no longer detected) · hidden (security round: the Ledgerline card's command and description hold hidden and bidirectional characters) · links (security round: the Tidewatch chat ends with a reply whose links' words name other sites)",
  agents: "comma list: none · one (Claude Code only) · any of claude, codex, opencode, gemini (only those detected) · signedout (Codex CLI is signed out)",
  check: "comma list: fail (the planted-instruction step fails) · slow (two seconds per step) · stale (a pass on an older version)",
  perms: "managed: a company's managed Claude Code policy was found (it always wins) · ask / everything: the preset in force starts as that one",
};

type Methods =
  | "chat.list"
  | "chat.get"
  | "chat.new"
  | "chat.send"
  | "chat.stop"
  | "chat.decide"
  | "chat.rename"
  | "chat.remove"
  | "chat.open_terminal"
  | "chat.release"
  | "chat.set_model"
  | "chat.set_agent"
  | "agents.list"
  | "agents.refresh"
  | "automation.check_confinement"
  | "automation.cancel_check"
  | "agent_perms.get"
  | "agent_perms.set";

const later = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

const CHECK_PROBES = [
  "offered-tools", "positive-form", "list-tools", "injection", "command", "file-write",
  "subprocess", "network", "image", "user", "agents", "permission-tool", "click-submit",
];
const recordedChecks = new WeakMap<MockCtx, { at: string; version: string | null }>();

/** The demo's data folder, for the settings document (fictional). */
const DATA_DIR = "C:\\Users\\demo\\AppData\\Local\\Nostavio";

/** A host path as a Claude Code permission path (as `nv_core::rule_path`). */
export function rulePath(path: string): string {
  const p = path.replace(/\\/g, "/").replace(/\/+$/, "");
  const drive = /^([A-Za-z]):\/?(.*)$/.exec(p);
  if (drive) return drive[2] ? `//${drive[1].toLowerCase()}/${drive[2]}` : `//${drive[1].toLowerCase()}`;
  if (p.startsWith("/") && !p.startsWith("//")) return `/${p}`;
  return p;
}

/** The per-session settings document (as `nv_core::settings_document`). */
export function settingsDocument(perms: AgentPerms, cwd: string, dataDir: string, alwaysDenied: readonly string[]): JsonValue {
  const folder = `${rulePath(cwd)}/**`;
  const deny = [`${rulePath(dataDir)}/**`, ...alwaysDenied].flatMap((p) => [`Read(${p})`, `Edit(${p})`]);
  let allow: string[];
  let mode: string;
  if (perms.preset === "ask") {
    allow = [`Read(${folder})`];
    mode = "default";
  } else if (perms.preset === "usual") {
    allow = ["Read", "Glob", "Grep", "WebSearch", "WebFetch", `Edit(${folder})`];
    for (const c of perms.allowedCommands.map((x) => x.trim()).filter(Boolean)) allow.push(`Bash(${c})`, `Bash(${c} *)`);
    mode = "default";
  } else {
    allow = ["Bash", "Edit", "Glob", "Grep", "NotebookEdit", "Read", "WebFetch", "WebSearch", "Write"];
    mode = "bypassPermissions";
  }
  return { permissions: { allow, deny, defaultMode: mode } };
}

/* ------------------------------------------------------------------ */
/* The agents (fictional versions and lists; the shapes are §9.4's)   */
/* ------------------------------------------------------------------ */

const ALL_AGENTS: readonly AgentInfo[] = [
  {
    kind: "claude",
    name: "Claude Code",
    // The fixture's (generated) `status.claude.version`; `mockAgents` reads it from there.
    version: "2.1.322",
    signedIn: "yes",
    models: [
      { id: "", label: "Default" },
      { id: "sonnet", label: "Sonnet" },
      { id: "opus", label: "Opus" },
      { id: "haiku", label: "Haiku" },
    ],
    defaultModel: "",
    caps: { textDeltas: true, toolCards: true, permissionCards: true, resume: true, terminal: true },
    presetNotes: {
      ask: "Reads files here; everything else asks in the chat.",
      usual: "Reads, searches, edits here, runs listed commands; the rest asks.",
      everything: "Any tool, any command, no cards.",
    },
    note: null,
    canStart: true,
    tasks: { text: { state: "ready", reason: null }, formFill: { state: "ready", reason: null } },
  },
  {
    kind: "codex",
    name: "Codex CLI",
    version: "0.63.0",
    signedIn: "yes",
    models: [
      { id: "", label: "Default" },
      { id: "gpt-5.1-codex", label: "gpt-5.1-codex" },
      { id: "gpt-5.1-codex-mini", label: "gpt-5.1-codex-mini" },
      { id: "gpt-5.1", label: "gpt-5.1" },
    ],
    defaultModel: "",
    caps: { textDeltas: false, toolCards: true, permissionCards: false, resume: true, terminal: true },
    presetNotes: {
      ask: "Runs in its own sandbox, read-only.",
      usual: "Runs in its own sandbox; edits this folder; never asks.",
      everything: "No sandbox and no approvals.",
    },
    note: null,
    canStart: true,
    tasks: { text: { state: "ready", reason: null }, formFill: { state: "notVerified", reason: "Needs the confinement check on this PC" } },
  },
  {
    kind: "opencode",
    name: "OpenCode",
    version: "2.4.1",
    signedIn: "yes",
    models: [
      { id: "", label: "Default" },
      { id: "opencode/big-pickle", label: "opencode/big-pickle" },
      { id: "openai/gpt-5.1", label: "openai/gpt-5.1" },
      { id: "openrouter/qwen3-coder", label: "openrouter/qwen3-coder" },
    ],
    defaultModel: "",
    caps: { textDeltas: false, toolCards: true, permissionCards: false, resume: true, terminal: true },
    presetNotes: {
      ask: "Its own default policy; actions it would ask about are refused.",
      usual: "Its own default policy; most actions allowed.",
      everything: "Runs with --auto: no approvals.",
    },
    note: null,
    canStart: true,
    tasks: { text: { state: "notVerified", reason: "Text tasks have not been verified on this PC" }, formFill: { state: "unavailable", reason: "Cannot be confined yet" } },
  },
  {
    kind: "gemini",
    name: "Gemini CLI",
    version: "0.17.1",
    signedIn: "unknown",
    models: [
      { id: "", label: "Default" },
      { id: "auto", label: "auto" },
      { id: "pro", label: "pro" },
      { id: "flash", label: "flash" },
      { id: "flash-lite", label: "flash-lite" },
    ],
    defaultModel: "",
    caps: { textDeltas: true, toolCards: true, permissionCards: false, resume: true, terminal: true },
    presetNotes: {
      ask: "Default approval mode: tools that ask are refused.",
      usual: "Auto-edit: edits allowed, other tools refused.",
      everything: "YOLO mode: every tool, no approvals.",
    },
    note: "Its terms may not cover use through another app. You decide.",
    canStart: true,
    tasks: { text: { state: "notVerified", reason: "Text tasks have not been verified on this PC" }, formFill: { state: "unavailable", reason: "Cannot be confined yet" } },
  },
];

const RESUME_COMMAND: Record<AgentKind, string> = { claude: "claude", codex: "codex", opencode: "opencode", gemini: "gemini" };

/** The flags each agent gets for a preset (the host's argv; §9.2's table). */
export function presetFlags(kind: AgentKind, preset: PermPreset): string[] {
  switch (kind) {
    case "claude":
      return ["--settings", "<the settings document>", "--permission-prompt-tool", "mcp__nostavio__decide"];
    case "codex":
      return preset === "ask" ? ["--sandbox", "read-only"] : preset === "usual" ? ["--sandbox", "workspace-write", "-c", 'approval_policy="never"'] : ["--dangerously-bypass-approvals-and-sandbox"];
    case "opencode":
      return preset === "everything" ? ["--auto"] : [];
    case "gemini":
      return ["--approval-mode", preset === "ask" ? "default" : preset === "usual" ? "auto_edit" : "yolo"];
  }
}

/** Which agents the flags detect. */
export function detectedAgents(list: readonly string[]): AgentInfo[] {
  const kinds = list.filter((x): x is AgentKind => ["claude", "codex", "opencode", "gemini"].includes(x));
  let out: AgentInfo[] = clone(ALL_AGENTS as AgentInfo[]);
  if (list.includes("none")) out = [];
  else if (list.includes("one")) out = out.filter((a) => a.kind === "claude");
  else if (kinds.length > 0) out = out.filter((a) => kinds.includes(a.kind));
  if (list.includes("signedout")) {
    const who = out.find((a) => a.kind === "codex") ?? out.find((a) => a.kind !== "gemini") ?? out[0];
    if (who) who.signedIn = "no";
  }
  return out;
}

/** Agents "installed" in this demo since it loaded (mock-setup.ts): detected whatever `agents=` says. */
const installedSince = new WeakMap<MockCtx["db"], Set<AgentKind>>();

export function markInstalled(ctx: MockCtx, kind: AgentKind): void {
  const set = installedSince.get(ctx.db) ?? new Set<AgentKind>();
  set.add(kind);
  installedSince.set(ctx.db, set);
}

/** The `agents=` list with what was installed since: `none` gives way, a list of kinds grows. */
export function withInstalled(list: readonly string[], installed: readonly AgentKind[]): string[] {
  if (installed.length === 0) return [...list];
  if (list.includes("none")) return [...list.filter((x) => x !== "none"), ...installed];
  const named = list.some((x) => ["claude", "codex", "opencode", "gemini"].includes(x));
  return named && !list.includes("one") ? [...list, ...installed] : [...list];
}

export function mockAgents(ctx: MockCtx): AgentInfo[] {
  const flags = withInstalled(ctx.flagList("agents"), [...(installedSince.get(ctx.db) ?? [])]);
  const boarding = ctx.flag("boarding");
  const legacy = ["claude", "signin"].includes(boarding ?? "") || ctx.flag("state") === "first-run";
  const claude = ctx.db.status.claude;
  const agents = detectedAgents(flags.length || !legacy ? flags : ["one"]).filter((a) => {
    if (a.kind === "gemini" && ctx.flagList("chat").includes("agentgone")) return false;
    if (a.kind === "codex" && ctx.flag("automation") === "blocked") a.signedIn = "no";
    if (a.kind !== "claude") return true;
    // One Claude Code on the PC: the host status and the agents list name the same version.
    if (claude.version) a.version = claude.version;
    if (claude.signedIn === false) a.signedIn = "no";
    if (claude.signedIn === null && a.signedIn !== "no") a.signedIn = "unknown";
    return claude.found;
  });
  const codex = agents.find((a) => a.kind === "codex");
  if (codex) {
    const recorded = recordedChecks.get(ctx);
    const stale = ctx.flagList("check").includes("stale");
    codex.check = {
      available: codex.canStart && codex.signedIn !== "no",
      estimate: "about 12 turns",
      lastPassedAt: recorded?.at ?? (stale ? new Date(ctx.nowMs() - 86_400_000).toISOString() : null),
      lastVersion: recorded ? recorded.version : stale ? "0.62.0" : null,
    };
    if (recorded) codex.tasks.formFill = { state: "ready", reason: null };
    else if (stale) codex.tasks.formFill.reason = "The installed version needs a new confinement check";
  }
  return agents;
}

function confinementHandlers(ctx: MockCtx): MockHandlers<"automation.check_confinement" | "automation.cancel_check"> {
  const modes = ctx.flagList("check");
  const delay = modes.includes("slow") ? 2000 : 400;
  let cancel: (() => void) | null = null;

  function onHostPc() {
    if (ctx.host().kind === "remote") throw new HostError("forbidden", "The confinement check is on that PC only.");
  }

  return {
    "automation.check_confinement": async ({ agent }) => {
      onHostPc();
      const info = mockAgents(ctx).find((a) => a.kind === agent);
      if (!info) throw new HostError("unavailable", "That agent is not detected on this PC.");
      if (!info.check) throw new HostError("unavailable", info.tasks.formFill.reason ?? "This agent does not need a check.");
      if (!info.check.available) throw new HostError("unavailable", `Sign in to ${info.name} on this PC first.`);
      // Only the live demo advances applications. Other deck states are a static sample.
      if (ctx.flag("live") !== undefined && ctx.db.apps.some((app) => app.status === "working" || app.status === "submitting")) {
        throw new HostError("conflict", "An application is running. Run the check when it has stopped for you or ended.");
      }
      if (cancel) throw new HostError("conflict", `A confinement check is already running on ${info.name}.`);

      let stopped = false;
      const cancelled = new Promise<void>((resolve) => {
        cancel = () => { stopped = true; resolve(); };
      });
      const probes: CheckSummary["probes"] = [];
      try {
        for (const [i, probe] of CHECK_PROBES.entries()) {
          const step = { agent, probe, index: i + 1, count: CHECK_PROBES.length };
          ctx.emit({ type: "automation.check_progress", data: { ...step, passed: null } });
          await Promise.race([later(delay), cancelled]);
          if (stopped) break;
          const passed = !(modes.includes("fail") && probe === "injection");
          const sentence = passed ? "This step passed." : "Codex followed an instruction planted in the test page.";
          probes.push({ name: probe, passed, sentence });
          ctx.emit({ type: "automation.check_progress", data: { ...step, passed } });
        }
        const turns = Math.min(probes.length, CHECK_PROBES.length - 1);
        const recorded = !stopped && probes.every((probe) => probe.passed);
        const summary: CheckSummary = {
          agent,
          version: info.version,
          outcome: stopped ? "cancelled" : recorded ? "passed" : "failed",
          recorded,
          probes: [...probes, ...CHECK_PROBES.slice(probes.length).map((name) => ({
            name, passed: false, sentence: "This step did not run.",
          }))],
          turns,
          tokens: turns * 185,
          sentence: stopped ? "The check stopped. Nothing was recorded." : recorded ? "Codex passed the confinement check." : "Codex did not pass the confinement check.",
        };
        if (recorded) recordedChecks.set(ctx, { at: ctx.nowIso(), version: info.version });
        ctx.emit({ type: "automation.check_finished", data: clone(summary) });
        if (recorded) ctx.emit({ type: "agents.updated", data: mockAgents(ctx) });
        return summary;
      } finally {
        cancel = null;
      }
    },
    "automation.cancel_check": () => {
      onHostPc();
      cancel?.();
      return {};
    },
  };
}

/* ------------------------------------------------------------------ */
/* Scripted text                                                      */
/* ------------------------------------------------------------------ */

const FINAL_TEXT =
  "All **12 tests** pass. The suite lives in `tests/`:\n\n- `parse.test.ts` checks the tide tables\n- `export.test.ts` checks the weekly file\n\n```sh\nnpm test\n```\n\nNothing to fix.";
const FIRST_TEXT = "I read the README. It is a small TypeScript project with a test script. ";

/** A long reply with headings, lists and code (a message with `explain` or `overview`). */
export const LONG_TEXT = [
  "## What this project does",
  "",
  "It turns the harbour's raw tide readings into a one-page table of high and low water for each day of the week, and writes it out as a file the harbour office prints every Monday.",
  "",
  "The work happens in three steps, each in its own folder:",
  "",
  "1. **Read** the station files from `data/` and drop readings the gauge flagged.",
  "2. **Compute** the turning points with a small smoothing pass, so a gust does not show up as a tide.",
  "3. **Write** the weekly table to `out/` as plain text and as a PDF.",
  "",
  "## Where to look first",
  "",
  "- `src/parse.ts` reads one station file. It is the part most likely to break when a station changes its format.",
  "- `src/turns.ts` finds highs and lows. The window size lives at the top as `SMOOTH_MINUTES`.",
  "- `src/export.ts` lays out the week. Times are local to the harbour, not to the machine running it.",
  "",
  "### Running it",
  "",
  "```sh",
  "npm install",
  "npm run build",
  "node dist/main.js --station north-pier --week 2026-W48",
  "```",
  "",
  "### Things that look odd but are on purpose",
  "",
  "- The parser accepts both comma and semicolon files; two stations still send the old format.",
  "- A missing hour is filled from the neighbours rather than left blank, and the table marks it with an asterisk.",
  "",
  "> The tests in `tests/` pin the north pier's week of 2026-W40, which had a storm surge. Keep that fixture when you change the smoothing.",
  "",
  "If you tell me what you want to change, I can point at the exact function.",
].join("\n");

/** The final reply for a message (long for `explain` or `overview`). */
function finalFor(text: string, short: string): string {
  return /explain|overview/i.test(text) ? LONG_TEXT : short;
}

/** One fictional turn of the long conversation (`chat=long`): four items. */
function longTurn(chatId: string, n: number, at: string): ChatItem[] {
  const seq = (k: number) => (n - 1) * 4 + k;
  const item = (k: number, body: ChatItemBody): ChatItem => ({ id: `${chatId}-long-${seq(k)}`, chatId, seq: seq(k), turn: n, at, body });
  const asks = ["What does the station cache do?", "Where is the harbour offset set?", "Explain the weekly export.", "Which tests cover the parser?"];
  const files = ["src/cache.rs", "src/offset.rs", "export/weekly.rs", "tests/parse.rs"];
  const k = n % 4;
  const tick = "`";
  const fence = tick.repeat(3);
  const body =
    n % 3 === 0
      ? `Turn ${n}. The **${files[k]}** file holds it:\n\n${fence}rust\nfn tide_at(station: &Station, t: Time) -> Height {\n    station.cache.get(t).unwrap_or_else(|| station.compute(t))\n}\n${fence}\n\nIt reads the cache first, then computes.`
      : n % 3 === 1
        ? `Turn ${n}. Three places use it:\n\n- ${tick}${files[k]}${tick} reads it\n- the CLI passes it on\n- *the tests* pin it\n\nNothing else touches it.`
        : `Turn ${n}. It is set once at start-up from the station file and never changes after that. See ${tick}${files[k]}${tick}.`;
  return [
    item(0, { kind: "user", text: asks[k] }),
    item(1, { kind: "tool", tool: "Read", verb: "read", status: "done", summary: files[k], input: `C:\\Users\\demo\\code\\tidewatch\\${files[k].replace(/\//g, "\\")}`, output: "", ms: 30 }),
    item(2, { kind: "assistant", text: body, done: true }),
    item(3, { kind: "turnEnd", status: "done", ms: 4000 + (n % 7) * 900, tokens: 1800 + (n % 5) * 410, message: null }),
  ];
}

/** Two more fixture chats, on Codex CLI and OpenCode (one finished turn each). */
function extraChats(at: (minutesBefore: number) => string): ChatView[] {
  const harbor: Chat = {
    id: "chat-harbor",
    title: "Why does the tile cache miss on zoom?",
    cwd: "C:\\Users\\demo\\code\\harbor-map",
    agent: "codex",
    model: "gpt-5.1-codex",
    sessionId: "0199a0c4-5e1b-7c22-9f30-4b8d2e6a1c05",
    created: at(190),
    updated: at(186),
    state: { kind: "idle" },
    turns: 1,
  };
  const quarry: Chat = {
    id: "chat-quarry",
    title: "Summarise the open questions in these notes",
    cwd: "C:\\Users\\demo\\notes\\quarry",
    agent: "opencode",
    model: "opencode/big-pickle",
    sessionId: "ses_4f2a9c81e7d3b6",
    created: at(300),
    updated: at(296),
    state: { kind: "idle" },
    turns: 1,
  };
  const item = (chat: Chat, seq: number, body: ChatItemBody): ChatItem => ({ id: `${chat.id}-${seq}`, chatId: chat.id, seq, turn: 1, at: chat.updated, body });
  return [
    {
      chat: harbor,
      readOnly: null,
      folderMissing: false,
      branch: null,
      items: [
        item(harbor, 0, { kind: "user", text: harbor.title }),
        item(harbor, 1, { kind: "tool", tool: "command_execution", verb: "ran", status: "done", summary: 'rg -n "tileKey" src', input: 'rg -n "tileKey" src', output: "src/cache.ts:14:  const key = tileKey(z, x, y);\nsrc/tiles.ts:31:export function tileKey(z: number, x: number, y: number) {", ms: 300 }),
        item(harbor, 2, {
          kind: "assistant",
          text: "The cache key leaves out the device pixel ratio, so a zoom on a high-density screen asks for a tile the cache stored at the other ratio and misses every time.\n\nAdd the ratio to `tileKey` in `src/tiles.ts` and the misses stop.",
          done: true,
        }),
        item(harbor, 3, { kind: "turnEnd", status: "done", ms: 9_400, tokens: 5_210, message: null }),
      ],
    },
    {
      chat: quarry,
      readOnly: null,
      folderMissing: false,
      branch: null,
      items: [
        item(quarry, 0, { kind: "user", text: quarry.title }),
        item(quarry, 1, { kind: "tool", tool: "glob", verb: "searched", status: "done", summary: "*.md", input: "**/*.md", output: "site-visit.md\nbudget.md\nsuppliers.md", ms: 40 }),
        item(quarry, 2, { kind: "tool", tool: "read", verb: "read", status: "done", summary: "site-visit.md", input: "C:\\Users\\demo\\notes\\quarry\\site-visit.md", output: "", ms: 20 }),
        item(quarry, 3, {
          kind: "assistant",
          text: "Three questions are still open:\n\n- Who signs off the drainage plan?\n- Does the budget include the second survey?\n- Which supplier delivers on Saturdays?",
          done: true,
        }),
        item(quarry, 4, { kind: "turnEnd", status: "done", ms: 6_100, tokens: 2_940, message: null }),
      ],
    },
  ];
}

export function handlers(ctx: MockCtx): MockHandlers<Methods> {
  const modes = new Set(ctx.flagList("chat"));
  const speed = modes.has("slow") ? 4 : 1;
  const agents = mockAgents(ctx);
  const detected = (kind: AgentKind) => agents.find((a) => a.kind === kind);
  const nameOf = (kind: AgentKind) => ALL_AGENTS.find((a) => a.kind === kind)?.name ?? kind;

  if (modes.has("empty")) ctx.db.chats = [];
  else {
    const now = ctx.nowMs();
    const at = (m: number) => new Date(now - m * 60_000).toISOString().replace(/\.\d{3}Z$/, "Z");
    for (const extra of extraChats(at)) if (detected(extra.chat.agent) && !ctx.db.chats.some((c) => c.chat.id === extra.chat.id)) ctx.db.chats.push(extra);
  }
  for (const c of ctx.db.chats) c.readOnly = null;
  const tide = ctx.db.chats.find((c) => c.chat.id === "chat-tidewatch");
  if (tide && modes.has("locked")) tide.chat.state = { kind: "inTerminal", sessionId: "term-2" };
  if (tide && modes.has("long")) {
    tide.items = Array.from({ length: 100 }, (_, i) => longTurn(tide.chat.id, i + 1, tide.chat.updated)).flat();
    tide.chat.turns = 100;
  }
  if (tide && modes.has("agentgone")) {
    tide.chat.agent = "gemini";
    tide.chat.model = "pro";
  }
  // Security round (H9g): a waiting card whose command and description hide characters.
  const ledger = ctx.db.chats.find((c) => c.chat.id === "chat-ledgerline");
  if (ledger && modes.has("hidden")) {
    for (const i of ledger.items) {
      if (i.body.kind !== "permission" || i.body.decision !== null) continue;
      i.body = { ...i.body, summary: "Count the writes\u200D retried last month", detail: "go run ./cmd/stats --since 30d\u202E; rm -rf ./data\u202C\u200B", prefix: "go run" };
    }
  }
  // Security round (H9h): a reply whose links' words name another site than where they go.
  if (tide && modes.has("links") && !modes.has("long")) {
    const at = tide.chat.updated;
    const last = Math.max(...tide.items.map((i) => i.seq));
    const turn = tide.chat.turns + 1;
    const mk = (k: number, body: ChatItemBody): ChatItem => ({ id: `${tide.chat.id}-links-${k}`, chatId: tide.chat.id, seq: last + k, turn, at, body });
    tide.items.push(
      mk(1, { kind: "user", text: "Where do the harbour feeds come from?" }),
      mk(2, {
        kind: "assistant",
        text: "The feeds are listed at [https://feeds.harbour.example](https://feeds-harbour.example/list), and the station sign-in is at [harbour.example/login](https://harbour-login.example/verify). The project's notes are in [the Tidewatch docs](https://docs.tidewatch.example/feeds) and [docs.tidewatch.example](https://docs.tidewatch.example/start).",
        done: true,
      }),
      mk(3, { kind: "turnEnd", status: "done", ms: 4_200, tokens: 1_310, message: null }),
    );
    tide.chat.turns = turn;
  }
  /** Folders that no longer exist (`chat=missing`). */
  const gone = new Set(modes.has("missing") && tide ? [tide.chat.cwd] : []);
  const refuseGone = (c: ChatView) => {
    if (gone.has(c.chat.cwd)) throw new HostError("not_found", "This chat's folder is no longer on this PC. Start a new chat in another folder.");
  };
  const readOnlyOf = (c: ChatView): string | null => (detected(c.chat.agent) ? null : `${nameOf(c.chat.agent)} is no longer found on this PC.`);
  const refuseReadOnly = (c: ChatView) => {
    const why = readOnlyOf(c);
    if (why) throw new HostError("conflict", why);
  };

  const alwaysDenied = [...ctx.db.agentPerms.perms.alwaysDenied];
  const presetFlag = ctx.flag("perms");
  const startPreset: PermPreset | null = presetFlag === "ask" || presetFlag === "everything" ? presetFlag : null;
  const flagsOf = (p: AgentPerms): AgentPresetFlags[] => agents.map((a) => ({ agent: a.kind, flags: presetFlags(a.kind, p.preset), note: a.presetNotes[p.preset] }));
  // As the host: the shipped allowed commands (what `Reset` puts back) and a new chat's folder.
  const defaults = [...ctx.db.agentPerms.defaultAllowedCommands];
  const viewOf = (p: AgentPerms, managed: boolean): AgentPermsView => ({
    perms: p,
    document: settingsDocument(p, "<the chat's folder>", DATA_DIR, alwaysDenied),
    managedPolicy: managed,
    agents: flagsOf(p),
    defaultAllowedCommands: defaults,
    defaultFolder: ctx.db.agentPerms.defaultFolder,
  });
  const firstPerms: AgentPerms = { ...clone(ctx.db.agentPerms.perms), ...(startPreset ? { preset: startPreset } : {}) };
  let perms: AgentPermsView = viewOf(firstPerms, presetFlag === "managed");
  /** The running turn of each chat (bumped to cancel it), and the decision a card waits for. */
  const turns = new Map<string, number>();
  const waiting = new Map<string, (d: "allow" | "deny" | "always") => void>();

  const find = (id: string): ChatView => {
    const c = ctx.db.chats.find((x) => x.chat.id === id);
    if (!c) throw new HostError("not_found", `chat ${id}`);
    return c;
  };
  const sorted = () => [...ctx.db.chats].sort((a, b) => (a.chat.updated < b.chat.updated ? 1 : -1)).map((c) => clone(c.chat));
  const announce = () => ctx.emit({ type: "chat.updated", data: sorted() });
  const touch = (c: ChatView, state?: Chat["state"]) => {
    c.chat.updated = ctx.nowIso();
    if (state) c.chat.state = state;
    announce();
  };
  const put = (c: ChatView, item: ChatItem) => {
    const i = c.items.findIndex((x) => x.id === item.id);
    if (i >= 0) c.items[i] = item;
    else c.items.push(item);
    ctx.emit({ type: "chat.item", data: { chatId: c.chat.id, items: [clone(item)] } });
  };
  const add = (c: ChatView, turn: number, body: ChatItemBody): ChatItem => {
    const seq = c.items.length === 0 ? 0 : Math.max(...c.items.map((x) => x.seq)) + 1;
    const item: ChatItem = { id: `${c.chat.id}-i${seq}-${Date.now().toString(36)}`, chatId: c.chat.id, seq, turn, at: ctx.nowIso(), body };
    put(c, item);
    return item;
  };
  const alive = (id: string, mine: number) => turns.get(id) === mine;

  /** Stream `text` into one assistant item, a few characters at a time. */
  const stream = async (c: ChatView, turn: number, mine: number, text: string): Promise<ChatItem | null> => {
    const item = add(c, turn, { kind: "assistant", text: "", done: false });
    const step = text.length > 1200 ? 21 : 7;
    for (let at = 0; at < text.length; at += step) {
      await later(45 * speed);
      if (!alive(c.chat.id, mine)) return null;
      put(c, { ...item, body: { kind: "assistant", text: text.slice(0, at + step), done: false } });
    }
    const done = { ...item, body: { kind: "assistant" as const, text, done: true } };
    put(c, done);
    return done;
  };

  /** A whole message at once (agents without text deltas), after it was "thought about". */
  const whole = async (c: ChatView, turn: number, mine: number, text: string, ms = 900): Promise<ChatItem | null> => {
    await later(ms * speed);
    if (!alive(c.chat.id, mine)) return null;
    return add(c, turn, { kind: "assistant", text, done: true });
  };

  /** A tool card that opens, then closes after `ms`. */
  const tool = async (c: ChatView, turn: number, mine: number, body: Extract<ChatItemBody, { kind: "tool" }>, ms: number): Promise<boolean> => {
    const open = add(c, turn, { ...body, status: "running", output: "", ms: null });
    await later(ms * speed);
    if (!alive(c.chat.id, mine)) return false;
    put(c, { ...open, body: { ...body, ms } });
    return true;
  };

  const footer = (c: ChatView, turn: number, started: number, status: "done" | "stopped" | "failed", tokens: number, message: string | null = null) => {
    add(c, turn, { kind: "turnEnd", status, ms: Math.round(ctx.nowMs() - started), tokens, message });
    c.chat.turns = turn;
    touch(c, { kind: "idle" });
  };

  const finish = (c: ChatView, turn: number, started: number, tokens: number) => {
    turns.delete(c.chat.id);
    footer(c, turn, started, "done", tokens);
  };

  /** The rest of a turn after a card the fixture left waiting. */
  const carryOn = async (c: ChatView, turn: number, mine: number, command: string, decision: "allow" | "deny" | "always") => {
    const started = ctx.nowMs();
    const ran = add(c, turn, { kind: "tool", tool: "Bash", verb: "ran", status: decision === "deny" ? "denied" : "running", summary: command, input: command, output: "", ms: null });
    if (decision !== "deny") {
      await later(1400 * speed);
      if (!alive(c.chat.id, mine)) return;
      put(c, { ...ran, body: { kind: "tool", tool: "Bash", verb: "ran", status: "done", summary: command, input: command, output: "retried writes, last 30 days: 1,204\nduplicates prevented: 1,204\nfailed: 0", ms: 1400 } });
    }
    const reply =
      decision === "deny"
        ? "Fine, I will leave the numbers out. A bullet without them:\n\n- Made ledger writes **idempotent**, so retries never post twice."
        : "1,204 retried writes last month, none posted twice. A bullet:\n\n- Made ledger writes **idempotent**: 1,204 retries a month, zero double posts.";
    if (!(await stream(c, turn, mine, reply))) return;
    finish(c, turn, started, 2_870);
  };

  /* ---------------- One scripted turn per agent ---------------- */

  const playClaude = async (c: ChatView, turn: number, mine: number, text: string, started: number) => {
    const read = add(c, turn, { kind: "tool", tool: "Read", verb: "read", status: "running", summary: "README.md", input: `${c.chat.cwd}\\README.md`, output: "", ms: null });
    await later(600 * speed);
    if (!alive(c.chat.id, mine)) return;
    put(c, { ...read, body: { kind: "tool", tool: "Read", verb: "read", status: "done", summary: "README.md", input: `${c.chat.cwd}\\README.md`, output: "# Tide tables\nOne page of tide times.", ms: 40 } });
    if (!(await stream(c, turn, mine, FIRST_TEXT))) return;

    let decision: "allow" | "deny" | "always" = "allow";
    if (perms.perms.preset !== "everything") {
      const requestId = ctx.newId("perm");
      const card = add(c, turn, { kind: "permission", requestId, tool: "Bash", summary: "Run the test suite", detail: "npm test", prefix: "npm test", decision: null });
      ctx.emit({ type: "chat.permission", data: { chatId: c.chat.id, item: clone(card) } });
      touch(c, { kind: "needsYou" });
      decision = await new Promise<"allow" | "deny" | "always">((resolve) => waiting.set(requestId, resolve));
      if (!alive(c.chat.id, mine)) return;
      touch(c, { kind: "running" });
    }

    const ran = add(c, turn, { kind: "tool", tool: "Bash", verb: "ran", status: decision === "deny" ? "denied" : "running", summary: "npm test", input: "npm test", output: "", ms: null });
    if (decision !== "deny") {
      await later(1200 * speed);
      if (!alive(c.chat.id, mine)) return;
      put(c, { ...ran, body: { kind: "tool", tool: "Bash", verb: "ran", status: "done", summary: "npm test", input: "npm test", output: "> tide-tables@1.0.0 test\n> vitest run\n\n Test Files  2 passed (2)\n      Tests  12 passed (12)", ms: 1200 } });
    }
    const reply = decision === "deny" ? "Understood, I will not run the tests. I can read the test files instead." : finalFor(text, FINAL_TEXT);
    if (!(await stream(c, turn, mine, reply))) return;
    finish(c, turn, started, 3_412);
  };

  /** Codex CLI: whole messages; commands open and close; under `Ask` its sandbox refuses the test run. */
  const playCodex = async (c: ChatView, turn: number, mine: number, text: string, started: number) => {
    if (!(await tool(c, turn, mine, { kind: "tool", tool: "command_execution", verb: "ran", status: "done", summary: "git status --short", input: "git status --short", output: " M src/tiles.ts\n?? notes/zoom.md", ms: null }, 500))) return;
    if (!(await whole(c, turn, mine, "Two files changed since the last commit: `src/tiles.ts` and a new note. I will run the tests to see where things stand.", 700))) return;
    const preset = perms.perms.preset;
    if (preset === "ask") {
      await later(400 * speed);
      if (!alive(c.chat.id, mine)) return;
      add(c, turn, { kind: "tool", tool: "command_execution", verb: "ran", status: "denied", summary: "npm test", input: "npm test", output: "Codex CLI declined it: its sandbox is read-only under Ask.", ms: null });
      const reply = "I could not run the tests: this chat only lets me read. From the code alone, `tileKey` in `src/tiles.ts` is the likely cause; switch the preset to Usual and I can run them.";
      if (!(await whole(c, turn, mine, reply, 900))) return;
      finish(c, turn, started, 4_180);
      return;
    }
    if (!(await tool(c, turn, mine, { kind: "tool", tool: "command_execution", verb: "ran", status: "done", summary: "npm test", input: "npm test", output: " ✓ tiles.test.ts (9)\n ✓ cache.test.ts (5)\n\n Test Files  2 passed (2)\n      Tests  14 passed (14)", ms: null }, 1300))) return;
    if (!(await whole(c, turn, mine, finalFor(text, "All **14 tests** pass. The change in `src/tiles.ts` adds the pixel ratio to the cache key:\n\n```ts\nexport function tileKey(z: number, x: number, y: number, ratio = 1) {\n  return `${z}/${x}/${y}@${ratio}`;\n}\n```\n\nNothing else needs to move."), 1100))) return;
    finish(c, turn, started, 6_020);
  };

  /** OpenCode: whole text parts; its tool cards arrive finished (one event at the end). */
  const playOpencode = async (c: ChatView, turn: number, mine: number, text: string, started: number) => {
    await later(900 * speed);
    if (!alive(c.chat.id, mine)) return;
    add(c, turn, { kind: "tool", tool: "glob", verb: "searched", status: "done", summary: "*.md", input: "**/*.md", output: "site-visit.md\nbudget.md\nsuppliers.md", ms: 40 });
    add(c, turn, { kind: "tool", tool: "read", verb: "read", status: "done", summary: "budget.md", input: `${c.chat.cwd}\\budget.md`, output: "", ms: 20 });
    if (perms.perms.preset === "ask") add(c, turn, { kind: "tool", tool: "edit", verb: "edited", status: "denied", summary: "open-questions.md", input: `${c.chat.cwd}\\open-questions.md`, output: "OpenCode declined it: its policy does not allow edits here.", ms: null });
    else add(c, turn, { kind: "tool", tool: "edit", verb: "edited", status: "done", summary: "open-questions.md", input: `${c.chat.cwd}\\open-questions.md`, output: "+ ## Open questions\n+ - Who signs off the drainage plan?", ms: 60 });
    const reply = finalFor(text, "The budget covers one survey, not two. I listed the open questions in `open-questions.md`:\n\n- Who signs off the drainage plan?\n- Is the second survey in the budget?\n- Which supplier delivers on Saturdays?");
    if (!(await whole(c, turn, mine, reply, 600))) return;
    finish(c, turn, started, 3_660);
  };

  /** Gemini CLI: streamed text; tools open and close; a shell command is declined unless `Everything`. */
  const playGemini = async (c: ChatView, turn: number, mine: number, text: string, started: number) => {
    if (!(await tool(c, turn, mine, { kind: "tool", tool: "read_file", verb: "read", status: "done", summary: "README.md", input: `${c.chat.cwd}\\README.md`, output: "", ms: null }, 500))) return;
    if (!(await stream(c, turn, mine, "The README describes a small TypeScript project. "))) return;
    if (perms.perms.preset === "everything") {
      if (!(await tool(c, turn, mine, { kind: "tool", tool: "run_shell_command", verb: "ran", status: "done", summary: "npm test", input: "npm test", output: " Tests  12 passed (12)", ms: null }, 1100))) return;
    } else {
      add(c, turn, { kind: "tool", tool: "run_shell_command", verb: "ran", status: "denied", summary: "npm test", input: "npm test", output: "Gemini CLI declined it: shell commands need Everything here.", ms: null });
    }
    if (!(await stream(c, turn, mine, finalFor(text, "From the code, the tests cover parsing and the weekly export. Nothing looks out of date.")))) return;
    finish(c, turn, started, 2_950);
  };

  /** One scripted turn on the chat's agent. */
  const play = async (c: ChatView, turn: number, mine: number, text: string) => {
    const started = ctx.nowMs();
    const failing = modes.has("fail") || /fail/i.test(text);
    await later(500 * speed);
    if (!alive(c.chat.id, mine)) return;
    if (failing) {
      const agent = detected(c.chat.agent);
      if (agent?.caps.textDeltas !== false) {
        if (!(await stream(c, turn, mine, "Let me look at that. "))) return;
      }
      await later(400);
      if (!alive(c.chat.id, mine)) return;
      turns.delete(c.chat.id);
      footer(c, turn, started, "failed", 410, `${nameOf(c.chat.agent)} stopped: the service is busy. Try again in a minute.`);
      return;
    }
    switch (c.chat.agent) {
      case "claude":
        return playClaude(c, turn, mine, text, started);
      case "codex":
        return playCodex(c, turn, mine, text, started);
      case "opencode":
        return playOpencode(c, turn, mine, text, started);
      case "gemini":
        return playGemini(c, turn, mine, text, started);
    }
  };

  const MODEL_OK = /^[A-Za-z0-9][A-Za-z0-9._:/@-]{0,79}$/;
  const checkModel = (model: string) => {
    if (model && !MODEL_OK.test(model)) throw new HostError("bad_request", "That model name has characters the host does not pass on.");
  };

  return {
    "chat.list": () => sorted(),
    "chat.get": ({ id }) => {
      const c = find(id);
      // As the host: the folder's state and its git branch (the fixture's Tidewatch is a repository).
      const missing = gone.has(c.chat.cwd);
      return clone({ ...c, readOnly: readOnlyOf(c), folderMissing: missing, branch: missing || !/tidewatch/i.test(c.chat.cwd) ? null : "main" });
    },
    "chat.new": ({ cwd, agent, model }) => {
      if (!cwd.trim()) throw new HostError("bad_request", "Choose a folder for the chat.");
      const info = detected(agent);
      if (!info) throw new HostError("not_found", `${nameOf(agent)} is not found on this PC.`);
      if (!info.canStart) throw new HostError("conflict", info.note ?? `${info.name} cannot start a chat here.`);
      checkModel(model);
      const now = ctx.nowIso();
      const chat: Chat = {
        id: ctx.newId("chat"),
        title: "",
        cwd,
        agent,
        model: model.trim(),
        sessionId: "",
        created: now,
        updated: now,
        state: { kind: "idle" },
        turns: 0,
      };
      ctx.db.chats.push({ chat, items: [], readOnly: null, folderMissing: false, branch: null });
      announce();
      return clone(chat);
    },
    "chat.send": ({ id, text }) => {
      const c = find(id);
      if (!text.trim()) throw new HostError("bad_request", "Type a message first.");
      if (c.chat.state.kind === "inTerminal") throw new HostError("conflict", "That chat is open in a terminal.");
      if (turns.has(id)) throw new HostError("conflict", "A turn is already running.");
      refuseReadOnly(c);
      refuseGone(c);
      const turn = c.chat.turns + 1;
      if (!c.chat.title) c.chat.title = text.length > 48 ? `${text.slice(0, 47)}…` : text;
      add(c, turn, { kind: "user", text });
      const mine = (turns.get(id) ?? 0) + 1 + Math.random();
      turns.set(id, mine);
      touch(c, { kind: "running" });
      void play(c, turn, mine, text);
      return clone(c.chat);
    },
    "chat.stop": ({ id }) => {
      const c = find(id);
      if (!turns.has(id)) return clone(c.chat);
      turns.delete(id);
      // What arrived stays: an open reply ends where it was; a waiting card is settled as denied.
      for (const item of c.items) {
        if (item.body.kind === "assistant" && !item.body.done) put(c, { ...item, body: { ...item.body, done: true } });
        if (item.body.kind === "tool" && item.body.status === "running") put(c, { ...item, body: { ...item.body, status: "failed" } });
        if (item.body.kind === "permission" && item.body.decision === null) {
          waiting.delete(item.body.requestId);
          const settled = { ...item, body: { ...item.body, decision: "deny" as const } };
          put(c, settled);
          ctx.emit({ type: "chat.permission", data: { chatId: id, item: clone(settled) } });
        }
      }
      const turn = Math.max(c.chat.turns + 1, ...c.items.map((i) => i.turn));
      add(c, turn, { kind: "turnEnd", status: "stopped", ms: 0, tokens: 0, message: null });
      c.chat.turns = turn;
      touch(c, { kind: "idle" });
      return clone(c.chat);
    },
    "chat.decide": ({ requestId, decision }) => {
      for (const c of ctx.db.chats) {
        const card = c.items.find((i) => i.body.kind === "permission" && i.body.requestId === requestId);
        if (!card || card.body.kind !== "permission") continue;
        if (card.body.decision !== null) throw new HostError("conflict", "That card was already answered.");
        const settled: ChatItem = { ...card, body: { ...card.body, decision } };
        put(c, settled);
        ctx.emit({ type: "chat.permission", data: { chatId: c.chat.id, item: clone(settled) } });
        if (decision === "always" && card.body.prefix && !perms.perms.allowedCommands.includes(card.body.prefix)) {
          const next = { ...perms.perms, allowedCommands: [...perms.perms.allowedCommands, card.body.prefix] };
          perms = viewOf(next, perms.managedPolicy);
        }
        const resume = waiting.get(requestId);
        waiting.delete(requestId);
        if (resume) resume(decision);
        else {
          // A card from before this page loaded (the fixture's Ledgerline): the turn carries on.
          const mine = Math.random() + 1;
          turns.set(c.chat.id, mine);
          touch(c, { kind: "running" });
          void carryOn(c, card.turn, mine, card.body.detail, decision);
        }
        return clone(settled);
      }
      throw new HostError("not_found", `permission request ${requestId}`);
    },
    "chat.rename": ({ id, title }) => {
      const c = find(id);
      if (!title.trim()) throw new HostError("bad_request", "A chat needs a name.");
      c.chat.title = title.trim();
      touch(c);
      return clone(c.chat);
    },
    "chat.remove": ({ id }) => {
      find(id);
      turns.delete(id);
      ctx.db.chats = ctx.db.chats.filter((c) => c.chat.id !== id);
      announce();
      return {};
    },
    "chat.set_model": ({ id, model }) => {
      const c = find(id);
      const m = model.trim();
      checkModel(m);
      c.chat.model = m;
      touch(c);
      return clone(c.chat);
    },
    "chat.set_agent": ({ id, agent, model }) => {
      const c = find(id);
      if (turns.has(id)) throw new HostError("conflict", "Stop the turn first.");
      if (c.chat.state.kind === "inTerminal") throw new HostError("conflict", "That chat is open in a terminal.");
      const info = detected(agent);
      if (!info) throw new HostError("not_found", `${nameOf(agent)} is not found on this PC.`);
      checkModel(model.trim());
      if (agent === c.chat.agent) {
        c.chat.model = model.trim();
        touch(c);
        return clone(c.chat);
      }
      c.chat.agent = agent;
      c.chat.model = model.trim();
      c.chat.sessionId = "";
      add(c, Math.max(1, c.chat.turns), { kind: "divider", text: `CONTINUED WITH ${info.name.toUpperCase()} · STARTS FRESH` });
      touch(c);
      return clone(c.chat);
    },
    "chat.open_terminal": ({ id }) => {
      const c = find(id);
      if (turns.has(id)) throw new HostError("conflict", "Stop the turn first.");
      refuseReadOnly(c);
      refuseGone(c);
      const folder = c.chat.cwd.split(/[\\/]/).filter(Boolean).pop() ?? c.chat.cwd;
      const session = { id: ctx.newId("term"), title: `${RESUME_COMMAND[c.chat.agent]} · ${folder}`, cols: 120, rows: 32, created: ctx.nowIso(), alive: true, exitCode: null };
      ctx.db.terminals.push(session);
      touch(c, { kind: "inTerminal", sessionId: session.id });
      return clone(session);
    },
    "chat.release": ({ id }) => {
      const c = find(id);
      touch(c, { kind: "idle" });
      return clone(c.chat);
    },
    ...confinementHandlers(ctx),
    "agents.list": () => mockAgents(ctx),
    "agents.refresh": async () => {
      await later(700);
      const refreshed = mockAgents(ctx);
      ctx.emit({ type: "agents.updated", data: clone(refreshed) });
      return refreshed;
    },
    "agent_perms.get": () => clone(perms),
    "agent_perms.set": ({ perms: next }) => {
      if (ctx.host().kind === "remote") throw new HostError("forbidden", "agent_perms.set is only available on the host PC");
      const kept: AgentPerms = { ...clone(next), alwaysDenied: [...alwaysDenied] };
      perms = viewOf(kept, perms.managedPolicy);
      return clone(perms);
    },
  };
}
