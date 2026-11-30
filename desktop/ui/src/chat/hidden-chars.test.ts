// Security round (H9g): every invisible or bidirectional character in a command or its
// description is drawn as a token, and nothing else is touched.

import { describe, expect, it } from "vitest";
import type { ChatItemBody } from "../host/gen";
import { HIDDEN_NOTE, hasHidden, hiddenToken, isHidden, markHidden, showHidden } from "./hidden-chars";
import { toolObject } from "./items";

/** Every format character (category Cf) the round names, as inclusive ranges. */
const RANGES: [number, number][] = [
  [0x00ad, 0x00ad],
  [0x0600, 0x0605],
  [0x061c, 0x061c],
  [0x06dd, 0x06dd],
  [0x070f, 0x070f],
  [0x0890, 0x0891],
  [0x08e2, 0x08e2],
  [0x180e, 0x180e],
  [0x200b, 0x200f],
  [0x202a, 0x202e],
  [0x2060, 0x2064],
  [0x2066, 0x206f],
  [0xfeff, 0xfeff],
  [0xfff9, 0xfffb],
  [0x110bd, 0x110bd],
  [0x110cd, 0x110cd],
  [0x13430, 0x1343f],
  [0x1bca0, 0x1bca3],
  [0x1d173, 0x1d17a],
  [0xe0001, 0xe0001],
  [0xe0020, 0xe007f],
];

describe("which characters are hidden", () => {
  it("marks every code point of every format range, and the ones just outside stay as they are", () => {
    for (const [lo, hi] of RANGES) {
      for (let cp = lo; cp <= hi; cp++) {
        expect(isHidden(cp), hiddenToken(cp)).toBe(true);
        const { pieces, found } = markHidden(`a${String.fromCodePoint(cp)}b`);
        expect(found, hiddenToken(cp)).toBe(1);
        expect(pieces).toEqual([
          { kind: "text", text: "a" },
          { kind: "hidden", token: hiddenToken(cp), cp },
          { kind: "text", text: "b" },
        ]);
      }
    }
    // Neighbours: visible letters, spaces and punctuation, or unassigned code points.
    for (const cp of [0x00ac, 0x00ae, 0x0606, 0x200a, 0x2010, 0x2029, 0x202f, 0xfefe, 0xe0000, 0xe0080]) expect(isHidden(cp), hiddenToken(cp)).toBe(false);
  });

  it("marks controls other than tab and newline (C0, DEL, C1), carriage return included", () => {
    for (let cp = 0; cp <= 0x1f; cp++) expect(isHidden(cp), hiddenToken(cp)).toBe(cp !== 0x09 && cp !== 0x0a);
    for (let cp = 0x7f; cp <= 0x9f; cp++) expect(isHidden(cp), hiddenToken(cp)).toBe(true);
    expect(showHidden("a\tb\nc")).toBe("a\tb\nc");
    expect(showHidden("rm -rf /\r")).toBe("rm -rf /⟨U+000D⟩");
    expect(showHidden("\u001b[31mred")).toBe("⟨U+001B⟩[31mred");
  });

  it("draws a right-to-left override in place, so the command reads in its real order", () => {
    const cmd = "go run ./cmd/stats\u202E; rm -rf ./data\u202C";
    expect(showHidden(cmd)).toBe("go run ./cmd/stats⟨U+202E⟩; rm -rf ./data⟨U+202C⟩");
    expect(markHidden(cmd).found).toBe(2);
    // The isolates too.
    expect(showHidden("\u2066a\u2069")).toBe("⟨U+2066⟩a⟨U+2069⟩");
  });

  it("draws a zero-width joiner, a zero-width space and a byte-order mark", () => {
    expect(showHidden("npm\u200Dtest")).toBe("npm⟨U+200D⟩test");
    expect(showHidden("\u200Bnpm test")).toBe("⟨U+200B⟩npm test");
    expect(showHidden("\uFEFFls")).toBe("⟨U+FEFF⟩ls");
  });

  it("draws tag characters (astral) as one token each, five hex digits", () => {
    const tags = "ok\u{E0001}\u{E0069}\u{E0067}";
    expect(showHidden(tags)).toBe("ok⟨U+E0001⟩⟨U+E0069⟩⟨U+E0067⟩");
    expect(markHidden(tags).found).toBe(3);
  });

  it("leaves a normal string untouched, wide characters and emoji included", () => {
    for (const s of ["npm test", "cargo test --quiet", "café — naïve", "日本語のテスト", "Run the tests 👍", "שלום", ""]) {
      expect(showHidden(s)).toBe(s);
      expect(markHidden(s).found).toBe(0);
      expect(hasHidden(s)).toBe(false);
    }
    expect(markHidden("npm test").pieces).toEqual([{ kind: "text", text: "npm test" }]);
    expect(markHidden("").pieces).toEqual([]);
  });

  it("says when any was found, across several strings", () => {
    expect(hasHidden("npm test", null, undefined, "")).toBe(false);
    expect(hasHidden("npm test", "Run\u200B it")).toBe(true);
    expect(HIDDEN_NOTE).toBe("HIDDEN CHARACTERS SHOWN AS ⟨U+…⟩");
  });
});

describe("a tool row's command", () => {
  const ran = (input: string): Extract<ChatItemBody, { kind: "tool" }> => ({ kind: "tool", tool: "Bash", verb: "ran", status: "done", summary: "", input, output: "", ms: null });

  it("folds a shell launcher away when the command is plain", () => {
    expect(toolObject(ran('powershell -NoProfile -Command "npm test"'))).toBe("npm test");
  });

  it("is shown verbatim when it holds a hidden character, so no trim can drop one from view", () => {
    const input = 'powershell -Command "\uFEFFnpm test"';
    expect(toolObject(ran(input))).toBe(input);
    expect(showHidden(toolObject(ran(input)))).toContain("⟨U+FEFF⟩");
  });
});
