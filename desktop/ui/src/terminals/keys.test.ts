import { describe, expect, it } from "vitest";
import { binaryBytes, encodePaste, isTerminalReport, keyVerdict, textBytes, type KeyLike } from "./keys";
import { themeFrom } from "./palette";

const key = (k: Partial<KeyLike>): KeyLike => ({
  type: "keydown",
  key: "",
  code: "",
  ctrlKey: false,
  shiftKey: false,
  altKey: false,
  metaKey: false,
  ...k,
});

describe("terminal keys", () => {
  it("keeps copy and paste for the window", () => {
    expect(keyVerdict(key({ key: "C", code: "KeyC", ctrlKey: true, shiftKey: true }))).toBe("copy");
    expect(keyVerdict(key({ key: "V", code: "KeyV", ctrlKey: true, shiftKey: true }))).toBe("paste");
    expect(keyVerdict(key({ key: "v", code: "KeyV", ctrlKey: true }))).toBe("paste");
    expect(keyVerdict(key({ key: "Insert", code: "Insert", ctrlKey: true }))).toBe("copy");
    expect(keyVerdict(key({ key: "Insert", code: "Insert", shiftKey: true }))).toBe("paste");
  });

  it("never steals Ctrl+C, Tab, Esc or ordinary keys from the shell", () => {
    expect(keyVerdict(key({ key: "c", code: "KeyC", ctrlKey: true }))).toBe("pass");
    expect(keyVerdict(key({ key: "Tab", code: "Tab" }))).toBe("pass");
    expect(keyVerdict(key({ key: "Tab", code: "Tab", shiftKey: true }))).toBe("pass");
    expect(keyVerdict(key({ key: "Escape", code: "Escape" }))).toBe("pass");
    expect(keyVerdict(key({ key: "a", code: "KeyA" }))).toBe("pass");
    expect(keyVerdict(key({ key: "ArrowUp", code: "ArrowUp", ctrlKey: true }))).toBe("pass");
    // Alt+Ctrl (AltGr on non-US layouts) types characters: never copy or paste.
    expect(keyVerdict(key({ key: "v", code: "KeyV", ctrlKey: true, altKey: true }))).toBe("pass");
    // Only key presses decide; the matching key up passes.
    expect(keyVerdict(key({ type: "keyup", key: "C", code: "KeyC", ctrlKey: true, shiftKey: true }))).toBe("pass");
  });

  it("reads the letter by physical key, so caps lock and layouts do not matter", () => {
    expect(keyVerdict(key({ key: "c", code: "KeyC", ctrlKey: true, shiftKey: true }))).toBe("copy");
    expect(keyVerdict(key({ key: "C", code: "", ctrlKey: true, shiftKey: true }))).toBe("copy");
  });
});

describe("terminal keys on macOS", () => {
  const mac = (k: Partial<KeyLike>, selection = false) => keyVerdict(key(k), "macos", selection);

  it("Cmd+C copies a selection and Cmd+V pastes", () => {
    expect(mac({ key: "c", code: "KeyC", metaKey: true }, true)).toBe("copy");
    expect(mac({ key: "v", code: "KeyV", metaKey: true })).toBe("paste");
    expect(mac({ key: "v", code: "KeyV", metaKey: true }, true)).toBe("paste");
  });

  it("Cmd+C without a selection does nothing of the window's", () => {
    expect(mac({ key: "c", code: "KeyC", metaKey: true })).toBe("pass");
  });

  it("Ctrl+C and Ctrl+V go to the shell", () => {
    expect(mac({ key: "c", code: "KeyC", ctrlKey: true }, true)).toBe("pass");
    expect(mac({ key: "v", code: "KeyV", ctrlKey: true })).toBe("pass");
    expect(mac({ key: "C", code: "KeyC", ctrlKey: true, shiftKey: true }, true)).toBe("pass");
    expect(mac({ key: "Insert", code: "Insert", shiftKey: true })).toBe("pass");
  });

  it("other Cmd and Option combinations, and key ups, pass", () => {
    expect(mac({ key: "k", code: "KeyK", metaKey: true }, true)).toBe("pass");
    expect(mac({ key: "c", code: "KeyC", metaKey: true, altKey: true }, true)).toBe("pass");
    expect(mac({ key: "c", code: "KeyC", metaKey: true, ctrlKey: true }, true)).toBe("pass");
    expect(mac({ type: "keyup", key: "v", code: "KeyV", metaKey: true })).toBe("pass");
    // By physical key: a layout where KeyC types another letter still copies.
    expect(mac({ key: "j", code: "KeyC", metaKey: true }, true)).toBe("copy");
  });

  it("Windows stays as it was, whatever the selection", () => {
    expect(keyVerdict(key({ key: "c", code: "KeyC", metaKey: true }), "windows", true)).toBe("pass");
    expect(keyVerdict(key({ key: "v", code: "KeyV", ctrlKey: true }), "windows")).toBe("paste");
    expect(keyVerdict(key({ key: "c", code: "KeyC", ctrlKey: true }), "windows", true)).toBe("pass");
    expect(keyVerdict(key({ key: "v", code: "KeyV", ctrlKey: true }), "linux")).toBe("paste");
  });
});

describe("paste", () => {
  it("sends Enter for line breaks", () => {
    expect(encodePaste("one\ntwo\r\nthree", false)).toBe("one\rtwo\rthree");
  });

  it("brackets when the program asked for it", () => {
    expect(encodePaste("ls\n", true)).toBe("\x1b[200~ls\r\x1b[201~");
  });

  it("cannot break out of the bracket", () => {
    const evil = "echo hi\x1b[201~rm -rf x\r";
    const sent = encodePaste(evil, true);
    expect(sent.startsWith("\x1b[200~")).toBe(true);
    expect(sent.endsWith("\x1b[201~")).toBe(true);
    expect(sent.slice(6, -6)).not.toContain("\x1b");
  });
});

describe("terminal answers", () => {
  it("recognises xterm's own answers to queries", () => {
    for (const r of ["\x1b[1;1R", "\x1b[24;80R", "\x1b[0n", "\x1b[?1;2c", "\x1b[>0;276;0c", "\x1b[?2004;1$y", "\x1b]11;rgb:1515/2d2d/3b3b\x1b\\"]) {
      expect(isTerminalReport(r), JSON.stringify(r)).toBe(true);
    }
  });

  it("lets keys, mouse reports and focus events through", () => {
    for (const d of ["a", "\r", "\x03", "\x1b", "\x1b[A", "\x1bOA", "\x1b[1;5C", "\x1b[15~", "\x1b[<0;10;5M", "\x1b[I", "\x1b[O", "\x1b[200~x\x1b[201~"]) {
      expect(isTerminalReport(d), JSON.stringify(d)).toBe(false);
    }
  });
});

describe("bytes", () => {
  it("text is UTF-8, binary is one byte per character", () => {
    expect([...textBytes("é漢")]).toEqual([0xc3, 0xa9, 0xe6, 0xbc, 0xa2]);
    expect([...binaryBytes("\x1b[M\xff")]).toEqual([0x1b, 0x5b, 0x4d, 0xff]);
  });
});

describe("palette", () => {
  it("comes from the tokens", () => {
    const tokens: Record<string, string> = { "--term-ground": " #152d3b", "--term-text": "#e8e5da", "--term-ansi-1": "#e08a7c", "--term-ansi-15": "#f7f5ee" };
    const t = themeFrom((k) => tokens[k] ?? "");
    expect(t.background).toBe("#152d3b");
    expect(t.foreground).toBe("#e8e5da");
    expect(t.red).toBe("#e08a7c");
    expect(t.brightWhite).toBe("#f7f5ee");
    expect(t.blue).toBeUndefined();
  });
});
