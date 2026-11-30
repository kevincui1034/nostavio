// Settings › the needs-attention dots on the rail, pure: a page gets a dot when it holds something
// the user must do, from status the window already has. Agents: no agent found, or the chosen one
// (automation's default agent, else the one new chats start on) signed out. Chrome: not found, or
// its profile not set up. Job boards: every board failing. Company sites: a session asking for a
// sign-in (signed out or stale). About: an update of this window is available or ready (and not
// put aside with `Later`). Web view: failing (the link could not be made, or the website does
// not take the updates). Nothing still loading counts. Tested in attention.test.ts.

import type { AgentInfo, BoardStatus, HostStatus, PortalSession, Settings } from "../host/gen";
import type { SettingsPageId } from "../shell/router";
import { defaultAgentOf } from "./agents.logic";

export type AttentionInput = {
  status: HostStatus | null;
  settings: Settings | null;
  agents: readonly AgentInfo[] | null;
  boards: readonly BoardStatus[] | null;
  sessions: readonly PortalSession[] | null;
  /** `updates.logic.ts` `aboutNeedsAttention`. */
  update?: boolean;
};

/** The agent the app counts on: automation's default, else the one new chats start on. */
export function chosenAgent(settings: Settings | null, agents: readonly AgentInfo[]): AgentInfo | undefined {
  if (!settings) return undefined;
  const kind = settings.automation.defaultAgent ?? defaultAgentOf(settings.chat, agents);
  return kind ? agents.find((a) => a.kind === kind) : undefined;
}

export function attentionPages({ status, settings, agents, boards, sessions, update = false }: AttentionInput): Set<SettingsPageId> {
  const out = new Set<SettingsPageId>();
  if (agents && (agents.length === 0 || chosenAgent(settings, agents)?.signedIn === "no")) out.add("agents");
  if (status && (!status.chrome.found || !status.chrome.profileReady)) out.add("chrome");
  if (boards && boards.length > 0 && boards.every((b) => b.failures > 0)) out.add("boards");
  if (sessions?.some((s) => s.state === "signedOut" || s.state === "stale")) out.add("sites");
  if (update) out.add("about");
  if (status?.webView?.state === "failing") out.add("web-view");
  return out;
}
