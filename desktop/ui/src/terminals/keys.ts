// Keyboard and paste policy for the terminal screen. xterm.js encodes ordinary keys (arrows,
// function keys, Ctrl+letter, application cursor mode) itself; this file decides the few keys
// the window keeps (copy and paste), how a paste is bracketed, and which of xterm's own answers
// to the host must not be sent. Pure: tested in keys.test.ts.
/* eslint-disable no-control-regex -- escape sequences are what this file is about */

import type { Platform } from "../host/platform";

/** The fields of a KeyboardEvent the policy reads. */
export type KeyLike = Pick<KeyboardEvent, "type" | "key" | "code" | "ctrlKey" | "shiftKey" | "altKey" | "metaKey">;

/**
 * `copy`: copy the selection (the shell never sees the key).
 * `paste`: let the web view paste (a `paste` event follows, read by the screen).
 * `pass`: the terminal encodes it (Ctrl+C is always `^C`, Tab and Esc go to the shell).
 */
export type KeyVerdict = "copy" | "paste" | "pass";

/**
 * Windows and Linux (the default): Windows Terminal's bindings, below. macOS (port phase A2):
 * Cmd+C copies when the screen has a selection and Cmd+V pastes, as in Terminal.app; Ctrl+C and
 * Ctrl+V go to the shell (`^C`, `^V`). `hasSelection` is read on macOS only.
 */
export function keyVerdict(e: KeyLike, platform: Platform = "windows", hasSelection = false): KeyVerdict {
  const letter = e.code === "KeyC" ? "c" : e.code === "KeyV" ? "v" : e.key.length === 1 ? e.key.toLowerCase() : "";
  if (platform === "macos") {
    if (e.type !== "keydown" || !e.metaKey || e.ctrlKey || e.altKey) return "pass";
    if (letter === "c" && hasSelection) return "copy";
    if (letter === "v") return "paste";
    return "pass";
  }
  if (e.type !== "keydown" || e.metaKey || e.altKey) return "pass";
  if (e.ctrlKey && e.shiftKey && letter === "c") return "copy";
  if (e.ctrlKey && e.shiftKey && letter === "v") return "paste";
  // Windows Terminal's own bindings: Ctrl+V pastes, Ctrl+Insert copies, Shift+Insert pastes.
  if (e.ctrlKey && !e.shiftKey && letter === "v") return "paste";
  if (e.ctrlKey && !e.shiftKey && e.key === "Insert") return "copy";
  if (e.shiftKey && !e.ctrlKey && e.key === "Insert") return "paste";
  return "pass";
}

const PASTE_START = "\x1b[200~";
const PASTE_END = "\x1b[201~";

/**
 * The bytes a paste sends: line endings become `\r` (what Enter sends), and when the program
 * asked for bracketed paste (`CSI ? 2004 h`) the text is wrapped in `CSI 200 ~` ... `CSI 201 ~`.
 * Escape characters inside a bracketed paste are dropped so the text cannot end the bracket
 * early and run as keystrokes.
 */
export function encodePaste(text: string, bracketed: boolean): string {
  const lines = text.replace(/\r?\n/g, "\r");
  if (!bracketed) return lines;
  return `${PASTE_START}${lines.replace(/\x1b/g, "")}${PASTE_END}`;
}

/** Terminal answers xterm.js produces on its own (cursor position, device attributes, ...). */
const REPORTS: RegExp[] = [
  /^\x1b\[\d+;\d+R$/, // cursor position (DSR 6)
  /^\x1b\[\??\d*n$/, // device status
  /^\x1b\[[?>=][\d;]*c$/, // primary / secondary / tertiary device attributes
  /^\x1b\[\??[\d;]+\$y$/, // mode report (DECRQM)
  /^\x1b\[\d+(;\d+){1,2}t$/, // window reports
  /^\x1b\][\s\S]*(\x07|\x1b\\)$/, // OSC answers (colours)
  /^\x1bP[\s\S]*\x1b\\$/, // DCS answers (DECRQSS, XTGETTCAP)
];

/**
 * Whether data xterm.js wants to send is one of its own answers to a query in the output, not
 * something the user typed. The host's pseudo console answers these itself (and the host
 * answers ConPTY's start-up cursor query), so the screen drops them; otherwise replaying the
 * scrollback after every attach would type `ESC[1;1R` into the shell.
 */
export function isTerminalReport(data: string): boolean {
  return data.length > 2 && data.charCodeAt(0) === 0x1b && REPORTS.some((r) => r.test(data));
}

const encoder = new TextEncoder();

/** xterm's `onData` strings are UTF-16 text: send them as UTF-8. */
export function textBytes(data: string): Uint8Array {
  return encoder.encode(data);
}

/** xterm's `onBinary` strings carry one byte per character (some mouse reports). */
export function binaryBytes(data: string): Uint8Array {
  const out = new Uint8Array(data.length);
  for (let i = 0; i < data.length; i++) out[i] = data.charCodeAt(i) & 0xff;
  return out;
}
