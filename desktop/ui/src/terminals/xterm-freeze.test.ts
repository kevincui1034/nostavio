/// <reference types="node" />
// The window runs with Tauri's freezePrototype (`Object.freeze(Object.prototype)` before any
// page script). The published xterm build throws on load there; the build the Vite plugin
// (xterm-freeze.ts) produces must not. Each load runs in its own Node process so this test
// runner's prototype stays unfrozen.

import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { afterAll, describe, expect, it } from "vitest";
import { XTERM_ENTRY, makeFreezeSafe } from "../../xterm-freeze";

const PUBLISHED = "./node_modules/@xterm/xterm/lib/xterm.mjs";

function loadFrozen(specifier: string): string {
  const script = `Object.freeze(Object.prototype);
try { const m = await import(${JSON.stringify(specifier)}); console.log(typeof m.Terminal); }
catch (e) { console.log("throws: " + e.message); }`;
  const r = spawnSync(process.execPath, ["--input-type=module", "-e", script], { encoding: "utf8" });
  return r.stdout.trim();
}

const dir = mkdtempSync(join(tmpdir(), "nv-xterm-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

describe("xterm under a frozen Object.prototype", () => {
  it("the published build throws, which is why the window transforms it", () => {
    expect(loadFrozen(PUBLISHED)).toMatch(/^throws: .*toString/);
  });

  it("the transformed build loads", () => {
    const file = join(dir, "xterm.mjs");
    writeFileSync(file, makeFreezeSafe(readFileSync(PUBLISHED, "utf8")));
    expect(loadFrozen(pathToFileURL(file).href)).toBe("function");
  });

  it("the guard refuses a build without exactly that one write", () => {
    expect(() => makeFreezeSafe("const a = 1;")).toThrow(/found 0/);
    expect(() => makeFreezeSafe("o.toString=s;p.toString=t;")).toThrow(/found 2/);
  });

  it("matches the module Vite resolves @xterm/xterm to", () => {
    expect(XTERM_ENTRY.test("C:/x/node_modules/@xterm/xterm/lib/xterm.mjs")).toBe(true);
    expect(XTERM_ENTRY.test("C:\\x\\node_modules\\@xterm\\xterm\\lib\\xterm.mjs?v=1")).toBe(true);
    expect(XTERM_ENTRY.test("C:/x/node_modules/@xterm/addon-fit/lib/addon-fit.mjs")).toBe(false);
  });
});
