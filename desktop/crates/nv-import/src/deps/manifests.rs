//! One reader per manifest format: package names out, nothing else. Each parses its format
//! properly (JSON, TOML, YAML and XML through real parsers; the PEP 508 requirements grammar,
//! `go.mod`, Gradle scripts, Gemfiles and `mix.exs` by their own grammar) and never runs or
//! evaluates anything. A broken JSON, TOML, YAML or XML manifest is
//! [`ImportError::Unreadable`]; the line-based formats read what they can.
//!
//! Errors name the file, never its contents.

use std::sync::LazyLock;

use nv_core::Ecosystem;
use regex::Regex;

use crate::ImportError;

/// A manifest format this module reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    PackageJson,
    Pyproject,
    Requirements,
    SetupPy,
    SetupCfg,
    Pipfile,
    CondaEnv,
    Cargo,
    GoMod,
    Pom,
    Gradle,
    GradleCatalog,
    DotnetProject,
    PackagesConfig,
    Gemfile,
    Gemspec,
    Pubspec,
    Composer,
    Mix,
}

fn last_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn kind_of(path: &str) -> Option<Kind> {
    let p = path.replace('\\', "/").to_ascii_lowercase();
    let name = last_name(&p);
    Some(match name {
        "package.json" => Kind::PackageJson,
        "pyproject.toml" => Kind::Pyproject,
        "setup.py" => Kind::SetupPy,
        "setup.cfg" => Kind::SetupCfg,
        "pipfile" => Kind::Pipfile,
        "environment.yml" | "environment.yaml" => Kind::CondaEnv,
        "cargo.toml" => Kind::Cargo,
        "go.mod" => Kind::GoMod,
        "pom.xml" => Kind::Pom,
        "build.gradle" | "build.gradle.kts" => Kind::Gradle,
        "directory.packages.props" | "directory.build.props" => Kind::DotnetProject,
        "packages.config" => Kind::PackagesConfig,
        "gemfile" => Kind::Gemfile,
        "pubspec.yaml" => Kind::Pubspec,
        "composer.json" => Kind::Composer,
        "mix.exs" => Kind::Mix,
        _ if name.ends_with(".versions.toml") => Kind::GradleCatalog,
        _ if name.ends_with(".csproj")
            || name.ends_with(".fsproj")
            || name.ends_with(".vbproj") =>
        {
            Kind::DotnetProject
        }
        _ if name.ends_with(".gemspec") => Kind::Gemspec,
        _ if (name.starts_with("requirements") || name.ends_with("requirements.txt"))
            && (name.ends_with(".txt") || name.ends_with(".in")) =>
        {
            Kind::Requirements
        }
        _ if p.contains("requirements/") && name.ends_with(".txt") => Kind::Requirements,
        _ => return None,
    })
}

/// Whether `path` (a file name or a relative path) is a dependency manifest this module reads.
pub fn is_manifest_name(path: &str) -> bool {
    kind_of(path).is_some()
}

fn unreadable(path: &str, what: &str) -> ImportError {
    ImportError::Unreadable(format!("{} is not valid {what}", last_name(path)))
}

/// The packages a manifest depends on, as `(ecosystem, name as written)`, in file order. The
/// caller maps them to skills through the table ([`super::skills_of_packages`]).
pub fn dependencies_of(
    path: &str,
    contents: &str,
) -> Result<Vec<(Ecosystem, String)>, ImportError> {
    let Some(kind) = kind_of(path) else {
        return Err(ImportError::Unsupported(format!(
            "{} is not a manifest the project reader knows",
            last_name(path)
        )));
    };
    let text = contents.trim_start_matches('\u{feff}');
    let (eco, names) = match kind {
        Kind::PackageJson => (Ecosystem::Npm, package_json(path, text)?),
        Kind::Pyproject => (Ecosystem::PyPi, pyproject(path, text)?),
        Kind::Requirements => (Ecosystem::PyPi, requirements(text)),
        Kind::SetupPy => (Ecosystem::PyPi, setup_py(text)),
        Kind::SetupCfg => (Ecosystem::PyPi, setup_cfg(text)),
        Kind::Pipfile => (Ecosystem::PyPi, pipfile(path, text)?),
        Kind::CondaEnv => (Ecosystem::PyPi, conda_env(path, text)?),
        Kind::Cargo => (Ecosystem::Crates, cargo_toml(path, text)?),
        Kind::GoMod => (Ecosystem::Go, go_mod(text)),
        Kind::Pom => (Ecosystem::Maven, pom(path, text)?),
        Kind::Gradle => (Ecosystem::Maven, gradle(text)),
        Kind::GradleCatalog => (Ecosystem::Maven, gradle_catalog(path, text)?),
        Kind::DotnetProject => (Ecosystem::NuGet, dotnet_project(path, text)?),
        Kind::PackagesConfig => (Ecosystem::NuGet, packages_config(path, text)?),
        Kind::Gemfile => (Ecosystem::RubyGems, gemfile(text)),
        Kind::Gemspec => (Ecosystem::RubyGems, gemspec(text)),
        Kind::Pubspec => (Ecosystem::Pub, pubspec(path, text)?),
        Kind::Composer => (Ecosystem::Composer, composer(path, text)?),
        Kind::Mix => (Ecosystem::Hex, mix_exs(text)),
    };
    let mut out: Vec<(Ecosystem, String)> = Vec::new();
    for n in names {
        let n = n.trim().to_string();
        if !n.is_empty() && !out.iter().any(|(_, have)| have == &n) {
            out.push((eco, n));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// JSON: npm and Composer

fn json(path: &str, text: &str) -> Result<serde_json::Value, ImportError> {
    serde_json::from_str(text).map_err(|_| unreadable(path, "JSON"))
}

fn json_keys(v: &serde_json::Value, sections: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for s in sections {
        if let Some(obj) = v.get(*s).and_then(|d| d.as_object()) {
            out.extend(obj.keys().cloned());
        }
    }
    out
}

fn package_json(path: &str, text: &str) -> Result<Vec<String>, ImportError> {
    let v = json(path, text)?;
    Ok(json_keys(
        &v,
        &[
            "dependencies",
            "devDependencies",
            "peerDependencies",
            "optionalDependencies",
        ],
    ))
}

fn composer(path: &str, text: &str) -> Result<Vec<String>, ImportError> {
    let v = json(path, text)?;
    Ok(json_keys(&v, &["require", "require-dev"])
        .into_iter()
        .filter(|k| {
            let k = k.to_ascii_lowercase();
            k != "php"
                && !k.starts_with("ext-")
                && !k.starts_with("lib-")
                && !k.starts_with("composer-")
                && k.contains('/')
        })
        .collect())
}

// ---------------------------------------------------------------------------------------------
// TOML: pyproject, Pipfile, Cargo, Gradle version catalogs

fn toml_table(path: &str, text: &str) -> Result<toml::Table, ImportError> {
    toml::from_str::<toml::Table>(text).map_err(|_| unreadable(path, "TOML"))
}

fn get<'a>(t: &'a toml::Table, dotted: &str) -> Option<&'a toml::Value> {
    let mut parts = dotted.split('.');
    let mut cur = t.get(parts.next()?)?;
    for p in parts {
        cur = cur.as_table()?.get(p)?;
    }
    Some(cur)
}

/// Requirement strings in an array value (`["fastapi[all]>=0.110", ...]`).
fn spec_array(v: Option<&toml::Value>) -> Vec<String> {
    v.and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .filter_map(requirement_name)
                .collect()
        })
        .unwrap_or_default()
}

/// Every array of requirement strings in a table of arrays (`[project.optional-dependencies]`).
fn spec_arrays(v: Option<&toml::Value>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(t) = v.and_then(|v| v.as_table()) {
        for (_, arr) in t {
            out.extend(spec_array(Some(arr)));
        }
    }
    out
}

fn table_keys(v: Option<&toml::Value>) -> Vec<String> {
    v.and_then(|v| v.as_table())
        .map(|t| t.keys().cloned().collect())
        .unwrap_or_default()
}

fn pyproject(path: &str, text: &str) -> Result<Vec<String>, ImportError> {
    let t = toml_table(path, text)?;
    let mut out = Vec::new();
    out.extend(spec_array(get(&t, "project.dependencies")));
    out.extend(spec_arrays(get(&t, "project.optional-dependencies")));
    out.extend(spec_arrays(get(&t, "dependency-groups")));
    out.extend(spec_arrays(get(&t, "tool.pdm.dev-dependencies")));
    out.extend(spec_array(get(&t, "tool.uv.dev-dependencies")));
    let poetry = |keys: Vec<String>| {
        keys.into_iter()
            .filter(|k| !k.eq_ignore_ascii_case("python"))
            .collect::<Vec<_>>()
    };
    out.extend(poetry(table_keys(get(&t, "tool.poetry.dependencies"))));
    out.extend(poetry(table_keys(get(&t, "tool.poetry.dev-dependencies"))));
    if let Some(groups) = get(&t, "tool.poetry.group").and_then(|g| g.as_table()) {
        for (_, g) in groups {
            if let Some(g) = g.as_table() {
                out.extend(poetry(table_keys(g.get("dependencies"))));
            }
        }
    }
    Ok(out)
}

fn pipfile(path: &str, text: &str) -> Result<Vec<String>, ImportError> {
    let t = toml_table(path, text)?;
    let mut out = table_keys(t.get("packages"));
    out.extend(table_keys(t.get("dev-packages")));
    Ok(out)
}

/// The crates of one dependency table; a renamed one (`x = { package = "y" }`) counts as `y`.
fn cargo_deps(v: Option<&toml::Value>, out: &mut Vec<String>) {
    let Some(t) = v.and_then(|v| v.as_table()) else {
        return;
    };
    for (key, val) in t {
        let real = val
            .as_table()
            .and_then(|d| d.get("package"))
            .and_then(|p| p.as_str())
            .unwrap_or(key);
        out.push(real.to_string());
    }
}

fn cargo_toml(path: &str, text: &str) -> Result<Vec<String>, ImportError> {
    let t = toml_table(path, text)?;
    let mut out = Vec::new();
    const SECTIONS: [&str; 4] = [
        "dependencies",
        "dev-dependencies",
        "build-dependencies",
        "dev_dependencies",
    ];
    for s in SECTIONS {
        cargo_deps(t.get(s), &mut out);
    }
    cargo_deps(get(&t, "workspace.dependencies"), &mut out);
    if let Some(targets) = t.get("target").and_then(|x| x.as_table()) {
        for (_, cfg) in targets {
            if let Some(cfg) = cfg.as_table() {
                for s in SECTIONS {
                    cargo_deps(cfg.get(s), &mut out);
                }
            }
        }
    }
    Ok(out)
}

/// `group:artifact` of a `g:a[:v]` string, else `None`.
fn coordinate(s: &str) -> Option<String> {
    let mut parts = s.trim().split(':');
    let g = parts.next()?.trim();
    let a = parts.next()?.trim();
    let ok = |x: &str| {
        !x.is_empty()
            && x.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    };
    (ok(g) && ok(a)).then(|| format!("{g}:{a}"))
}

fn gradle_catalog(path: &str, text: &str) -> Result<Vec<String>, ImportError> {
    let t = toml_table(path, text)?;
    let mut out = Vec::new();
    if let Some(libs) = t.get("libraries").and_then(|l| l.as_table()) {
        for (_, v) in libs {
            let c = match v {
                toml::Value::String(s) => coordinate(s),
                toml::Value::Table(d) => match d.get("module").and_then(|m| m.as_str()) {
                    Some(m) => coordinate(m),
                    None => match (
                        d.get("group").and_then(|g| g.as_str()),
                        d.get("name").and_then(|n| n.as_str()),
                    ) {
                        (Some(g), Some(n)) => coordinate(&format!("{g}:{n}")),
                        _ => None,
                    },
                },
                _ => None,
            };
            out.extend(c);
        }
    }
    if let Some(plugins) = t.get("plugins").and_then(|l| l.as_table()) {
        for (_, v) in plugins {
            let id = match v {
                toml::Value::String(s) => s.split(':').next().map(str::to_string),
                toml::Value::Table(d) => d.get("id").and_then(|i| i.as_str()).map(str::to_string),
                _ => None,
            };
            out.extend(id.filter(|i| !i.trim().is_empty()));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// The PEP 508 requirements grammar (requirements files, setup.py, setup.cfg, conda's `pip:`)

/// The project name of one requirement (`Django[argon2]>=4.2 ; python_version < "3.12"`,
/// `name @ https://...`, `git+https://...#egg=name`), else `None` (an option line, a local
/// path, a bare URL without an egg name).
pub fn requirement_name(spec: &str) -> Option<String> {
    let s = spec.trim();
    if s.is_empty() || s.starts_with('#') {
        return None;
    }
    // Editable installs and VCS URLs name the project in their `#egg=` fragment.
    let s = s
        .strip_prefix("--editable")
        .or_else(|| s.strip_prefix("-e"))
        .map(str::trim)
        .unwrap_or(s);
    if let Some(i) = s.find("#egg=") {
        let egg = &s[i + 5..];
        let end = egg
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .unwrap_or(egg.len());
        let name = &egg[..end];
        return (!name.is_empty()).then(|| name.to_string());
    }
    if s.starts_with('-') || s.contains("://") && !s.contains(" @ ") && !s.contains("@ ") {
        return None;
    }
    if s.starts_with('.') || s.starts_with('/') || s.contains('\\') {
        return None;
    }
    let first = s.chars().next()?;
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(s.len());
    let name = s[..end].trim_end_matches(['.', '-', '_']);
    // A bare file name (`pkg-1.0.tar.gz`, `x.whl`) is not a requirement.
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".whl") || lower.ends_with(".tar") || lower.ends_with(".zip") {
        return None;
    }
    (!name.is_empty()).then(|| name.to_string())
}

/// A requirements line with its comment removed: `#` at the start or after whitespace starts a
/// comment (`#egg=` inside a URL does not).
fn strip_req_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return &line[..i];
        }
    }
    line
}

fn requirements(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut joined = String::new();
    for raw in text.lines() {
        let line = strip_req_comment(raw);
        if let Some(cont) = line.trim_end().strip_suffix('\\') {
            joined.push_str(cont);
            joined.push(' ');
            continue;
        }
        joined.push_str(line);
        let l = std::mem::take(&mut joined);
        let l = l.trim();
        // `-r other.txt`, `-c constraints.txt`, `--index-url ...`, `--hash=...` lines.
        let editable = l.starts_with("-e ") || l.starts_with("--editable");
        if l.starts_with('-') && !editable {
            continue;
        }
        out.extend(requirement_name(l));
    }
    out
}

/// Quoted string literals in `s` (`'a'`, `"b"`), without their quotes.
fn quoted(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c != '"' && c != '\'' {
            continue;
        }
        let start = i + 1;
        let mut end = None;
        for (j, d) in chars.by_ref() {
            if d == c {
                end = Some(j);
                break;
            }
        }
        match end {
            Some(e) => out.push(s[start..e].to_string()),
            None => break,
        }
    }
    out
}

/// The text from just after `open` (which starts at `from`) to its matching `close`, skipping
/// brackets inside quotes. `None` when unbalanced.
fn balanced(s: &str, from: usize, open: char, close: char) -> Option<&str> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for (i, c) in s[from..].char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => quote = Some(c),
                _ if c == open => depth += 1,
                _ if c == close => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(&s[from + open.len_utf8()..from + i]);
                    }
                }
                _ => {}
            },
        }
    }
    None
}

fn setup_py(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["install_requires", "tests_require", "extras_require"] {
        let mut rest = 0;
        while let Some(at) = text[rest..].find(key) {
            let after = rest + at + key.len();
            rest = after;
            let tail = text[after..].trim_start();
            let Some(tail) = tail.strip_prefix('=') else {
                continue;
            };
            let tail_start = text.len() - tail.len();
            let open_at = tail_start + (tail.len() - tail.trim_start().len());
            let open = text[open_at..].chars().next();
            let body = match open {
                Some('[') => balanced(text, open_at, '[', ']'),
                Some('{') => balanced(text, open_at, '{', '}'),
                _ => None,
            };
            if let Some(body) = body {
                // In `extras_require = {"dev": ["pytest"]}` the keys are extra names, not
                // packages: only strings inside the lists count.
                if open == Some('{') {
                    let mut i = 0;
                    while let Some(o) = body[i..].find('[') {
                        let at = i + o;
                        match balanced(body, at, '[', ']') {
                            Some(inner) => {
                                out.extend(
                                    quoted(inner).iter().filter_map(|q| requirement_name(q)),
                                );
                                i = at + inner.len() + 2;
                            }
                            None => break,
                        }
                    }
                } else {
                    out.extend(quoted(body).iter().filter_map(|q| requirement_name(q)));
                }
            }
        }
    }
    out
}

fn setup_cfg(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut section = String::new();
    let mut collecting = false;
    for raw in text.lines() {
        let line = strip_req_comment(raw);
        if line.trim().is_empty() {
            continue;
        }
        let indented = line.starts_with([' ', '\t']);
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            section = t.trim_matches(['[', ']']).trim().to_ascii_lowercase();
            collecting = false;
            continue;
        }
        if indented && collecting {
            out.extend(requirement_name(t));
            continue;
        }
        collecting = false;
        if let Some((k, v)) = t.split_once('=') {
            let k = k.trim().to_ascii_lowercase();
            let wanted = (section == "options"
                && matches!(k.as_str(), "install_requires" | "tests_require"))
                || section == "options.extras_require";
            if wanted {
                collecting = true;
                for spec in v.split(';').next().unwrap_or("").split(',') {
                    out.extend(requirement_name(spec));
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// YAML: conda environments and pubspec

fn yaml(path: &str, text: &str) -> Result<serde_yaml::Value, ImportError> {
    serde_yaml::from_str(text).map_err(|_| unreadable(path, "YAML"))
}

fn conda_env(path: &str, text: &str) -> Result<Vec<String>, ImportError> {
    let v = yaml(path, text)?;
    let mut out = Vec::new();
    let Some(deps) = v.get("dependencies").and_then(|d| d.as_sequence()) else {
        return Ok(out);
    };
    for d in deps {
        if let Some(s) = d.as_str() {
            // `conda-forge::numpy>=1.26`, `python=3.11`, `pytorch`.
            let s = s.rsplit("::").next().unwrap_or(s).trim();
            let end = s
                .find(['=', '<', '>', '!', ' ', '~', '['])
                .unwrap_or(s.len());
            let name = &s[..end];
            if !name.is_empty()
                && !name.eq_ignore_ascii_case("python")
                && !name.eq_ignore_ascii_case("pip")
            {
                out.push(name.to_string());
            }
        } else if let Some(pip) = d.get("pip").and_then(|p| p.as_sequence()) {
            out.extend(
                pip.iter()
                    .filter_map(|p| p.as_str())
                    .filter_map(requirement_name),
            );
        }
    }
    Ok(out)
}

fn pubspec(path: &str, text: &str) -> Result<Vec<String>, ImportError> {
    let v = yaml(path, text)?;
    let mut out = Vec::new();
    for s in ["dependencies", "dev_dependencies"] {
        if let Some(m) = v.get(s).and_then(|m| m.as_mapping()) {
            out.extend(m.keys().filter_map(|k| k.as_str()).map(str::to_string));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// go.mod

fn go_mod(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_require = false;
    for raw in text.lines() {
        let (code, comment) = match raw.find("//") {
            Some(i) => (&raw[..i], &raw[i + 2..]),
            None => (raw, ""),
        };
        let indirect = comment.trim().starts_with("indirect");
        let line = code.trim();
        if line.is_empty() {
            continue;
        }
        if in_require {
            if line.starts_with(')') {
                in_require = false;
                continue;
            }
            if !indirect && let Some(m) = line.split_whitespace().next() {
                out.push(m.trim_matches('"').to_string());
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("require") {
            let rest = rest.trim();
            if rest.starts_with('(') {
                in_require = true;
            } else if !indirect && let Some(m) = rest.split_whitespace().next() {
                out.push(m.trim_matches('"').to_string());
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// XML: Maven and .NET

fn xml<'a>(path: &str, text: &'a str) -> Result<roxmltree::Document<'a>, ImportError> {
    roxmltree::Document::parse(text).map_err(|_| unreadable(path, "XML"))
}

fn child_text<'a>(node: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name)
        .and_then(|c| c.text())
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

fn pom(path: &str, text: &str) -> Result<Vec<String>, ImportError> {
    let doc = xml(path, text)?;
    let mut out = Vec::new();
    for n in doc.descendants().filter(|n| n.is_element()) {
        let tag = n.tag_name().name();
        if !matches!(tag, "dependency" | "plugin" | "parent" | "extension") {
            continue;
        }
        let Some(artifact) = child_text(n, "artifactId") else {
            continue;
        };
        let group = child_text(n, "groupId").unwrap_or(if tag == "plugin" {
            "org.apache.maven.plugins"
        } else {
            ""
        });
        if group.is_empty() {
            continue;
        }
        out.push(format!("{group}:{artifact}"));
    }
    Ok(out)
}

fn dotnet_project(path: &str, text: &str) -> Result<Vec<String>, ImportError> {
    let doc = xml(path, text)?;
    let mut out = Vec::new();
    // The project SDK names the framework a project builds on.
    if let Some(sdk) = doc.root_element().attribute("Sdk") {
        let sdk = sdk.split('/').next().unwrap_or(sdk).trim();
        match sdk {
            "Microsoft.NET.Sdk.Web" | "Microsoft.NET.Sdk.Razor" => {
                out.push("Microsoft.AspNetCore.App".to_string());
            }
            "Microsoft.NET.Sdk.BlazorWebAssembly" => {
                out.push("Microsoft.AspNetCore.Components.WebAssembly".to_string());
            }
            _ => {}
        }
    }
    for n in doc.descendants().filter(|n| n.is_element()) {
        let tag = n.tag_name().name();
        if matches!(
            tag,
            "PackageReference" | "PackageVersion" | "GlobalPackageReference" | "FrameworkReference"
        ) && let Some(id) = n.attribute("Include").or_else(|| n.attribute("Update"))
        {
            out.push(id.trim().to_string());
        }
    }
    Ok(out)
}

fn packages_config(path: &str, text: &str) -> Result<Vec<String>, ImportError> {
    let doc = xml(path, text)?;
    Ok(doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "package")
        .filter_map(|n| n.attribute("id"))
        .map(|s| s.trim().to_string())
        .collect())
}

// ---------------------------------------------------------------------------------------------
// Gradle scripts (Groovy and Kotlin DSL)

static GRADLE_MAP: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"group\s*[:=]\s*["']([^"']+)["']\s*,\s*name\s*[:=]\s*["']([^"']+)["']"#).ok()
});
static GRADLE_PLUGIN: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?:\bid\s*\(?\s*|apply\s+plugin\s*:\s*)["']([A-Za-z0-9_.\-]+)["']"#).ok()
});
static GRADLE_KOTLIN: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"\bkotlin\s*\(\s*["']([A-Za-z0-9_.\-]+)["']"#).ok());

/// The script without comments: `/* ... */` blocks and `//` to the end of a line (a `//`
/// right after `:` is a URL, not a comment).
fn gradle_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("/*") {
        out.push_str(&rest[..open]);
        rest = rest[open + 2..]
            .find("*/")
            .map_or("", |close| &rest[open + 2 + close + 2..]);
    }
    out.push_str(rest);
    out.lines()
        .map(|l| {
            let mut cut = l.len();
            let b = l.as_bytes();
            for i in 0..b.len().saturating_sub(1) {
                if b[i] == b'/' && b[i + 1] == b'/' && (i == 0 || b[i - 1] != b':') {
                    cut = i;
                    break;
                }
            }
            &l[..cut]
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn gradle(text: &str) -> Vec<String> {
    let code = gradle_code(text);
    let mut out = Vec::new();
    for line in code.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        // `implementation("g:a:v")`, `testImplementation 'g:a:v'`, `classpath "g:a:v"`,
        // `implementation(platform("g:a:v"))`.
        for q in quoted(t) {
            out.extend(coordinate(&q));
        }
        if let Some(re) = GRADLE_MAP.as_ref() {
            for c in re.captures_iter(t) {
                out.extend(coordinate(&format!("{}:{}", &c[1], &c[2])));
            }
        }
        if let Some(re) = GRADLE_PLUGIN.as_ref() {
            for c in re.captures_iter(t) {
                out.push(c[1].to_string());
            }
        }
        if let Some(re) = GRADLE_KOTLIN.as_ref() {
            for c in re.captures_iter(t) {
                // `kotlin("jvm")` in `plugins`, `kotlin("stdlib")` in `dependencies`.
                out.push(format!("org.jetbrains.kotlin.{}", &c[1]));
                out.push(format!("org.jetbrains.kotlin:kotlin-{}", &c[1]));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Ruby: Gemfile and gemspec

/// A Ruby line without its `#` comment (a `#` inside quotes is kept).
fn ruby_code(line: &str) -> &str {
    let mut quote: Option<char> = None;
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => quote = Some(c),
                '#' => return &line[..i],
                _ => {}
            },
        }
    }
    line
}

fn first_quoted_after(line: &str, word: &str) -> Option<String> {
    let rest = line.strip_prefix(word)?;
    if !rest.starts_with([' ', '\t', '(']) {
        return None;
    }
    quoted(rest).into_iter().next()
}

fn gemfile(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| first_quoted_after(ruby_code(l).trim(), "gem"))
        .collect()
}

fn gemspec(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let t = ruby_code(raw).trim();
        let t = t.split_once('.').map_or(t, |(recv, rest)| {
            if recv.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                rest
            } else {
                t
            }
        });
        for w in [
            "add_dependency",
            "add_runtime_dependency",
            "add_development_dependency",
        ] {
            if let Some(n) = first_quoted_after(t, w) {
                out.push(n);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Elixir: mix.exs

static MIX_DEP: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\{\s*:([a-z_][a-z0-9_]*)\s*,").ok());

fn mix_exs(text: &str) -> Vec<String> {
    // Only the `deps` function lists dependencies; other tuples (`{:ok, x}`) are not packages.
    let Some(start) = text.find("defp deps").or_else(|| text.find("def deps")) else {
        return Vec::new();
    };
    let body: String = text[start..]
        .lines()
        .skip(1)
        .take_while(|l| l.trim() != "end")
        .map(ruby_code)
        .collect::<Vec<_>>()
        .join("\n");
    match MIX_DEP.as_ref() {
        Some(re) => re.captures_iter(&body).map(|c| c[1].to_string()).collect(),
        None => Vec::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// A manifest's own name and description (for naming a project without a README)

/// What a manifest says about its project.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManifestInfo {
    pub name: Option<String>,
    pub description: Option<String>,
}

fn one_line(s: &str) -> Option<String> {
    let t: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let t: String = t.chars().take(160).collect();
    (!t.is_empty()).then_some(t)
}

/// The name and description a manifest declares (`package.json`, `Cargo.toml`, `pyproject.toml`,
/// `composer.json`, `pubspec.yaml`, `pom.xml`, `go.mod`, `mix.exs`); empty for other files or a
/// manifest that does not parse.
pub fn manifest_info(path: &str, contents: &str) -> ManifestInfo {
    let text = contents.trim_start_matches('\u{feff}');
    let s = |v: Option<&str>| v.and_then(one_line);
    match kind_of(path) {
        Some(Kind::PackageJson | Kind::Composer) => {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
                return ManifestInfo::default();
            };
            let name = v.get("name").and_then(|n| n.as_str()).map(|n| {
                // `@scope/kelp-notes`, `vendor/package`: the package part.
                n.rsplit('/').next().unwrap_or(n)
            });
            ManifestInfo {
                name: s(name),
                description: s(v.get("description").and_then(|d| d.as_str())),
            }
        }
        Some(Kind::Cargo | Kind::Pyproject) => {
            let Ok(t) = toml::from_str::<toml::Table>(text) else {
                return ManifestInfo::default();
            };
            let pick = |key: &str| {
                ["package", "project", "tool.poetry"]
                    .iter()
                    .find_map(|sec| get(&t, &format!("{sec}.{key}")).and_then(|v| v.as_str()))
            };
            ManifestInfo {
                name: s(pick("name")),
                description: s(pick("description")),
            }
        }
        Some(Kind::Pubspec) => {
            let Ok(v) = serde_yaml::from_str::<serde_yaml::Value>(text) else {
                return ManifestInfo::default();
            };
            ManifestInfo {
                name: s(v.get("name").and_then(|n| n.as_str())),
                description: s(v.get("description").and_then(|d| d.as_str())),
            }
        }
        Some(Kind::Pom) => {
            let Ok(doc) = roxmltree::Document::parse(text) else {
                return ManifestInfo::default();
            };
            let root = doc.root_element();
            ManifestInfo {
                name: s(child_text(root, "name").or_else(|| child_text(root, "artifactId"))),
                description: s(child_text(root, "description")),
            }
        }
        Some(Kind::GoMod) => {
            let module = text
                .lines()
                .find_map(|l| l.trim().strip_prefix("module "))
                .map(|m| m.trim().trim_matches('"'));
            let name = module.map(|m| {
                let mut segs: Vec<&str> = m.split('/').collect();
                // `example.com/harbor-cli/v2` is `harbor-cli`.
                if segs.len() > 1
                    && segs.last().is_some_and(|l| {
                        l.len() > 1
                            && l.starts_with('v')
                            && l[1..].chars().all(|c| c.is_ascii_digit())
                    })
                {
                    segs.pop();
                }
                segs.last().copied().unwrap_or(m)
            });
            ManifestInfo {
                name: s(name),
                description: None,
            }
        }
        Some(Kind::Mix) => {
            let name = text.find("app:").and_then(|i| {
                let rest = text[i + 4..].trim_start().strip_prefix(':')?;
                let end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len());
                Some(&rest[..end])
            });
            ManifestInfo {
                name: s(name),
                description: None,
            }
        }
        _ => ManifestInfo::default(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn requirement_names() {
        for (spec, want) in [
            (
                "Django[argon2]>=4.2 ; python_version < \"3.12\"",
                Some("Django"),
            ),
            ("requests", Some("requests")),
            (
                "psycopg2-binary==2.9.9 --hash=sha256:abc",
                Some("psycopg2-binary"),
            ),
            (
                "torch @ https://download.example.com/torch.whl",
                Some("torch"),
            ),
            (
                "-e git+https://example.com/x/kelp.git#egg=kelp_core",
                Some("kelp_core"),
            ),
            ("git+https://example.com/x/y.git", None),
            ("./local/pkg", None),
            ("-r base.txt", None),
            ("", None),
        ] {
            assert_eq!(requirement_name(spec).as_deref(), want, "{spec}");
        }
    }

    #[test]
    fn gradle_comments_and_urls() {
        let code = gradle_code("a // c\nmaven { url 'https://x.example/m2' }\n/* x\ny */b");
        assert!(code.contains("https://x.example/m2"));
        assert!(!code.contains("// c"));
        assert!(code.contains('b') && !code.contains('y'));
    }
}
