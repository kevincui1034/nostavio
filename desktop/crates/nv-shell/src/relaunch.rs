//! The arguments the window comes back with after an update.
//!
//! The update runs the new NSIS installer in update mode and exits; the installer relaunches
//! the window when it is given `/R`, with whatever follows `/ARGS` on its command line
//! (`installer.nsi` `.onInstSuccess`: `${GetOptions} $CMDLINE "/ARGS" $R0`, then
//! `nsis_tauri_utils::RunAsUser "$INSTDIR\nostavio.exe" "$R0"`). The updater plugin builds that
//! tail itself from the window's own arguments, but NSIS's `GetOptions` is not a Windows
//! argument parser: any `/` outside quotes starts the next installer option, `'` and `` ` ``
//! open quotes too, and a value that starts and ends with a quote loses both quotes. With the
//! plugin's quoting, `nostavio "--data-dir=C:\My data"` comes back as `--data-dir=C:\My` plus a
//! stray `data`, which the window refuses at start.
//!
//! So the shell switches the plugin's relaunch off (`restart_after_install(false)`) and passes
//! `/R /ARGS <args>` itself, built here: `--name=value` is split into `--name value` (the window
//! reads both the same way), and every argument that holds a space, a tab, a slash or a quote
//! character is double-quoted. When an argument cannot pass through `GetOptions` and come back
//! exactly (a `"` inside it, a name that would need quotes, text that is not Unicode), the window
//! is NOT relaunched at all: coming back without `--demo` or `--data-dir` would start the real
//! host on the real data folder. The tests below run every case through a port of `GetOptions`
//! and of the Windows argument rules and check the arguments come back unchanged.

use std::ffi::OsString;

/// The installer arguments that relaunch the window with `args` (the window's own arguments,
/// without the program name), or `None` when they cannot be carried exactly.
pub fn installer_args(args: &[OsString]) -> Option<Vec<String>> {
    let tokens = normalized(args)?;
    let mut out = vec!["/R".to_string(), "/ARGS".to_string()];
    for (i, t) in tokens.iter().enumerate() {
        if t.contains('"') {
            return None;
        }
        let quoted = needs_quotes(t);
        // The first token is always a `--name` (the window refuses anything else): quoted, its
        // quote would open the value and `GetOptions` would strip it with the last one's.
        if i == 0 && quoted {
            return None;
        }
        out.push(if quoted { quote(t) } else { t.clone() });
    }
    Some(out)
}

/// The window's arguments as separate tokens: `--name=value` becomes `--name`, `value` (unless the
/// value is empty or itself starts with `--`, which the inline form keeps apart from a flag).
fn normalized(args: &[OsString]) -> Option<Vec<String>> {
    let mut out = Vec::with_capacity(args.len());
    for a in args {
        let a = a.to_str()?.to_string();
        match a.strip_prefix("--").and_then(|rest| rest.split_once('=')) {
            Some((name, value))
                if !name.is_empty() && !value.is_empty() && !value.starts_with("--") =>
            {
                out.push(format!("--{name}"));
                out.push(value.to_string());
            }
            _ => out.push(a),
        }
    }
    Some(out)
}

/// Characters that end an argument for Windows (space, tab) or that `GetOptions` reads as an
/// option start (`/`) or a quote (`'`, `` ` ``) when they are outside double quotes.
fn needs_quotes(t: &str) -> bool {
    t.is_empty()
        || t.chars()
            .any(|c| matches!(c, ' ' | '\t' | '/' | '\'' | '`'))
}

/// Double quotes for the Windows argument rules: backslashes before the closing quote doubled
/// (an argument never holds `"`: `installer_args` refuses one).
fn quote(t: &str) -> String {
    let trailing = t.len() - t.trim_end_matches('\\').len();
    format!("\"{t}{}\"", "\\".repeat(trailing))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NSIS `FileFunc.nsh` `GetOptions` (NSIS 3.x, the bundler's 3.13), ported line for line:
    /// the option's first character is the delimiter; `"`, `'` and `` ` `` open and close quotes
    /// (only the one that opened them closes them); a delimiter outside quotes starts an option
    /// (names compared without case); the value runs to the next delimiter outside quotes or the
    /// end, spaces trimmed, and loses its quotes when it starts and ends with the same one.
    fn get_options(cmdline: &str, option: &str) -> Option<String> {
        let chars: Vec<char> = cmdline.chars().collect();
        let opt: Vec<char> = option.chars().collect();
        let (delim, name) = (opt[0], &opt[1..]);
        let mut s: Vec<char> = chars;
        let mut found = false;
        'begin: loop {
            let mut quote: Option<char> = None;
            let mut i = 0usize;
            loop {
                let Some(&c) = s.get(i) else {
                    if !found {
                        return None;
                    }
                    return Some(trim_right(&s[..i]));
                };
                if matches!(c, '"' | '\'' | '`') {
                    match quote {
                        None => {
                            quote = Some(c);
                            i += 1;
                            continue;
                        }
                        Some(q) if q == c => {
                            quote = None;
                            i += 1;
                            continue;
                        }
                        _ => {}
                    }
                }
                if quote.is_some() || c != delim {
                    i += 1;
                    continue;
                }
                if found {
                    return Some(trim_right(&s[..i]));
                }
                let at = i + 1;
                let candidate: String = s.iter().skip(at).take(name.len()).collect();
                let wanted: String = name.iter().collect();
                if candidate.is_empty() {
                    return None;
                }
                if !candidate.eq_ignore_ascii_case(&wanted) {
                    // As NSIS: the character after a delimiter that names another option is
                    // passed over without being looked at (`trimleft` steps once, `quote` again).
                    i += 2;
                    continue;
                }
                let mut rest: Vec<char> = s[at + name.len()..].to_vec();
                while rest.first() == Some(&' ') {
                    rest.remove(0);
                }
                s = rest;
                found = true;
                continue 'begin;
            }
        }
    }

    fn trim_right(v: &[char]) -> String {
        let mut t: String = v.iter().collect();
        while t.ends_with(' ') {
            t.pop();
        }
        let first = t.chars().next();
        let last = t.chars().last();
        if t.chars().count() >= 2 && first == last && matches!(first, Some('"' | '\'' | '`')) {
            let inner: String = t.chars().skip(1).take(t.chars().count() - 2).collect();
            return inner;
        }
        t
    }

    /// The Windows argument rules (the C runtime's and Rust's `std::env::args` on Windows) for
    /// what `RunAsUser` hands the new window after its program name.
    fn windows_args(tail: &str) -> Vec<String> {
        let mut out = Vec::new();
        let chars: Vec<char> = tail.chars().collect();
        let mut i = 0;
        loop {
            while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
                i += 1;
            }
            if i >= chars.len() {
                return out;
            }
            let mut arg = String::new();
            let mut quoted = false;
            while i < chars.len() {
                let c = chars[i];
                if c == '\\' {
                    let mut n = 0;
                    while i < chars.len() && chars[i] == '\\' {
                        n += 1;
                        i += 1;
                    }
                    if i < chars.len() && chars[i] == '"' {
                        arg.push_str(&"\\".repeat(n / 2));
                        if n % 2 == 1 {
                            arg.push('"');
                            i += 1;
                        }
                    } else {
                        arg.push_str(&"\\".repeat(n));
                    }
                    continue;
                }
                if c == '"' {
                    if quoted && chars.get(i + 1) == Some(&'"') {
                        arg.push('"');
                        i += 2;
                        continue;
                    }
                    quoted = !quoted;
                    i += 1;
                    continue;
                }
                if !quoted && (c == ' ' || c == '\t') {
                    break;
                }
                arg.push(c);
                i += 1;
            }
            out.push(arg);
        }
    }

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    /// What the installer's `$CMDLINE` is when the plugin starts it in passive update mode with
    /// our arguments, and what the relaunched window then receives.
    fn round_trip(args: &[&str]) -> Option<Vec<String>> {
        let tail = installer_args(&os(args))?;
        let cmdline = format!(
            "\"C:\\Users\\Juno\\AppData\\Local\\Temp\\Nostavio-0.2.0-updater-x1\\Nostavio-0.2.0-installer.exe\" /P /UPDATE {}",
            tail.join(" ")
        );
        assert!(
            get_options(&cmdline, "/R").is_some(),
            "relaunch asked: {cmdline}"
        );
        assert!(get_options(&cmdline, "/UPDATE").is_some(), "{cmdline}");
        assert!(get_options(&cmdline, "/P").is_some(), "{cmdline}");
        // Nothing in the window's arguments may reach the installer as an option of its own.
        for o in ["/D", "/S", "/NS"] {
            assert!(get_options(&cmdline, o).is_none(), "{o} leaked: {cmdline}");
        }
        let value = get_options(&cmdline, "/ARGS").unwrap_or_default();
        Some(windows_args(&value))
    }

    fn expect_same(args: &[&str], want: &[&str]) {
        assert_eq!(
            round_trip(args),
            Some(want.iter().map(|s| s.to_string()).collect()),
            "{args:?}"
        );
    }

    #[test]
    fn the_demo_and_a_data_folder_come_back_as_they_went() {
        expect_same(&[], &[]);
        expect_same(&["--demo"], &["--demo"]);
        expect_same(
            &["--demo", "--state", "empty", "--update", "live"],
            &["--demo", "--state", "empty", "--update", "live"],
        );
        expect_same(
            &["--data-dir", "C:\\tmp\\nv-x"],
            &["--data-dir", "C:\\tmp\\nv-x"],
        );
        expect_same(
            &[
                "--demo",
                "--data-dir",
                "C:\\Users\\Juno Vale\\Nostavio second",
            ],
            &[
                "--demo",
                "--data-dir",
                "C:\\Users\\Juno Vale\\Nostavio second",
            ],
        );
        expect_same(
            &["--data-dir", "C:/tmp/forward/slashes"],
            &["--data-dir", "C:/tmp/forward/slashes"],
        );
        expect_same(&["--data-dir", "D:\\data\\"], &["--data-dir", "D:\\data\\"]);
        expect_same(
            &["--data-dir", "D:\\my data\\"],
            &["--data-dir", "D:\\my data\\"],
        );
        expect_same(
            &["--connect", "100.64.0.7:7420"],
            &["--connect", "100.64.0.7:7420"],
        );
        expect_same(
            &["--data-dir", "C:\\Users\\O'Brien\\x"],
            &["--data-dir", "C:\\Users\\O'Brien\\x"],
        );
        expect_same(
            &["--demo", "--needs", "budget,consent", "--solo"],
            &["--demo", "--needs", "budget,consent", "--solo"],
        );
    }

    #[test]
    fn the_inline_form_is_split_so_its_spaces_survive() {
        // The case the plugin's own relaunch loses: one quoted argument that is the whole tail.
        expect_same(&["--data-dir=C:\\My data"], &["--data-dir", "C:\\My data"]);
        expect_same(
            &["--demo", "--state=empty"],
            &["--demo", "--state", "empty"],
        );
        // Kept inline where splitting would change the meaning.
        expect_same(&["--state=--x"], &["--state=--x"]);
        expect_same(&["--state="], &["--state="]);
    }

    #[test]
    fn an_installer_option_inside_an_argument_stays_an_argument() {
        expect_same(
            &["--data-dir", "C:\\x /D=C:\\evil"],
            &["--data-dir", "C:\\x /D=C:\\evil"],
        );
        expect_same(&["--note", "/S"], &["--note", "/S"]);
        expect_same(&["--note", "`a"], &["--note", "`a"]);
    }

    #[test]
    fn arguments_that_cannot_come_back_exactly_mean_no_relaunch() {
        assert_eq!(installer_args(&os(&["--data-dir", "C:\\a\"b"])), None);
        assert_eq!(installer_args(&os(&["--odd name"])), None);
        assert_eq!(installer_args(&os(&["--a/b"])), None);
    }

    #[test]
    fn the_port_of_get_options_reads_the_stock_examples() {
        // The examples in NSIS's own documentation of GetOptions.
        assert_eq!(get_options("/S /T", "/T").as_deref(), Some(""));
        assert_eq!(
            get_options(
                "-TMP=temp.tmp -INSTDIR=C:\\Program Files\\Common Files -SILENT=yes",
                "-INSTDIR="
            )
            .as_deref(),
            Some("C:\\Program Files\\Common Files")
        );
        assert_eq!(
            get_options(
                "/INSTDIR=\"C:/Program Files/Common Files\" /SILENT=yes",
                "/INSTDIR="
            )
            .as_deref(),
            Some("C:/Program Files/Common Files")
        );
        assert_eq!(get_options("/S", "/D"), None);
    }
}
