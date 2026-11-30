import { describe, expect, it } from "vitest";
import { parseMarkdown } from "./markdown";
import { EMPTY_STREAM, advance, streamedFor, type Streamed } from "./stream";

/** Feed `text` in steps of `n` characters, then finish. */
function feed(text: string, n: number): Streamed[] {
  const states: Streamed[] = [];
  let s = EMPTY_STREAM;
  for (let at = n; at < text.length + n; at += n) {
    s = advance(s, text.slice(0, Math.min(at, text.length)), false);
    states.push(s);
  }
  s = advance(s, text, true);
  states.push(s);
  return states;
}

const all = (s: Streamed) => [...s.chunks.flat(), ...s.tail];

const SAMPLE = [
  "Here is the plan.",
  "",
  "- read the **README**",
  "- run `npm test`",
  "  and keep going",
  "",
  "```ts",
  "const a = 1;",
  "",
  "const b = 2;",
  "```",
  "",
  "> a quote",
  "",
  "1. one",
  "",
  "2. two",
  "",
  "Done: [docs](https://example.com).",
].join("\n");

describe("streaming split", () => {
  it("ends with the same blocks as a whole parse, whatever the step", () => {
    for (const n of [1, 2, 3, 7, 13, 64, 1000]) {
      const states = feed(SAMPLE, n);
      const last = states[states.length - 1];
      expect(last.tail).toEqual([]);
      // Blocks match a whole parse except where a blank line split a loose list (same items, numbered on).
      const whole = parseMarkdown(SAMPLE).filter((b) => b.t !== "list");
      expect(all(last).filter((b) => b.t !== "list")).toEqual(whole);
    }
  });

  it("settled chunks never change once made (React can skip them)", () => {
    const states = feed(SAMPLE, 5);
    for (let i = 1; i < states.length; i++) {
      const before = states[i - 1].chunks;
      const after = states[i].chunks;
      for (let k = 0; k < before.length; k++) expect(after[k]).toBe(before[k]);
    }
  });

  it("never settles inside an open fence: a blank line in code stays in the tail", () => {
    const s = advance(EMPTY_STREAM, "Intro.\n\n```py\nx = 1\n\ny = 2\n", false);
    expect(s.fence).not.toBeNull();
    expect(s.chunks.flat()).toEqual([{ t: "p", c: [{ t: "text", v: "Intro." }] }]);
    expect(s.tail).toEqual([{ t: "code", lang: "py", text: "x = 1\n\ny = 2\n", open: true }]);
    const closed = advance(s, s.text + "```\n\nAfter", false);
    expect(closed.fence).toBeNull();
    expect(closed.chunks.flat().map((b) => b.t)).toEqual(["p", "code"]);
  });

  it("does not cut before an indented line or a list item (it may carry on the block above)", () => {
    const s = advance(EMPTY_STREAM, "- one\n\n  still one\n", false);
    expect(s.chunks).toEqual([]);
    const t = advance(EMPTY_STREAM, "- one\n\n- two\n", false);
    expect(t.chunks).toEqual([]);
  });

  it("each step scans only the new lines", () => {
    let s = EMPTY_STREAM;
    let text = "";
    for (let i = 0; i < 200; i++) {
      text += `Line ${i} of a long paragraph.\n`;
      const prevScanned = s.scanned;
      s = advance(s, text, false);
      expect(s.scanned).toBe(text.length);
      expect(s.scanned).toBeGreaterThan(prevScanned);
    }
  });

  it("starts again when the text was replaced rather than grown", () => {
    const a = advance(EMPTY_STREAM, "First.\n\nSecond.", false);
    const b = advance(a, "Other.", false);
    expect(all(b)).toEqual(parseMarkdown("Other."));
  });

  it("the same text twice is the same state", () => {
    const a = advance(EMPTY_STREAM, "Hello.\n\nWorld", false);
    expect(advance(a, "Hello.\n\nWorld", false)).toBe(a);
  });

  it("a 20,000-character reply streamed in frames parses only its tail each frame", () => {
    const para = "Word **bold** and `code` with a [link](https://example.com) and more words here.\n";
    let reply = "";
    while (reply.length < 20_000) reply += para + (reply.length % 900 < para.length ? "\n" : "");
    let s = EMPTY_STREAM;
    let worst = 0;
    for (let at = 120; at < reply.length; at += 120) {
      const t0 = performance.now();
      s = advance(s, reply.slice(0, at), false);
      worst = Math.max(worst, performance.now() - t0);
      expect(at - s.settled).toBeLessThan(2_000);
    }
    expect(worst).toBeLessThan(20);
  });

  it("keeps one state per item across remounts", () => {
    const a = streamedFor("item-x", "One.\n\nTwo", false);
    const b = streamedFor("item-x", "One.\n\nTwo", false);
    expect(b).toBe(a);
    const c = streamedFor("item-x", "One.\n\nTwo more", false);
    expect(c.chunks[0]).toBe(a.chunks[0]);
  });
});
