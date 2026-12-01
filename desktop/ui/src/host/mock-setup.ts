// The mock host's `Install Claude Code` and `Sign in` (the browser demo and `nostavio --demo`):
// a terminal that plays a fictional installer and ends, after which Claude Code is "found",
// signed out; and a terminal that plays a fictional sign-in. Nothing is downloaded, started or
// contacted, and the screens say so. Like the host, when either terminal ends the agents are
// looked for again (`agents.updated`).
//
// Flags (also in the README):
//   install=fail   the installer ends with EXIT 1 and nothing is found
//   install=slow   the installer runs for 30 s (the running state can be looked at)
//   install=off    the host offers no install of its own (as on macOS): the instructions open
//   signin=slow    the sign-in never completes by itself (the waiting state can be looked at)

import type { DemoFixture, TermSession } from "./gen";
import { markInstalled, mockAgents } from "./mock-chat";
import { clone, type MockCtx, type MockHandlers } from "./mock-types";
import { HostError } from "./transport";

export const SETUP_FLAGS: Record<string, string> = {
  install: "fail (the installer ends with EXIT 1; nothing is found) · slow (it runs for 30 s) · off (no install from the window, as on macOS: Install Claude Code opens the instructions)",
  signin: "slow (the sign-in terminal never completes by itself)",
};

type Methods = "setup.install_claude" | "setup.sign_in_claude";

/** The mock's terminals, as far as a module that starts one needs them. */
export type MockTerms = {
  /** A new session showing `text`; listed and attached like any other. */
  open: (title: string, text: string) => TermSession;
  write: (sessionId: string, text: string) => void;
  /** The program ended by itself (`term.closed` with its code). */
  end: (sessionId: string, exitCode: number) => void;
  alive: (sessionId: string) => boolean;
  /** Run `fn` once when the session ends, however it ends. */
  onEnd: (sessionId: string, fn: () => void) => void;
};

export function applySetupFlags(db: DemoFixture, flag: (name: string) => string | undefined): void {
  if (flag("install") === "off") db.status.claudeInstallCommand = null;
}

const VERSION = "2.1.322";

export function handlers(ctx: MockCtx, terms: MockTerms): MockHandlers<Methods> {
  let installing: string | null = null;
  const lookAgain = () => {
    ctx.emit({ type: "sys.updated", data: ctx.status() });
    ctx.emit({ type: "agents.updated", data: clone(mockAgents(ctx)) });
  };
  const hostOnly = (method: string) => {
    if (ctx.host().kind === "remote") throw new HostError("forbidden", `${method} is only available on the host PC`);
  };

  return {
    "setup.install_claude": () => {
      hostOnly("setup.install_claude");
      if (!ctx.db.status.claudeInstallCommand) {
        throw new HostError("unavailable", "Claude Code is installed from this window on Windows only. Follow Anthropic's instructions on this system.");
      }
      const running = installing ? ctx.db.terminals.find((t) => t.id === installing && t.alive) : undefined;
      if (running) return clone(running);

      const mode = ctx.flag("install");
      const session = terms.open("Install Claude Code", "");
      const id = session.id;
      installing = id;
      const step = mode === "slow" ? 10_000 : 900;
      const at = (ms: number, fn: () => void) => window.setTimeout(() => terms.alive(id) && fn(), ms);
      at(350, () => terms.write(id, "Setting up Claude Code...\r\n"));
      if (mode === "fail") {
        at(step, () => terms.write(id, "\x1b[91mFailed to get latest version: the download service could not be reached (demo).\x1b[0m\r\n"));
        at(step + 500, () => terms.end(id, 1));
      } else {
        at(step, () => terms.write(id, "\x1b[90m(demo: nothing is downloaded or installed here)\x1b[0m\r\n"));
        at(step * 2, () => terms.write(id, `Claude Code ${VERSION} is in C:\\Users\\demo\\.local\\bin\r\n`));
        at(step * 3, () => terms.write(id, "\r\n\u2705 Installation complete!\r\n\r\n"));
        at(step * 3 + 400, () => {
          ctx.db.status.claude = { found: true, version: VERSION, signedIn: false, method: null, chromeCapable: null };
          markInstalled(ctx, "claude");
          terms.end(id, 0);
        });
      }
      // The host looks again a moment after the terminal ends, found or not.
      terms.onEnd(id, () => window.setTimeout(lookAgain, 600));
      return session;
    },
    "setup.sign_in_claude": () => {
      hostOnly("setup.sign_in_claude");
      if (!ctx.db.status.claude.found) throw new HostError("unavailable", "Claude Code was not found on this PC. Install it, then sign in.");
      const session = terms.open(
        "Claude Code sign-in",
        "PowerShell 7.6.0\r\nPS C:\\Users\\demo> & 'C:\\Users\\demo\\.local\\bin\\claude.exe' ; exit\r\n\r\n" +
          `\x1b[1mClaude Code\x1b[0m ${VERSION}\r\n\r\n` +
          "Opening the sign-in page in your browser...\r\n\x1b[90m(demo: no page opens and no account is contacted)\x1b[0m\r\n",
      );
      const id = session.id;
      if (ctx.flag("signin") !== "slow") {
        window.setTimeout(() => {
          if (!terms.alive(id)) return;
          terms.write(id, "\r\nSigned in.\r\n\r\n> ");
          ctx.db.status.claude = { ...ctx.db.status.claude, signedIn: true, method: "subscription", chromeCapable: true };
        }, 2600);
      }
      terms.onEnd(id, () => window.setTimeout(lookAgain, 600));
      return session;
    },
  };
}
