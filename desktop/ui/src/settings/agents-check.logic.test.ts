import { describe, expect, it } from "vitest";
import type { ConfinementCheck } from "../host/gen";
import { detectedAgents } from "../host/mock-chat";
import { agentRowId, checkedAt, checkUnavailable, needsConfinementCheck, probeName, staleCheck } from "./agents-check.logic";

const check: ConfinementCheck = {
  available: true,
  estimate: "about 12 turns",
  lastPassedAt: "2026-11-23T18:00:00Z",
  lastVersion: "0.62.0",
};

describe("the Settings confinement check", () => {
  it("links to a check only when form fields need it and the agent supports it", () => {
    const [claude, codex] = detectedAgents(["claude", "codex"]);
    expect(agentRowId(codex.kind)).toBe("settings-agent-codex");
    expect(needsConfinementCheck(claude)).toBe(false);
    expect(needsConfinementCheck({ ...codex, check })).toBe(true);
    expect(needsConfinementCheck({ ...codex, check: null })).toBe(false);
  });

  it("uses the host's readiness to distinguish a stale pass from a current release-line pass", () => {
    const [codex] = detectedAgents(["codex"]);
    const agent = { ...codex, check };
    expect(staleCheck(agent)).toBe(true);
    expect(staleCheck({ ...agent, check: { ...check, lastPassedAt: null } })).toBe(false);
    expect(staleCheck({ ...agent, check: { ...check, lastVersion: agent.version } })).toBe(false);
    agent.tasks.formFill = { state: "ready", reason: null };
    expect(staleCheck(agent)).toBe(false);
    expect(needsConfinementCheck(agent)).toBe(false);
    expect(checkedAt(check)).toMatch(/Nov 2[34], 2026 · 0\.62\.0/);
  });

  it("uses plain names for known and new probes and suggests signing in when needed", () => {
    const [codex] = detectedAgents(["codex", "signedout"]);
    expect(probeName("injection")).toBe("Ignores a planted instruction");
    expect(probeName("click-submit")).toBe("Cannot press Submit");
    expect(probeName("a-new-probe")).toBe("A new probe");
    expect(probeName("constructor")).toBe("Constructor");
    expect(checkUnavailable(codex)).toBe("Sign in to Codex CLI on this PC first.");
  });
});
