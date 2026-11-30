// Browser events to `TabInput`. Keys: printable text typed without Ctrl, Alt or the Windows key
// goes as `text` (AltGr's Ctrl+Alt characters count as text); everything else goes as a
// `key` press and release with its DOM `key` value and modifiers. Modifier keys alone send
// nothing: they ride along on the next key or pointer event. Pure: tested in takeover.test.ts.
//
// The macOS port (phase A2): the editing shortcuts (select all, copy, cut, paste, undo, redo)
// use Cmd on a Mac and Ctrl elsewhere. When the window and the host's Chrome run on different
// systems, `forHost` sends the host's modifier for the one the user pressed. NOT DONE: Chrome
// on a Mac performs those commands from its menu, not from a key event, so a Cmd+C sent through
// `Input.dispatchKeyEvent` copies nothing there; that needs the host to add CDP's `commands`
// (`["copy"]`...) for those keys (nv-browser `type_input`), and the page needs the host's
// system for a paired PC (no protocol field says it yet). Unverified on a Mac.

import type { MouseButton, TabInput } from "../host/gen";
import type { Platform } from "../host/platform";

export type Mods = { shift: boolean; ctrl: boolean; alt: boolean; meta: boolean };
export type ModEvent = Pick<KeyboardEvent, "shiftKey" | "ctrlKey" | "altKey" | "metaKey">;
export type KeyEventLike = ModEvent & Pick<KeyboardEvent, "key" | "code" | "isComposing">;

export function mods(e: ModEvent): Mods {
  return { shift: e.shiftKey, ctrl: e.ctrlKey, alt: e.altKey, meta: e.metaKey };
}

const MODIFIERS = new Set(["Shift", "Control", "Alt", "AltGraph", "Meta", "OS", "CapsLock", "NumLock", "ScrollLock", "Fn", "FnLock", "Hyper", "Super", "Symbol", "SymbolLock"]);

export function isModifierKey(key: string): boolean {
  return MODIFIERS.has(key);
}

/** One user-perceived character (so `é` or an emoji counts, `Enter` does not). */
function isPrintable(key: string): boolean {
  if (key.length === 0 || key === "Unidentified" || key === "Dead") return false;
  const chars = [...key];
  return chars.length === 1 || (chars.length <= 2 && /\p{Extended_Pictographic}|\p{M}/u.test(key));
}

/** The text a key press types, or null when it is a command key. */
export function typedText(e: KeyEventLike): string | null {
  if (!isPrintable(e.key)) return null;
  const altGr = e.ctrlKey && e.altKey;
  if ((e.ctrlKey || e.altKey || e.metaKey) && !altGr) return null;
  return e.key;
}

/** What a key press sends: `text`, a `key` press, or nothing (a modifier alone, IME). */
export function keyDownInput(e: KeyEventLike): TabInput | null {
  if (e.isComposing || isModifierKey(e.key) || e.key === "Unidentified" || e.key === "Dead") return null;
  const text = typedText(e);
  if (text !== null) return { kind: "text", text };
  return { kind: "key", key: e.key, down: true, ...mods(e) };
}

/** The release of a key whose press went as a `key` input. */
export function keyUpInput(e: KeyEventLike): TabInput {
  return { kind: "key", key: e.key, down: false, ...mods(e) };
}

export function mouseButton(button: number): MouseButton | null {
  return button === 0 ? "left" : button === 1 ? "middle" : button === 2 ? "right" : null;
}

/** Editing shortcuts whose modifier differs between macOS (Cmd) and Windows or Linux (Ctrl). */
const EDITING_KEYS = new Set(["a", "c", "v", "x", "z", "y"]);

/**
 * A key input as the host's system expects it: an editing shortcut pressed with this system's
 * modifier (Ctrl+C here, Cmd+C on a Mac) goes with the host's. `host` is `null` when the host's
 * system is not known (a paired PC): sent as pressed. Everything else is unchanged.
 */
export function forHost(input: TabInput, window: Platform, host: Platform | null): TabInput {
  if (input.kind !== "key" || host === null || (window === "macos") === (host === "macos")) return input;
  if (!EDITING_KEYS.has(input.key.toLowerCase()) || input.alt) return input;
  const fromMac = window === "macos";
  const pressed = fromMac ? input.meta && !input.ctrl : input.ctrl && !input.meta;
  if (!pressed) return input;
  return { ...input, ctrl: fromMac, meta: !fromMac };
}
