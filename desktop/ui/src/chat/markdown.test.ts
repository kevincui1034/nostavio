import { describe, expect, it } from "vitest";
import { LIMITS, inlineText, parseInline, parseMarkdown, safeHref, type Block, type Inline } from "./markdown";

const p = (...c: Inline[]): Block => ({ t: "p", c });
const text = (v: string): Inline => ({ t: "text", v });

/** Every block and inline kind in a tree (for "nothing outside the subset"). */
function kinds(blocks: readonly Block[], out = new Set<string>()): Set<string> {
  const inl = (xs: readonly Inline[]) => {
    for (const x of xs) {
      out.add(`i:${x.t}`);
      if (x.t === "strong" || x.t === "em" || x.t === "link") inl(x.c);
    }
  };
  for (const b of blocks) {
    out.add(`b:${b.t}`);
    if (b.t === "p" || b.t === "heading") inl(b.c);
    if (b.t === "quote") kinds(b.c, out);
    if (b.t === "list") for (const item of b.items) kinds(item, out);
  }
  return out;
}

/** Deepest list nesting in a tree. */
function listDepth(blocks: readonly Block[]): number {
  let max = 0;
  for (const b of blocks) {
    if (b.t === "list") for (const item of b.items) max = Math.max(max, 1 + listDepth(item));
    if (b.t === "quote") max = Math.max(max, listDepth(b.c));
  }
  return max;
}

describe("blocks", () => {
  it("paragraphs split on blank lines and keep their line breaks", () => {
    expect(parseMarkdown("One\ntwo\n\nThree")).toEqual([p(text("One"), { t: "br" }, text("two")), p(text("Three"))]);
  });

  it("fenced code keeps its text, its language and its indentation", () => {
    expect(parseMarkdown("```ts\nconst a = 1;\n  b();\n```\nafter")).toEqual([
      { t: "code", lang: "ts", text: "const a = 1;\n  b();", open: false },
      p(text("after")),
    ]);
    expect(parseMarkdown("~~~~\n```\nnot closed by backticks\n~~~~")).toEqual([{ t: "code", lang: "", text: "```\nnot closed by backticks", open: false }]);
  });

  it("an unterminated fence runs to the end, marked open", () => {
    expect(parseMarkdown("Look:\n\n```sh\nnpm test\n**not bold**")).toEqual([
      p(text("Look:")),
      { t: "code", lang: "sh", text: "npm test\n**not bold**", open: true },
    ]);
  });

  it("headings are bold lines at any level", () => {
    expect(parseMarkdown("## Plan ##\n# One")).toEqual([
      { t: "heading", level: 2, c: [text("Plan")] },
      { t: "heading", level: 1, c: [text("One")] },
    ]);
    expect(parseMarkdown("#hashtag")).toEqual([p(text("#hashtag"))]);
  });

  it("block quotes parse their inside again", () => {
    expect(parseMarkdown("> **Note**\n> - one")).toEqual([
      { t: "quote", c: [p({ t: "strong", c: [text("Note")] }), { t: "list", ordered: false, start: 1, items: [[p(text("one"))]] }] },
    ]);
  });

  it("unordered and ordered lists, nested by indent, keep the first number", () => {
    const tree = parseMarkdown("3. three\n4. four\n   - sub *a*\n   - sub b\n5) five");
    expect(tree[0]).toEqual({
      t: "list",
      ordered: true,
      start: 3,
      items: [
        [p(text("three"))],
        [p(text("four")), { t: "list", ordered: false, start: 1, items: [[p(text("sub "), { t: "em", c: [text("a")] })], [p(text("sub b"))]] }],
      ],
    });
    // `5)` is another kind of ordered list.
    expect(tree[1]).toMatchObject({ t: "list", ordered: true, start: 5 });
  });

  it("a list item carries on over a lazy line and an indented paragraph after a blank line", () => {
    const tree = parseMarkdown("- first\nlazy\n\n  more of it\n- second");
    expect(tree).toHaveLength(1);
    expect(tree[0]).toEqual({
      t: "list",
      ordered: false,
      start: 1,
      items: [[p(text("first"), { t: "br" }, text("lazy")), p(text("more of it"))], [p(text("second"))]],
    });
  });

  it("an ordered list interrupts a paragraph only from 1", () => {
    expect(parseMarkdown("In\n2026. was a year")).toEqual([p(text("In"), { t: "br" }, text("2026. was a year"))]);
    expect(parseMarkdown("Steps:\n1. go")[1]).toMatchObject({ t: "list", ordered: true });
  });

  it("`---`, `***` and a bare `-` are not list items", () => {
    expect(parseMarkdown("---")).toEqual([p(text("---"))]);
    expect(parseMarkdown("***")).toEqual([p(text("***"))]);
  });

  it("tabs indent like four spaces", () => {
    expect(listDepth(parseMarkdown("- a\n\t- b"))).toBe(2);
  });
});

describe("inline", () => {
  it("bold, italic, both, and code", () => {
    expect(parseInline("**b** *i* __b__ _i_ ***bi*** `c`")).toEqual([
      { t: "strong", c: [text("b")] },
      text(" "),
      { t: "em", c: [text("i")] },
      text(" "),
      { t: "strong", c: [text("b")] },
      text(" "),
      { t: "em", c: [text("i")] },
      text(" "),
      { t: "em", c: [{ t: "strong", c: [text("bi")] }] },
      text(" "),
      { t: "code", v: "c" },
    ]);
  });

  it("italic around bold, and bold around code", () => {
    expect(parseInline("*a **b** c*")).toEqual([{ t: "em", c: [text("a "), { t: "strong", c: [text("b")] }, text(" c")] }]);
    expect(parseInline("**run `npm test`**")).toEqual([{ t: "strong", c: [text("run "), { t: "code", v: "npm test" }] }]);
  });

  it("underscores inside words and lone stars stay text", () => {
    expect(parseInline("snake_case_name and 2 * 3 * 4")).toEqual([text("snake_case_name and 2 * 3 * 4")]);
    expect(parseInline("** not bold**")).toEqual([text("** not bold**")]);
  });

  it("code spans take any run length and trim one space", () => {
    expect(parseInline("`` a ` b ``")).toEqual([{ t: "code", v: "a ` b" }]);
    expect(parseInline("`**x**`")).toEqual([{ t: "code", v: "**x**" }]);
    expect(parseInline("`open")).toEqual([text("`open")]);
  });

  it("backslash escapes punctuation only", () => {
    expect(parseInline("\\*not\\* a\\b")).toEqual([text("*not* a\\b")]);
  });

  it("links: http(s) only; anything else keeps just its label as text", () => {
    expect(parseInline("[docs](https://example.com/a?b=1 \"Title\")")).toEqual([{ t: "link", href: "https://example.com/a?b=1", c: [text("docs")] }]);
    expect(parseInline("[x](http://example.com)")).toEqual([{ t: "link", href: "http://example.com", c: [text("x")] }]);
    expect(parseInline("[click](javascript:alert(1))")).toEqual([text("click)")]);
    for (const bad of ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,x", "file:///c:/x", "vbscript:x", "//evil.example", "/relative", "mailto:a@b.c"]) {
      const out = parseInline(`[label](${bad})`);
      expect(out.some((n) => n.t === "link")).toBe(false);
      expect(inlineText(out)).toContain("label");
    }
  });

  it("a link's label never holds another link", () => {
    const out = parseInline("[see https://a.example](https://b.example)");
    expect(out).toEqual([{ t: "link", href: "https://b.example", c: [text("see https://a.example")] }]);
  });

  it("bare and angle-bracket urls are links, without the sentence's punctuation", () => {
    expect(parseInline("See https://example.com/x. And <https://example.org>!")).toEqual([
      text("See "),
      { t: "link", href: "https://example.com/x", c: [text("https://example.com/x")] },
      text(". And "),
      { t: "link", href: "https://example.org", c: [text("https://example.org")] },
      text("!"),
    ]);
    expect(parseInline("(https://en.example/wiki/A_(b))")).toEqual([text("("), { t: "link", href: "https://en.example/wiki/A_(b)", c: [text("https://en.example/wiki/A_(b)")] }, text(")")]);
  });

  it("raw HTML is text", () => {
    const html = '<script>alert("x")</script><img src=x onerror=alert(1)> &amp; <b>b</b>';
    expect(parseInline(html)).toEqual([text(html)]);
    expect(parseMarkdown(html)).toEqual([p(text(html))]);
  });
});

describe("limits and hostile input", () => {
  it("nothing outside the subset ever comes out", () => {
    const allowed = new Set(["b:p", "b:heading", "b:code", "b:list", "b:quote", "i:text", "i:br", "i:code", "i:strong", "i:em", "i:link"]);
    const nasty = [
      "<iframe src=x></iframe>\n\n<style>*{}</style>",
      "[a](javascript:x) ![img](https://x.example/a.png) <a href=x>y</a>",
      "| a | b |\n|---|---|\n| 1 | 2 |",
      "> > > > > > > > deep\n\n- - - - - - - - - - deep",
      "***bold italic*** ~~strike~~ ==mark== <u>u</u>",
    ].join("\n\n");
    for (const k of kinds(parseMarkdown(nasty))) expect(allowed.has(k)).toBe(true);
  });

  it("deeply nested lists stop at the list limit; the rest stays text", () => {
    const deep = Array.from({ length: 60 }, (_, i) => `${"  ".repeat(i)}- level ${i}`).join("\n");
    const tree = parseMarkdown(deep);
    expect(listDepth(tree)).toBe(LIMITS.maxListDepth);
    expect(JSON.stringify(tree)).toContain("level 59");
    const stacked = parseMarkdown("- ".repeat(5000) + "x");
    expect(listDepth(stacked)).toBeLessThanOrEqual(LIMITS.maxListDepth);
  });

  it("deep quotes stop at the quote limit", () => {
    const tree = parseMarkdown(">".repeat(500) + " x");
    let depth = 0;
    let at: Block | undefined = tree[0];
    while (at?.t === "quote") {
      depth++;
      at = at.c[0];
    }
    expect(depth).toBe(LIMITS.maxQuoteDepth);
  });

  it("nested emphasis stops at the inline limit", () => {
    const s = "*a _b *c _d *e* d_ c* b_ a*";
    const depthOf = (xs: readonly Inline[]): number => Math.max(0, ...xs.map((x) => (x.t === "em" || x.t === "strong" ? 1 + depthOf(x.c) : 0)));
    expect(depthOf(parseInline(s))).toBeLessThanOrEqual(LIMITS.maxInlineDepth);
  });

  it("huge and pathological input stays fast", () => {
    const cases = [
      "*".repeat(100_000),
      "*a ".repeat(30_000),
      "[".repeat(60_000) + "]",
      "[a](".repeat(30_000),
      "`".repeat(50_000) + "x",
      "` ".repeat(50_000),
      "_a ".repeat(30_000) + "b_",
      "<http".repeat(20_000),
      "https://x.example/" + "a".repeat(100_000),
      "> - ".repeat(20_000),
      ("word **bold** `code` [l](https://x.example) " + "x".repeat(40) + "\n").repeat(3000),
    ];
    for (const c of cases) {
      const t0 = performance.now();
      parseMarkdown(c);
      expect(performance.now() - t0).toBeLessThan(400);
    }
  });

  it("text past the character limit is kept as one plain paragraph", () => {
    const tree = parseMarkdown("a".repeat(LIMITS.maxChars) + "**tail**");
    expect(tree[tree.length - 1]).toEqual(p(text("**tail**")));
  });

  it("a url longer than the limit is not a link", () => {
    expect(safeHref("https://x.example/" + "a".repeat(LIMITS.maxUrl))).toBeNull();
    expect(safeHref("https://x.example/ok")).toBe("https://x.example/ok");
    expect(safeHref("https://exa mple.com")).toBeNull();
  });
});
