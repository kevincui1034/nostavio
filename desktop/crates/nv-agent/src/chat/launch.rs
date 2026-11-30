//! Starting an agent CLI safely on Windows (`nostavio-chat-permissions.md` §9.5).
//!
//! Several agent CLIs install as npm shims (`codex.cmd`, `gemini.ps1`) that `cmd.exe` or
//! PowerShell would run. A user's message must never pass through `cmd.exe`'s re-parsing, so a
//! shim is resolved to the real program it launches (the `.exe`, or `node.exe` and the
//! package's script) and that is started directly with an argument array. Prompts go on
//! stdin; model ids are checked against [`valid_model_id`].
//!
//! - [`resolve_shim`]: parse a `.cmd` / `.bat` / `.ps1` shim; the target must be an absolute
//!   path to an existing file. `node` is the one beside the shim, else the first `node.exe` in
//!   an absolute folder on PATH (never the current directory).
//! - [`package_bin`]: the fallback when a shim cannot be read: the npm package's own `bin`
//!   script (from its `package.json`), run with `node`.
//!
//! On Unix (the macOS port) npm's global `bin` holds a link to the package's script, whose
//! first line names its interpreter (`#!/usr/bin/env node`). [`script_launcher`] reads that
//! line ([`read_shebang`], [`shebang_interpreter`]) and starts the resolved interpreter with
//! the script first, as the Windows shim resolution does: never through a shell. A script
//! whose interpreter is a shell (`#!/bin/sh`, `#!/usr/bin/env bash`...) is refused, like a
//! `.cmd` that names no program.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// How to start one agent CLI: the real program, and the words that go before the agent's own
/// arguments (`node.exe` gets the script first).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    pub program: PathBuf,
    pub prefix: Vec<String>,
}

impl Launcher {
    /// The program itself, no prefix.
    pub fn direct(program: PathBuf) -> Launcher {
        Launcher {
            program,
            prefix: Vec::new(),
        }
    }

    /// Whether starting it would go through `cmd.exe` (a `.cmd` / `.bat`) or PowerShell (a
    /// `.ps1`), or (any platform) the program is a shell itself, or (Unix) it is a script whose
    /// interpreter is a shell: the argument list would be re-parsed by a shell.
    pub fn through_shell(&self) -> bool {
        runs_through_shell(&self.program)
    }

    /// The prefix, then `args`.
    pub fn argv(&self, args: &[String]) -> Vec<String> {
        let mut a = self.prefix.clone();
        a.extend(args.iter().cloned());
        a
    }

    /// A launcher Nostavio may start: an absolute path to an existing file that is not a shell
    /// or a shell script, and a script prefix (if any) whose last word, the script, is an
    /// absolute existing file too (before it, only an interpreter's own options from a
    /// script's first line).
    pub fn is_safe(&self) -> bool {
        let file_ok = |p: &Path| p.is_absolute() && p.is_file();
        file_ok(&self.program)
            && !self.through_shell()
            && self.prefix.last().is_none_or(|s| file_ok(Path::new(s)))
    }
}

/// Shells and command interpreters, by file name (`.exe` aside, any case): a launch never
/// starts one of these with the agent's arguments.
pub const SHELLS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "mksh",
    "csh",
    "tcsh",
    "fish",
    "nu",
    "elvish",
    "xonsh",
    "cmd",
    "command",
    "powershell",
    "pwsh",
    "wsl",
    "busybox",
];

/// The program is a shell or command interpreter itself ([`SHELLS`]).
pub fn is_shell_program(p: &Path) -> bool {
    let Some(name) = p.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    let base = lower.strip_suffix(".exe").unwrap_or(&lower);
    SHELLS.contains(&base)
}

/// Whether starting `p` re-parses its arguments in a shell: a `.cmd` / `.bat` / `.ps1`, a
/// shell itself, or (Unix only, where the kernel reads a script's first line) a script whose
/// interpreter is a shell or cannot be read safely.
pub fn runs_through_shell(p: &Path) -> bool {
    is_shell_script(p) || is_shell_program(p) || (cfg!(unix) && script_via_shell(p))
}

/// The words after `#!` on a script's first line (the interpreter, then its options), from the
/// file's first bytes. `None`: not a script (no `#!`: a compiled program). An empty list: a
/// first line that cannot be read safely (too long, not UTF-8, a NUL, nothing named).
pub fn read_shebang(head: &[u8]) -> Option<Vec<String>> {
    let rest = head.strip_prefix(b"#!")?;
    let end = rest.iter().position(|b| *b == b'\n');
    let line = match end {
        Some(i) => &rest[..i],
        // The kernel reads a bounded first line; a longer one is not read here either.
        None if rest.len() >= SHEBANG_MAX => return Some(Vec::new()),
        None => rest,
    };
    if line.len() >= SHEBANG_MAX || line.contains(&0) {
        return Some(Vec::new());
    }
    let Ok(text) = std::str::from_utf8(line) else {
        return Some(Vec::new());
    };
    Some(
        text.trim_end_matches('\r')
            .split_whitespace()
            .map(str::to_string)
            .collect(),
    )
}

/// The longest first line read (macOS reads at most 512 bytes of it).
pub const SHEBANG_MAX: usize = 512;

/// A script's interpreter, from its first line's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Interpreter {
    /// `#!/usr/bin/env node [options]` (`env -S` too): found by name beside the script, else
    /// in an absolute PATH folder.
    Named { name: String, options: Vec<String> },
    /// `#!/opt/homebrew/bin/node [options]`.
    Path { path: PathBuf, options: Vec<String> },
}

/// What the first line's words ask for; `None` when Nostavio does not start such a script:
/// nothing named, a relative interpreter, an `env` option other than `-S`, a name with a `/`,
/// or a shell ([`SHELLS`]) as the interpreter.
pub fn shebang_interpreter(words: &[String]) -> Option<Interpreter> {
    let (first, rest) = words.split_first()?;
    if !first.starts_with('/') {
        return None;
    }
    let first_name = first.rsplit('/').next().unwrap_or(first);
    let interp = if first_name == "env" {
        let mut it = rest.iter().peekable();
        while let Some(w) = it.peek() {
            if !w.starts_with('-') {
                break;
            }
            if w.as_str() != "-S" {
                return None;
            }
            it.next();
        }
        let name = it.next()?;
        if name.contains('/') || name.contains('=') || name.is_empty() {
            return None;
        }
        Interpreter::Named {
            name: name.clone(),
            options: it.cloned().collect(),
        }
    } else {
        Interpreter::Path {
            path: PathBuf::from(first),
            options: rest.to_vec(),
        }
    };
    let name = match &interp {
        Interpreter::Named { name, .. } => name.as_str(),
        Interpreter::Path { .. } => first_name,
    };
    if is_shell_program(Path::new(name)) {
        return None;
    }
    Some(interp)
}

/// The first bytes of a file (at most [`SHEBANG_MAX`] + 2), following a link.
fn file_head(p: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(p)
        .ok()?
        .take(SHEBANG_MAX as u64 + 2)
        .read_to_end(&mut buf)
        .ok()?;
    Some(buf)
}

/// A script whose first line names a shell, or one Nostavio cannot read safely. A file that
/// cannot be opened, or that is not a script, is not.
fn script_via_shell(p: &Path) -> bool {
    match file_head(p).as_deref().and_then(read_shebang) {
        None => false,
        Some(words) => shebang_interpreter(&words).is_none(),
    }
}

/// `name` beside `beside` (the folder the agent was found in), else in the first absolute PATH
/// folder that has it (never the current directory).
fn find_named(name: &str, beside: &Path, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let local = beside.join(name);
    if local.is_file() {
        return Some(local);
    }
    path_dirs(path_var)
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// How to start a program found on Unix (the macOS port; portable, so it is tested on every
/// platform): a compiled program directly; a script as its resolved interpreter with the
/// script first (`node <script>`), the interpreter's own first-line options before it. `None`
/// when it must not be started: a shell script, an unreadable first line, an interpreter that
/// is not found.
pub fn script_launcher(found: &Path, path_var: Option<&OsStr>) -> Option<Launcher> {
    if !found.is_absolute() || !found.is_file() || is_shell_program(found) {
        return None;
    }
    let Some(words) = read_shebang(&file_head(found)?) else {
        return Some(Launcher::direct(found.to_path_buf()));
    };
    let (program, options) = match shebang_interpreter(&words)? {
        Interpreter::Named { name, options } => {
            (find_named(&name, found.parent()?, path_var)?, options)
        }
        Interpreter::Path { path, options } => (path, options),
    };
    if !program.is_absolute() || !program.is_file() || runs_through_shell(&program) {
        return None;
    }
    let mut prefix = options;
    prefix.push(found.to_string_lossy().into_owned());
    Some(Launcher { program, prefix })
}

fn ext_is(p: &Path, exts: &[&str]) -> bool {
    p.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// A `.cmd`, `.bat` or `.ps1` file.
pub fn is_shell_script(p: &Path) -> bool {
    ext_is(p, &["cmd", "bat", "ps1"])
}

/// A model id an agent's model flag may get: `[A-Za-z0-9._:/#@-]{1,120}` (OpenCode's
/// `provider/model#variant` included). Never a space, a quote, `%`, `^`, `&` or anything else a
/// shell reads.
pub fn valid_model_id(m: &str) -> bool {
    let n = m.chars().count();
    (1..=120).contains(&n)
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/#@-".contains(c))
}

/// The absolute, existing folders of a PATH value (relative and empty entries are skipped: they
/// would resolve against the current directory).
pub fn path_dirs(path_var: Option<&OsStr>) -> Vec<PathBuf> {
    path_var
        .map(|p| std::env::split_paths(p).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d.is_absolute() && d.is_dir())
        .collect()
}

/// `node.exe` beside the shim, else the first in an absolute PATH folder.
pub fn find_node(beside: &Path, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let name = if cfg!(windows) { "node.exe" } else { "node" };
    let local = beside.join(name);
    if local.is_file() {
        return Some(local);
    }
    path_dirs(path_var)
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Join a shim-relative path (`node_modules\@x\y\bin\z.js`) onto the shim's folder.
fn under(base: &Path, rel: &str) -> PathBuf {
    rel.trim_start_matches(['\\', '/'])
        .split(['\\', '/'])
        .filter(|s| !s.is_empty() && *s != ".")
        .fold(base.to_path_buf(), |p, part| p.join(part))
}

/// The paths a shim names relative to its own folder (`%dp0%\...` in a `.cmd`, `$basedir/...`
/// in a `.ps1`), in order.
fn shim_targets(text: &str, ps1: bool) -> Vec<String> {
    let pattern = if ps1 {
        r#"\$basedir[/\\]([^"$`\r\n]+?)["`]"#
    } else {
        r#""%~?dp0%?[\\/]?([^"%\r\n]+?)""#
    };
    let Ok(re) = regex::Regex::new(pattern) else {
        return Vec::new();
    };
    re.captures_iter(text)
        .filter_map(|c| c.get(1).map(|m| m.as_str().trim().to_string()))
        .filter(|s| !s.is_empty())
        .collect()
}

fn is_node_name(rel: &str) -> bool {
    let last = rel.rsplit(['\\', '/']).next().unwrap_or(rel);
    let last = last.to_ascii_lowercase();
    last == "node.exe" || last == "node" || last == "node$exe"
}

/// Resolve an npm shim (`.cmd`, `.bat`, `.ps1`) to the program it launches: its `.exe`
/// directly, or `node` with its script. `None` when the file is not such a shim, it names no
/// existing target, or (for a script) no `node` is found. Never runs the shim.
pub fn resolve_shim(shim: &Path, path_var: Option<&OsStr>) -> Option<Launcher> {
    if !is_shell_script(shim) || !shim.is_absolute() {
        return None;
    }
    let meta = std::fs::metadata(shim).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(shim).ok()?;
    let base = shim.parent()?;
    let ps1 = ext_is(shim, &["ps1"]);
    let target = shim_targets(&text, ps1)
        .into_iter()
        .filter(|rel| !is_node_name(rel))
        .map(|rel| under(base, &rel))
        .rfind(|p| p.is_file())?;
    if ext_is(&target, &["exe"]) {
        return Some(Launcher::direct(target));
    }
    let node = find_node(base, path_var)?;
    Some(Launcher {
        program: node,
        prefix: vec![target.to_string_lossy().into_owned()],
    })
}

/// The npm package's `bin` script for `bin_name`, from
/// `<folder>/node_modules/<package>/package.json`, run with `node`. The fallback when a shim
/// in `folder` cannot be read.
pub fn package_bin(
    folder: &Path,
    package: &str,
    bin_name: &str,
    path_var: Option<&OsStr>,
) -> Option<Launcher> {
    let pkg_dir = package
        .split('/')
        .fold(folder.join("node_modules"), |p, part| p.join(part));
    let text = std::fs::read_to_string(pkg_dir.join("package.json")).ok()?;
    if text.len() > 1024 * 1024 {
        return None;
    }
    let v: Value = serde_json::from_str(&text).ok()?;
    let rel = match v.get("bin")? {
        Value::String(s) => s.clone(),
        Value::Object(m) => m.get(bin_name)?.as_str()?.to_string(),
        _ => return None,
    };
    let script = under(&pkg_dir, &rel);
    if !script.is_file() {
        return None;
    }
    if ext_is(&script, &["exe"]) {
        return Some(Launcher::direct(script));
    }
    let node = find_node(folder, path_var)?;
    Some(Launcher {
        program: node,
        prefix: vec![script.to_string_lossy().into_owned()],
    })
}

/// A found program as a launcher: on Windows an `.exe` directly, a shim resolved
/// ([`resolve_shim`], then [`package_bin`] for `package`); on Unix [`script_launcher`] (a
/// program directly, a script as its interpreter and the script). `None` when it cannot be
/// started without a shell.
pub fn launcher_for(
    found: &Path,
    package: Option<(&str, &str)>,
    path_var: Option<&OsStr>,
) -> Option<Launcher> {
    if !found.is_absolute() || !found.is_file() {
        return None;
    }
    if cfg!(unix) {
        return script_launcher(found, path_var);
    }
    if !is_shell_script(found) {
        return Some(Launcher::direct(found.to_path_buf()));
    }
    resolve_shim(found, path_var).or_else(|| {
        let (pkg, bin) = package?;
        package_bin(found.parent()?, pkg, bin, path_var)
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn model_ids() {
        for ok in [
            "gpt-6.2-sol",
            "anthropic/claude-x",
            "provider/model#high",
            "flash-lite",
            "models/gemini:2.5@latest",
        ] {
            assert!(valid_model_id(ok), "{ok}");
        }
        for bad in [
            "",
            "a b",
            "x\"y",
            "50%",
            "a^b",
            "a&b",
            "a|b",
            "a\nb",
            "sonnet[1m]",
            &"x".repeat(121),
        ] {
            assert!(!valid_model_id(bad), "{bad:?}");
        }
    }

    const NODE_CMD: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@google\\gemini-cli\\dist\\index.js\" %*\r\n";

    const NODE_PS1: &str = "#!/usr/bin/env pwsh\n$basedir=Split-Path $MyInvocation.MyCommand.Definition -Parent\n\n$exe=\"\"\nif ($PSVersionTable.PSVersion -lt \"6.0\" -or $IsWindows) {\n  $exe=\".exe\"\n}\n$ret=0\nif (Test-Path \"$basedir/node$exe\") {\n  & \"$basedir/node$exe\"  \"$basedir/node_modules/@openai/codex/bin/codex.js\" $args\n} else {\n  & \"node$exe\"  \"$basedir/node_modules/@openai/codex/bin/codex.js\" $args\n}\nexit $ret\n";

    #[test]
    fn a_node_shim_resolves_to_node_and_its_script() {
        let dir = tempfile::tempdir().unwrap();
        let script_dir = dir
            .path()
            .join("node_modules")
            .join("@google")
            .join("gemini-cli")
            .join("dist");
        std::fs::create_dir_all(&script_dir).unwrap();
        std::fs::write(script_dir.join("index.js"), b"// fictional").unwrap();
        let shim = dir.path().join("gemini.cmd");
        std::fs::write(&shim, NODE_CMD).unwrap();
        // No node anywhere: cannot start it without a shell.
        assert_eq!(resolve_shim(&shim, Some(OsStr::new(""))), None);
        // node.exe beside the shim.
        let node = dir
            .path()
            .join(if cfg!(windows) { "node.exe" } else { "node" });
        std::fs::write(&node, b"x").unwrap();
        let l = resolve_shim(&shim, None).unwrap();
        assert_eq!(l.program, node);
        assert_eq!(
            l.prefix,
            [script_dir.join("index.js").to_string_lossy().into_owned()]
        );
        assert!(l.is_safe());
        assert_eq!(
            l.argv(&["--version".into()]).last().map(String::as_str),
            Some("--version")
        );
    }

    #[test]
    fn a_ps1_shim_and_node_on_path() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("node_modules/@openai/codex/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("codex.js"), b"// fictional").unwrap();
        let shim = dir.path().join("codex.ps1");
        std::fs::write(&shim, NODE_PS1).unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let node = elsewhere
            .path()
            .join(if cfg!(windows) { "node.exe" } else { "node" });
        std::fs::write(&node, b"x").unwrap();
        let path = std::env::join_paths([Path::new("relative-dir"), elsewhere.path()]).unwrap();
        let l = resolve_shim(&shim, Some(&path)).unwrap();
        assert_eq!(l.program, node);
        assert!(l.prefix[0].ends_with("codex.js"));
    }

    #[test]
    fn an_exe_shim_and_the_package_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("node_modules/@opencode/cli/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("opencode.exe"), b"x").unwrap();
        let shim = dir.path().join("opencode.cmd");
        std::fs::write(
            &shim,
            "@ECHO off\r\n\"%~dp0\\node_modules\\@opencode\\cli\\bin\\opencode.exe\"   %*\r\n",
        )
        .unwrap();
        let l = resolve_shim(&shim, None).unwrap();
        assert_eq!(l, Launcher::direct(bin.join("opencode.exe")));
        // A shim that names nothing: the package's own bin script.
        let odd = dir.path().join("odd.cmd");
        std::fs::write(&odd, "@echo off\r\nrem nothing here\r\n").unwrap();
        assert_eq!(resolve_shim(&odd, None), None);
        std::fs::write(
            dir.path().join("node_modules/@opencode/cli/package.json"),
            r#"{"name":"@opencode/cli","bin":{"opencode":"bin/opencode.exe"}}"#,
        )
        .unwrap();
        let fb = launcher_for(&odd, Some(("@opencode/cli", "opencode")), None).unwrap();
        assert_eq!(fb, Launcher::direct(bin.join("opencode.exe")));
        // A target outside what exists is never returned.
        let ghost = dir.path().join("ghost.cmd");
        std::fs::write(&ghost, "\"%dp0%\\node_modules\\nope\\nope.exe\" %*\r\n").unwrap();
        assert_eq!(resolve_shim(&ghost, None), None);
        // Not a shim at all.
        assert_eq!(resolve_shim(&bin.join("opencode.exe"), None), None);
        assert!(Launcher::direct(shim.clone()).through_shell());
        assert!(!Launcher::direct(shim).is_safe());
    }

    #[test]
    fn relative_path_entries_are_never_searched() {
        let path = std::env::join_paths([Path::new("."), Path::new("bin")]).unwrap();
        assert!(path_dirs(Some(&path)).is_empty());
    }

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn first_lines_are_read_defensively() {
        assert_eq!(read_shebang(b"\x7fELF\x02\x01"), None, "a compiled program");
        assert_eq!(read_shebang(b"\xcf\xfa\xed\xfe"), None, "Mach-O");
        assert_eq!(read_shebang(b""), None);
        assert_eq!(
            read_shebang(b"#!/usr/bin/env node\n// fictional\n"),
            Some(words("/usr/bin/env node"))
        );
        assert_eq!(
            read_shebang(b"#! /opt/homebrew/bin/node --no-warnings\r\nx"),
            Some(words("/opt/homebrew/bin/node --no-warnings"))
        );
        // Unreadable first lines: nothing is named, so nothing is started.
        assert_eq!(read_shebang(b"#!/usr/bin/env no\0de\n"), Some(Vec::new()));
        assert_eq!(read_shebang(b"#!/usr/bin/\xff\xfe\n"), Some(Vec::new()));
        let long = [b"#!/".as_slice(), &[b'a'; SHEBANG_MAX]].concat();
        assert_eq!(read_shebang(&long), Some(Vec::new()));
        assert_eq!(read_shebang(b"#!\n"), Some(Vec::new()));
    }

    #[test]
    fn interpreters_and_what_is_refused() {
        assert_eq!(
            shebang_interpreter(&words("/usr/bin/env node")),
            Some(Interpreter::Named {
                name: "node".into(),
                options: vec![]
            })
        );
        assert_eq!(
            shebang_interpreter(&words("/usr/bin/env -S node --no-warnings")),
            Some(Interpreter::Named {
                name: "node".into(),
                options: vec!["--no-warnings".into()]
            })
        );
        assert_eq!(
            shebang_interpreter(&words("/usr/local/bin/node --max-old-space-size=4096")),
            Some(Interpreter::Path {
                path: PathBuf::from("/usr/local/bin/node"),
                options: vec!["--max-old-space-size=4096".into()]
            })
        );
        for refused in [
            "",
            "/bin/sh",
            "/bin/bash -e",
            "/bin/zsh",
            "/usr/local/bin/fish",
            "/usr/bin/env bash",
            "/usr/bin/env -S bash -e",
            "/usr/bin/env sh",
            "/usr/bin/env pwsh",
            "/usr/bin/env -i node",
            "/usr/bin/env PATH=/tmp node",
            "/usr/bin/env ./node",
            "/usr/bin/env",
            "node",
            "bin/node",
        ] {
            assert_eq!(shebang_interpreter(&words(refused)), None, "{refused:?}");
        }
    }

    /// A fictional install as npm lays it out on a Mac: `<prefix>/bin/<agent>` (here a copy of
    /// the script, a link on a real Mac) and `node` beside it.
    fn fake_install(script: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let node = bin.join("node");
        std::fs::write(&node, b"\xcf\xfa\xed\xfe fictional program").unwrap();
        let agent = bin.join("codex");
        std::fs::write(&agent, script).unwrap();
        (dir, agent, node)
    }

    #[test]
    fn a_node_script_starts_as_node_and_the_script() {
        let (_d, agent, node) = fake_install("#!/usr/bin/env node\n// fictional\n");
        let l = script_launcher(&agent, Some(OsStr::new(""))).unwrap();
        assert_eq!(l.program, node);
        assert_eq!(l.prefix, [agent.to_string_lossy().into_owned()]);
        assert!(l.is_safe());
        assert_eq!(
            l.argv(&["exec".into(), "-".into()]),
            [
                agent.to_string_lossy().into_owned(),
                "exec".into(),
                "-".into()
            ]
        );
        // The interpreter's own options come before the script.
        let (_d2, agent2, node2) =
            fake_install("#!/usr/bin/env -S node --no-warnings\n// fictional\n");
        let l2 = script_launcher(&agent2, None).unwrap();
        assert_eq!(l2.program, node2);
        assert_eq!(
            l2.prefix,
            [
                "--no-warnings".to_string(),
                agent2.to_string_lossy().into_owned()
            ]
        );
        assert!(l2.is_safe());
        // A direct interpreter path.
        let (_d3, agent3, node3) = fake_install("");
        std::fs::write(&agent3, format!("#!{}\n// fictional\n", node3.display())).unwrap();
        if node3.is_absolute() && node3.to_string_lossy().starts_with('/') {
            assert_eq!(script_launcher(&agent3, None).unwrap().program, node3);
        }
    }

    #[test]
    fn node_is_found_on_the_path_when_not_beside_the_script() {
        let (_d, agent, node) = fake_install("#!/usr/bin/env node\n");
        std::fs::remove_file(&node).unwrap();
        assert_eq!(script_launcher(&agent, Some(OsStr::new(""))), None);
        let elsewhere = tempfile::tempdir().unwrap();
        let other = elsewhere.path().join("node");
        std::fs::write(&other, b"x").unwrap();
        let path = std::env::join_paths([Path::new("relative"), elsewhere.path()]).unwrap();
        assert_eq!(script_launcher(&agent, Some(&path)).unwrap().program, other);
    }

    #[test]
    fn a_compiled_program_starts_directly() {
        let (_d, agent, _) = fake_install("");
        std::fs::write(&agent, b"\xcf\xfa\xed\xfe fictional").unwrap();
        assert_eq!(
            script_launcher(&agent, None),
            Some(Launcher::direct(agent.clone()))
        );
    }

    /// The no-shell property on every platform: no launcher Nostavio builds or accepts starts
    /// a shell (`sh -c`, `bash`, `cmd /c`, PowerShell) with the agent's arguments.
    #[test]
    fn no_launch_goes_through_a_shell() {
        for script in [
            "#!/bin/sh\nexec node \"$0.js\" \"$@\"\n",
            "#!/bin/bash\nnode x.js $*\n",
            "#!/usr/bin/env bash\n",
            "#!/usr/bin/env -S zsh -f\n",
            "#!/usr/bin/env\n",
            "#!relative/node\n",
        ] {
            let (_d, agent, _) = fake_install(script);
            assert_eq!(script_launcher(&agent, None), None, "{script:?}");
            assert_eq!(Launcher::direct(agent.clone()).through_shell(), cfg!(unix));
            if cfg!(unix) {
                assert!(!Launcher::direct(agent).is_safe(), "{script:?}");
            }
        }
        // A shell as the program, whatever its arguments: never safe, on any platform.
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "sh",
            "bash",
            "zsh",
            "fish",
            "cmd.exe",
            "CMD.EXE",
            "powershell.exe",
            "pwsh",
        ] {
            let p = dir.path().join(name);
            std::fs::write(&p, b"x").unwrap();
            for prefix in [vec![], vec!["-c".to_string()], vec!["/c".to_string()]] {
                let l = Launcher {
                    program: p.clone(),
                    prefix,
                };
                assert!(!l.is_safe(), "{name} {:?}", l.prefix);
            }
            assert!(runs_through_shell(&p), "{name}");
            assert_eq!(script_launcher(&p, None), None, "{name}");
        }
        // Every launcher the resolvers return is a program that is not a shell.
        let (_d, agent, _) = fake_install("#!/usr/bin/env node\n");
        let found = [
            script_launcher(&agent, None),
            launcher_for(&agent, None, None),
        ];
        for l in found.into_iter().flatten() {
            assert!(!is_shell_program(&l.program), "{l:?}");
            assert!(!l.through_shell(), "{l:?}");
        }
    }
}
