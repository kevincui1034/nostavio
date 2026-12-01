// Setting an agent up from the window, the pure part: whether `Install Claude Code` runs
// Anthropic's installer here or opens the instructions, the words shown before it runs, and
// what the Terminals tab says over a terminal the window opened for an install or a sign-in.
// Tested in agent-setup.logic.test.ts.

import type { AgentKind, HostStatus } from "../host/gen";
import type { Route } from "../shell/router";

/** Where the installer comes from, as shown before it runs. */
export const INSTALL_SOURCE = "ANTHROPIC'S OFFICIAL INSTALLER";
/** What Claude Code needs, as shown before it is installed. */
export const INSTALL_NEEDS = "NEEDS A PAID CLAUDE PLAN OR A CONSOLE ACCOUNT";

/**
 * How `Install Claude Code` behaves here.
 * - `run`: the host runs `command` (its own constant, `HostStatus.claudeInstallCommand`) in a
 *   terminal on this PC.
 * - `thatPc`: the host could, but the window is on another PC: only that PC's own window starts
 *   it, so this one opens the instructions.
 * - `link`: the host does not install (macOS, Linux, the sandbox): the instructions.
 */
export type InstallOffer = { kind: "run"; command: string } | { kind: "thatPc" } | { kind: "link" };

export function installOffer(status: Pick<HostStatus, "claudeInstallCommand"> | null | undefined, remote: boolean): InstallOffer {
  const command = status?.claudeInstallCommand?.trim();
  if (!command) return { kind: "link" };
  return remote ? { kind: "thatPc" } : { kind: "run", command };
}

/** A terminal the window opened to set an agent up, and the view it was opened from. */
export type SetupStep = "install" | "signIn";
export type SetupTerm = {
  sessionId: string;
  step: SetupStep;
  agent: AgentKind;
  /** The host started the agent itself (Claude Code on this PC); else its command is typed and waits for Enter. */
  started: boolean;
  from: Route;
  /** The terminal has ended (`term.closed`). */
  ended: boolean;
  /** The host has looked for agents again since it ended (`agents.updated`). */
  looked: boolean;
};

/** The way back, named after where the terminal was opened from. */
export function backLabel(from: Route): string {
  switch (from.view) {
    case "boarding":
      return "Back to setup";
    case "settings":
      return "Back to Settings";
    case "chat":
      return "Back to Chat";
    case "home":
      return "Back to Home";
    default:
      return "Back";
  }
}

/**
 * What the strip under a set-up terminal says. `next`: it offers `Sign in` (the installer has
 * ended and the agent is found, signed out). `busy`: something is still running or being
 * looked for.
 */
export type Strip = { word: string; line: string; next: "signIn" | null; busy: boolean };

/** Whether going back should look for the agents again first (a sign-in the host has not seen yet). */
export function looksAgainOnBack(term: Pick<SetupTerm, "step">, signedIn: "yes" | "no" | "unknown" | null): boolean {
  return term.step === "signIn" && signedIn !== "yes";
}

export function stripFor(
  term: Pick<SetupTerm, "step" | "started" | "looked">,
  name: string,
  session: { alive: boolean; exitCode: number | null },
  agent: { found: boolean; signedIn: "yes" | "no" | "unknown" | null },
): Strip {
  const NAME = name.toUpperCase();
  if (term.step === "install") {
    if (session.alive) return { word: `INSTALLING ${NAME}`, line: "Anthropic's installer is running here. Nothing else is needed until it ends.", next: null, busy: true };
    if (agent.found) {
      return agent.signedIn === "yes"
        ? { word: `${NAME} IS INSTALLED`, line: "It is signed in already.", next: null, busy: false }
        : { word: `${NAME} IS INSTALLED`, line: "Next, sign in to it.", next: "signIn", busy: false };
    }
    if (!term.looked) return { word: `LOOKING FOR ${NAME}`, line: "The installer has ended.", next: null, busy: true };
    return session.exitCode !== null && session.exitCode !== 0
      ? { word: "THE INSTALLER STOPPED", line: "What it printed is above. Try again, or follow Anthropic's instructions.", next: null, busy: false }
      : { word: `${NAME} WAS NOT FOUND`, line: "The installer ended, but the program is not where it is looked for. Try Check again.", next: null, busy: false };
  }
  if (agent.signedIn === "yes") return { word: `${NAME} IS SIGNED IN`, line: "You can go back.", next: null, busy: false };
  if (!session.alive) {
    return term.looked
      ? { word: `${NAME} IS NOT SIGNED IN YET`, line: "Open the sign-in again when you are ready.", next: null, busy: false }
      : { word: `CHECKING ${NAME}`, line: "The terminal has ended.", next: null, busy: true };
  }
  return term.started
    ? { word: `SIGN IN TO ${NAME}`, line: "Follow its steps here; it opens the sign-in page in your browser. When it shows its prompt, go back.", next: null, busy: false }
    : { word: `SIGN IN TO ${NAME}`, line: "Press Enter to run the command, follow its steps, then go back.", next: null, busy: false };
}
