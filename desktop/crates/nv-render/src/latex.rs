//! `LatexRenderer`: the Jake preamble verbatim plus an escaped body (port of `tex.ts`), compiled
//! by `pdflatex` in a private scratch folder that is removed afterwards.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use nv_core::{ResumeDoc, ResumeEntry};

use crate::content::{ContactItem, ContactKind, bold_runs, contact_lines, letter_parts, link_item};
use crate::{LatexRenderer, LetterDoc, RenderError, Rendered, Renderer, Result, TemplateRef};

/// `templates/jake.tex`: Jake's preamble and a `% NV:BODY` marker.
pub const JAKE_TEX: &str = include_str!("../../../templates/jake.tex");
/// `templates/cover.tex`: the block-letter preamble and a `% NV:BODY` marker.
pub const COVER_TEX: &str = include_str!("../../../templates/cover.tex");

const BODY_MARKER: &str = "% NV:BODY";

/// How long one `pdflatex` run may take before it is killed.
pub const PDFLATEX_TIMEOUT: Duration = Duration::from_secs(60);

/// Typographic characters mapped to ASCII TeX input first (the `tex.ts` table).
fn typo(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{2018}' | '\u{2019}' | '\u{201A}' => "'",
        '\u{201C}' | '\u{201D}' | '\u{201E}' => "\"",
        '\u{2013}' => "--",
        '\u{2014}' => "---",
        '\u{2026}' => "...",
        '\u{2192}' => " to ",
        '\u{00D7}' => "x",
        '\u{00A0}' => " ",
        '\u{2022}' => "-",
        _ => return None,
    })
}

/// Escape user text for LaTeX body text. Every TeX special is neutralised, so user text can
/// never run a command: `\ { } $ & # ^ _ ~ %` and the OT1 oddities `< > |`.
pub fn tex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        if let Some(t) = typo(c) {
            out.push_str(t);
            continue;
        }
        match c {
            '\\' => out.push_str("\\textbackslash{}"),
            '&' | '%' | '$' | '#' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            // OT1 roman has no glyph for these: `\_` is a drawn rule (it vanishes from the
            // text layer, so `job_queue` reads back as `jobqueue`), `\textasciitilde` and
            // `\textasciicircum` are accents (U+02DC/U+02C6, ATS strays), and a backtick is a
            // curly quote. Typewriter CM has the real ASCII glyphs at these slots.
            '_' => out.push_str(r"{\fontfamily{cmtt}\selectfont\char95}"),
            '~' => out.push_str(r"{\fontfamily{cmtt}\selectfont\char126}"),
            '^' => out.push_str(r"{\fontfamily{cmtt}\selectfont\char94}"),
            '`' => out.push_str(r"{\fontfamily{cmtt}\selectfont\char18}"),
            // OT1 Computer Modern has no <, > or | in text fonts (they print as an inverted
            // !, ?, and a dash), so use the text symbols.
            '<' => out.push_str("\\textless{}"),
            '>' => out.push_str("\\textgreater{}"),
            '|' => out.push_str("\\textbar{}"),
            // Line breaks inside one field are spaces.
            '\n' | '\r' | '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// `**bold**` to `\textbf{}`, escaping everything else.
pub fn tex_inline(s: &str) -> String {
    bold_runs(s)
        .into_iter()
        .map(|r| {
            if r.bold {
                format!("\\textbf{{{}}}", tex_escape(&r.text))
            } else {
                tex_escape(&r.text)
            }
        })
        .collect()
}

/// A URL safe inside `\href{...}`: characters that would end the argument or start a command
/// are percent-encoded; `%` and `#` are escaped as hyperref expects.
fn tex_url(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for c in url.chars() {
        match c {
            '%' => out.push_str("\\%"),
            '#' => out.push_str("\\#"),
            '\\' | '{' | '}' | '^' | '~' | ' ' | '"' | '<' | '>' | '|' | '`' => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("\\%{b:02X}"));
                }
            }
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn tex_contact(item: &ContactItem, underline: bool) -> String {
    let text = tex_escape(&item.text);
    let shown = if underline {
        format!("\\underline{{{text}}}")
    } else {
        text.clone()
    };
    match item.kind {
        ContactKind::Text => text,
        ContactKind::Email | ContactKind::Link => {
            format!("\\href{{{}}}{{{shown}}}", tex_url(&item.url))
        }
    }
}

fn items(out: &mut Vec<String>, e: &ResumeEntry, indent: &str) {
    if e.bullets.is_empty() {
        return;
    }
    out.push(format!("{indent}\\resumeItemListStart"));
    for b in &e.bullets {
        out.push(format!("{indent}  \\resumeItem{{{}}}", tex_inline(&b.text)));
    }
    out.push(format!("{indent}\\resumeItemListEnd"));
}

/// The document body (everything between `\begin{document}` and `\end{document}`).
pub fn tex_body(doc: &ResumeDoc) -> String {
    let mut out: Vec<String> = Vec::new();

    // Heading.
    let lines = contact_lines(&doc.contact);
    out.push("%----------HEADING----------".into());
    out.push("\\begin{center}".into());
    let name = format!("    \\textbf{{\\Huge \\scshape {}}}", tex_escape(&doc.name));
    if lines.is_empty() {
        out.push(name);
    } else {
        out.push(format!("{name} \\\\ \\vspace{{2pt}}"));
        let rendered: Vec<String> = lines
            .iter()
            .map(|l| {
                l.iter()
                    .map(|i| tex_contact(i, true))
                    .collect::<Vec<_>>()
                    .join(" $|$ ")
            })
            .collect();
        out.push(format!(
            "    \\small {}",
            rendered.join(" \\\\ \\vspace{2pt}\n    ")
        ));
    }
    out.push("\\end{center}".into());
    out.push(String::new());

    if !doc.education.is_empty() {
        out.push("%-----------EDUCATION-----------".into());
        out.push("\\section{Education}".into());
        out.push("  \\resumeSubHeadingListStart".into());
        for e in &doc.education {
            out.push("    \\resumeSubheading".into());
            out.push(format!(
                "      {{{}}}{{{}}}",
                tex_escape(&e.school),
                tex_escape(&e.dates)
            ));
            out.push(format!(
                "      {{{}}}{{{}}}",
                tex_escape(&e.degree),
                tex_escape(&e.location)
            ));
            if !e.coursework.is_empty() {
                out.push("      \\resumeItemListStart".into());
                out.push(format!(
                    "        \\resumeItem{{Relevant Coursework: {}}}",
                    tex_escape(&e.coursework.join(", "))
                ));
                out.push("      \\resumeItemListEnd".into());
            }
        }
        out.push("  \\resumeSubHeadingListEnd".into());
        out.push(String::new());
    }

    if !doc.experience.is_empty() {
        out.push("%-----------EXPERIENCE-----------".into());
        out.push("\\section{Experience}".into());
        out.push("\\resumeSubHeadingListStart".into());
        out.push(String::new());
        for e in &doc.experience {
            let org = match link_item(&e.link) {
                Some(l) => format!("{} $|$ {}", tex_escape(&e.heading), tex_contact(&l, true)),
                None => tex_escape(&e.heading),
            };
            out.push("\\resumeSubheading".into());
            out.push(format!(
                "  {{{}}}{{{}}}",
                tex_escape(&e.sub),
                tex_escape(&e.dates)
            ));
            out.push(format!("  {{{org}}}{{{}}}", tex_escape(&e.location)));
            items(&mut out, e, "  ");
            out.push(String::new());
        }
        out.push("\\resumeSubHeadingListEnd".into());
        out.push(String::new());
    }

    if !doc.projects.is_empty() {
        out.push("%-----------PROJECTS-----------".into());
        out.push("\\section{Projects}".into());
        out.push("  \\resumeSubHeadingListStart".into());
        out.push(String::new());
        for e in &doc.projects {
            let head = match link_item(&e.link) {
                Some(l) => format!(
                    "\\textbf{{{}}} $|$ \\emph{{{}}}",
                    tex_escape(&e.heading),
                    tex_contact(&l, true)
                ),
                None => format!("\\textbf{{{}}}", tex_escape(&e.heading)),
            };
            out.push("\\resumeProjectHeading".into());
            out.push(format!("  {{{head}}}{{{}}}", tex_escape(&e.dates)));
            items(&mut out, e, "  ");
            out.push(String::new());
        }
        out.push("  \\resumeSubHeadingListEnd".into());
        out.push(String::new());
    }

    let skills: Vec<_> = doc.skills.iter().filter(|s| !s.items.is_empty()).collect();
    if !skills.is_empty() {
        out.push("%-----------TECHNICAL SKILLS-----------".into());
        out.push("\\section{Technical Skills}".into());
        out.push(" \\begin{itemize}[leftmargin=0.15in, label={}]".into());
        out.push("    \\small{\\item{".into());
        let rows: Vec<String> = skills
            .iter()
            .map(|s| {
                format!(
                    "     \\textbf{{{}}}{{: {}}}",
                    tex_escape(&s.category),
                    tex_escape(&s.items.join(", "))
                )
            })
            .collect();
        out.push(rows.join(" \\\\\n"));
        out.push("    }}".into());
        out.push(" \\end{itemize}".into());
        out.push(String::new());
    }
    out.join("\n")
}

/// Put `body` where the template's `% NV:BODY` line is. A template without the marker gets the
/// body just before `\end{document}`.
fn splice(template: &str, body: &str) -> Result<String> {
    // The marker counts only on a line of its own (the header comments mention it too).
    let mut offset = 0;
    for line in template.split_inclusive('\n') {
        if line.trim_end() == BODY_MARKER {
            let end = offset + line.trim_end().len();
            return Ok(format!(
                "{}{}{}",
                &template[..offset],
                body,
                &template[end..]
            ));
        }
        offset += line.len();
    }
    match template.rfind("\\end{document}") {
        Some(i) => Ok(format!("{}{}\n{}", &template[..i], body, &template[i..])),
        None => Err(RenderError::Compile(
            "LaTeX template has no `% NV:BODY` marker or \\end{document}".into(),
        )),
    }
}

/// `% SOURCING` trailer lines, comment-safe ASCII (non-printable characters become `-`).
fn sourcing_trailer(sourcing: &[String]) -> String {
    if sourcing.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n% SOURCING\n");
    for s in sourcing {
        let clean: String = s
            .chars()
            .map(|c| if (' '..='~').contains(&c) { c } else { '-' })
            .collect();
        out.push_str("% ");
        out.push_str(&clean);
        out.push('\n');
    }
    out
}

impl LatexRenderer {
    /// Find `pdflatex` on PATH, then in the usual TinyTeX and MiKTeX install folders.
    pub fn discover(work_dir: PathBuf) -> LatexRenderer {
        LatexRenderer {
            pdflatex: find_pdflatex(),
            work_dir,
        }
    }

    /// The `.tex` source for a doc (port of `tex.ts` `renderResumeTex`).
    pub fn emit_tex(doc: &ResumeDoc) -> String {
        Self::emit_tex_with_sourcing(doc, &[])
    }

    /// `emit_tex` plus a commented `% SOURCING` block after `\end{document}` (format.md,
    /// "Sourcing & honesty"): which notes each section drew from, what was left off.
    pub fn emit_tex_with_sourcing(doc: &ResumeDoc, sourcing: &[String]) -> String {
        // The bundled template always has the marker.
        let tex = splice(JAKE_TEX, &tex_body(doc)).unwrap_or_default();
        format!("{}{}", tex.trim_end(), "\n") + &sourcing_trailer(sourcing)
    }

    /// The `.tex` source for a cover letter in the block-letter layout.
    pub fn emit_letter_tex(letter: &LetterDoc) -> String {
        splice(COVER_TEX, &letter_body(letter)).unwrap_or_default()
    }

    fn compile(&self, tex: &str) -> Result<Rendered> {
        let Some(exe) = self.pdflatex.as_deref() else {
            return Err(RenderError::PdflatexMissing);
        };
        if !exe.is_file() {
            return Err(RenderError::PdflatexMissing);
        }
        let scratch = Scratch::new(&self.work_dir)?;
        let dir = scratch.path();
        std::fs::write(dir.join("doc.tex"), tex)?;
        let mut cmd = pdflatex_command(exe, dir);
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                RenderError::PdflatexMissing
            } else {
                RenderError::Io(e)
            }
        })?;
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if started.elapsed() > PDFLATEX_TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RenderError::Latex {
                    code: None,
                    log_tail: format!("timed out after {}s", PDFLATEX_TIMEOUT.as_secs()),
                });
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let pdf_path = dir.join("doc.pdf");
        if !status.success() || !pdf_path.is_file() {
            let log = std::fs::read(dir.join("doc.log")).unwrap_or_default();
            return Err(RenderError::Latex {
                code: status.code(),
                log_tail: log_tail(&String::from_utf8_lossy(&log)),
            });
        }
        let pdf = std::fs::read(&pdf_path)?;
        let pages = crate::page_count(&pdf)?;
        Ok(Rendered {
            pdf,
            pages,
            source: tex.to_string(),
        })
    }

    fn template_source<'a>(template: &'a TemplateRef, fallback: &'a str) -> &'a str {
        template.source.as_deref().unwrap_or(fallback)
    }
}

impl Renderer for LatexRenderer {
    fn render(&self, doc: &ResumeDoc, template: &TemplateRef) -> Result<Rendered> {
        let tex = match &template.source {
            None if template.id == "jake" => Self::emit_tex(doc),
            None => return Err(RenderError::TemplateNotFound(template.id.clone())),
            Some(_) => splice(Self::template_source(template, JAKE_TEX), &tex_body(doc))?,
        };
        self.compile(&tex)
    }

    fn render_letter(&self, letter: &LetterDoc, template: &TemplateRef) -> Result<Rendered> {
        let tex = match &template.source {
            None => Self::emit_letter_tex(letter),
            Some(src) => splice(src, &letter_body(letter))?,
        };
        self.compile(&tex)
    }
}

/// The pdflatex run for `doc.tex` in `dir`: no shell escape (the flag and kpathsea's
/// `shell_escape`), and kpathsea's paranoid file access for reading and writing alike
/// (`openin_any=p`, `openout_any=p`: no dot files, nothing above the folder, no absolute path
/// outside TeX's own trees), whatever texmf.cnf says. Stdio closed.
fn pdflatex_command(exe: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(dir)
        .arg("-interaction=nonstopmode")
        .arg("-halt-on-error")
        .arg("-no-shell-escape")
        .arg("-output-directory=.");
    if exe
        .to_string_lossy()
        .to_ascii_lowercase()
        .contains("miktex")
    {
        // MiKTeX would otherwise download missing packages mid-render.
        cmd.arg("--disable-installer");
    }
    cmd.arg("doc.tex")
        .env("shell_escape", "f")
        .env("openin_any", "p")
        .env("openout_any", "p")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

fn letter_body(letter: &LetterDoc) -> String {
    let parts = letter_parts(&letter.body);
    let mut out: Vec<String> = Vec::new();
    let mut head: Vec<String> = Vec::new();
    if !letter.name.trim().is_empty() {
        head.push(tex_escape(&letter.name));
    }
    for line in contact_lines(&letter.contact) {
        for item in line {
            head.push(tex_contact(&item, false));
        }
    }
    if !head.is_empty() {
        out.push("\\begin{singlespace}".into());
        out.push(head.join(" \\\\\n"));
        out.push("\\end{singlespace}".into());
        out.push(String::new());
        out.push("\\vspace{9pt}".into());
        out.push(String::new());
    }
    let mut recipient: Vec<String> = Vec::new();
    if !letter.date.trim().is_empty() {
        recipient.push(tex_escape(&letter.date));
    }
    if !letter.company.trim().is_empty() {
        recipient.push(tex_escape(&letter.company));
    }
    if !recipient.is_empty() {
        out.push("\\begin{singlespace}".into());
        out.push(recipient.join(" \\\\[9pt]\n"));
        out.push("\\end{singlespace}".into());
        out.push(String::new());
        out.push("\\vspace{9pt}".into());
        out.push(String::new());
    }
    out.push(tex_escape(&parts.salutation));
    out.push(String::new());
    out.push("\\vspace{6pt}".into());
    out.push(String::new());
    out.push("\\begin{spacing}{1.4}".into());
    out.push("\\setlength{\\parskip}{5pt}".into());
    for p in &parts.paragraphs {
        out.push(tex_inline(p));
        out.push(String::new());
    }
    out.push("\\end{spacing}".into());
    out.push(String::new());
    out.push("\\vspace{6pt}".into());
    out.push(String::new());
    out.push("\\begin{singlespace}".into());
    let mut close = tex_escape(&parts.closing);
    if !letter.name.trim().is_empty() {
        close = format!("{close} \\\\\n{}", tex_escape(&letter.name));
    }
    out.push(close);
    out.push("\\end{singlespace}".into());
    out.join("\n")
}

/// The last lines of a LaTeX log that say what went wrong (starting at the first `!` error
/// line when there is one). No document text beyond what TeX quotes in its error context.
fn log_tail(log: &str) -> String {
    let lines: Vec<&str> = log.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.starts_with('!'))
        .unwrap_or(lines.len().saturating_sub(12));
    lines[start..]
        .iter()
        .take(12)
        .copied()
        .collect::<Vec<_>>()
        .join("\n")
}

fn find_pdflatex() -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        "pdflatex.exe"
    } else {
        "pdflatex"
    };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join(exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        if let Some(pd) = std::env::var_os("ProgramData") {
            candidates.push(PathBuf::from(pd).join("TinyTeX\\bin\\windows\\pdflatex.exe"));
        }
        if let Some(ad) = std::env::var_os("APPDATA") {
            candidates.push(PathBuf::from(ad).join("TinyTeX\\bin\\windows\\pdflatex.exe"));
        }
        if let Some(la) = std::env::var_os("LOCALAPPDATA") {
            candidates
                .push(PathBuf::from(la).join("Programs\\MiKTeX\\miktex\\bin\\x64\\pdflatex.exe"));
        }
    } else {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        candidates.extend(unix_pdflatex_candidates(home.as_deref()));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// `pdflatex` beyond PATH on a Mac and on Linux, in order: the system's, MacTeX's
/// `/Library/TeX/texbin`, Homebrew's, then TinyTeX in the user's home (`~/Library/TinyTeX` on a
/// Mac, `~/.TinyTeX` on Linux; its `bin/universal-darwin`, older `bin/x86_64-darwin`,
/// `bin/x86_64-linux` and `bin/aarch64-linux`). Pure.
pub fn unix_pdflatex_candidates(home: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = [
        "/usr/bin/pdflatex",
        "/Library/TeX/texbin/pdflatex",
        "/opt/homebrew/bin/pdflatex",
        "/usr/local/bin/pdflatex",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Some(h) = home.filter(|h| h.has_root()) {
        for (root, arch) in [
            (h.join("Library").join("TinyTeX"), "universal-darwin"),
            (h.join("Library").join("TinyTeX"), "x86_64-darwin"),
            (h.join("Library").join("TinyTeX"), "x86_64-darwinlegacy"),
            (h.join(".TinyTeX"), "x86_64-linux"),
            (h.join(".TinyTeX"), "aarch64-linux"),
        ] {
            out.push(root.join("bin").join(arch).join("pdflatex"));
        }
    }
    out
}

/// A private scratch folder under `work_dir`, removed (with everything in it) on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(work_dir: &Path) -> Result<Scratch> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(work_dir)?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        for _ in 0..16 {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = work_dir.join(format!("nv-tex-{}-{n}-{nanos:08x}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(Scratch(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err(RenderError::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "no free scratch folder name",
        )))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// H9e: pdflatex runs without shell escape and with kpathsea's paranoid setting for files
    /// it reads as well as files it writes.
    #[test]
    fn pdflatex_runs_without_shell_escape_and_reads_and_writes_paranoid() {
        let cmd = pdflatex_command(Path::new("C:/texlive/bin/pdflatex.exe"), Path::new("."));
        let envs: Vec<(String, Option<String>)> = cmd
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        for want in [
            ("shell_escape", "f"),
            ("openin_any", "p"),
            ("openout_any", "p"),
        ] {
            assert!(
                envs.contains(&(want.0.to_string(), Some(want.1.to_string()))),
                "{want:?} in {envs:?}"
            );
        }
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"-no-shell-escape".to_string()));
        assert!(
            !args
                .iter()
                .any(|a| a.contains("shell-escape") && a != "-no-shell-escape")
        );
    }

    #[test]
    fn tinytex_on_a_mac_is_found_in_the_home_folder() {
        let home = Path::new("/Users/robin");
        let c = unix_pdflatex_candidates(Some(home));
        let tiny = home
            .join("Library")
            .join("TinyTeX")
            .join("bin")
            .join("universal-darwin")
            .join("pdflatex");
        assert!(c.contains(&tiny), "{c:?}");
        assert!(c.contains(&PathBuf::from("/Library/TeX/texbin/pdflatex")));
        assert!(c.contains(&PathBuf::from("/opt/homebrew/bin/pdflatex")));
        // The system's and MacTeX's come before the user's own.
        let pos = |p: &Path| c.iter().position(|x| x == p);
        assert!(pos(Path::new("/Library/TeX/texbin/pdflatex")) < pos(&tiny));
        assert_eq!(unix_pdflatex_candidates(None).len(), 4);
        assert_eq!(unix_pdflatex_candidates(Some(Path::new("rel"))).len(), 4);
    }

    #[test]
    fn escapes_tex_specials() {
        assert_eq!(
            tex_escape("100% & 5_x #1 $9"),
            r"100\% \& 5{\fontfamily{cmtt}\selectfont\char95}x \#1 \$9"
        );
        assert_eq!(
            tex_escape("a\\b {c} ~^`"),
            concat!(
                r"a\textbackslash{}b \{c\} ",
                r"{\fontfamily{cmtt}\selectfont\char126}",
                r"{\fontfamily{cmtt}\selectfont\char94}",
                r"{\fontfamily{cmtt}\selectfont\char18}"
            )
        );
        assert_eq!(
            tex_escape("x < y > z | w"),
            "x \\textless{} y \\textgreater{} z \\textbar{} w"
        );
        assert_eq!(
            tex_escape("2019\u{2013}2021 \u{201C}q\u{201D}"),
            "2019--2021 \"q\""
        );
    }

    #[test]
    fn bold_markers_become_textbf_and_stay_escaped() {
        assert_eq!(
            tex_inline("Cut **50%** of **C#** time"),
            "Cut \\textbf{50\\%} of \\textbf{C\\#} time"
        );
    }

    #[test]
    fn urls_cannot_break_out_of_href() {
        assert_eq!(
            tex_url("https://a.example/x#y%z"),
            "https://a.example/x\\#y\\%z"
        );
        assert_eq!(tex_url("a}{\\x"), "a\\%7D\\%7B\\%5Cx");
    }

    #[test]
    fn emit_tex_uses_the_preamble_and_sourcing() {
        let ws = nv_core::demo::workspace();
        let doc = &ws.versions[0].doc;
        let tex = LatexRenderer::emit_tex_with_sourcing(doc, &["Experience: brightwater".into()]);
        assert!(tex.contains("\\newcommand{\\resumeSubheading}[4]"));
        assert!(tex.contains("\\section{Experience}"));
        assert!(tex.lines().all(|l| l.trim_end() != BODY_MARKER));
        assert!(tex.find("\\begin{document}") < tex.find("\\section{Experience}"));
        assert!(tex.contains("\\textbf{Kubernetes}"));
        assert!(tex.trim_end().ends_with("% Experience: brightwater"));
        let end = tex.find("\\end{document}").unwrap_or(0);
        assert!(tex.find("% SOURCING").unwrap_or(0) > end);
    }

    #[test]
    fn scratch_folder_is_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let p = {
            let s = Scratch::new(tmp.path()).unwrap();
            std::fs::write(s.path().join("x.log"), "x").unwrap();
            s.path().to_path_buf()
        };
        assert!(!p.exists());
    }
}
