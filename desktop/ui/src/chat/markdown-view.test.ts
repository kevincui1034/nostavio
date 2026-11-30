import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { parseMarkdown } from "./markdown";
import { Blocks } from "./markdown-view";

/** The element types the renderer may make. */
const ALLOWED = new Set(["p", "strong", "em", "code", "pre", "ul", "ol", "li", "a", "blockquote", "br", "div", "span", "button", "svg", "path", "rect"]);

const render = (text: string) => renderToStaticMarkup(createElement(Blocks, { blocks: parseMarkdown(text) }));
const tags = (html: string) => [...html.matchAll(/<([a-zA-Z][a-zA-Z0-9]*)/g)].map((m) => m[1].toLowerCase());

const HOSTILE = [
  '<script>alert(1)</script><img src=x onerror="alert(1)"><iframe src="https://evil.example"></iframe>',
  "<style>body{display:none}</style><svg onload=alert(1)><math><mtext><table><mglyph><style><img src=x onerror=alert(1)>",
  "[x](javascript:alert(document.cookie)) [y](data:text/html;base64,PHNjcmlwdD4=) [z](  JAVASCRIPT:alert(1))",
  "<a href=\"javascript:alert(1)\">a</a> <https://ok.example> <javascript:alert(1)>",
  "```html\n<script>alert(1)</script>\n```",
  "> <b onmouseover=alert(1)>quote</b>\n\n- <i>item</i>\n  1. **<u>deep</u>**",
  "&lt;script&gt; &#x3C;script&#x3E; \u0000 ‮",
];

describe("the renderer", () => {
  it("makes only allowed element types, whatever the text", () => {
    for (const text of HOSTILE) for (const t of tags(render(text))) expect(ALLOWED.has(t)).toBe(true);
  });

  it("shows raw HTML as text", () => {
    const html = render("<script>alert(1)</script>");
    expect(html).toMatch(/^<p[^>]*>&lt;script&gt;alert\(1\)&lt;\/script&gt;<\/p>$/);
    expect(html).not.toContain("<script");
  });

  it("links only to http(s)", () => {
    const html = render(HOSTILE[2] + " [ok](https://example.com/a)");
    const hrefs = [...html.matchAll(/href="([^"]*)"/g)].map((m) => m[1]);
    expect(hrefs).toEqual(["https://example.com/a"]);
    expect(html.toLowerCase()).not.toContain("javascript:");
  });

  it("renders every construct", () => {
    const html = render("## Head\n\n**b** *i* `c` [l](https://x.example)\n\n> q\n\n- u\n\n3. o\n\n```ts\nx\n```");
    expect(tags(html)).toEqual(expect.arrayContaining(["p", "strong", "em", "code", "a", "blockquote", "ul", "li", "ol", "pre", "button"]));
    expect(html).toContain('start="3"');
  });
});
