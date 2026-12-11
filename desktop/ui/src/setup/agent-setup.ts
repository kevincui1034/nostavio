// Setting an agent up from the window (first run's TOOLS, Settings › Agents, the chat picker and
// the chat's gate band): `Install Claude Code` runs Anthropic's installer in a host terminal the
// person watches; `Sign in` opens a host terminal on the agent. Both go to the Terminals tab at
// that terminal, which says what comes next and leads back (terminals.tsx reads `useSetupTerm`).
//
// What the installer runs is the host's own line (`HostStatus.claudeInstallCommand`); the window
// only shows it and asks for it to start. No sign-in passes through the window either: the
// agent's own program asks for it in the terminal and the browser.

import { useState, useSyncExternalStore } from "react";
import { AGENT_INSTALL, AGENT_NAME, SIGN_IN_COMMAND } from "../chat/agents.logic";
import { installClaude, openTerminal, signInClaude, termInput } from "../host/actions";
import { openLink } from "../host/links";
import type { AgentKind } from "../host/gen";
import { onHostEvent, useConn, useStatus } from "../host/store";
import { asHostError } from "../host/transport";
import { navigate, type Route } from "../shell/router";
import { installOffer, type InstallOffer, type SetupTerm } from "./agent-setup.logic";

/* The terminals this window opened for a set-up step, for the page's life. */

const terms = new Map<string, SetupTerm>();
const listeners = new Set<() => void>();
let watching = false;

function put(term: SetupTerm): void {
  terms.set(term.sessionId, term);
  listeners.forEach((fn) => fn());
}

/**
 * A set-up terminal ends (`term.closed`); the host then looks for agents again, and the
 * `agents.updated` after the end says it has.
 */
function watch(): void {
  if (watching) return;
  watching = true;
  onHostEvent(({ event }) => {
    if (event.type === "term.closed") {
      const term = terms.get(event.data.sessionId);
      if (term && !term.ended) put({ ...term, ended: true });
    } else if (event.type === "agents.updated") {
      for (const term of terms.values()) if (term.ended && !term.looked) put({ ...term, looked: true });
    }
  });
}

function remember(term: Omit<SetupTerm, "looked">): void {
  watch();
  put({ ...term, looked: false });
}

function subscribe(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

/** The set-up step a terminal was opened for, or null (any other terminal). */
export function useSetupTerm(sessionId: string | null | undefined): SetupTerm | null {
  const read = () => (sessionId ? (terms.get(sessionId) ?? null) : null);
  return useSyncExternalStore(subscribe, read, read);
}

/** The installer's terminal while it runs (so its button reads `Watch the installer`), or null. */
export function useInstallRunning(): string | null {
  const read = () => {
    for (const term of terms.values()) if (term.step === "install" && !term.ended) return term.sessionId;
    return null;
  };
  return useSyncExternalStore(subscribe, read, read);
}

/**
 * `Install Claude Code` on this PC: the host starts Anthropic's installer in a terminal, and the
 * window goes there (`leave` runs first: a sheet closing itself). While one runs the host
 * answers the same terminal, so a second press only goes back to it.
 */
export async function startInstall(from: Route, leave?: () => void): Promise<void> {
  const s = await installClaude();
  if (!terms.has(s.id)) remember({ sessionId: s.id, step: "install", agent: "claude", started: true, ended: !s.alive, from });
  leave?.();
  navigate({ view: "terminals", sessionId: s.id });
}

/**
 * `Sign in`: a terminal on the host for the agent's own sign-in. Claude Code on this PC is
 * started by the host from where it was found (one press). Any other agent, and any agent on
 * another PC, gets its sign-in command typed into a new terminal, where Enter runs it.
 */
export async function startSignIn(kind: AgentKind, remote: boolean, from: Route, leave?: () => void): Promise<void> {
  const byHost = kind === "claude" && !remote;
  let s;
  if (byHost) {
    s = await signInClaude();
  } else {
    s = await openTerminal(100, 30, `${AGENT_NAME[kind]} sign-in`);
    await termInput(s.id, SIGN_IN_COMMAND[kind]);
  }
  remember({ sessionId: s.id, step: "signIn", agent: kind, started: byHost, ended: !s.alive, from });
  leave?.();
  navigate({ view: "terminals", sessionId: s.id });
}

/**
 * `Install Claude Code` as a button, wherever it is offered (`from`: where its terminal leads
 * back to). `note`: the line to show beside it before it is pressed (the host's own), when a
 * press runs the installer here. A press runs it and goes to its terminal; goes to that terminal
 * while it runs (`installing`); or opens Anthropic's instructions where this window cannot start
 * it (another PC's host, a system the host does not install on). `leave` runs before the window
 * goes to a terminal (a sheet closing itself).
 */
export function useClaudeInstall(from: Route, leave?: () => void): {
  offer: InstallOffer;
  installing: boolean;
  note: string | null;
  busy: boolean;
  error: string | null;
  press: () => void;
} {
  const status = useStatus();
  const { host } = useConn();
  const running = useInstallRunning();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const offer = installOffer(status.status === "ready" ? status.value : null, host.kind === "remote");

  const press = () => {
    if (running) {
      leave?.();
      navigate({ view: "terminals", sessionId: running });
      return;
    }
    if (offer.kind !== "run") {
      void openLink(AGENT_INSTALL.claude);
      return;
    }
    setBusy(true);
    setError(null);
    startInstall(from, leave)
      .catch((e: unknown) => setError(asHostError(e).message))
      .finally(() => setBusy(false));
  };

  return { offer, installing: running !== null, note: offer.kind === "run" && !running ? offer.command : null, busy, error, press };
}
