// Settings › WHAT AGENTS MAY DO HERE, the rules (round 5, area G; `plans/nostavio-chat-permissions.md`
// §5, addendum §9.3): the presets' words, how the preset in force applies to each detected agent
// (its line and the exact flags), the allowed-commands list's edits (Claude Code's), the shipped
// list `Reset` goes back to, and the paths denied to the file tools as people read them. Pure; tested in
// agent-perms.logic.test.ts.

import type { AgentInfo, AgentKind, AgentPerms, AgentPermsView, JsonValue, PermPreset } from "../host/gen";

/**
 * The presets' words. `caution` (security round, H6): shown under the preset's line at all
 * times, since what a command can reach is the account's, not the preset's.
 */
export const PRESETS: { value: PermPreset; label: string; line: string; caution: string | null }[] = [
  { value: "ask", label: "Ask", line: "Reads files in the chat's folder.", caution: null },
  { value: "usual", label: "Usual", line: "Reads, searches, edits here, runs listed commands.", caution: "An allowed command can read any file your account can. Use Usual only in folders you trust." },
  { value: "everything", label: "Everything", line: "Any tool, any command, never asks.", caution: "Any command runs without asking and can read or change any file your account can." },
];

/**
 * The denied list's words (H6). The list holds for Claude Code's file tools only (its deny rules
 * are `Read(...)` and `Edit(...)`); a command the preset allows is not stopped by it, so the
 * words never say "always" or "in every preset" of the files themselves.
 */
export const DENIED_WORDS = {
  /** The row's title (and the Settings search row's name). */
  title: "Denied to file tools",
  /** The mono hint beside the title. */
  hint: "CLAUDE CODE'S READ AND EDIT TOOLS · NOT ITS COMMANDS",
  /** The chip list's accessible name. */
  label: "Denied to Claude Code's file tools (Read and Edit), not to its commands",
  /** The sentence under the chips. */
  sentence: "File tools can never read these. A command the preset allows can still read any file your account can, so the Usual preset should be used only in folders you trust.",
} as const;

/** The preset as the chat header names it. */
export const PRESET_WORD: Record<PermPreset, string> = { ask: "ASK", usual: "USUAL", everything: "EVERYTHING" };


/** The longest prefix that can be typed, and the most the list holds. */
export const MAX_COMMAND = 120;
export const MAX_COMMANDS = 200;

/** A typed prefix as it is kept: spaces collapsed, a trailing ` *` dropped (the host adds it). */
export function cleanCommand(raw: string): string {
  return raw.replace(/\s+/g, " ").trim().replace(/\s*\*$/, "").trim().slice(0, MAX_COMMAND);
}

/** The list with `raw` added (last), unless it is empty, already there or the list is full. */
export function addCommand(list: readonly string[], raw: string): string[] {
  const v = cleanCommand(raw);
  if (!v || list.length >= MAX_COMMANDS || list.some((c) => c.toLowerCase() === v.toLowerCase())) return list.slice();
  return [...list, v];
}

export function removeCommand(list: readonly string[], v: string): string[] {
  return list.filter((c) => c !== v);
}

/** The list is what Nostavio ships (same entries, any order): `shipped` is the host's
 * (`AgentPermsView.defaultAllowedCommands`, what `Reset` puts back). */
export function isShipped(list: readonly string[], shipped: readonly string[]): boolean {
  if (list.length !== shipped.length) return false;
  const a = new Set(list);
  return shipped.every((c) => a.has(c));
}

/** What `agent_perms.set` is sent for a preset change (switching to Everything asks first). */
export function withPreset(perms: AgentPerms, preset: PermPreset): AgentPerms {
  return { ...perms, preset };
}

/** Switching to this preset asks once. */
export function asksFirst(from: PermPreset, to: PermPreset): boolean {
  return to === "everything" && from !== "everything";
}

/** A path denied to the file tools, as people read it (`~/.ssh/**` → `~/.ssh`). */
export function deniedLabel(path: string): string {
  return path.replace(/\/\*\*$/, "").replace(/\\\*\*$/, "");
}

/** The exact settings document, pretty-printed (read-only). */
export function documentText(doc: JsonValue): string {
  return JSON.stringify(doc, null, 2) ?? "";
}

/* ------------------------------------------------------------------ */
/* Per agent (addendum §9.3)                                          */
/* ------------------------------------------------------------------ */

/** One detected agent's row: what the preset in force means for it, and what the host passes. */
export type AgentRow = { kind: AgentKind; name: string; line: string; flags: string[]; cards: boolean };

/**
 * A row per detected agent, in the agents' order: the host's line for the preset in force (from
 * `agent_perms.get`, else the agent's own `presetNotes`) and its exact flags.
 */
export function agentRows(agents: readonly AgentInfo[], view: Pick<AgentPermsView, "perms" | "agents">): AgentRow[] {
  const preset = view.perms.preset;
  return agents.map((a) => {
    const passed = view.agents.find((x) => x.agent === a.kind);
    const line = (passed?.note || a.presetNotes[preset] || "").trim();
    return { kind: a.kind, name: a.name, line, flags: passed?.flags ?? [], cards: a.caps.permissionCards };
  });
}

/** Claude Code's own controls (cards, allowed commands, the file tools' denied list) show when it is detected. */
export function claudeDetected(agents: readonly AgentInfo[] | null): boolean {
  return !!agents?.some((a) => a.kind === "claude");
}

/** Flags as they would be typed: a word with a space or a quote is quoted. Empty: none. */
export function flagsLine(flags: readonly string[]): string {
  return flags.map((f) => (f === "" ? '""' : /[\s"]/.test(f) ? `"${f.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"` : f)).join(" ");
}
