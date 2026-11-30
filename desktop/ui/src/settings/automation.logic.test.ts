import { describe, expect, it } from "vitest";
import { detectedAgents } from "../host/mock-chat";
import { automationAgentName, capabilityFor, capabilityProblem, usageByAgent, validAutomationModel } from "./automation.logic";
import { USES } from "./ai-use.logic";

describe("automation settings", () => {
  it("checks the form capability for unknown fields and text capability for every other use", () => {
    const [codex] = detectedAgents(["codex"]);
    for (const { kind } of USES) {
      const cap = capabilityFor(codex, kind);
      expect(cap).toBe(kind === "unknownFields" ? codex.tasks.formFill : codex.tasks.text);
      expect(capabilityProblem(cap)).toBe(kind === "unknownFields" ? "Needs the confinement check on this PC" : undefined);
    }
  });

  it("accepts the agent default and names of up to 120 allowed characters", () => {
    for (const value of ["", "A1._-/model:tag@revision#v2", "x".repeat(120)]) expect(validAutomationModel(value)).toBe(true);
    for (const value of ["x".repeat(121), "model name", " café", "bad\n", "name;other"]) expect(validAutomationModel(value)).toBe(false);
  });

  it("labels the resolved agent and only shows a usage breakdown for multiple agents", () => {
    expect(automationAgentName("codex")).toBe("Codex");
    expect(automationAgentName(null)).toBe("the agent");
    const first = { agent: "claude", runs: 2, tokens: 2000 } as const;
    const second = { agent: "codex", runs: 1, tokens: 1000 } as const;
    const row = { kind: "gapFill", agent: "codex", runs: 3, tokens: 3000, problem: null, byAgent: [first, second] } as const;
    expect(usageByAgent({ ...row, byAgent: [first, second] })).toBe("CLAUDE CODE 2 · CODEX 1");
    expect(usageByAgent({ ...row, byAgent: [first] })).toBeNull();
  });
});
