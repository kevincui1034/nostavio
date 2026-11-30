// Streaming Markdown without re-parsing the whole reply every frame (round 5, area G). A reply
// grows at its end; once a stretch of it can no longer change it is "settled": parsed once, kept
// as a chunk of blocks whose identity never changes (so React skips it), and only the growing
// tail is parsed again on each frame. Pure; tested in stream.test.ts.
//
// Where the text settles: at a blank line outside a code fence whose next line has already
// arrived, starts at the margin and is not a list item (so a list or an indented continuation
// is never cut in two). The fence state is carried line by line from the last settled point, and
// every complete line is scanned once.

import { closesFence, parseMarkdown, type Block } from "./markdown";

export type Streamed = {
  /** The text this state was built from. */
  text: string;
  /** Settled chunks, in order; each array keeps its identity once made. */
  chunks: Block[][];
  /** Characters settled (the chunks' text). */
  settled: number;
  /** The tail's blocks (parsed again whenever the text grows). */
  tail: Block[];
  /** Scan state: the next unscanned line starts here; the fence open at that point. */
  scanned: number;
  fence: { ch: string; len: number } | null;
  /** The last complete line scanned was blank (outside a fence). */
  blank: boolean;
  /** The last settle point found by the scan (≥ settled), and whether the reply is done. */
  cut: number;
  done: boolean;
};

export const EMPTY_STREAM: Streamed = { text: "", chunks: [], settled: 0, tail: [], scanned: 0, fence: null, blank: false, cut: 0, done: false };

const OPEN_FENCE = /^ {0,3}(`{3,}|~{3,})(.*)$/;
const LIST_OR_INDENT = /^(?:[ \t]|[-*+][ \t]|\d{1,9}[.)][ \t])/;

/**
 * The next state for `text` (`done`: nothing more will arrive, so everything settles). When the
 * text does not extend the previous one (replaced, not grown), it starts again.
 */
export function advance(prev: Streamed, text: string, done: boolean): Streamed {
  if (prev.text === text && prev.done === done) return prev;
  const base = text.startsWith(prev.text) && prev.text.length > 0 && !prev.done ? prev : EMPTY_STREAM;
  let { scanned, fence, cut, blank } = base;

  // Scan each complete line once: track fences, note where a block starts after a blank line.
  let pos = scanned;
  for (;;) {
    const nl = text.indexOf("\n", pos);
    if (nl < 0) break;
    const line = text.slice(pos, nl);
    if (fence) {
      if (closesFence(line, fence.ch, fence.len)) fence = null;
      blank = false;
    } else if (line.trim() === "") {
      blank = true;
    } else {
      if (blank && !LIST_OR_INDENT.test(line)) cut = pos;
      const m = OPEN_FENCE.exec(line);
      if (m && !(m[1][0] === "`" && m[2].includes("`"))) fence = { ch: m[1][0], len: m[1].length };
      blank = false;
    }
    pos = nl + 1;
  }
  scanned = pos;
  // A line that has started (no newline yet) after a blank line settles what is above it once
  // it is clearly not an indented continuation or a list item.
  if (!fence && blank && pos < text.length) {
    const partial = text.slice(pos);
    if (partial.length >= 3 && !LIST_OR_INDENT.test(partial)) cut = pos;
  }

  let chunks = base.chunks;
  let settled = base.settled;
  if (done) cut = text.length;
  if (cut > settled) {
    chunks = [...chunks, parseMarkdown(text.slice(settled, cut))];
    settled = cut;
  }
  const tailText = text.slice(settled);
  const tail = tailText.trim() === "" ? EMPTY_BLOCKS : parseMarkdown(tailText);
  return { text, chunks, settled, tail, scanned, fence, blank, cut, done };
}

const EMPTY_BLOCKS: Block[] = [];

/* ------------------------------------------------------------------ */
/* A small cache per item (survives the item scrolling out and back)  */
/* ------------------------------------------------------------------ */

const MAX_CACHED = 400;
const cache = new Map<string, Streamed>();

/** The streamed state for item `id` at `text`, reusing what was parsed before. */
export function streamedFor(id: string, text: string, done: boolean): Streamed {
  const prev = cache.get(id) ?? EMPTY_STREAM;
  const next = advance(prev, text, done);
  if (next !== prev) {
    cache.delete(id);
    cache.set(id, next);
    if (cache.size > MAX_CACHED) cache.delete(cache.keys().next().value as string);
  }
  return next;
}
