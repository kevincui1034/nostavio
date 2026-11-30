// The chat's Markdown subset (round 5, area G; `plans/nostavio-chat-permissions.md` §6): written
// here, no dependency. Text in, a plain tree out; markdown-view.tsx turns the tree into React
// elements (never HTML). Raw HTML in the text stays text. Pure; tested in markdown.test.ts.
//
// Grammar (lines; a tab at the start of a line counts as four spaces):
//   fence      up to 3 spaces, then ``` or ~~~ (3 or more) and an optional language word; ends at
//              a line of the same character at least as long, or at the end of the text (`open`)
//   heading    up to 3 spaces, 1 to 6 `#`, a space, the text (closing #s dropped): a bold line
//   quote      lines starting `>` (one optional space after it); the inside is parsed again
//   list       `-`, `*` or `+` then a space (unordered); 1 to 9 digits, `.` or `)`, then a space
//              (ordered, keeps its first number). An item goes on over lines indented to its
//              text, blank lines followed by such lines, and lazy paragraph lines; a deeper
//              marker inside an item is a nested list. An ordered list interrupts a paragraph
//              only when it starts at 1
//   paragraph  any other run of non-blank lines; each line break is kept
// Inline:
//   \x         a backslash before ASCII punctuation is that character
//   `code`     a run of N backticks to the next run of exactly N; one space each side trimmed
//   **b** __b__  bold; *i* _i_ italic; ***x*** both. `_` never opens or closes inside a word.
//              A closer must follow a non-space; an opener must precede one
//   [label](url)  a link when url is http(s) (an optional "title" after it is dropped); any
//              other url leaves the label as plain text
//   <https://…> and bare http(s)://… words are links (trailing .,;:!?'" and an unbalanced ) dropped)
//   everything else, `<b>` and `&amp;` included, is text
// Limits (LIMITS): 200,000 characters (the rest is one plain paragraph), quotes 4 deep, lists 6
// deep, bold and italic 3 deep, a link's url 2,048 characters. Past a limit the text stays text.
// Every inline search remembers where it failed, so hostile input stays linear.

export type Inline =
  | { t: "text"; v: string }
  | { t: "br" }
  | { t: "code"; v: string }
  | { t: "strong"; c: Inline[] }
  | { t: "em"; c: Inline[] }
  | { t: "link"; href: string; c: Inline[] };

export type Block =
  | { t: "p"; c: Inline[] }
  | { t: "heading"; level: number; c: Inline[] }
  | { t: "code"; lang: string; text: string; open: boolean }
  | { t: "list"; ordered: boolean; start: number; items: Block[][] }
  | { t: "quote"; c: Block[] };

export const LIMITS = {
  maxChars: 200_000,
  maxQuoteDepth: 4,
  maxListDepth: 6,
  maxInlineDepth: 3,
  maxUrl: 2048,
} as const;

/* ------------------------------------------------------------------ */
/* Blocks                                                             */
/* ------------------------------------------------------------------ */

type Depth = { quote: number; list: number };

const FENCE = /^ {0,3}(`{3,}|~{3,})(.*)$/;
const HEADING = /^ {0,3}(#{1,6})(?:[ \t]+(.*?))?(?:[ \t]+#+)?[ \t]*$/;
const QUOTE = /^ {0,3}>/;
const BULLET = /^( {0,3})([-*+])([ \t]+|$)/;
const ORDERED = /^( {0,3})(\d{1,9})([.)])([ \t]+|$)/;

const isBlank = (line: string) => line.trim() === "";

/** Leading tabs as four spaces each (only the indentation; the rest of the line is kept). */
function expandIndent(line: string): string {
  if (!line.startsWith("\t") && !line.startsWith(" \t") && !line.startsWith("  \t") && !line.startsWith("   \t")) return line;
  let i = 0;
  let col = 0;
  while (i < line.length && (line[i] === " " || line[i] === "\t")) {
    col = line[i] === "\t" ? col + 4 - (col % 4) : col + 1;
    i++;
  }
  return " ".repeat(col) + line.slice(i);
}

function indentOf(line: string): number {
  let n = 0;
  while (n < line.length && line[n] === " ") n++;
  return n;
}

type Marker = { indent: number; ordered: boolean; bullet: string; start: number; width: number; rest: string };

function markerOf(line: string): Marker | null {
  const b = BULLET.exec(line);
  if (b) {
    // `---` or `***` alone is not a list (and `- ` needs its space).
    const pad = b[3].length > 4 ? 1 : Math.max(1, b[3].length);
    return { indent: b[1].length, ordered: false, bullet: b[2], start: 1, width: b[1].length + 1 + pad, rest: line.slice(b[0].length) };
  }
  const o = ORDERED.exec(line);
  if (o) {
    const pad = o[4].length > 4 ? 1 : Math.max(1, o[4].length);
    return { indent: o[1].length, ordered: true, bullet: o[3], start: Number(o[2]), width: o[1].length + o[2].length + 1 + pad, rest: line.slice(o[0].length) };
  }
  return null;
}

function fenceOf(line: string): { ch: string; len: number; info: string } | null {
  const m = FENCE.exec(line);
  if (!m) return null;
  const ch = m[1][0];
  if (ch === "`" && m[2].includes("`")) return null;
  return { ch, len: m[1].length, info: m[2].trim() };
}

/** Whether `line` closes a fence opened with `len` × `ch`. */
export function closesFence(line: string, ch: string, len: number): boolean {
  const m = /^ {0,3}(`{3,}|~{3,})[ \t]*$/.exec(line);
  return !!m && m[1][0] === ch && m[1].length >= len;
}

/** A line that starts a block other than a paragraph (it ends a paragraph above it). */
function interrupts(line: string): boolean {
  if (fenceOf(line) || HEADING.test(line) || QUOTE.test(line)) return true;
  const m = markerOf(line);
  if (!m || m.rest.trim() === "") return false;
  return !m.ordered || m.start === 1;
}

/** Parse the whole text into blocks. */
export function parseMarkdown(text: string): Block[] {
  const capped = text.length > LIMITS.maxChars;
  const body = capped ? text.slice(0, LIMITS.maxChars) : text;
  const blocks = parseLines(body.replace(/\r\n?/g, "\n").split("\n"), { quote: 0, list: 0 });
  if (capped) blocks.push({ t: "p", c: [{ t: "text", v: text.slice(LIMITS.maxChars) }] });
  return blocks;
}

function parseLines(raw: readonly string[], depth: Depth): Block[] {
  const lines = raw.map(expandIndent);
  const out: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (isBlank(line)) {
      i++;
      continue;
    }

    const fence = fenceOf(line);
    if (fence) {
      const indent = indentOf(line);
      const body: string[] = [];
      let j = i + 1;
      let closed = false;
      for (; j < lines.length; j++) {
        if (closesFence(lines[j], fence.ch, fence.len)) {
          closed = true;
          break;
        }
        const l = lines[j];
        body.push(l.slice(Math.min(indent, indentOf(l))));
      }
      out.push({ t: "code", lang: fence.info.split(/\s+/)[0] ?? "", text: body.join("\n"), open: !closed });
      i = closed ? j + 1 : j;
      continue;
    }

    const heading = HEADING.exec(line);
    if (heading) {
      out.push({ t: "heading", level: heading[1].length, c: parseInline(heading[2] ?? "") });
      i++;
      continue;
    }

    if (QUOTE.test(line)) {
      const inner: string[] = [];
      while (i < lines.length && QUOTE.test(lines[i])) {
        inner.push(lines[i].replace(/^ {0,3}> ?/, ""));
        i++;
      }
      if (depth.quote >= LIMITS.maxQuoteDepth) out.push(paragraphOf(inner));
      else out.push({ t: "quote", c: parseLines(inner, { ...depth, quote: depth.quote + 1 }) });
      continue;
    }

    const marker = markerOf(line);
    if (marker) {
      i = parseList(lines, i, marker, depth, out);
      continue;
    }

    const para: string[] = [];
    while (i < lines.length && !isBlank(lines[i]) && (para.length === 0 || !interrupts(lines[i]))) {
      para.push(lines[i]);
      i++;
    }
    out.push(paragraphOf(para));
  }
  return out;
}

function paragraphOf(lines: readonly string[]): Block {
  return { t: "p", c: parseInline(lines.map((l) => l.trim()).join("\n")) };
}

/** A list from line `i`; pushes it to `out` and returns the line after it. */
function parseList(lines: readonly string[], i: number, first: Marker, depth: Depth, out: Block[]): number {
  const items: Block[][] = [];
  const sameKind = (m: Marker) => m.ordered === first.ordered && (m.ordered ? m.bullet === first.bullet : true);
  let marker: Marker | null = first;
  while (marker) {
    const width = marker.width;
    const body: string[] = [marker.rest];
    let j = i + 1;
    let lastBlank = false;
    let next: Marker | null = null;
    for (; j < lines.length; j++) {
      const l = lines[j];
      if (isBlank(l)) {
        // A blank line stays in the item only when the item goes on after it.
        let k = j + 1;
        while (k < lines.length && isBlank(lines[k])) k++;
        if (k < lines.length && indentOf(lines[k]) >= width) {
          for (; j < k; j++) body.push("");
          j--;
          lastBlank = true;
          continue;
        }
        const m = k < lines.length ? markerOf(lines[k]) : null;
        if (m && m.indent < width && sameKind(m)) {
          j = k;
          next = m;
        }
        break;
      }
      if (indentOf(l) >= width) {
        body.push(l.slice(width));
        lastBlank = false;
        continue;
      }
      const m = markerOf(l);
      if (m) {
        if (m.indent < width && sameKind(m)) next = m;
        break;
      }
      // A lazy paragraph line (no indent) right after text carries on the item's paragraph.
      if (!lastBlank && !interrupts(l)) {
        body.push(l.trim());
        continue;
      }
      break;
    }
    items.push(depth.list + 1 >= LIMITS.maxListDepth ? [paragraphOf(body.filter((b) => !isBlank(b)))] : parseLines(body, { ...depth, list: depth.list + 1 }));
    i = j;
    marker = next;
  }
  out.push({ t: "list", ordered: first.ordered, start: first.start, items });
  return i;
}

/* ------------------------------------------------------------------ */
/* Inline                                                             */
/* ------------------------------------------------------------------ */

const PUNCT = new Set("!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~".split(""));
const isSpace = (c: string | undefined) => c === undefined || c === " " || c === "\t" || c === "\n";
const isWordChar = (c: string | undefined) => c !== undefined && /[\p{L}\p{N}]/u.test(c);

/** An http(s) url, or null. */
export function safeHref(raw: string): string | null {
  const s = raw.trim();
  if (s.length === 0 || s.length > LIMITS.maxUrl) return null;
  if (!/^https?:\/\/[^\s<>"`]+$/i.test(s)) return null;
  try {
    const u = new URL(s);
    return u.protocol === "http:" || u.protocol === "https:" ? s : null;
  } catch {
    return null;
  }
}

type Ctx = {
  s: string;
  depth: number;
  links: boolean;
  /** Per searched-for string: searching at or after this index is known to fail. */
  failed: Map<string, number>;
  /** Per character: the last plain search, so a run of openers never rescans the text. */
  seen?: Map<string, { from: number; at: number }>;
};

/** `s.indexOf(ch, from)`, remembering the last answer (the next search from inside it is free). */
function find(ctx: Ctx, ch: string, from: number): number {
  const seen = (ctx.seen ??= new Map());
  const last = seen.get(ch);
  if (last && from >= last.from && (last.at < 0 || from <= last.at)) return last.at;
  const at = ctx.s.indexOf(ch, from);
  seen.set(ch, { from, at });
  return at;
}

/** Inline elements of one paragraph's text (`\n` is a kept line break). */
export function parseInline(s: string, depth = 0, links = true): Inline[] {
  return inline({ s, depth, links, failed: new Map() }, 0, s.length);
}

function inline(ctx: Ctx, from: number, to: number): Inline[] {
  const { s } = ctx;
  const out: Inline[] = [];
  let textStart = from;
  const flush = (end: number) => {
    if (end > textStart) {
      const prev = out[out.length - 1];
      if (prev?.t === "text") prev.v += s.slice(textStart, end);
      else out.push({ t: "text", v: s.slice(textStart, end) });
    }
  };
  const text = (v: string) => {
    const prev = out[out.length - 1];
    if (prev?.t === "text") prev.v += v;
    else out.push({ t: "text", v });
  };

  let i = from;
  while (i < to) {
    const c = s[i];
    if (c === "\\" && i + 1 < to && PUNCT.has(s[i + 1])) {
      flush(i);
      text(s[i + 1]);
      i += 2;
      textStart = i;
      continue;
    }
    if (c === "\n") {
      flush(i);
      out.push({ t: "br" });
      i++;
      textStart = i;
      continue;
    }
    if (c === "`") {
      let r = 1;
      while (i + r < to && s[i + r] === "`") r++;
      const close = findCodeClose(ctx, i + r, to, r);
      if (close < 0) {
        i += r;
        continue;
      }
      flush(i);
      let v = s.slice(i + r, close).replace(/\n/g, " ");
      if (v.length > 2 && v.startsWith(" ") && v.endsWith(" ") && v.trim() !== "") v = v.slice(1, -1);
      out.push({ t: "code", v });
      i = close + r;
      textStart = i;
      continue;
    }
    if ((c === "*" || c === "_") && ctx.depth < LIMITS.maxInlineDepth) {
      let r = 1;
      while (i + r < to && s[i + r] === c) r++;
      const opens = !isSpace(s[i + r]) && (c === "*" || !isWordChar(s[i - 1]));
      if (opens) {
        const n = Math.min(r, 3);
        const delim = c.repeat(n);
        const close = findEmphClose(ctx, i + n, to, delim);
        if (close >= 0) {
          flush(i);
          const inner = { ...ctx, depth: ctx.depth + 1, failed: new Map<string, number>() };
          const kids = inline(inner, i + n, close);
          out.push(n === 1 ? { t: "em", c: kids } : n === 2 ? { t: "strong", c: kids } : { t: "em", c: [{ t: "strong", c: kids }] });
          i = close + n;
          textStart = i;
          continue;
        }
      }
      i += r;
      continue;
    }
    if (c === "[" && ctx.links) {
      const link = tryLink(ctx, i, to);
      if (link) {
        flush(i);
        if (link.href) out.push({ t: "link", href: link.href, c: link.label });
        else for (const k of link.label) out.push(k);
        i = link.end;
        textStart = i;
        continue;
      }
      i++;
      continue;
    }
    if (c === "<" && ctx.links && s.startsWith("http", i + 1)) {
      const end = find(ctx, ">", i + 1);
      if (end > 0 && end < to) {
        const href = safeHref(s.slice(i + 1, end));
        if (href) {
          flush(i);
          out.push({ t: "link", href, c: [{ t: "text", v: href }] });
          i = end + 1;
          textStart = i;
          continue;
        }
      }
      i++;
      continue;
    }
    if (c === "h" && ctx.links && (s.startsWith("https://", i) || s.startsWith("http://", i)) && !isWordChar(s[i - 1])) {
      let end = i;
      while (end < to && !isSpace(s[end]) && s[end] !== "<" && s[end] !== ">" && s[end] !== "`") end++;
      end = trimUrlEnd(s, i, end);
      const href = safeHref(s.slice(i, end));
      if (href) {
        flush(i);
        out.push({ t: "link", href, c: [{ t: "text", v: href }] });
        i = end;
        textStart = i;
        continue;
      }
    }
    i++;
  }
  flush(to);
  return out;
}

/** Trailing punctuation that ends a sentence, not the url; a `)` only when unbalanced. */
function trimUrlEnd(s: string, start: number, end: number): number {
  while (end > start) {
    const c = s[end - 1];
    if (".,;:!?'\"*_".includes(c)) {
      end--;
      continue;
    }
    if (c === ")") {
      const part = s.slice(start, end);
      const open = part.split("(").length - 1;
      const shut = part.split(")").length - 1;
      if (shut > open) {
        end--;
        continue;
      }
    }
    break;
  }
  return end;
}

/** The next run of exactly `r` backticks in [from, to), or -1. */
function findCodeClose(ctx: Ctx, from: number, to: number, r: number): number {
  const key = `\`${r}`;
  const failedAt = ctx.failed.get(key);
  if (failedAt !== undefined && from >= failedAt) return -1;
  const run = "`".repeat(r);
  let at = from;
  for (;;) {
    const k = ctx.s.indexOf(run, at);
    if (k < 0 || k + r > to) break;
    let end = k + r;
    while (end < to && ctx.s[end] === "`") end++;
    if (end - k === r) return k;
    at = end;
  }
  ctx.failed.set(key, from);
  return -1;
}

/** A closing `delim` in [from, to): after a non-space, not inside a longer run, and for `_` not before a word character. */
function findEmphClose(ctx: Ctx, from: number, to: number, delim: string): number {
  const { s } = ctx;
  const failedAt = ctx.failed.get(delim);
  if (failedAt !== undefined && from >= failedAt) return -1;
  const ch = delim[0];
  let at = from;
  while (at < to) {
    const k = s.indexOf(delim, at);
    if (k < 0 || k + delim.length > to) break;
    // The whole run of this character around k.
    let start = k;
    while (start > from && s[start - 1] === ch) start--;
    let end = k + delim.length;
    while (end < to && s[end] === ch) end++;
    const run = end - start;
    // Skip code spans: a backtick between here and k means a span might hold it; keep it simple
    // and let the closer stand (code inside emphasis still parses as code).
    const ok =
      start > from &&
      !isSpace(s[start - 1]) &&
      (delim.length === 1 ? run === 1 : run >= delim.length) &&
      (ch === "*" || !isWordChar(s[end]));
    if (ok) return delim.length === 1 ? start : end - delim.length;
    at = end;
  }
  ctx.failed.set(delim, from);
  return -1;
}

/** `[label](url)` at `i`; the label as inlines, the href when it is http(s). */
function tryLink(ctx: Ctx, i: number, to: number): { label: Inline[]; href: string | null; end: number } | null {
  const { s } = ctx;
  const failedAt = ctx.failed.get("]");
  if (failedAt !== undefined && i + 1 >= failedAt) return null;
  const close = find(ctx, "]", i + 1);
  if (close < 0 || close >= to) {
    ctx.failed.set("]", i + 1);
    return null;
  }
  if (s[close + 1] !== "(") return null;
  const paren = find(ctx, ")", close + 2);
  if (paren < 0 || paren >= to) return null;
  const inside = s.slice(close + 2, paren).trim();
  if (inside.includes("\n")) return null;
  const url = inside.split(/\s+/)[0] ?? "";
  const labelText = s.slice(i + 1, close);
  const label = inline({ s: labelText, depth: ctx.depth + 1, links: false, failed: new Map() }, 0, labelText.length);
  return { label, href: safeHref(url), end: paren + 1 };
}

/* ------------------------------------------------------------------ */
/* Links whose words name another site (security round, H9h)          */
/* ------------------------------------------------------------------ */

/** A scheme at the start: the words are written as an address. */
const SCHEME = /^[a-z][a-z0-9+.-]*:\/\//i;
/** Format characters and controls, dropped before the words are read as an address. */
const INVISIBLE = /[\p{Cf}\p{Cc}]/gu;
/** A last label that names a site: two or more letters, or an IDN label (`xn--…`). */
const TLD = /^(?:[\p{L}\p{M}]{2,}|xn--[a-z0-9-]+)$/iu;
/** File names an agent links often (`README.md`, `Node.js`): words with one dot and these are not read as a site. */
const FILE_ENDINGS = new Set(["md", "mdx", "txt", "ts", "tsx", "js", "jsx", "mjs", "cjs", "json", "py", "rs", "go", "rb", "java", "kt", "swift", "c", "h", "cpp", "hpp", "cs", "css", "scss", "html", "htm", "xml", "yml", "yaml", "toml", "lock", "sh", "ps1", "bat", "sql", "csv", "pdf", "png", "jpg", "svg", "log", "env", "ini", "cfg", "zip"]);

/** The words, when they read as a site's address (`https://bank.example`, `bank.example/login`, `www.bank.example`); else null. */
function addressWords(text: string): { scheme: boolean; text: string } | null {
  const t = text.replace(INVISIBLE, "").trim();
  if (!t || /\s/.test(t)) return null;
  if (SCHEME.test(t)) return { scheme: true, text: t };
  // The host part: before any path, query or fragment; without a user and a port.
  const hostPart = t.split(/[/?#]/)[0] ?? "";
  const host = hostPart.replace(/^[^@]*@/, "").replace(/:\d{1,5}$/, "").replace(/\.$/, "");
  const labels = host.split(".");
  if (labels.length < 2 || labels.some((l) => l === "" || /[:@\\]/.test(l))) return null;
  const tld = labels[labels.length - 1];
  if (!TLD.test(tld)) return null;
  const bare = labels.length === 2 && hostPart === host && hostPart === t && !/^www$/i.test(labels[0]);
  if (bare && FILE_ENDINGS.has(tld.toLowerCase())) return null;
  return { scheme: false, text: t };
}

/** A site as two addresses are compared: the host (lower case, no `www.`, no trailing dot) and a port other than the scheme's own. */
function siteKey(u: URL): string {
  const name = u.hostname.toLowerCase().replace(/\.$/, "").replace(/^www\./, "");
  return u.port ? `${name}:${u.port}` : name;
}

/**
 * A link whose words read as a site's address but whose destination is another site (H9h): the
 * chat shows the real destination and opens it only when asked. Case, a `www.`, a trailing slash
 * or dot and the scheme's own port make no difference; another port, another host, or a
 * look-alike (an IDN or punycode host differs from its plain-letter twin) does. Words that do not
 * read as an address (`the docs`, `README.md`) never ask.
 */
export function linkMisleads(text: string, href: string): boolean {
  const words = addressWords(text);
  if (!words) return false;
  let dest: URL;
  try {
    dest = new URL(href);
  } catch {
    return true;
  }
  try {
    const said = new URL(words.scheme ? words.text : `${dest.protocol}//${words.text}`);
    return siteKey(said) !== siteKey(dest);
  } catch {
    // Written as an address that cannot be read as one: never taken at its word.
    return true;
  }
}

/** The destination as it will be reached: the parsed address (a look-alike host in its `xn--`
 *  form, anything invisible percent-encoded), shown before such a link opens. */
export function realDestination(href: string): string {
  try {
    return new URL(href).href;
  } catch {
    return href;
  }
}

/* ------------------------------------------------------------------ */
/* Plain text (copy, accessible names)                                */
/* ------------------------------------------------------------------ */

export function inlineText(nodes: readonly Inline[]): string {
  let out = "";
  for (const n of nodes) {
    if (n.t === "text" || n.t === "code") out += n.v;
    else if (n.t === "br") out += "\n";
    else out += inlineText(n.c);
  }
  return out;
}
