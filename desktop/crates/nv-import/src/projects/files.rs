//! What the finder and the fact card make of a file or folder by its name alone: project
//! markers, folders never entered, secret-looking files never opened, generated and vendored
//! files not counted, and the extension-to-language table. Plain data with small lookups.

/// Folders the finder and the fact card never enter: dependencies, build output, caches, tool
/// state and system folders (compared ignoring ASCII case). `ScanRules::skip` adds to it.
#[rustfmt::skip]
pub const SKIP_DIRS: &[&str] = &[
    // Dependencies and vendored trees.
    "node_modules", "bower_components", "jspm_packages", "vendor", "third_party", "third-party",
    "deps", "Pods", "Carthage", "packages", "site-packages", "venv", "env", ".venv",
    // Build output and caches.
    "target", "dist", "build", "out", "bin", "obj", "_build", ".next", ".nuxt", ".svelte-kit",
    ".turbo", ".cache", ".parcel-cache", ".angular", ".expo", ".dart_tool", ".gradle",
    ".terraform", ".serverless", "__pycache__", ".tox", ".mypy_cache", ".pytest_cache",
    ".ruff_cache", "coverage", "htmlcov", "DerivedData", ".ipynb_checkpoints",
    // Version control and editor state.
    ".git", ".hg", ".svn", ".idea", ".vs", ".vscode",
    // System and profile folders.
    "AppData", "Application Data", "Library", "$RECYCLE.BIN", "System Volume Information",
    "Windows", "Program Files", "Program Files (x86)", "ProgramData",
];

/// `SKIP_DIRS` entries the fact card does enter inside a project (a monorepo's `packages/` holds
/// its own code; `bin/` and `env/` are often source). The finder still never enters them.
const PROJECT_DIRS: &[&str] = &["packages", "bin", "env"];

/// Hidden folders the fact card enters (their files are markers: CI workflows, Storybook).
const HIDDEN_KEPT: &[&str] = &[
    ".github",
    ".circleci",
    ".storybook",
    ".gitlab",
    ".devcontainer",
];

/// Whether the finder skips a folder by name: [`SKIP_DIRS`], `extra` (`ScanRules::skip`), and
/// every hidden folder (`.cache`, `.cargo`...).
pub fn finder_skips(name: &str, extra: &[String]) -> bool {
    name.starts_with('.')
        || SKIP_DIRS.iter().any(|s| s.eq_ignore_ascii_case(name))
        || extra.iter().any(|s| s.trim().eq_ignore_ascii_case(name))
}

/// Whether the fact card's walk skips a folder inside a project.
pub fn card_skips(name: &str, extra: &[String]) -> bool {
    if name.starts_with('.') {
        return !HIDDEN_KEPT.iter().any(|h| h.eq_ignore_ascii_case(name));
    }
    if PROJECT_DIRS.iter().any(|p| p.eq_ignore_ascii_case(name)) {
        return extra.iter().any(|s| s.trim().eq_ignore_ascii_case(name));
    }
    SKIP_DIRS.iter().any(|s| s.eq_ignore_ascii_case(name))
        || extra.iter().any(|s| s.trim().eq_ignore_ascii_case(name))
}

/// Manifest names that make a folder a project (compared ignoring ASCII case).
#[rustfmt::skip]
const MARKER_NAMES: &[&str] = &[
    "package.json", "pyproject.toml", "requirements.txt", "setup.py", "Pipfile",
    "environment.yml", "Cargo.toml", "go.mod", "pom.xml", "build.gradle", "build.gradle.kts",
    "Gemfile", "pubspec.yaml", "composer.json", "mix.exs", "Package.swift", "CMakeLists.txt",
    "DESCRIPTION",
];

/// Extensions (no dot) whose files at a folder's top level make it a project.
const MARKER_EXTS: &[&str] = &["csproj", "sln", "fsproj", "ipynb"];

/// Whether a file at a folder's top level marks the folder as a project.
pub fn is_project_marker_file(name: &str) -> bool {
    MARKER_NAMES.iter().any(|m| m.eq_ignore_ascii_case(name))
        || extension(name).is_some_and(|e| MARKER_EXTS.contains(&e.as_str()))
}

/// The lower-case extension of a file name, without the dot.
pub fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_ascii_lowercase())
}

/// Exact names (lower case) of files that may hold secrets: never opened, never counted.
#[rustfmt::skip]
const SECRET_NAMES: &[&str] = &[
    ".env", ".envrc", ".npmrc", ".pypirc", ".netrc", "_netrc", ".git-credentials", ".htpasswd",
    ".pgpass", ".dockercfg", "credentials", "known_hosts", "authorized_keys", "id_rsa", "id_dsa",
    "id_ecdsa", "id_ed25519", "google-services.json", "googleservice-info.plist",
    "terraform.tfstate", "terraform.tfstate.backup", "keystore.properties", "local.settings.json",
    "appsettings.development.json", "secrets.json", "secrets.yaml", "secrets.yml", "secrets.toml",
    "service-account.json",
];

/// Extensions (lower case) of key, certificate, vault and state files.
#[rustfmt::skip]
const SECRET_EXTS: &[&str] = &[
    "pem", "key", "p12", "pfx", "jks", "keystore", "ppk", "kdbx", "asc", "gpg", "pgp", "ovpn",
    "der", "crt", "cer", "tfstate", "tfvars", "env",
];

/// Words that make a file name secret-looking wherever they appear in it.
const SECRET_WORDS: &[&str] = &[
    "secret",
    "credential",
    "password",
    "passwd",
    "private_key",
    "privatekey",
    "apikey",
    "api_key",
    "id_rsa",
    "id_ed25519",
];

/// Whether a file name looks like it holds a secret (`.env`, `.env.local`, `prod.key`,
/// `db-credentials.json`, `id_rsa.pub`...). Such a file is never opened, read or counted.
pub fn is_secret_looking(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    SECRET_NAMES.contains(&n.as_str())
        || n.starts_with(".env.")
        || extension(&n).is_some_and(|e| SECRET_EXTS.contains(&e.as_str()))
        || SECRET_WORDS.iter().any(|w| n.contains(w))
}

/// Lock files: dependency resolution output, never counted.
#[rustfmt::skip]
const LOCK_FILES: &[&str] = &[
    "package-lock.json", "npm-shrinkwrap.json", "yarn.lock", "pnpm-lock.yaml", "bun.lockb",
    "bun.lock", "cargo.lock", "poetry.lock", "pipfile.lock", "pdm.lock", "uv.lock",
    "gemfile.lock", "composer.lock", "go.sum", "pubspec.lock", "mix.lock", "packages.lock.json",
    "gradle.lockfile", "flake.lock", "podfile.lock", "package.resolved",
];

/// Name endings of generated, minified or bundled files (lower case), never counted.
#[rustfmt::skip]
const GENERATED_SUFFIXES: &[&str] = &[
    ".min.js", ".min.css", ".min.mjs", ".bundle.js", ".chunk.js", ".map", ".pb.go", ".pb.gw.go",
    "_pb2.py", "_pb2_grpc.py", "_pb2.pyi", ".pb.cc", ".pb.h", "_pb.js", "_pb.d.ts",
    "_grpc_pb.js", "_grpc_pb.d.ts", ".pb.swift", ".g.dart", ".freezed.dart", ".mocks.dart",
    ".g.cs", ".designer.cs", ".generated.cs", ".generated.ts", ".generated.js", ".d.ts",
    ".snap", ".lock",
];

/// Whether a file is generated, minified, bundled or a lock file (by name).
pub fn is_generated(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    LOCK_FILES.contains(&n.as_str()) || GENERATED_SUFFIXES.iter().any(|s| n.ends_with(s))
}

/// File extensions (lower case, no dot) to the language they are written in, as GitHub and the
/// vocabulary spell it.
#[rustfmt::skip]
pub const LANGUAGES: &[(&str, &str)] = &[
    ("rs", "Rust"), ("ts", "TypeScript"), ("tsx", "TypeScript"), ("mts", "TypeScript"),
    ("cts", "TypeScript"), ("js", "JavaScript"), ("jsx", "JavaScript"), ("mjs", "JavaScript"),
    ("cjs", "JavaScript"), ("py", "Python"), ("pyi", "Python"), ("pyw", "Python"),
    ("ipynb", "Jupyter Notebook"), ("go", "Go"), ("java", "Java"), ("kt", "Kotlin"),
    ("kts", "Kotlin"), ("rb", "Ruby"), ("rake", "Ruby"), ("php", "PHP"), ("swift", "Swift"),
    ("c", "C"), ("h", "C"), ("cpp", "C++"), ("cc", "C++"), ("cxx", "C++"), ("hpp", "C++"),
    ("hh", "C++"), ("hxx", "C++"), ("cs", "C#"), ("fs", "F#"), ("fsx", "F#"), ("vb", "Visual Basic"),
    ("scala", "Scala"), ("sc", "Scala"), ("sql", "SQL"), ("html", "HTML"), ("htm", "HTML"),
    ("css", "CSS"), ("scss", "CSS"), ("sass", "CSS"), ("less", "CSS"), ("sh", "Bash"),
    ("bash", "Bash"), ("zsh", "Bash"), ("ps1", "PowerShell"), ("psm1", "PowerShell"),
    ("psd1", "PowerShell"), ("r", "R"), ("rmd", "R"), ("dart", "Dart"), ("ex", "Elixir"),
    ("exs", "Elixir"), ("erl", "Erlang"), ("lua", "Lua"), ("hs", "Haskell"), ("zig", "Zig"),
    ("clj", "Clojure"), ("cljs", "Clojure"), ("cljc", "Clojure"), ("pl", "Perl"), ("pm", "Perl"),
    ("ml", "OCaml"), ("mli", "OCaml"), ("jl", "Julia"), ("vue", "Vue"), ("svelte", "Svelte"),
    ("tf", "HCL"), ("hcl", "HCL"), ("sol", "Solidity"), ("groovy", "Groovy"), ("gradle", "Groovy"),
    ("elm", "Elm"), ("m", "Objective-C"), ("mm", "Objective-C"), ("asm", "Assembly"),
    ("f90", "Fortran"), ("cu", "CUDA"), ("proto", "Protocol Buffers"), ("graphql", "GraphQL"),
];

/// The language of a file name by its extension.
pub fn language_of(name: &str) -> Option<&'static str> {
    let ext = extension(name)?;
    LANGUAGES.iter().find(|(e, _)| *e == ext).map(|(_, l)| *l)
}

/// Text extensions counted besides the languages (docs, config, data as text).
#[rustfmt::skip]
const TEXT_EXTS: &[&str] = &[
    "md", "markdown", "rst", "txt", "adoc", "json", "jsonc", "json5", "yaml", "yml", "toml",
    "xml", "ini", "cfg", "conf", "properties", "csv", "tsv", "svg", "csproj", "fsproj", "vbproj",
    "sln", "props", "targets", "gemspec", "plist", "cmake", "mk", "dockerfile", "prisma", "tex",
    "bat", "cmd", "editorconfig", "gitignore", "gitattributes", "lock",
];

/// File names without a telling extension that are text.
#[rustfmt::skip]
const TEXT_NAMES: &[&str] = &[
    "dockerfile", "makefile", "gemfile", "rakefile", "procfile", "jenkinsfile", "pipfile",
    "readme", "license", "licence", "copying", "description", "namespace", "brewfile", "justfile",
    "vagrantfile", "workspace", "build", "codeowners", ".gitignore", ".gitattributes",
    ".dockerignore", ".editorconfig", "gradlew", "mvnw",
];

/// Whether a file is counted as text (and its lines counted): a language, a known text
/// extension, or a known text name.
pub fn is_text(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if TEXT_NAMES.contains(&n.as_str()) || n.starts_with("dockerfile.") {
        return true;
    }
    match extension(&n) {
        Some(e) => language_of(&n).is_some() || TEXT_EXTS.contains(&e.as_str()),
        None => false,
    }
}

/// A README at a project's top level (`README.md`, `readme.rst`, `README`).
pub fn is_readme(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == "readme"
        || [
            "readme.md",
            "readme.markdown",
            "readme.rst",
            "readme.txt",
            "readme.adoc",
        ]
        .contains(&n.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_looking_names() {
        for n in [
            ".env",
            ".env.local",
            "prod.key",
            "server.pem",
            "db-credentials.json",
            "id_rsa.pub",
            "my_secrets.txt",
            "terraform.tfstate",
            "prod.tfvars",
        ] {
            assert!(is_secret_looking(n), "{n}");
        }
        for n in [
            "main.rs",
            "README.md",
            "keyboard.ts",
            "tokenizer.py",
            "package.json",
        ] {
            assert!(!is_secret_looking(n), "{n}");
        }
    }

    #[test]
    fn generated_and_text() {
        assert!(is_generated("vendor.min.js"));
        assert!(is_generated("service.pb.go"));
        assert!(is_generated("package-lock.json"));
        assert!(!is_generated("main.go"));
        assert!(is_text("main.go") && is_text("Dockerfile") && is_text("README.md"));
        assert!(!is_text("logo.png"));
        assert_eq!(language_of("page.tsx"), Some("TypeScript"));
        assert_eq!(language_of("Makefile"), None);
    }

    #[test]
    fn markers_and_skips() {
        assert!(is_project_marker_file("Cargo.toml"));
        assert!(is_project_marker_file("LanternDesk.csproj"));
        assert!(is_project_marker_file("tide-model.ipynb"));
        assert!(!is_project_marker_file("notes.md"));
        assert!(finder_skips("node_modules", &[]));
        assert!(finder_skips(".cache", &[]));
        assert!(finder_skips("Archive", &["archive".to_string()]));
        assert!(!finder_skips("code", &[]));
        assert!(!card_skips(".github", &[]) && card_skips(".git", &[]));
        assert!(!card_skips("packages", &[]) && card_skips("node_modules", &[]));
    }
}
