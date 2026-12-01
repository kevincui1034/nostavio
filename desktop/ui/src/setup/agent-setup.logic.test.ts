import { describe, expect, it } from "vitest";
import demo from "../host/fixtures/demo.json";
import { detectedAgents, withInstalled } from "../host/mock-chat";
import { INSTALL_NEEDS, INSTALL_SOURCE, backLabel, installOffer, looksAgainOnBack, stripFor, type SetupTerm } from "./agent-setup.logic";

const COMMAND = "irm https://claude.ai/install.ps1 | iex";
const term = (over: Partial<SetupTerm> = {}): SetupTerm => ({
  sessionId: "term-1",
  step: "install",
  agent: "claude",
  started: true,
  from: { view: "boarding" },
  ended: false,
  looked: false,
  ...over,
});
const RUNNING = { alive: true, exitCode: null };
const ended = (exitCode: number | null) => ({ alive: false, exitCode });
const NONE = { found: false, signedIn: null };

describe("what Install Claude Code does here", () => {
  it("runs the host's own line on this PC, and only that", () => {
    expect(installOffer({ claudeInstallCommand: COMMAND }, false)).toEqual({ kind: "run", command: COMMAND });
    // The demo PC is a Windows PC: the fixture carries the documented line, unchanged.
    expect(demo.status.claudeInstallCommand).toBe(COMMAND);
  });

  it("opens the instructions where this window cannot start it", () => {
    // Another PC's host: only its own window starts the installer.
    expect(installOffer({ claudeInstallCommand: COMMAND }, true)).toEqual({ kind: "thatPc" });
    // A host that does not install (macOS, Linux, the sandbox), or a status not read yet.
    expect(installOffer({ claudeInstallCommand: null }, false)).toEqual({ kind: "link" });
    expect(installOffer({ claudeInstallCommand: "  " }, false)).toEqual({ kind: "link" });
    expect(installOffer(null, false)).toEqual({ kind: "link" });
    expect(installOffer(undefined, true)).toEqual({ kind: "link" });
  });

  it("says where it comes from and what Claude Code needs", () => {
    expect(INSTALL_SOURCE).toBe("ANTHROPIC'S OFFICIAL INSTALLER");
    expect(INSTALL_NEEDS).toContain("PAID CLAUDE PLAN");
    expect(INSTALL_NEEDS).toContain("CONSOLE ACCOUNT");
  });
});

describe("the strip under a set-up terminal", () => {
  it("follows the installer to its end, then offers the sign-in", () => {
    expect(stripFor(term(), "Claude Code", RUNNING, NONE)).toMatchObject({ word: "INSTALLING CLAUDE CODE", next: null, busy: true });
    // Ended, and the host has not looked yet.
    expect(stripFor(term({ ended: true }), "Claude Code", ended(0), NONE)).toMatchObject({ word: "LOOKING FOR CLAUDE CODE", busy: true });
    // Found, signed out: sign in next.
    const found = stripFor(term({ ended: true, looked: true }), "Claude Code", ended(0), { found: true, signedIn: "no" });
    expect(found).toMatchObject({ word: "CLAUDE CODE IS INSTALLED", next: "signIn", busy: false });
    // Found before the look was heard of: the same.
    expect(stripFor(term({ ended: true }), "Claude Code", ended(0), { found: true, signedIn: "unknown" }).next).toBe("signIn");
    // Already signed in (an earlier install's sign-in was kept): nothing more to do.
    expect(stripFor(term({ ended: true, looked: true }), "Claude Code", ended(0), { found: true, signedIn: "yes" })).toMatchObject({ next: null, busy: false });
  });

  it("says so when the installer stopped or nothing was found", () => {
    const stopped = stripFor(term({ ended: true, looked: true }), "Claude Code", ended(1), NONE);
    expect(stopped).toMatchObject({ word: "THE INSTALLER STOPPED", next: null, busy: false });
    expect(stopped.line).toContain("instructions");
    for (const code of [0, null]) {
      expect(stripFor(term({ ended: true, looked: true }), "Claude Code", ended(code), NONE)).toMatchObject({ word: "CLAUDE CODE WAS NOT FOUND", next: null });
    }
  });

  it("leads a sign-in back", () => {
    const signIn = (over: Partial<SetupTerm> = {}) => term({ step: "signIn", ...over });
    const out = { found: true, signedIn: "no" as const };
    // Started by the host: nothing to type.
    expect(stripFor(signIn(), "Claude Code", RUNNING, out).line).toContain("browser");
    // Typed for the person (another agent, another PC): Enter runs it.
    expect(stripFor(signIn({ agent: "codex", started: false }), "Codex CLI", RUNNING, out)).toMatchObject({ word: "SIGN IN TO CODEX CLI" });
    expect(stripFor(signIn({ started: false }), "Codex CLI", RUNNING, out).line).toContain("Press Enter");
    expect(stripFor(signIn(), "Claude Code", RUNNING, { found: true, signedIn: "yes" })).toMatchObject({ word: "CLAUDE CODE IS SIGNED IN", busy: false });
    expect(stripFor(signIn({ ended: true }), "Claude Code", ended(0), out)).toMatchObject({ word: "CHECKING CLAUDE CODE", busy: true });
    expect(stripFor(signIn({ ended: true, looked: true }), "Claude Code", ended(0), out)).toMatchObject({ word: "CLAUDE CODE IS NOT SIGNED IN YET", busy: false });
    // No strip ever offers a sign-in from a sign-in.
    expect(stripFor(signIn({ ended: true, looked: true }), "Claude Code", ended(0), out).next).toBeNull();
  });

  it("looks for the agents again on the way back from a sign-in only", () => {
    expect(looksAgainOnBack({ step: "signIn" }, "no")).toBe(true);
    expect(looksAgainOnBack({ step: "signIn" }, "unknown")).toBe(true);
    expect(looksAgainOnBack({ step: "signIn" }, "yes")).toBe(false);
    // The host looks by itself when the installer ends.
    expect(looksAgainOnBack({ step: "install" }, null)).toBe(false);
  });

  it("names the way back after where it came from", () => {
    expect(backLabel({ view: "boarding" })).toBe("Back to setup");
    expect(backLabel({ view: "settings", page: "agents" })).toBe("Back to Settings");
    expect(backLabel({ view: "chat", chatId: null })).toBe("Back to Chat");
    expect(backLabel({ view: "home" })).toBe("Back to Home");
    expect(backLabel({ view: "devices" })).toBe("Back");
  });
});

describe("the demo's installed agents", () => {
  it("shows what the demo installed, whatever the agents flag said", () => {
    const kinds = (list: string[]) => detectedAgents(list).map((a) => a.kind);
    expect(kinds(withInstalled(["none"], []))).toEqual([]);
    expect(kinds(withInstalled(["none"], ["claude"]))).toEqual(["claude"]);
    expect(kinds(withInstalled(["codex"], ["claude"])).sort()).toEqual(["claude", "codex"]);
    // Every agent, or Claude Code only: it is there already.
    expect(kinds(withInstalled([], ["claude"]))).toHaveLength(4);
    expect(kinds(withInstalled(["one"], ["claude"]))).toEqual(["claude"]);
    expect(withInstalled(["none", "signedout"], ["claude"])).toEqual(["signedout", "claude"]);
  });
});
