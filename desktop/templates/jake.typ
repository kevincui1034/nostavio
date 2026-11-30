// ----------------------------------------------------------------------------
// TEMPLATE: jake (Typst)                                        Nostavio desktop
//
// A Typst reproduction of Jake Gutierrez's resume template
// (https://github.com/jakegut/resume), itself based off
// https://github.com/sb2nov/resume (sb2nov). Both are released under the MIT
// License; credit to Jake Gutierrez and sb2nov for the layout.
//
// Layout only. The content arrives as data in `sys.inputs.doc`, never as markup:
//   doc.name                         string
//   doc.contact                      array of lines; a line is an array of
//                                    (text, kind: "text" | "email" | "link", url)
//   doc.education                    array of (school, degree, dates, location,
//                                    coursework: string, may be empty)
//   doc.experience, doc.projects     array of (heading, sub, dates, location,
//                                    link: none | (text, kind, url),
//                                    bullets: array of runs)
//   doc.skills                       array of (category, items: string)
//   a run is (text: string, bold: bool); whitespace is already single spaces
// Strings are printed as text, so markup characters in them stay literal.
//
// `sys.inputs.options` carries per-template choices (`full_line_bullets: bool`, the user's
// choice for a rebuilt layout). Jake's layout has one bullet style and ignores it.
//
// Fidelity notes. Lengths are TeX points (`tp`, 1/72.27 in) and font sizes are
// the article class's 11pt sizes. The fonts are Latin Modern at the optical
// sizes pdflatex picks: cmr9/cmbx9 for bullets, cmr10/cmbx10/cmti10, cmbx12
// for the name, cmcsc10 for section titles. Paragraphs are broken the way TeX
// breaks Jake's \raggedright text (see `tex-par`), and every vertical gap is a
// baseline-to-baseline distance measured from the LaTeX original.
// ----------------------------------------------------------------------------

#let tp = 1in / 72.27

// The article class at 11pt: (size, baselineskip).
#let normalsize = (10.95 * tp, 13.6 * tp)
#let small = (10 * tp, 12 * tp)
#let footnotesize = (9 * tp, 11 * tp)
#let large = (12 * tp, 14 * tp)
#let huge = (24.88 * tp, 30 * tp)

#let roman = "Latin Modern Roman"
#let roman9 = "Latin Modern Roman 9"
#let roman12 = "Latin Modern Roman 12"
#let caps = "Latin Modern Roman Caps"

#let textwidth = 556.47879 * tp
#let indent = 0.15in              // the entry list's leftmargin
#let rowwidth = 0.97 * textwidth  // tabular* width of the heading rows
#let itemindent = 24.09003 * tp   // \leftmarginii
#let labelsep = 5.475 * tp
#let rule = 0.4 * tp              // \titlerule and \underline thickness

// Baseline-to-baseline distances (tp), measured from pdflatex output.
#let sp = (
  name-contact: 14,         // name to the first contact line
  contact-contact: 14,      // between contact lines
  head-title: 27.88,        // last contact line to the first section title
  above-title: 25.98,       // last line of a section to the next section title
  title-rule: 4.2,          // section title baseline to the top of its rule
  rule-row: 11.35,          // bottom of the rule to a first subheading row
  rule-project: 14.15,      // bottom of the rule to a first project heading
  rule-skills: 10.85,       // bottom of the rule to the first skills line
  row-row: 13.6,            // subheading row 1 to row 2
  row-item: 13.3,           // subheading row 2 to the first bullet
  item-item: 15,            // last line of a bullet to the next bullet
  item-row: 20.1,           // last bullet of an entry to the next subheading
  project-item: 14.55,      // project heading to its first bullet
  item-project: 22.5,       // last bullet of a project to the next project heading
  skill-skill: 12,          // between skills lines
)

#let empty = (name: "", contact: (), education: (), experience: (), projects: (), skills: ())
#let doc = sys.inputs.at("doc", default: empty)

#set document(title: doc.name)
#set page(
  paper: "us-letter",
  margin: (left: 0.35in, right: 0.45in, top: 0.5in, bottom: 0.5in),
)
// Every line box is exactly 1em tall, 0.75em above the baseline, so the gap
// between two lines is easy to set from a baseline-to-baseline distance.
#set text(
  font: roman,
  size: normalsize.at(0),
  lang: "en",
  hyphenate: false,
  top-edge: 0.75em,
  bottom-edge: -0.25em,
)
#set par(justify: false, spacing: 0pt)
#set block(spacing: 0pt)

// v() between two lines of sizes `above` and `below` so their baselines end up
// `dist` TeX points apart.
#let gap(above, below, dist) = v(dist * tp - 0.25 * above.at(0) - 0.75 * below.at(0))

// ---------------------------------------------------------------- TeX lines
// Interword glue of the TFM fonts pdflatex uses, in TeX points:
// (space, stretch, shrink, extra space), fontdimens 2, 3, 4 and 7.
#let glue-params = (
  "9": (regular: (3.08331, 1.54166, 1.02777, 1.02777), bold: (3.54996, 1.77498, 1.18332, 1.18332)),
  "10": (regular: (3.33333, 1.66666, 1.11111, 1.11111), bold: (3.83331, 1.91666, 1.27777, 1.27777)),
)

// TeX's \sfcode table under \nonfrenchspacing.
#let sfcode(c) = {
  if c == "." or c == "?" or c == "!" { 3000 }
  else if c == ":" { 2000 }
  else if c == ";" { 1500 }
  else if c == "," { 1250 }
  else if c == ")" or c == "'" or c == "]" { 0 }
  else if c.match(regex("^\p{Lu}$")) != none { 999 }
  else { 1000 }
}

// The space factor after a word.
#let space-factor(text) = {
  let f = 1000
  for c in text.clusters() {
    let s = sfcode(c)
    if s == 0 { continue }
    f = if s > 1000 and f < 1000 { 1000 } else { s }
  }
  f
}

// TeX's badness of stretching or shrinking `t` with `s` available.
#let badness(t, s) = {
  if t <= 0 { return 0 }
  if s <= 0 { return 10000 }
  let r = calc.floor(t * 297 / s)
  if r > 1290 { 10000 } else { calc.floor((r * r * r + 131072) / 262144) }
}

#let word-content(word) = for seg in word {
  if seg.bold { strong(seg.text) } else { seg.text }
}

// Split runs into words (segments between spaces) and the boldness of each space.
#let split-words(rs) = {
  let words = ()
  let spaces = ()
  let cur = ()
  for r in rs {
    for (k, part) in r.text.split(" ").enumerate() {
      if k > 0 and cur.len() > 0 {
        words.push(cur)
        spaces.push(r.bold)
        cur = ()
      }
      if part != "" { cur.push((text: part, bold: r.bold)) }
    }
  }
  if cur.len() > 0 { words.push(cur) }
  (words, spaces)
}

// A paragraph broken the way TeX breaks \raggedright text: the right margin
// stretches without limit (`\rightskip 0pt plus 1fil`), interword glue may
// shrink, and Knuth-Plass picks the breaks with \linepenalty 10, ties going to
// the later break. So a line takes one more word whenever shrinking its spaces
// costs no badness, as TeX does. Typst's own ragged lines never shrink.
// `key` selects the glue table ("9" or "10").
#let tex-par(rs, key, first: none) = layout(size => {
  let (words, spaces) = split-words(rs)
  let n = words.len()
  if n == 0 { return }
  let width = size.width / tp
  let widths = words.map(w => measure(word-content(w)).width / tp)
  // glues.at(i): the space after word i.
  let glues = range(n - 1).map(i => {
    let (w, st, sh, ex) = glue-params.at(key).at(if spaces.at(i) { "bold" } else { "regular" })
    let f = space-factor(words.at(i).map(s => s.text).join())
    let width = if f >= 2000 { w + ex } else { w }
    (w: width, sh: sh * 1000 / f)
  })
  // best.at(j): least demerits for lines covering words 0..j.
  let best = (0,) + (none,) * n
  let prev = (0,) * (n + 1)
  let ratio = (0,) * (n + 1)
  for j in range(1, n + 1) {
    let nat = 0
    let shrink = 0
    let i = j - 1
    while i >= 0 {
      nat += widths.at(i)
      if i < j - 1 {
        nat += glues.at(i).w
        shrink += glues.at(i).sh
      }
      let t = nat - width
      let b = if t <= 0 { 0 } else if t <= shrink { badness(t, shrink) } else { none }
      if b == none and i < j - 1 { break }
      if b == none or b > 100 { b = 10000 }
      if best.at(i) != none {
        let d = best.at(i) + calc.pow(10 + b, 2)
        if best.at(j) == none or d < best.at(j) {
          best.at(j) = d
          prev.at(j) = i
          ratio.at(j) = if t > 0 and shrink > 0 { calc.min(t / shrink, 1) } else { 0 }
        }
      }
      i -= 1
    }
  }
  let lines = ()
  let j = n
  while j > 0 {
    let i = prev.at(j)
    lines.insert(0, (i, j, ratio.at(j)))
    j = i
  }
  for (k, (i, j, r)) in lines.enumerate() {
    if k > 0 { linebreak() }
    box({
      if k == 0 and first != none { first }
      for w in range(i, j) {
        word-content(words.at(w))
        if w < j - 1 {
          let g = glues.at(w)
          text(spacing: (g.w - r * g.sh) * tp, " ")
        }
      }
    })
  }
})

// ---------------------------------------------------------------- pieces
// \underline: a rule `rule` thick whose top sits 3 rule widths below the
// text's depth, as TeX places it.
#let tex-underline(body) = context {
  let depth = measure(text(top-edge: "baseline", bottom-edge: "bounds", body)).height
  underline(offset: depth + 3.5 * rule, stroke: rule, evade: false, body)
}

#let contact-item(item) = {
  if item.kind == "text" { item.text } else { link(item.url, tex-underline(item.text)) }
}

// The `$|$` separator.
#let bar = [ #text(style: "normal", "|") ]

// \textit ends with the italic correction of its last letter (cmti10 at 10pt,
// TeX points), which moves right-aligned italic text left by that much.
#let italic-correction = (
  "0": 1.35556, "1": 1.35556, "2": 1.35556, "3": 1.35556, "4": 1.35556,
  "5": 1.35556, "6": 1.35556, "7": 1.35556, "8": 1.35556, "9": 1.35556,
  B: 1.0257, C: 1.45276, D: 0.94026, E: 1.20277, F: 1.33054, G: 0.87221,
  H: 1.63889, I: 1.58055, J: 1.40279, K: 1.45276, M: 1.63889, N: 1.63889,
  O: 0.94026, P: 1.0257, Q: 0.94026, R: 0.38681, S: 1.19722, T: 1.33054,
  U: 1.63889, V: 1.8361, W: 1.8361, X: 1.58055, Y: 1.93832, Z: 1.45276,
  a: 0.76714, b: 0.63123, c: 0.56528, d: 1.03334, e: 0.75139, f: 2.11945,
  g: 0.88472, h: 0.76714, i: 1.01895, j: 1.44673, k: 1.07637, l: 1.03334,
  m: 0.76714, n: 0.76714, o: 0.63123, p: 0.63123, q: 0.88472, r: 1.07637,
  s: 0.82082, t: 0.94861, u: 0.76714, v: 1.07637, w: 1.07637, x: 1.20416,
  y: 0.88472, z: 1.22917, ")": 0.36943, "?": 1.22499, "!": 1.24168,
)

#let emph-end(body) = {
  let last = body.clusters().at(-1, default: "")
  emph(body)
  h(italic-correction.at(last, default: 0) * tp)
}

#let row(left, right) = grid(columns: (1fr, auto), left, right)

#let at-size(spec, font: roman, body) = {
  set text(size: spec.at(0), font: font)
  body
}

// \labelitemii is a \tiny cmsy bullet \vcentered on the math axis of the size
// current at \item: normal size for an entry's first bullet, footnote size
// after (\resumeItem switches to \footnotesize and it sticks). Placed by its
// ink centre, labelsep to the left of the text.
#let bullet(first) = box(width: 0pt, place(center + horizon,
  dx: -7.47 * tp,
  dy: -(if first { 2.55 } else { 1.94 }) * tp,
  text(size: 9.64 * tp, font: roman, top-edge: "bounds", bottom-edge: "bounds", "•"),
))

#let bullets(items, above) = {
  for (i, b) in items.enumerate() {
    if i == 0 { gap(above, footnotesize, if above == normalsize { sp.project-item } else { sp.row-item }) }
    else { gap(footnotesize, footnotesize, sp.item-item) }
    pad(left: indent + itemindent, at-size(footnotesize, font: roman9, {
      set par(leading: footnotesize.at(1) - footnotesize.at(0))
      tex-par(b, "9", first: bullet(i == 0))
    }))
  }
}

#let subheading(top-left, top-right, bottom-left, bottom-right) = pad(left: indent, block(width: rowwidth, {
  row(strong(top-left), top-right)
  gap(normalsize, small, sp.row-row)
  at-size(small, row(emph(bottom-left), emph-end(bottom-right)))
}))

#let project-heading(entry) = pad(left: indent, block(width: rowwidth, row(
  at-size(small, {
    strong(entry.heading)
    if entry.link != none { bar; emph(contact-item(entry.link)) }
  }),
  entry.dates,
)))

#let section(title) = {
  at-size(large, font: caps, title)
  // A stroke is centred on its line, so the line sits half a rule below the
  // rule's top; the gaps after a title are measured from the rule's bottom.
  v((sp.title-rule + 0.2) * tp - 0.25 * large.at(0))
  line(length: 100%, stroke: rule)
  v(rule / 2)
}

// ---------------------------------------------------------------- page
#{
  set align(center)
  at-size(huge, font: roman12, text(top-edge: "bounds", strong(doc.name)))
  for (i, line) in doc.contact.enumerate() {
    if i == 0 { gap(huge, small, sp.name-contact) } else { gap(small, small, sp.contact-contact) }
    at-size(small, line.map(contact-item).join(bar))
  }
}

// What the previous section ended with, for the gap above the next title.
#let last = small

#if doc.education.len() > 0 {
  gap(last, large, sp.head-title)
  section("Education")
  for (i, e) in doc.education.enumerate() {
    if i == 0 { v(sp.rule-row * tp - 0.75 * normalsize.at(0)) }
    else { gap(if last == small { small } else { footnotesize }, normalsize, sp.item-row) }
    subheading(e.school, e.dates, e.degree, e.location)
    last = small
    if e.coursework != "" {
      bullets(((("text": "Relevant Coursework: " + e.coursework, "bold": false),),), small)
      last = footnotesize
    }
  }
}

#if doc.experience.len() > 0 {
  gap(last, large, sp.above-title)
  section("Experience")
  for (i, e) in doc.experience.enumerate() {
    if i == 0 { v(sp.rule-row * tp - 0.75 * normalsize.at(0)) }
    else { gap(last, normalsize, sp.item-row) }
    let org = if e.link == none { e.heading } else { [#e.heading#bar#contact-item(e.link)] }
    subheading(e.sub, e.dates, org, e.location)
    last = small
    if e.bullets.len() > 0 {
      bullets(e.bullets, small)
      last = footnotesize
    }
  }
}

#if doc.projects.len() > 0 {
  gap(last, large, sp.above-title)
  section("Projects")
  for (i, e) in doc.projects.enumerate() {
    if i == 0 { v(sp.rule-project * tp - 0.75 * normalsize.at(0)) }
    else { gap(last, normalsize, sp.item-project) }
    project-heading(e)
    last = normalsize
    if e.bullets.len() > 0 {
      bullets(e.bullets, normalsize)
      last = footnotesize
    }
  }
}

#if doc.skills.len() > 0 {
  gap(last, large, sp.above-title)
  section("Technical Skills")
  v(sp.rule-skills * tp - 0.75 * small.at(0))
  pad(left: indent, at-size(small, {
    set par(leading: small.at(1) - small.at(0))
    for (i, s) in doc.skills.enumerate() {
      if i > 0 { gap(small, small, sp.skill-skill) }
      tex-par(((text: s.category, bold: true), (text: ": " + s.items, bold: false)), "10")
    }
  }))
}
