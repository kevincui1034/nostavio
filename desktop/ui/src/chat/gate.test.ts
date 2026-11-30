import { describe, expect, it } from "vitest";
import type { ClaudeStatus } from "../host/gen";
import { blockedWord, gateOf } from "./gate";

const ok: ClaudeStatus = { found: true, version: "2.1.0", signedIn: true, method: "subscription", chromeCapable: true };

describe("the send gate", () => {
  it("blocks first on the host, then Claude Code, then the lock, then the folder", () => {
    expect(gateOf({ state: "offline", error: "refused", code: null }, ok)).toMatchObject({ word: "HOST NOT RUNNING", line: "refused" });
    expect(gateOf({ state: "reconnecting", attempt: 2, error: "" }, ok, { locked: true })).toMatchObject({ word: "RECONNECTING" });
    expect(gateOf({ state: "demo" }, { ...ok, found: false, signedIn: null })).toMatchObject({ word: "CLAUDE CODE NOT FOUND", fix: "install" });
    expect(gateOf({ state: "demo" }, { ...ok, signedIn: false }, { locked: true })).toMatchObject({ word: "CLAUDE CODE SIGNED OUT", fix: "signIn" });
    expect(gateOf({ state: "demo" }, ok, { locked: true, gone: true })).toMatchObject({ word: "OPEN IN TERMINAL" });
    expect(gateOf({ state: "demo" }, ok, { gone: true })).toMatchObject({ word: "FOLDER NOT FOUND" });
    expect(gateOf({ state: "connected", hostName: "PC", demo: false, sandbox: true }, ok)).toEqual({ kind: "open" });
  });

  it("a status not read yet, or a sign-in not checked, does not block", () => {
    expect(gateOf({ state: "demo" }, null)).toEqual({ kind: "open" });
    expect(gateOf({ state: "demo" }, { ...ok, signedIn: null })).toEqual({ kind: "open" });
    expect(blockedWord({ kind: "open" })).toBeNull();
    expect(blockedWord({ kind: "locked", word: "OPEN IN TERMINAL" })).toBe("OPEN IN TERMINAL");
  });
});
