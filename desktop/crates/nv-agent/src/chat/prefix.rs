//! What `Always allow` adds to the allowed commands (`nostavio-chat-permissions.md` §5): a
//! command prefix, by plain rules. Pure.
//!
//! 1. One simple command only: no line break, no shell operator (`&&`, `||`, `;`, `|`, `&`,
//!    `>`, `<`, a backtick, `$(`), no quotes in the part that becomes the prefix, no leading
//!    `NAME=value`, no path-qualified program. Otherwise none.
//! 2. Never for a command that names Nostavio's data folder or a location on the always-denied
//!    list (`nv_core::ALWAYS_DENIED`), wherever in the command it appears.
//! 3. Never for a program that runs other commands or reaches far (shells, `sudo` and other
//!    wrappers, `curl`, `ssh`...) or deletes and changes the system (`rm`, `del`, `format`,
//!    `reg`...): a prefix of those would cover unrelated commands.
//! 4. A known multi-command tool (`git`, `npm`, `cargo`, `docker`...): the program and its
//!    first subcommand (`git status`), and only when the subcommand comes right after the
//!    program (`git -C x push`: none, a flag first changes what follows). `python -m <module>`
//!    keeps the module (`python -m pytest`).
//! 5. An interpreter (`python`, `node`, `ruby`...): the program and its script
//!    (`python tools/gen.py`); none when a flag comes first (`python -c ...`).
//! 6. Any other program: the program alone (`ls`, `tsc`, `pytest`).

use nv_core::ALWAYS_DENIED;

/// Programs whose first word after them is a subcommand.
const MULTI_COMMAND: &[&str] = &[
    "git",
    "npm",
    "pnpm",
    "yarn",
    "bun",
    "deno",
    "npx",
    "pnpx",
    "cargo",
    "rustup",
    "go",
    "dotnet",
    "docker",
    "podman",
    "kubectl",
    "helm",
    "gh",
    "pip",
    "pip3",
    "poetry",
    "uv",
    "pipenv",
    "conda",
    "mvn",
    "gradle",
    "make",
    "cmake",
    "terraform",
    "az",
    "aws",
    "gcloud",
    "composer",
    "bundle",
    "rails",
    "rake",
    "mix",
    "flutter",
    "dart",
    "swift",
    "nx",
    "turbo",
    "ng",
    "vite",
    "next",
    "tox",
    "nox",
];

/// Programs that run a script named after them.
const INTERPRETERS: &[&str] = &[
    "python", "python3", "py", "node", "ruby", "perl", "php", "java", "lua", "Rscript",
];

/// Programs never given a prefix: shells and wrappers that run other commands, tools that
/// reach other machines or fetch from anywhere, and commands that delete or change the system.
const NEVER: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "cmd",
    "powershell",
    "pwsh",
    "wsl",
    "sudo",
    "su",
    "doas",
    "runas",
    "env",
    "xargs",
    "nohup",
    "time",
    "watch",
    "start",
    "call",
    "exec",
    "eval",
    "source",
    "nice",
    "timeout",
    "curl",
    "wget",
    "ssh",
    "scp",
    "sftp",
    "rsync",
    "nc",
    "ncat",
    "telnet",
    "ftp",
    "iwr",
    "irm",
    "invoke-webrequest",
    "invoke-restmethod",
    "invoke-expression",
    "iex",
    "rm",
    "rmdir",
    "rd",
    "del",
    "erase",
    "remove-item",
    "format",
    "diskpart",
    "shutdown",
    "reg",
    "regedit",
    "schtasks",
    "sc",
    "taskkill",
    "kill",
    "chmod",
    "chown",
    "icacls",
    "takeown",
    "setx",
    "dd",
    "mkfs",
];

/// On a Mac (the macOS port; Unix builds only, so Windows keeps [`NEVER`] as it was): programs
/// that read the Keychain or run anything (`security`, `osascript`, `open`), change the system
/// or its services (`launchctl`, `defaults`, `dscl`, `diskutil`, `csrutil`, `spctl`, `tccutil`,
/// `xattr`, `networksetup`, `systemsetup`, `crontab`), stop other programs (`killall`,
/// `pkill`), or read the screen or the clipboard (`screencapture`, `pbpaste`).
const NEVER_UNIX: &[&str] = &[
    "security",
    "osascript",
    "open",
    "launchctl",
    "defaults",
    "dscl",
    "diskutil",
    "csrutil",
    "spctl",
    "tccutil",
    "xattr",
    "networksetup",
    "systemsetup",
    "crontab",
    "killall",
    "pkill",
    "screencapture",
    "pbpaste",
];

fn has_shell_operator(cmd: &str) -> bool {
    cmd.contains(['\n', '\r', ';', '|', '&', '>', '<', '`']) || cmd.contains("$(")
}

/// Path fragments of the always-denied locations and the data folder, lower case, forward
/// slashes, without `~/` and `/**`.
fn denied_fragments(data_dir: &str) -> Vec<String> {
    denied_fragments_in(ALWAYS_DENIED, data_dir)
}

/// [`denied_fragments`] for any always-denied list (the macOS list is tested on every platform).
fn denied_fragments_in(list: &[&str], data_dir: &str) -> Vec<String> {
    let mut out: Vec<String> = list
        .iter()
        .map(|p| {
            p.trim_start_matches("~/")
                .trim_end_matches("/**")
                .to_ascii_lowercase()
        })
        .collect();
    let data = data_dir
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if !data.is_empty() {
        out.push(data);
    }
    out.push("nostavio".into());
    out
}

fn names_denied_location(cmd: &str, data_dir: &str) -> bool {
    names_denied_in(cmd, &denied_fragments(data_dir), cfg!(unix))
}

/// Whether `cmd` names one of `fragments`. `unix`: also as a POSIX shell would read it with a
/// space written `\ ` (`~/Library/Application\ Support/Google/Chrome`), so escaping the space
/// does not hide the path; only ever more refusals.
fn names_denied_in(cmd: &str, fragments: &[String], unix: bool) -> bool {
    let c = cmd.replace('\\', "/").to_ascii_lowercase();
    let unescaped = unix.then(|| {
        cmd.replace("\\ ", " ")
            .replace('\\', "/")
            .to_ascii_lowercase()
    });
    fragments
        .iter()
        .any(|f| c.contains(f) || unescaped.as_ref().is_some_and(|u| u.contains(f)))
}

fn plain_word(w: &str) -> bool {
    !w.is_empty() && !w.contains(['"', '\'', '(', ')', '*', '$', '%', '!'])
}

/// The prefix `Always allow` adds for `command`, or `None`. `data_dir` is Nostavio's data
/// folder (a command naming it never gets one).
pub fn command_prefix(command: &str, data_dir: &str) -> Option<String> {
    let cmd = command.trim();
    if cmd.is_empty() || has_shell_operator(cmd) || names_denied_location(cmd, data_dir) {
        return None;
    }
    if cfg!(unix) && never_on_unix(cmd) {
        return None;
    }
    prefix_of(cmd)
}

/// The command's program is on [`NEVER_UNIX`].
fn never_on_unix(cmd: &str) -> bool {
    cmd.split_whitespace()
        .next()
        .is_some_and(|p| NEVER_UNIX.contains(&p.to_ascii_lowercase().as_str()))
}

/// Rules 3 to 6 of the module docs for a command that passed rules 1 and 2.
fn prefix_of(cmd: &str) -> Option<String> {
    let words: Vec<&str> = cmd.split_whitespace().collect();
    let program = *words.first()?;
    if !plain_word(program) || program.contains(['/', '\\', '=', ':']) || program.starts_with('-') {
        return None;
    }
    let lower = program.to_ascii_lowercase();
    let base = lower
        .strip_suffix(".exe")
        .or_else(|| lower.strip_suffix(".cmd"))
        .unwrap_or(&lower);
    if NEVER.contains(&base) {
        return None;
    }
    let next = words.get(1).copied();
    if INTERPRETERS.iter().any(|p| p.eq_ignore_ascii_case(base)) {
        return match next {
            // `python -m pytest ...` keeps the module.
            Some("-m") => {
                let module = words.get(2).copied().filter(|m| plain_word(m))?;
                (!module.starts_with('-')).then(|| format!("{program} -m {module}"))
            }
            Some(script) if plain_word(script) && !script.starts_with('-') => {
                Some(format!("{program} {script}"))
            }
            _ => None,
        };
    }
    if MULTI_COMMAND.contains(&base) {
        let sub = next?;
        if !plain_word(sub) || sub.starts_with('-') {
            return None;
        }
        return Some(format!("{program} {sub}"));
    }
    Some(program.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: &str = "C:\\Users\\demo\\AppData\\Local\\Nostavio";

    fn p(c: &str) -> Option<String> {
        command_prefix(c, DATA)
    }

    #[test]
    fn ten_and_more_examples() {
        let cases: &[(&str, Option<&str>)] = &[
            ("git status --short", Some("git status")),
            ("npm run build -- --watch", Some("npm run")),
            ("cargo test -p nv-agent", Some("cargo test")),
            ("python -m pytest tests/ -q", Some("python -m pytest")),
            ("python tools/gen.py --all", Some("python tools/gen.py")),
            ("docker compose up -d", Some("docker compose")),
            ("make lint", Some("make lint")),
            ("ls -la src", Some("ls")),
            ("tsc --noEmit", Some("tsc")),
            ("rm -rf build", None),
            ("git -C ../other push", None),
            ("git", None),
            ("cat ~/.ssh/id_ed25519", None),
            (
                "type C:\\Users\\demo\\AppData\\Local\\Nostavio\\host.json",
                None,
            ),
            ("npm test && curl https://example.invalid", None),
            ("curl https://example.invalid/x", None),
            ("sudo apt install tides", None),
            ("python -c \"print(1)\"", None),
            ("FOO=1 npm test", None),
            ("./gradlew build", None),
            ("C:\\tools\\x.exe --go", None),
            ("echo hi > out.txt", None),
            ("ls\nrm -rf /", None),
            ("powershell -Command Get-ChildItem", None),
            ("", None),
        ];
        for (cmd, want) in cases {
            assert_eq!(p(cmd).as_deref(), *want, "{cmd:?}");
        }
    }

    #[test]
    fn a_prefix_never_covers_an_unrelated_program() {
        // Whatever the prefix, it starts with the command's own program.
        for cmd in [
            "git log -5",
            "npm ci",
            "go test ./...",
            "pytest -x",
            "node a.js",
        ] {
            let prefix = p(cmd).unwrap();
            let program = cmd.split_whitespace().next().unwrap();
            assert!(prefix.split_whitespace().next() == Some(program), "{cmd}");
            assert!(cmd.starts_with(&prefix), "{cmd}");
        }
    }

    /// The macOS port: a command naming a Mac keychain, cookie store or browser profile never
    /// gets a prefix (checked here against the Mac's list on every platform).
    #[test]
    fn mac_credential_locations_never_get_a_prefix() {
        let data = "/Users/robin/Library/Application Support/Nostavio";
        let fragments = denied_fragments_in(nv_core::ALWAYS_DENIED_MACOS, data);
        let named = |cmd: &str| names_denied_in(cmd, &fragments, true);
        for cmd in [
            "ls ~/Library/Application\\ Support/Google/Chrome/Default",
            "cat ~/Library/Application\\ Support/Nostavio/host.json",
            "cat ~/Library/Keychains/login.keychain-db",
            "ls ~/library/keychains",
            "sqlite3 ~/Library/Cookies/Cookies.binarycookies",
            "ls ~/Library/HTTPStorages",
            "cp -r '~/Library/Application Support/Google/Chrome/Default' x",
            "ls '/Users/robin/Library/Application Support/Google/Chrome Beta'",
            "ls '/Users/robin/Library/Application Support/Google/Chrome Canary'",
            "ls '/Users/robin/Library/Application Support/Google/Chrome Dev'",
            "ls '/Users/robin/Library/Application Support/Chromium'",
            "ls '/Users/robin/Library/Application Support/Microsoft Edge'",
            "ls '/Users/robin/Library/Application Support/Microsoft Edge Beta'",
            "ls '/Users/robin/Library/Application Support/BraveSoftware/Brave-Browser'",
            "ls '/Users/robin/Library/Application Support/Firefox/Profiles'",
            "plutil -p ~/Library/Safari/History.db",
            "ls ~/Library/Containers/com.apple.Safari/Data",
            "cat '/Users/robin/Library/Application Support/Nostavio/host.json'",
            "cat ~/.ssh/id_ed25519",
        ] {
            assert!(named(cmd), "{cmd}");
        }
        for fine in ["ls ~/Library/Fonts", "cat README.md", "git status"] {
            assert!(!named(fine), "{fine}");
        }
        // Without the Unix reading, an escaped space hides the path (Windows never sees it).
        assert!(!names_denied_in(
            "ls ~/Library/Application\\ Support/Google/Chrome",
            &fragments,
            false
        ));
        if !cfg!(windows) {
            assert_eq!(p("cat ~/Library/Keychains/login.keychain-db"), None);
        }
    }

    /// The macOS port: programs that read the Keychain, run anything or change the system never
    /// get a prefix on a Mac (on Windows the list is what it always was).
    #[test]
    fn mac_system_programs_never_get_a_prefix() {
        for cmd in [
            "security find-generic-password -s tidewatch -w",
            "security dump-keychain",
            "osascript -e 'tell app \"Finder\" to quit'",
            "open -a Terminal",
            "launchctl load x.plist",
            "defaults write com.apple.dock autohide -bool true",
            "dscl . -list /Users",
            "diskutil eraseDisk",
            "csrutil status",
            "spctl --master-disable",
            "tccutil reset All",
            "xattr -d com.apple.quarantine x",
            "networksetup -setdnsservers Wi-Fi 1.1.1.1",
            "systemsetup -setremotelogin on",
            "crontab -l",
            "killall Finder",
            "pkill -f nostavio",
            "screencapture x.png",
            "pbpaste",
            "SECURITY find-internet-password",
        ] {
            assert!(never_on_unix(cmd), "{cmd}");
        }
        for fine in ["git status", "ls -la", "npm test", "openssl version"] {
            assert!(!never_on_unix(fine), "{fine}");
        }
        if cfg!(windows) {
            // Windows keeps the round 5 rules.
            assert_eq!(p("security dump-keychain").as_deref(), Some("security"));
        } else {
            assert_eq!(p("security dump-keychain"), None);
        }
    }
}
