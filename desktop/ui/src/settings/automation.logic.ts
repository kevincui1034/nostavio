import { AGENT_NAME } from "../chat/agents.logic";
import type { AgentInfo, AgentKind, AiUseKind, AiUseToday, Capability } from "../host/gen";

export function automationAgentName(kind: AgentKind | null | undefined): string {
  if (!kind) return "the agent";
  return kind === "codex" ? "Codex" : AGENT_NAME[kind];
}

export function capabilityFor(agent: AgentInfo, use: AiUseKind): Capability {
  return use === "unknownFields" ? agent.tasks.formFill : agent.tasks.text;
}

export const CAPABILITY_WORD: Record<Capability["state"], string> = {
  ready: "READY",
  notVerified: "NOT VERIFIED",
  unavailable: "NOT AVAILABLE",
};

export function capabilityProblem(cap: Capability): string | undefined {
  return cap.state === "ready" ? undefined : (cap.reason ?? CAPABILITY_WORD[cap.state]);
}

export function validAutomationModel(value: string): boolean {
  return value.length <= 120 && !/[^A-Za-z0-9._/\-:@#]/.test(value);
}

export function usageByAgent(row?: AiUseToday): string | null {
  const agents = row?.byAgent.filter((a) => a.runs > 0) ?? [];
  return agents.length > 1 ? agents.map((a) => `${automationAgentName(a.agent).toUpperCase()} ${a.runs}`).join(" · ") : null;
}
