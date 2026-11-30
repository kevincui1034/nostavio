import { describe, expect, it } from "vitest";
import demo from "../host/fixtures/demo.json";
import type { DemoFixture } from "../host/gen";
import { DENIED_WORDS, MAX_COMMANDS, PRESETS, addCommand, asksFirst, cleanCommand, deniedLabel, documentText, isShipped, removeCommand, withPreset } from "./agent-perms.logic";

const fixture = demo as unknown as DemoFixture;

describe("what Claude may do", () => {
  it("ships the host's allowed commands (Reset goes back to the host's list)", () => {
    const shipped = fixture.agentPerms.defaultAllowedCommands;
    expect(shipped.length).toBeGreaterThan(10);
    expect([...shipped]).toEqual(fixture.agentPerms.perms.allowedCommands);
    expect(isShipped(fixture.agentPerms.perms.allowedCommands, shipped)).toBe(true);
    expect(isShipped([...shipped].reverse(), shipped)).toBe(true);
    expect(isShipped(addCommand(shipped, "make"), shipped)).toBe(false);
  });

  it("three presets, each with one line of at most eight words", () => {
    expect(PRESETS.map((p) => p.value)).toEqual(["ask", "usual", "everything"]);
    for (const p of PRESETS) expect(p.line.split(/\s+/).length).toBeLessThanOrEqual(8);
  });

  it("Usual and Everything carry their caution, word for word; Ask none (H6)", () => {
    const caution = Object.fromEntries(PRESETS.map((p) => [p.value, p.caution]));
    expect(caution).toEqual({
      ask: null,
      usual: "An allowed command can read any file your account can. Use Usual only in folders you trust.",
      everything: "Any command runs without asking and can read or change any file your account can.",
    });
    // What each allows is unchanged: the lines are the same words as before.
    expect(PRESETS.map((p) => p.line)).toEqual(["Reads files in the chat's folder.", "Reads, searches, edits here, runs listed commands.", "Any tool, any command, never asks."]);
  });

  it("says the denied list holds for the file tools only, never that the files are always denied (H6)", () => {
    expect(DENIED_WORDS.title).toBe("Denied to file tools");
    expect(DENIED_WORDS.sentence).toBe("File tools can never read these. A command the preset allows can still read any file your account can, so the Usual preset should be used only in folders you trust.");
    for (const w of Object.values(DENIED_WORDS)) {
      expect(w).not.toMatch(/always denied/i);
      expect(w).not.toMatch(/sign-in files/i);
    }
    expect(DENIED_WORDS.hint).toMatch(/NOT ITS COMMANDS/);
    expect(DENIED_WORDS.label).toMatch(/not to its commands/);
  });

  it("only Everything asks first", () => {
    expect(asksFirst("usual", "everything")).toBe(true);
    expect(asksFirst("ask", "everything")).toBe(true);
    expect(asksFirst("everything", "everything")).toBe(false);
    expect(asksFirst("everything", "usual")).toBe(false);
    expect(asksFirst("usual", "ask")).toBe(false);
    expect(withPreset(fixture.agentPerms.perms, "ask").allowedCommands).toBe(fixture.agentPerms.perms.allowedCommands);
  });

  it("adds a command once, cleaned; removes it", () => {
    expect(cleanCommand("  npm   run  build * ")).toBe("npm run build");
    const list = addCommand(["npm test"], "make  check");
    expect(list).toEqual(["npm test", "make check"]);
    expect(addCommand(list, "MAKE CHECK")).toEqual(list);
    expect(addCommand(list, "   ")).toEqual(list);
    expect(removeCommand(list, "npm test")).toEqual(["make check"]);
    const full = Array.from({ length: MAX_COMMANDS }, (_, i) => `cmd${i}`);
    expect(addCommand(full, "one more")).toHaveLength(MAX_COMMANDS);
  });

  it("reads the denied paths and the document plainly", () => {
    expect(deniedLabel("~/.ssh/**")).toBe("~/.ssh");
    expect(deniedLabel("~/.claude.json")).toBe("~/.claude.json");
    const text = documentText(fixture.agentPerms.document);
    expect(text).toContain('"defaultMode": "default"');
    expect(JSON.parse(text)).toEqual(fixture.agentPerms.document);
  });
});
