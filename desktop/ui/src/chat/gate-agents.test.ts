// The send gate per agent (addendum §9): another agent's sign-in comes from `agents.list`; a chat
// whose agent is gone is read-only (the host's reason first).

import { describe, expect, it } from "vitest";
import type { ClaudeStatus } from "../host/gen";
import { detectedAgents } from "../host/mock-chat";
import { blockedWord, gateOf } from "./gate";

const ok: ClaudeStatus = { found: true, version: "2.1.0", signedIn: true, method: "subscription", chromeCapable: true };
const demo = { state: "demo" } as const;

describe("the send gate per agent", () => {
  it("another agent ignores Claude Code's status and reads its own sign-in", () => {
    const agents = detectedAgents(["signedout"]);
    expect(gateOf(demo, { ...ok, found: false }, { agent: "opencode", agents })).toEqual({ kind: "open" });
    expect(gateOf(demo, ok, { agent: "codex", agents })).toMatchObject({ kind: "agent", word: "CODEX CLI SIGNED OUT", fix: "signIn", agent: "codex" });
    // Gemini's sign-in cannot be checked: it does not block.
    expect(gateOf(demo, ok, { agent: "gemini", agents: detectedAgents([]) })).toEqual({ kind: "open" });
  });

  it("an agent no longer detected makes the chat read-only; the host's reason wins", () => {
    const agents = detectedAgents(["claude", "codex"]);
    const g = gateOf(demo, ok, { agent: "gemini", agents });
    expect(g).toMatchObject({ kind: "readOnly", word: "GEMINI CLI NOT FOUND" });
    expect(blockedWord(g)).toBe("GEMINI CLI NOT FOUND");
    expect(gateOf(demo, ok, { agent: "codex", agents, readOnly: "Codex CLI was removed." })).toMatchObject({ kind: "readOnly", line: "Codex CLI was removed." });
    // The list not read yet: nothing judged from it.
    expect(gateOf(demo, ok, { agent: "gemini", agents: null })).toEqual({ kind: "open" });
  });

  it("the host first, then the agent, then the lock", () => {
    expect(gateOf({ state: "offline", error: "x", code: null }, ok, { agent: "gemini", agents: [] })).toMatchObject({ kind: "host" });
    expect(gateOf(demo, ok, { agent: "codex", agents: detectedAgents([]), locked: true })).toMatchObject({ kind: "locked" });
  });
});
