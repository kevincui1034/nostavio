import { describe, expect, it } from "vitest";
import type { ChatSettings } from "../host/gen";
import { detectedAgents, presetFlags } from "../host/mock-chat";
import { agentRows, claudeDetected, flagsLine } from "./agent-perms.logic";
import { defaultAgentOf, defaultModelOf, withDefaultAgent, withDefaultModel } from "./agents.logic";

const FOUR = detectedAgents([]);
const CHAT: ChatSettings = { defaultAgent: null, defaultModels: {}, textSize: "m" };

describe("Settings › AGENTS", () => {
  it("the default agent is the saved one while it is detected", () => {
    expect(defaultAgentOf({ ...CHAT, defaultAgent: "codex" }, FOUR)).toBe("codex");
    expect(defaultAgentOf({ ...CHAT, defaultAgent: "codex" }, detectedAgents(["claude"]))).toBeNull();
    expect(withDefaultAgent(CHAT, "gemini").defaultAgent).toBe("gemini");
  });

  it("each agent's default model: the saved one if allowed, else the agent's default", () => {
    const gemini = FOUR.find((a) => a.kind === "gemini")!;
    expect(defaultModelOf(CHAT, gemini)).toBe("");
    const next = withDefaultModel(CHAT, "gemini", "flash");
    expect(next.defaultModels).toEqual({ gemini: "flash" });
    expect(defaultModelOf(next, gemini)).toBe("flash");
    expect(withDefaultModel(next, "codex", "gpt-5.1").defaultModels).toEqual({ gemini: "flash", codex: "gpt-5.1" });
  });
});

describe("Settings › WHAT AGENTS MAY DO HERE, per agent", () => {
  const view = (preset: "ask" | "usual" | "everything", agents = FOUR) => ({
    perms: { preset, allowedCommands: [], alwaysDenied: [] },
    agents: agents.map((a) => ({ agent: a.kind, flags: presetFlags(a.kind, preset), note: a.presetNotes[preset] })),
  });

  it("one row per detected agent, with the preset's line and the exact flags", () => {
    const rows = agentRows(FOUR, view("ask"));
    expect(rows.map((r) => r.kind)).toEqual(["claude", "codex", "opencode", "gemini"]);
    expect(rows[1]).toMatchObject({ name: "Codex CLI", line: "Runs in its own sandbox, read-only.", flags: ["--sandbox", "read-only"], cards: false });
    expect(rows[0].cards).toBe(true);
    expect(agentRows(FOUR, view("everything"))[3].flags).toEqual(["--approval-mode", "yolo"]);
  });

  it("without the host's flags for an agent: its own note, no flags", () => {
    const rows = agentRows(FOUR, { perms: { preset: "usual", allowedCommands: [], alwaysDenied: [] }, agents: [] });
    expect(rows[2]).toMatchObject({ line: "Its own default policy; most actions allowed.", flags: [] });
  });

  it("Claude Code's own controls show only when it is detected", () => {
    expect(claudeDetected(FOUR)).toBe(true);
    expect(claudeDetected(detectedAgents(["codex", "gemini"]))).toBe(false);
    expect(claudeDetected(null)).toBe(false);
  });

  it("flags read as typed: quoted when they hold a space or a quote", () => {
    expect(flagsLine(["--sandbox", "workspace-write", "-c", 'approval_policy="never"'])).toBe('--sandbox workspace-write -c "approval_policy=\\"never\\""');
    expect(flagsLine(["--settings", "<the settings document>"])).toBe('--settings "<the settings document>"');
    expect(flagsLine([])).toBe("");
  });
});
