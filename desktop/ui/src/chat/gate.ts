// Whether a message can be sent now, and if not the one reason shown (round 5, area G; addendum
// §9: per agent). Pure; tested in gate.test.ts. The order is what blocks first: no host, the
// chat's agent gone (read-only, `Switch agent…`), the agent not found or signed out, the chat
// lent to a terminal, its folder gone. Claude Code's state comes from the host status (as
// before); another agent's from `agents.list`.

import type { AgentInfo, AgentKind, ClaudeStatus } from "../host/gen";
import type { ConnView } from "../host/transport";
import { AGENT_NAME } from "./agents.logic";

export type Gate =
  | { kind: "open" }
  | { kind: "host"; word: "HOST NOT RUNNING" | "RECONNECTING" | "CONNECTING"; line: string | null }
  | { kind: "agent"; word: string; fix: "install" | "signIn"; agent: AgentKind }
  | { kind: "readOnly"; word: string; line: string; agent: AgentKind }
  | { kind: "locked"; word: "OPEN IN TERMINAL" }
  | { kind: "gone"; word: "FOLDER NOT FOUND" };

export type GateOpts = {
  locked?: boolean;
  gone?: boolean;
  /** The chat's agent (absent: Claude Code, as before the addendum). */
  agent?: AgentKind;
  /** The detected agents, once read (null: not read yet, so nothing is judged from them). */
  agents?: readonly AgentInfo[] | null;
  /** The host's own reason the chat is read-only (`ChatView.readOnly`). */
  readOnly?: string | null;
};

export function gateOf(conn: ConnView, claude: ClaudeStatus | null, opts: GateOpts = {}): Gate {
  if (conn.state === "offline") return { kind: "host", word: "HOST NOT RUNNING", line: conn.error || null };
  if (conn.state === "reconnecting") return { kind: "host", word: "RECONNECTING", line: conn.error || null };
  if (conn.state === "connecting") return { kind: "host", word: "CONNECTING", line: null };
  const agent = opts.agent ?? "claude";
  const name = AGENT_NAME[agent].toUpperCase();
  const info = opts.agents?.find((a) => a.kind === agent);
  if (opts.readOnly) return { kind: "readOnly", word: `${name} NOT FOUND`, line: opts.readOnly, agent };
  if (opts.agents && !info && agent !== "claude") {
    return { kind: "readOnly", word: `${name} NOT FOUND`, line: `${AGENT_NAME[agent]} is no longer found on this PC.`, agent };
  }
  if (agent === "claude") {
    if (claude && !claude.found) return { kind: "agent", word: "CLAUDE CODE NOT FOUND", fix: "install", agent };
    if (claude && claude.signedIn === false) return { kind: "agent", word: "CLAUDE CODE SIGNED OUT", fix: "signIn", agent };
  } else if (info?.signedIn === "no") {
    return { kind: "agent", word: `${name} SIGNED OUT`, fix: "signIn", agent };
  }
  if (opts.locked) return { kind: "locked", word: "OPEN IN TERMINAL" };
  if (opts.gone) return { kind: "gone", word: "FOLDER NOT FOUND" };
  return { kind: "open" };
}

/** The composer's blocked line for a gate, or null when it is open. */
export function blockedWord(gate: Gate): string | null {
  return gate.kind === "open" ? null : gate.word;
}
