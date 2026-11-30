// A Vite plugin so @xterm/xterm loads under Tauri's `freezePrototype` (the window freezes
// Object.prototype before any page script). xterm's bundled VS Code key-code helper assigns
// `KeyCodeUtils.toString = ...` on a plain object; with Object.prototype.toString read-only that
// assignment throws in strict mode (`Cannot assign to read only property 'toString'`) when the
// module loads, and takes the page down. This rewrites that one assignment, at build time and in
// the dev server, as `Object.defineProperty`, which defines an own property instead.
//
// The guard: the build fails unless lib/xterm.mjs holds exactly one such assignment, and fails
// if lib/xterm.mjs was never transformed (a new xterm layout). After upgrading @xterm/xterm,
// `npm test` (src/terminals/xterm-freeze.test.ts) checks both builds under a frozen prototype.

import type { Plugin } from "vite";

/** The one write: `o.toString=s;` (minified names). */
const WRITE = /([A-Za-z_$][\w$]{0,3})\.toString=([A-Za-z_$][\w$]{0,3});/g;

/** The module Vite resolves `@xterm/xterm` to (its package `module` field). */
export const XTERM_ENTRY = /[\\/]@xterm[\\/]xterm[\\/]lib[\\/]xterm\.mjs(?:\?.*)?$/;

/** xterm's source with its one `toString` write made safe; throws unless there is exactly one. */
export function makeFreezeSafe(src: string): string {
  const hits = [...src.matchAll(WRITE)];
  if (hits.length !== 1) {
    throw new Error(
      `xterm-freeze: expected exactly one \`x.toString=y;\` in @xterm/xterm lib/xterm.mjs, found ${hits.length}. ` +
        "Check the new build under a frozen Object.prototype (src/terminals/xterm-freeze.test.ts) before changing xterm-freeze.ts.",
    );
  }
  return src.replace(WRITE, (_, o: string, f: string) => `Object.defineProperty(${o},"toString",{value:${f},writable:!0,enumerable:!0,configurable:!0});`);
}

export function xtermFreezeSafe(): Plugin {
  let build = false;
  let seen = false;
  return {
    name: "nostavio:xterm-freeze-safe",
    enforce: "pre",
    configResolved(config) {
      build = config.command === "build";
    },
    transform(code, id) {
      if (!XTERM_ENTRY.test(id)) return null;
      seen = true;
      return { code: makeFreezeSafe(code), map: null };
    },
    buildEnd(error) {
      if (build && !error && !seen) {
        this.error("xterm-freeze: @xterm/xterm lib/xterm.mjs was never transformed (did its entry move?); the window would not load it.");
      }
    },
  };
}
