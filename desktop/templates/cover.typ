// ----------------------------------------------------------------------------
// TEMPLATE: cover (Typst)                                       Nostavio desktop
//
// A plain block letter to sit beside the jake resume: left-aligned, single-
// spaced letterhead stack (name at body size, links plain), ~1in margins, no
// page number, body at 1.4 line spacing with 5pt between paragraphs, single-
// spaced close. Same fonts and units as jake.typ; spacing measured against the
// LaTeX version (templates/cover.tex).
//
// Layout only. The content arrives as data in `sys.inputs.letter`:
//   letter.name, letter.date, letter.company, letter.role     strings
//   letter.contact      array of (text, kind: "text" | "email" | "link", url)
//   letter.salutation   string, e.g. "Dear Hiring Team,"
//   letter.paragraphs   array of paragraphs; a paragraph is an array of runs
//                       (text: string, bold: bool)
//   letter.closing      string, e.g. "Best regards,"
// Strings are printed as text, so markup characters in them stay literal.
// ----------------------------------------------------------------------------

#let tp = 1in / 72.27
#let size = 10.95 * tp
#let single = 13.6 * tp          // \baselineskip at 11pt
#let spaced = 1.4 * single       // \begin{spacing}{1.4}

#let empty = (
  name: "", contact: (), date: "", company: "", role: "",
  salutation: "Dear Hiring Team,", paragraphs: (), closing: "Best regards,",
)
#let letter = sys.inputs.at("letter", default: empty)

#set document(title: letter.name)
#set page(
  paper: "us-letter",
  margin: (top: 0.9in, bottom: 0.6in, left: 1in, right: 1in),
)
#set text(
  font: "Latin Modern Roman",
  size: size,
  lang: "en",
  hyphenate: false,
  top-edge: 0.75em,
  bottom-edge: -0.25em,
)
#set par(justify: false, leading: single - size, spacing: 0pt)
#set block(spacing: 0pt)

#let runs(rs) = for r in rs {
  if r.bold { strong(r.text) } else { r.text }
}

#let item(c) = if c.kind == "text" { c.text } else { link(c.url, c.text) }

// Gap between two single-spaced lines, as extra space beyond the baselineskip.
#let skip(extra) = v(single - size + extra)

#let stack-lines(lines) = for (i, l) in lines.enumerate() {
  if i > 0 { skip(0pt) }
  block(l)
}

// The first baseline sits the topskip (11pt) below the top margin, as in TeX.
#v(11 * tp - 0.75 * size)

#let head = ()
#if letter.name != "" { head.push(letter.name) }
#for c in letter.contact { head.push(item(c)) }

#if head.len() > 0 {
  stack-lines(head)
  skip(9 * tp)
}

#let recipient = ()
#if letter.date != "" { recipient.push(letter.date) }
#if letter.company != "" { recipient.push(letter.company) }
#for (i, r) in recipient.enumerate() {
  if i > 0 { skip(9 * tp) }
  block(r)
}
#if recipient.len() > 0 { skip(9 * tp) }

// Inside LaTeX's `spacing` environment every paragraph, the first included, gets
// the 5pt parskip on top of the stretched baselineskip. The close follows a 6pt
// vspace and one stretched baselineskip from `singlespace`. Body text is
// justified and hyphenated, as LaTeX sets it.
#block(letter.salutation)
#v(spaced + 6 * tp + 5 * tp - size)

#{
  set par(leading: spaced - size, justify: true)
  set text(hyphenate: true)
  for (i, p) in letter.paragraphs.enumerate() {
    if i > 0 { v(spaced + 5 * tp - size) }
    block(runs(p))
  }
}

#v(spaced + 6 * tp + 5 * tp - size)
#stack-lines(
  if letter.name != "" { (letter.closing, letter.name) } else { (letter.closing,) },
)
