//! The dependency-to-skill and marker-to-skill tables (`nostavio-import-simplify.md` §2.2;
//! round 5 §3 B): several hundred entries across npm, PyPI, crates, Go modules, Maven/Gradle,
//! NuGet, RubyGems, pub, Composer and Hex (`next` → Next.js, `torch` → PyTorch, `psycopg2` →
//! PostgreSQL), plus files and folders (a `Dockerfile` → Docker, `.github/workflows/` → GitHub
//! Actions, `*.tf` → Terraform, `*.ipynb` → Jupyter). These are the built-in defaults of the
//! `RULES` page's tables; the user's differences apply on top (`RuleSet::effective`).
//!
//! The tables are data, not code: `data/dependency_skills.tsv` and `data/marker_skills.tsv`,
//! compiled in, one rule per line, so a later round can show, edit and reset them. Every skill
//! they name is spelled as `nv_core::lexicon` spells it (tests check).
//!
//! The readers ([`manifests`]) parse each manifest format properly (JSON, TOML, the PEP 508
//! requirements grammar, `go.mod`, Gradle's common dependency forms, XML for Maven and .NET,
//! YAML for pub and conda) and return package names; only names the table knows become skills.
//! A package the table does not know yields nothing: nothing is guessed from a name.
//!
//! Owner: round 5, area B.

pub mod manifests;

use std::sync::LazyLock;

use nv_core::{DependencySkill, Ecosystem, EffectiveRules, MarkerSkill};

use crate::ImportError;

pub use manifests::{ManifestInfo, dependencies_of, is_manifest_name, manifest_info};

const DEPENDENCY_DATA: &str = include_str!("../../data/dependency_skills.tsv");
const MARKER_DATA: &str = include_str!("../../data/marker_skills.tsv");

/// An ecosystem by its wire name (`pypi`, `nuget`...), as the data file writes it.
pub fn ecosystem_named(name: &str) -> Option<Ecosystem> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "npm" => Ecosystem::Npm,
        "pypi" => Ecosystem::PyPi,
        "crates" => Ecosystem::Crates,
        "go" => Ecosystem::Go,
        "maven" => Ecosystem::Maven,
        "nuget" => Ecosystem::NuGet,
        "rubygems" => Ecosystem::RubyGems,
        "pub" => Ecosystem::Pub,
        "composer" => Ecosystem::Composer,
        "hex" => Ecosystem::Hex,
        _ => return None,
    })
}

/// The lines of a data file that are not rules (bad ecosystem, missing column): empty for the
/// shipped files (a test checks); a later editor can show them.
pub fn bad_data_lines() -> Vec<String> {
    let mut bad = Vec::new();
    for line in rule_lines(DEPENDENCY_DATA) {
        if parse_dependency_line(line).is_none() {
            bad.push(line.to_string());
        }
    }
    for line in rule_lines(MARKER_DATA) {
        if parse_marker_line(line).is_none() {
            bad.push(line.to_string());
        }
    }
    bad
}

fn rule_lines(data: &str) -> impl Iterator<Item = &str> {
    data.lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
}

fn parse_dependency_line(line: &str) -> Option<DependencySkill> {
    let mut cols = line.split('\t').map(str::trim);
    let ecosystem = ecosystem_named(cols.next()?)?;
    let pattern = cols.next().filter(|p| !p.is_empty())?;
    let skill = cols.next().filter(|s| !s.is_empty())?;
    if cols.next().is_some() {
        return None;
    }
    Some(DependencySkill {
        ecosystem,
        pattern: pattern.to_string(),
        skill: skill.to_string(),
    })
}

fn parse_marker_line(line: &str) -> Option<MarkerSkill> {
    let mut cols = line.split('\t').map(str::trim);
    let marker = cols.next().filter(|p| !p.is_empty())?;
    let skill = cols.next().filter(|s| !s.is_empty())?;
    if cols.next().is_some() {
        return None;
    }
    Some(MarkerSkill {
        marker: marker.to_string(),
        skill: skill.to_string(),
    })
}

static DEPENDENCIES: LazyLock<Vec<DependencySkill>> = LazyLock::new(|| {
    rule_lines(DEPENDENCY_DATA)
        .filter_map(parse_dependency_line)
        .collect()
});

static MARKERS: LazyLock<Vec<MarkerSkill>> = LazyLock::new(|| {
    rule_lines(MARKER_DATA)
        .filter_map(parse_marker_line)
        .collect()
});

/// The built-in dependency table, in file order.
pub fn builtin_dependency_skills() -> Vec<DependencySkill> {
    DEPENDENCIES.clone()
}

/// The built-in marker table, in file order.
pub fn builtin_marker_skills() -> Vec<MarkerSkill> {
    MARKERS.clone()
}

/// The rules in force with this module's built-in tables filled in (every other table empty,
/// the scan rules default): what tests and a caller without stored rules use.
pub fn builtin_rules() -> EffectiveRules {
    EffectiveRules {
        dependency_skills: builtin_dependency_skills(),
        marker_skills: builtin_marker_skills(),
        ..EffectiveRules::default()
    }
}

/// A package name as the ecosystem compares it: ASCII lower case; PyPI also folds runs of `-`,
/// `_` and `.` to one `-` (PEP 503), crates folds `_` to `-`.
pub fn normalize_package(ecosystem: Ecosystem, name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    match ecosystem {
        Ecosystem::PyPi => {
            let mut out = String::with_capacity(lower.len());
            let mut sep = false;
            for c in lower.chars() {
                if matches!(c, '-' | '_' | '.') {
                    sep = true;
                } else {
                    if sep && !out.is_empty() {
                        out.push('-');
                    }
                    sep = false;
                    out.push(c);
                }
            }
            out
        }
        Ecosystem::Crates => lower.replace('_', "-"),
        _ => lower,
    }
}

/// Whether `pattern` (a name, or a prefix ending in `*`) names `package` in `ecosystem`.
pub fn pattern_matches(ecosystem: Ecosystem, pattern: &str, package: &str) -> bool {
    let pkg = normalize_package(ecosystem, package);
    if pkg.is_empty() {
        return false;
    }
    let p = pattern.trim();
    match p.strip_suffix('*') {
        Some(prefix) => {
            let prefix = normalize_prefix(ecosystem, prefix);
            !prefix.is_empty() && pkg.starts_with(&prefix)
        }
        None => normalize_package(ecosystem, p) == pkg,
    }
}

/// A prefix normalised like a name, keeping a trailing separator (`django-` stays `django-`).
fn normalize_prefix(ecosystem: Ecosystem, prefix: &str) -> String {
    let lower = prefix.trim().to_ascii_lowercase();
    match ecosystem {
        Ecosystem::PyPi => {
            let trailing = lower.ends_with(['-', '_', '.']);
            let mut n = normalize_package(ecosystem, &lower);
            if trailing {
                n.push('-');
            }
            n
        }
        _ => normalize_package(ecosystem, &lower),
    }
}

/// The skills the table names for these packages, each once, in first-seen order.
pub fn skills_of_packages(
    packages: &[(Ecosystem, String)],
    table: &[DependencySkill],
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (eco, pkg) in packages {
        for rule in table.iter().filter(|r| r.ecosystem == *eco) {
            if pattern_matches(*eco, &rule.pattern, pkg) && !out.contains(&rule.skill) {
                out.push(rule.skill.clone());
            }
        }
    }
    out
}

/// The skills one manifest names (`package.json`, `Cargo.toml`, `requirements.txt`...), by the
/// rules in force, each once. `file_name` may be a relative path; its last name decides the
/// format. [`ImportError::Unsupported`] for a file that is not a manifest this module reads,
/// [`ImportError::Unreadable`] for a JSON, TOML, XML or YAML manifest that does not parse.
pub fn skills_of_manifest(
    file_name: &str,
    contents: &str,
    rules: &EffectiveRules,
) -> Result<Vec<String>, ImportError> {
    let packages = dependencies_of(file_name, contents)?;
    Ok(skills_of_packages(&packages, &rules.dependency_skills))
}

/// Whether `marker` (see `data/marker_skills.tsv`) matches one of `paths`.
pub fn marker_matches(marker: &str, paths: &[String]) -> bool {
    let m = marker.trim().replace('\\', "/");
    if m.is_empty() {
        return false;
    }
    if let Some(folder) = m.strip_suffix('/') {
        let want: Vec<&str> = folder.split('/').filter(|s| !s.is_empty()).collect();
        if want.is_empty() {
            return false;
        }
        return paths.iter().any(|p| {
            let p = p.replace('\\', "/");
            let segs: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
            // The folders of a file path; a path ending in `/` is a folder itself.
            let dirs = if p.ends_with('/') {
                &segs[..]
            } else {
                &segs[..segs.len().saturating_sub(1)]
            };
            dirs.windows(want.len()).any(|w| {
                w.iter()
                    .zip(&want)
                    .all(|(have, pat)| glob_segment(pat, have))
            })
        });
    }
    let want: Vec<&str> = m.split('/').filter(|s| !s.is_empty()).collect();
    paths.iter().any(|p| {
        if p.ends_with('/') {
            return false;
        }
        let p = p.replace('\\', "/");
        let segs: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
        segs.len() >= want.len()
            && segs[segs.len() - want.len()..]
                .iter()
                .zip(&want)
                .all(|(have, pat)| glob_segment(pat, have))
    })
}

/// `*` matches any run of characters within one name; ASCII case is ignored.
fn glob_segment(pattern: &str, name: &str) -> bool {
    let p = pattern.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    let parts: Vec<&str> = p.split('*').collect();
    if parts.len() == 1 {
        return p == n;
    }
    let mut rest = n.as_str();
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else if let Some(at) = rest.find(part) {
            rest = &rest[at + part.len()..];
        } else {
            return false;
        }
    }
    true
}

/// The skills marker files and folders name, from a project's relative paths (`/` separated;
/// a folder may be listed with a trailing `/`), each once, in table order.
pub fn skills_of_markers(paths: &[String], rules: &EffectiveRules) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for rule in &rules.marker_skills {
        if !out.contains(&rule.skill) && marker_matches(&rule.marker, paths) {
            out.push(rule.skill.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn names_normalise_per_ecosystem() {
        assert_eq!(
            normalize_package(Ecosystem::PyPi, "Psycopg2_Binary"),
            "psycopg2-binary"
        );
        assert_eq!(
            normalize_package(Ecosystem::PyPi, "zope..interface"),
            "zope-interface"
        );
        assert_eq!(
            normalize_package(Ecosystem::Crates, "lambda_runtime"),
            "lambda-runtime"
        );
        assert!(pattern_matches(
            Ecosystem::PyPi,
            "django-*",
            "Django_Filter"
        ));
        assert!(!pattern_matches(Ecosystem::PyPi, "django-*", "djangoish"));
        assert!(pattern_matches(
            Ecosystem::Npm,
            "@aws-sdk/*",
            "@aws-sdk/client-s3"
        ));
        assert!(!pattern_matches(Ecosystem::Npm, "react", "react-dom"));
    }

    #[test]
    fn markers_match_at_any_depth() {
        let paths = vec![
            "apps/web/prisma/schema.prisma".to_string(),
            ".github/workflows/ci.yml".to_string(),
            "infra/main.tf".to_string(),
            "deploy/k8s/".to_string(),
        ];
        assert!(marker_matches("prisma/schema.prisma", &paths));
        assert!(marker_matches(".github/workflows/", &paths));
        assert!(marker_matches("*.tf", &paths));
        assert!(marker_matches("k8s/", &paths));
        assert!(!marker_matches("Dockerfile", &paths));
        assert!(!marker_matches("helm/", &paths));
        assert!(glob_segment("next.config.*", "next.config.mjs"));
        assert!(glob_segment(
            "docker-compose.*.yml",
            "docker-compose.dev.yml"
        ));
        assert!(!glob_segment("docker-compose.*.yml", "docker-compose.yml"));
    }
}
