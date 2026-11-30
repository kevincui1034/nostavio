// Security round (H9g): invisible and bidirectional characters in what a permission card or a
// tool row shows as a command or its description. Each one is drawn as a visible token
// (`⟨U+202E⟩`) in its place, so a right-to-left override, a zero-width space or a tag character
// can never make the text read as something other than what runs. Display only: what is sent
// back is the decision alone, never this text. Pure; tested in hidden-chars.test.ts.

/** Every Unicode format character (general category Cf), as code point ranges, inclusive. */
const FORMAT_RANGES: readonly (readonly [number, number])[] = [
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

/** A format character a newer Unicode adds is caught too, where the engine knows it. */
const FORMAT_CLASS = /^\p{Cf}$/u;

/** A character that is drawn as a token: a format character, or a control other than tab and newline. */
export function isHidden(cp: number): boolean {
  if (cp === 0x09 || cp === 0x0a) return false;
  if (cp <= 0x1f || (cp >= 0x7f && cp <= 0x9f)) return true;
  for (const [lo, hi] of FORMAT_RANGES) if (cp >= lo && cp <= hi) return true;
  return cp > 0x9f && FORMAT_CLASS.test(String.fromCodePoint(cp));
}

/** `⟨U+202E⟩`: the token drawn in a hidden character's place. */
export function hiddenToken(cp: number): string {
  return `⟨U+${cp.toString(16).toUpperCase().padStart(4, "0")}⟩`;
}

/** The note a card or a row shows when any were found. */
export const HIDDEN_NOTE = "HIDDEN CHARACTERS SHOWN AS ⟨U+…⟩";

export type MarkedPiece = { kind: "text"; text: string } | { kind: "hidden"; token: string; cp: number };

const hex = (cp: number) => `\\u{${cp.toString(16)}}`;
/** A quick test for any hidden character (the same set as `isHidden`). */
const ANY_HIDDEN = new RegExp(`[\\u{0}-\\u{8}\\u{b}-\\u{1f}\\u{7f}-\\u{9f}${FORMAT_RANGES.map(([lo, hi]) => (lo === hi ? hex(lo) : `${hex(lo)}-${hex(hi)}`)).join("")}]|\\p{Cf}`, "u");

/** The text as plain runs and tokens, in order; `found`: how many hidden characters it held. */
export function markHidden(text: string): { pieces: MarkedPiece[]; found: number } {
  if (!ANY_HIDDEN.test(text)) return { pieces: text ? [{ kind: "text", text }] : [], found: 0 };
  const pieces: MarkedPiece[] = [];
  let run = "";
  let found = 0;
  for (const ch of text) {
    const cp = ch.codePointAt(0) ?? 0;
    if (!isHidden(cp)) {
      run += ch;
      continue;
    }
    if (run) pieces.push({ kind: "text", text: run });
    run = "";
    found++;
    pieces.push({ kind: "hidden", token: hiddenToken(cp), cp });
  }
  if (run) pieces.push({ kind: "text", text: run });
  return { pieces, found };
}

/** The text with every hidden character as its token (accessible names, one-line strings). */
export function showHidden(text: string): string {
  return markHidden(text)
    .pieces.map((p) => (p.kind === "text" ? p.text : p.token))
    .join("");
}

/** Any hidden character in any of these. */
export function hasHidden(...texts: readonly (string | null | undefined)[]): boolean {
  return texts.some((t) => !!t && ANY_HIDDEN.test(t));
}
