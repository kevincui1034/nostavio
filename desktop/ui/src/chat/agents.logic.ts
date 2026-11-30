// The agents a chat can run on (round 5 addendum, `plans/nostavio-chat-permissions.md` §9): their
// names and words, what each can do here, the picker's choices (preselection, one agent, none,
// the model field's rule) and the header's model words. Pure; tested in agents.logic.test.ts.

import type { AgentInfo, AgentKind, ChatSettings, ModelChoice, PermPreset, SignedIn } from "../host/gen";

/** The agents' own names, for a chat whose agent is no longer listed (the host's `name` wins). */
export const AGENT_NAME: Record<AgentKind, string> = {
  claude: "Claude Code",
  codex: "Codex CLI",
  opencode: "OpenCode",
  gemini: "Gemini CLI",
};

/** The short name the composer uses (`Message Codex`). */
export const AGENT_SHORT: Record<AgentKind, string> = {
  claude: "Claude",
  codex: "Codex",
  opencode: "OpenCode",
  gemini: "Gemini",
};

/** Where each supported agent is installed from (the picker's `none detected` links). */
export const AGENT_INSTALL: Record<AgentKind, string> = {
  claude: "https://docs.claude.com/en/docs/claude-code/setup",
  codex: "https://developers.openai.com/codex/cli",
  opencode: "https://opencode.ai/docs",
  gemini: "https://github.com/google-gemini/gemini-cli",
};

/** Gemini CLI's terms page (its note's link). */
export const GEMINI_TERMS = "https://github.com/google-gemini/gemini-cli/blob/main/docs/tos-privacy.md";

/** Every supported agent, in the picker's order. */
export const AGENT_KINDS: readonly AgentKind[] = ["claude", "codex", "opencode", "gemini"];

export function infoOf(agents: readonly AgentInfo[] | null | undefined, kind: AgentKind): AgentInfo | undefined {
  return agents?.find((a) => a.kind === kind);
}

/** The agent's name (`Codex CLI`): the host's, or the built-in one when it is not detected. */
export function nameOf(agents: readonly AgentInfo[] | null | undefined, kind: AgentKind): string {
  return infoOf(agents, kind)?.name || AGENT_NAME[kind];
}

/** In caps, for mono words (`CODEX CLI ASKS`). */
export function agentWord(agents: readonly AgentInfo[] | null | undefined, kind: AgentKind): string {
  return nameOf(agents, kind).toUpperCase();
}

export const SIGNED_IN_WORD: Record<SignedIn, string> = {
  yes: "SIGNED IN",
  no: "SIGNED OUT",
  unknown: "SIGN-IN NOT KNOWN",
};

/** The command that signs an agent in, typed into a host terminal by `Sign in`. */
export const SIGN_IN_COMMAND: Record<AgentKind, string> = {
  claude: "claude",
  codex: "codex login",
  opencode: "opencode auth login",
  gemini: "gemini",
};

/**
 * One line on what the agent can do here, for the preset in force: permission cards where they
 * exist, else what the preset maps to for that agent (the host's `presetNotes`).
 */
export function capsLine(agent: AgentInfo, preset: PermPreset | null): string {
  if (agent.caps.permissionCards) return "ASKS BEFORE RUNNING COMMANDS";
  const note = preset ? agent.presetNotes[preset].trim() : "";
  return note ? note.replace(/\.$/, "").toUpperCase() : "THE AGENT DECIDES WHAT RUNS";
}

/* ------------------------------------------------------------------ */
/* Models                                                             */
/* ------------------------------------------------------------------ */

/** A model the user types: what the host accepts on a command line (letters, digits, `. _ - / : @`). */
export const MODEL_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._:/@-]{0,79}$/;

/** Why a typed model cannot be used, or null. Empty is not a choice (the chips are). */
export function modelProblem(raw: string): string | null {
  const v = raw.trim();
  if (!v) return "TYPE A MODEL NAME";
  if (v.length > 80) return "TOO LONG";
  if (!MODEL_PATTERN.test(v)) return "LETTERS, DIGITS AND . _ - / : @ ONLY";
  return null;
}

/** The chips for an agent: its models, with `Default` first when its default is the agent's own. */
export function modelChips(agent: AgentInfo): ModelChoice[] {
  const list = agent.models.filter((m) => m.id.trim() !== "" || m.label.trim() !== "");
  if (agent.defaultModel === "" && !list.some((m) => m.id === "")) return [{ id: "", label: "Default" }, ...list];
  return list;
}

/** A short list also offers `Other…` (a free field). */
export function offersOther(agent: AgentInfo): boolean {
  return modelChips(agent).length <= 5;
}

/** A model as the header shows it: its label, the typed name, or `Default`. */
export function modelLabel(agent: AgentInfo | undefined, model: string): string {
  const m = model.trim();
  const hit = agent?.models.find((x) => x.id === m);
  if (hit) return hit.label || hit.id || "Default";
  return m || "Default";
}

/** The model to preselect for an agent: the last one chosen for it if still allowed, else its default. */
export function modelFor(agent: AgentInfo, remembered: string | undefined): string {
  if (remembered === undefined) return agent.defaultModel;
  const r = remembered.trim();
  if (modelChips(agent).some((m) => m.id === r)) return r;
  if (r && offersOther(agent) && modelProblem(r) === null) return r;
  return agent.defaultModel;
}

/* ------------------------------------------------------------------ */
/* The picker                                                         */
/* ------------------------------------------------------------------ */

/** What the picker last started with, for the life of the window (Settings keeps it across). */
export type Remembered = { agent: AgentKind | null; models: Partial<Record<AgentKind, string>>; cwd: string | null };

export type PickerMode = { kind: "new" } | { kind: "switch"; chatId: string; current: AgentKind; cwd: string };

export type Pick = { agent: AgentKind | null; model: string; cwd: string | null };

/** The agents a chat can start on (detected, and supported in this version). */
export function startable(agents: readonly AgentInfo[]): AgentInfo[] {
  return agents.filter((a) => a.canStart);
}

/** The agents the picker lists (all detected ones; a switch leaves out the chat's own). */
export function listed(agents: readonly AgentInfo[], mode: PickerMode): AgentInfo[] {
  return mode.kind === "switch" ? agents.filter((a) => a.kind !== mode.current) : agents.slice();
}

/**
 * The picker's first choice: the last agent (this window, then Settings) if it is listed and can
 * start, else the first that can; its last model or default; the last folder, else the host's
 * default folder (its user's Documents), else the newest.
 */
export function initialPick(opts: {
  agents: readonly AgentInfo[];
  mode: PickerMode;
  remembered: Remembered;
  settings: ChatSettings | null | undefined;
  recent: readonly string[];
  /** `AgentPermsView.defaultFolder` (none from another PC). */
  defaultFolder?: string | null;
}): Pick {
  const { mode, remembered, settings, recent } = opts;
  const choices = startable(listed(opts.agents, mode));
  const prefer = [remembered.agent, settings?.defaultAgent ?? null];
  const agent = prefer.map((k) => choices.find((a) => a.kind === k)).find(Boolean) ?? choices[0] ?? null;
  const models = { ...(settings?.defaultModels ?? {}), ...remembered.models };
  const model = agent ? modelFor(agent, models[agent.kind]) : "";
  const cwd = mode.kind === "switch" ? mode.cwd : (remembered.cwd ?? opts.defaultFolder ?? recent[0] ?? null);
  return { agent: agent?.kind ?? null, model, cwd };
}

/** Where focus starts: the folder when there is only one agent to choose, else the agents. */
export function firstFocus(agents: readonly AgentInfo[], mode: PickerMode): "agents" | "folder" | "start" {
  const n = startable(listed(agents, mode)).length;
  if (n === 1) return mode.kind === "switch" ? "start" : "folder";
  return "agents";
}

/** Why `Start` cannot go yet, or null. */
export function startProblem(pick: Pick, agents: readonly AgentInfo[], other: string | null): string | null {
  if (!pick.agent) return "CHOOSE AN AGENT";
  const info = infoOf(agents, pick.agent);
  if (!info || !info.canStart) return "THAT AGENT CANNOT START A CHAT";
  if (info.signedIn === "no") return `${info.name.toUpperCase()} IS SIGNED OUT`;
  if (other !== null) {
    const problem = modelProblem(other);
    if (problem) return problem;
  }
  if (!pick.cwd) return "CHOOSE A FOLDER";
  return null;
}

/** The remembered choices after a start (the window's copy; Settings is saved alongside). */
export function rememberPick(was: Remembered, pick: Pick): Remembered {
  if (!pick.agent) return was;
  return { agent: pick.agent, models: { ...was.models, [pick.agent]: pick.model }, cwd: pick.cwd ?? was.cwd };
}

/** Settings' chat choices after a start: the agent, and its model. */
export function settingsAfterStart(chat: ChatSettings, pick: Pick): ChatSettings {
  if (!pick.agent) return chat;
  return { ...chat, defaultAgent: pick.agent, defaultModels: { ...chat.defaultModels, [pick.agent]: pick.model } };
}

/* ------------------------------------------------------------------ */
/* A chat's agent                                                     */
/* ------------------------------------------------------------------ */

/** Why a chat on `kind` cannot take a message, as the window knows it (the host's `readOnly` wins). */
export function goneReason(agents: readonly AgentInfo[] | null, kind: AgentKind): string | null {
  if (!agents) return null;
  return infoOf(agents, kind) ? null : `${AGENT_NAME[kind]} is no longer found on this PC.`;
}

/** The composer's placeholder: `Message Codex`, or the neutral words while the agent is unknown. */
export function placeholderFor(kind: AgentKind | null, running: boolean): string {
  const who = kind ? AGENT_SHORT[kind] : null;
  if (running) return who ? `${who} is working. Write the next one.` : "The agent is working. Write the next one.";
  return who ? `Message ${who}` : "Message the agent";
}
