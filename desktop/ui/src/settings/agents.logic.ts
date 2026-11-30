// Settings › AGENTS, the rules (round 5 addendum, area G): the default agent and each agent's
// default model as `Settings.chat` keeps them. Pure; tested in agents.logic.test.ts.

import type { AgentInfo, AgentKind, ChatSettings } from "../host/gen";
import { modelFor } from "../chat/agents.logic";

/** The default agent shown: the saved one when it is detected and can start, else none. */
export function defaultAgentOf(chat: ChatSettings, agents: readonly AgentInfo[]): AgentKind | null {
  const k = chat.defaultAgent;
  return k && agents.some((a) => a.kind === k && a.canStart) ? k : null;
}

export function withDefaultAgent(chat: ChatSettings, kind: AgentKind | null): ChatSettings {
  return { ...chat, defaultAgent: kind };
}

/** An agent's default model as the picker will preselect it. */
export function defaultModelOf(chat: ChatSettings, agent: AgentInfo): string {
  return modelFor(agent, chat.defaultModels[agent.kind]);
}

export function withDefaultModel(chat: ChatSettings, kind: AgentKind, model: string): ChatSettings {
  return { ...chat, defaultModels: { ...chat.defaultModels, [kind]: model } };
}
