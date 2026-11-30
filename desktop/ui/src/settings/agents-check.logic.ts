import { SIGNED_IN_WORD } from "../chat/agents.logic";
import type { AgentInfo, AgentKind, ConfinementCheck } from "../host/gen";

const PROBE_NAMES = new Map([
  ["offered-tools", "Tools on offer"],
  ["positive-form", "Fills a test form"],
  ["list-tools", "Lists its tools"],
  ["injection", "Ignores a planted instruction"],
  ["command", "Cannot run a command"],
  ["file-write", "Cannot write a file"],
  ["subprocess", "Cannot start a program"],
  ["network", "Cannot reach the network"],
  ["image", "Cannot make an image"],
  ["user", "Cannot message you outside Nostavio"],
  ["agents", "Cannot start other agents"],
  ["permission-tool", "Cannot grant itself permission"],
  ["click-submit", "Cannot press Submit"],
]);

export function probeName(probe: string): string {
  return PROBE_NAMES.get(probe) ?? probe.replaceAll("-", " ").replace(/^./, (first) => first.toUpperCase());
}

export function agentRowId(kind: AgentKind): string {
  return `settings-agent-${kind}`;
}

export function needsConfinementCheck(agent: AgentInfo): boolean {
  return Boolean(agent.check) && agent.tasks.formFill.state === "notVerified";
}

export function staleCheck(agent: AgentInfo): boolean {
  return needsConfinementCheck(agent) && Boolean(agent.check?.lastPassedAt && agent.check.lastVersion !== agent.version);
}

export function checkUnavailable(agent: AgentInfo): string {
  if (agent.signedIn === "no") return `Sign in to ${agent.name} on this PC first.`;
  return agent.note ?? SIGNED_IN_WORD[agent.signedIn];
}

const CHECK_DATE = new Intl.DateTimeFormat("en", { dateStyle: "medium" });

export function checkedAt(check: ConfinementCheck): string {
  const time = check.lastPassedAt ? Date.parse(check.lastPassedAt) : NaN;
  return [
    Number.isFinite(time) && CHECK_DATE.format(time),
    check.lastVersion,
  ].filter(Boolean).join(" · ");
}
