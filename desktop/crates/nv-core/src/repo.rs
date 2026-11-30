//! Repository scan, pure half: technologies from manifests and file types. nv-agent reads the
//! files and passes them in; a manifest proves a dependency, not that the user used it, so the
//! resulting skills are proposals (`confirmed: false`).
//!
//! Every reader is line- or key-based and tolerant: a malformed manifest yields what could be
//! read from it (often nothing), never a panic. Unknown dependencies are ignored; only the
//! well-known names in the tables below become technologies.
//!
//! Owner: nv-core engine.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::lexicon::category_of;
use crate::types::SkillCategory;

/// Apple's `git` stub: on a Mac without the command line developer tools, running it opens a
/// system dialog offering to install them (the macOS port, audit site 12).
pub const APPLE_GIT_STUB: &str = "/usr/bin/git";

/// Each `git` file in the absolute folders of a PATH value (`:` separated, the Unix form), in
/// order. Pure: `is_file` stands for the file system.
pub fn git_on_path(
    path_var: &str,
    is_file: &dyn Fn(&std::path::Path) -> bool,
) -> Vec<std::path::PathBuf> {
    path_var
        .split(':')
        .filter(|d| d.starts_with('/'))
        .map(|d| std::path::Path::new(d).join("git"))
        .filter(|p| is_file(p))
        .collect()
}

/// The `git` to run on a Mac: the first of `found` that is not Apple's stub; the stub only when
/// `developer_tools()` says the tools are installed (it is asked at most once). `None`: no git
/// that can run without a system dialog; the feature says so instead.
pub fn choose_git(
    found: &[std::path::PathBuf],
    developer_tools: &mut dyn FnMut() -> bool,
) -> Option<std::path::PathBuf> {
    let mut tools: Option<bool> = None;
    for p in found {
        if p.as_path() != std::path::Path::new(APPLE_GIT_STUB) {
            return Some(p.clone());
        }
        if *tools.get_or_insert_with(&mut *developer_tools) {
            return Some(p.clone());
        }
    }
    None
}

/// `xcode-select -p`'s answer read: it succeeded and printed an absolute developer folder whose
/// `usr/bin/git` exists (with the tools missing it fails, or names a folder without them).
pub fn developer_tools_present(
    succeeded: bool,
    stdout: &str,
    is_file: &dyn Fn(&std::path::Path) -> bool,
) -> bool {
    let dir = stdout.lines().next().unwrap_or_default().trim();
    succeeded
        && dir.starts_with('/')
        && !dir.chars().any(char::is_control)
        && is_file(
            &std::path::Path::new(dir)
                .join("usr")
                .join("bin")
                .join("git"),
        )
}

/// A manifest file read from the repository: `package.json`, `Cargo.toml`, `requirements.txt`,
/// `pyproject.toml`, `go.mod`, `Gemfile`, `Dockerfile`, `.github/workflows/*.yml`...
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFile {
    /// Repository-relative, forward slashes.
    pub path: String,
    pub contents: String,
}

/// A technology found by code.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedTech {
    /// Lexicon spelling, e.g. `PostgreSQL`.
    pub name: String,
    pub category: SkillCategory,
    /// Why: manifest paths, or `*.rs (42 files)`.
    pub evidence: Vec<String>,
}

/// A language seen in fewer files than this is ignored (a stray script is not a skill).
pub const MIN_LANGUAGE_FILES: u32 = 3;

/// At most this many evidence lines are kept per technology (strength counts them all).
pub const MAX_EVIDENCE: usize = 8;

use SkillCategory::{
    Database as Db, FrameworksLibraries as Fw, Languages as Lang, ToolsPlatforms as Tool,
};

/// (dependency, technology, category when the lexicon does not know it). A dependency ending in
/// `*` matches by prefix.
type DepTable = &'static [(&'static str, &'static str, SkillCategory)];

#[rustfmt::skip]
const NPM: DepTable = &[
    ("react", "React", Fw), ("react-dom", "React", Fw), ("next", "Next.js", Fw),
    ("vue", "Vue", Fw), ("nuxt", "Nuxt", Fw), ("@angular/core", "Angular", Fw),
    ("svelte", "Svelte", Fw), ("@sveltejs/kit", "Svelte", Fw), ("express", "Express", Fw),
    ("@nestjs/core", "NestJS", Fw), ("fastify", "Fastify", Fw), ("koa", "Koa", Fw),
    ("typescript", "TypeScript", Lang), ("tailwindcss", "Tailwind", Fw), ("prisma", "Prisma", Fw),
    ("@prisma/client", "Prisma", Fw), ("drizzle-orm", "Drizzle", Fw), ("vite", "Vite", Tool),
    ("jest", "Jest", Fw), ("vitest", "Vitest", Fw), ("@playwright/test", "Playwright", Fw),
    ("playwright", "Playwright", Fw), ("cypress", "Cypress", Fw), ("redux", "Redux", Fw),
    ("@reduxjs/toolkit", "Redux", Fw), ("graphql", "GraphQL", Fw), ("@apollo/client", "GraphQL", Fw),
    ("@apollo/server", "GraphQL", Fw), ("@trpc/server", "tRPC", Fw), ("@trpc/client", "tRPC", Fw),
    ("three", "Three.js", Fw), ("d3", "D3", Fw), ("electron", "Electron", Fw),
    ("@remix-run/*", "Remix", Fw), ("astro", "Astro", Fw), ("htmx.org", "htmx", Fw),
    ("react-native", "React Native", Fw), ("expo", "Expo", Fw), ("webpack", "Webpack", Tool),
    ("stripe", "Stripe", Tool), ("@stripe/*", "Stripe", Tool), ("@sentry/*", "Sentry", Tool),
    ("posthog-js", "PostHog", Tool), ("posthog-node", "PostHog", Tool), ("pg", "PostgreSQL", Db),
    ("postgres", "PostgreSQL", Db), ("mysql", "MySQL", Db), ("mysql2", "MySQL", Db),
    ("sqlite3", "SQLite", Db), ("better-sqlite3", "SQLite", Db), ("mongodb", "MongoDB", Db),
    ("mongoose", "MongoDB", Db), ("redis", "Redis", Db), ("ioredis", "Redis", Db),
    ("@supabase/supabase-js", "Supabase", Db), ("firebase", "Firebase", Db),
    ("firebase-admin", "Firebase", Db), ("aws-sdk", "AWS", Tool), ("@aws-sdk/*", "AWS", Tool),
    ("@google-cloud/*", "GCP", Tool), ("@azure/*", "Azure", Tool), ("openai", "OpenAI", Tool),
    ("@anthropic-ai/sdk", "Claude", Tool), ("langchain", "LangChain", Fw),
    ("@langchain/*", "LangChain", Fw), ("@opentelemetry/*", "OpenTelemetry", Tool),
    ("socket.io", "WebSockets", Tool), ("ws", "WebSockets", Tool), ("inngest", "Inngest", Tool),
    ("kafkajs", "Kafka", Db), ("amqplib", "RabbitMQ", Db), ("@elastic/elasticsearch", "Elasticsearch", Db),
    ("@vercel/*", "Vercel", Tool), ("@cloudflare/workers-types", "Cloudflare", Tool),
    ("wrangler", "Cloudflare", Tool),
];

/// npm packages that mean the project runs on Node.js (a server or tooling, not a browser page).
const NODE_SERVERS: &[&str] = &["express", "@nestjs/core", "fastify", "koa"];

#[rustfmt::skip]
const CRATES: DepTable = &[
    ("tokio", "Tokio", Fw), ("axum", "Axum", Fw), ("actix-web", "Actix Web", Fw),
    ("rocket", "Rocket", Fw), ("warp", "Warp", Fw), ("serde", "Serde", Fw), ("sqlx", "SQLx", Fw),
    ("diesel", "Diesel", Fw), ("rusqlite", "SQLite", Db), ("postgres", "PostgreSQL", Db),
    ("tokio-postgres", "PostgreSQL", Db), ("redis", "Redis", Db), ("mongodb", "MongoDB", Db),
    ("tonic", "gRPC", Tool), ("wasm-bindgen", "WebAssembly", Tool), ("bevy", "Bevy", Fw),
    ("tauri", "Tauri", Fw), ("leptos", "Leptos", Fw), ("yew", "Yew", Fw), ("gpui", "GPUI", Fw),
    ("aws-sdk-*", "AWS", Tool), ("aws-config", "AWS", Tool), ("rdkafka", "Kafka", Db),
    ("opentelemetry", "OpenTelemetry", Tool), ("tokio-tungstenite", "WebSockets", Tool),
    ("tungstenite", "WebSockets", Tool), ("async-graphql", "GraphQL", Fw), ("juniper", "GraphQL", Fw),
];

#[rustfmt::skip]
const PYPI: DepTable = &[
    ("django", "Django", Fw), ("djangorestframework", "Django", Fw), ("flask", "Flask", Fw),
    ("fastapi", "FastAPI", Fw), ("torch", "PyTorch", Fw), ("pytorch", "PyTorch", Fw),
    ("tensorflow", "TensorFlow", Fw), ("scikit-learn", "scikit-learn", Fw), ("sklearn", "scikit-learn", Fw),
    ("pandas", "pandas", Fw), ("numpy", "NumPy", Fw), ("langchain", "LangChain", Fw),
    ("langchain-*", "LangChain", Fw), ("transformers", "Hugging Face", Fw),
    ("huggingface-hub", "Hugging Face", Fw), ("pydantic", "Pydantic", Fw), ("celery", "Celery", Fw),
    ("psycopg2", "PostgreSQL", Db), ("psycopg2-binary", "PostgreSQL", Db), ("psycopg", "PostgreSQL", Db),
    ("asyncpg", "PostgreSQL", Db), ("pymysql", "MySQL", Db), ("mysqlclient", "MySQL", Db),
    ("pymongo", "MongoDB", Db), ("redis", "Redis", Db), ("sqlalchemy", "SQLAlchemy", Fw),
    ("boto3", "AWS", Tool), ("openai", "OpenAI", Tool), ("anthropic", "Claude", Tool),
    ("pytest", "pytest", Fw), ("playwright", "Playwright", Fw), ("apache-airflow", "Airflow", Tool),
    ("airflow", "Airflow", Tool), ("dbt-core", "dbt", Tool), ("pyspark", "Spark", Tool),
    ("kafka-python", "Kafka", Db), ("confluent-kafka", "Kafka", Db), ("elasticsearch", "Elasticsearch", Db),
    ("stripe", "Stripe", Tool), ("sentry-sdk", "Sentry", Tool), ("opentelemetry-*", "OpenTelemetry", Tool),
    ("streamlit", "Streamlit", Fw), ("google-cloud-*", "GCP", Tool), ("azure-*", "Azure", Tool),
];

#[rustfmt::skip]
const GO_MODULES: DepTable = &[
    ("github.com/gin-gonic/gin", "Gin", Fw), ("github.com/labstack/echo*", "Echo", Fw),
    ("github.com/gofiber/fiber*", "Fiber", Fw), ("github.com/gorilla/mux", "Gorilla", Fw),
    ("google.golang.org/grpc", "gRPC", Tool), ("github.com/jackc/pgx*", "PostgreSQL", Db),
    ("github.com/lib/pq", "PostgreSQL", Db), ("github.com/go-redis/redis*", "Redis", Db),
    ("github.com/redis/go-redis*", "Redis", Db), ("go.mongodb.org/mongo-driver*", "MongoDB", Db),
    ("github.com/aws/aws-sdk-go*", "AWS", Tool), ("gorm.io/gorm", "GORM", Fw),
    ("github.com/spf13/cobra", "Cobra", Fw), ("github.com/segmentio/kafka-go", "Kafka", Db),
    ("github.com/confluentinc/confluent-kafka-go*", "Kafka", Db),
    ("github.com/prometheus/client_golang", "Prometheus", Tool),
    ("go.opentelemetry.io/otel*", "OpenTelemetry", Tool), ("k8s.io/client-go", "Kubernetes", Tool),
    ("github.com/gorilla/websocket", "WebSockets", Tool),
];

#[rustfmt::skip]
const GEMS: DepTable = &[
    ("rails", "Rails", Fw), ("sinatra", "Sinatra", Fw), ("rspec", "RSpec", Fw),
    ("rspec-rails", "RSpec", Fw), ("pg", "PostgreSQL", Db), ("mysql2", "MySQL", Db),
    ("sqlite3", "SQLite", Db), ("redis", "Redis", Db), ("sidekiq", "Sidekiq", Fw),
    ("graphql", "GraphQL", Fw), ("stripe", "Stripe", Tool), ("sentry-ruby", "Sentry", Tool),
    ("aws-sdk-*", "AWS", Tool),
];

/// Maven/Gradle artifacts (`group:artifact` or the artifact alone).
#[rustfmt::skip]
const JVM: DepTable = &[
    ("org.springframework.boot*", "Spring Boot", Fw), ("spring-boot*", "Spring Boot", Fw),
    ("org.springframework*", "Spring", Fw), ("spring-*", "Spring", Fw), ("junit*", "JUnit", Fw),
    ("org.junit*", "JUnit", Fw), ("postgresql", "PostgreSQL", Db), ("org.postgresql*", "PostgreSQL", Db),
    ("mysql-connector*", "MySQL", Db), ("kafka-clients", "Kafka", Db), ("spring-kafka", "Kafka", Db),
    ("hibernate-core", "Hibernate", Fw), ("org.hibernate*", "Hibernate", Fw),
    ("org.jetbrains.kotlin*", "Kotlin", Lang), ("kotlin-stdlib*", "Kotlin", Lang),
    ("com.android*", "Android", Tool), ("software.amazon.awssdk*", "AWS", Tool),
    ("io.grpc*", "gRPC", Tool), ("grpc-*", "gRPC", Tool),
];

#[rustfmt::skip]
const COMPOSER: DepTable = &[
    ("laravel/framework", "Laravel", Fw), ("symfony/*", "Symfony", Fw),
    ("phpunit/phpunit", "PHPUnit", Fw), ("doctrine/orm", "Doctrine", Fw),
    ("predis/predis", "Redis", Db), ("stripe/stripe-php", "Stripe", Tool),
    ("aws/aws-sdk-php", "AWS", Tool), ("guzzlehttp/guzzle", "Guzzle", Fw),
];

/// Base images (`FROM` in a Dockerfile, `image:` in compose files).
#[rustfmt::skip]
const IMAGES: DepTable = &[
    ("node", "Node.js", Fw), ("python", "Python", Lang), ("golang", "Go", Lang), ("rust", "Rust", Lang),
    ("nginx", "Nginx", Tool), ("postgres", "PostgreSQL", Db), ("redis", "Redis", Db),
    ("mysql", "MySQL", Db), ("mongo", "MongoDB", Db), ("openjdk", "Java", Lang),
    ("eclipse-temurin", "Java", Lang), ("ruby", "Ruby", Lang), ("php", "PHP", Lang),
    ("elasticsearch", "Elasticsearch", Db), ("rabbitmq", "RabbitMQ", Db), ("clickhouse/*", "ClickHouse", Db),
    ("bitnami/kafka", "Kafka", Db), ("confluentinc/*", "Kafka", Db), ("grafana/grafana", "Grafana", Tool),
    ("prom/prometheus", "Prometheus", Tool),
];

/// `uses:` actions in GitHub workflows.
#[rustfmt::skip]
const ACTIONS: DepTable = &[
    ("aws-actions/*", "AWS", Tool), ("google-github-actions/*", "GCP", Tool),
    ("azure/*", "Azure", Tool), ("docker/*", "Docker", Tool), ("hashicorp/setup-terraform", "Terraform", Tool),
    ("amondnet/vercel-action", "Vercel", Tool), ("superfly/flyctl-actions*", "Fly.io", Tool),
    ("cloudflare/*", "Cloudflare", Tool),
];

/// Terraform providers.
#[rustfmt::skip]
const TF_PROVIDERS: DepTable = &[
    ("aws", "AWS", Tool), ("google", "GCP", Tool), ("google-beta", "GCP", Tool),
    ("azurerm", "Azure", Tool), ("cloudflare", "Cloudflare", Tool), ("kubernetes", "Kubernetes", Tool),
    ("helm", "Kubernetes", Tool), ("vercel", "Vercel", Tool), ("datadog", "Datadog", Tool),
];

/// File extensions (lower case, no dot) to languages.
#[rustfmt::skip]
const EXTENSIONS: &[(&str, &str)] = &[
    ("rs", "Rust"), ("ts", "TypeScript"), ("tsx", "TypeScript"), ("mts", "TypeScript"),
    ("cts", "TypeScript"), ("js", "JavaScript"), ("jsx", "JavaScript"), ("mjs", "JavaScript"),
    ("cjs", "JavaScript"), ("py", "Python"), ("go", "Go"), ("java", "Java"), ("kt", "Kotlin"),
    ("kts", "Kotlin"), ("rb", "Ruby"), ("php", "PHP"), ("swift", "Swift"), ("c", "C"), ("h", "C"),
    ("cpp", "C++"), ("cc", "C++"), ("cxx", "C++"), ("hpp", "C++"), ("hh", "C++"), ("cs", "C#"),
    ("scala", "Scala"), ("sql", "SQL"), ("html", "HTML"), ("htm", "HTML"), ("css", "CSS"),
    ("scss", "CSS"), ("sass", "CSS"), ("less", "CSS"), ("sh", "Bash"), ("bash", "Bash"),
    ("ps1", "PowerShell"), ("psm1", "PowerShell"), ("r", "R"), ("dart", "Dart"), ("ex", "Elixir"),
    ("exs", "Elixir"), ("lua", "Lua"), ("hs", "Haskell"), ("tf", "Terraform"), ("vue", "Vue"),
    ("svelte", "Svelte"),
];

#[derive(Default)]
struct Found {
    /// name -> (category, evidence in first-seen order).
    techs: BTreeMap<String, (SkillCategory, Vec<String>)>,
}

impl Found {
    fn add(&mut self, name: &str, fallback: SkillCategory, evidence: String) {
        let category = category_of(name).unwrap_or(fallback);
        let entry = self
            .techs
            .entry(name.to_string())
            .or_insert_with(|| (category, Vec::new()));
        if !entry.1.contains(&evidence) {
            entry.1.push(evidence);
        }
    }

    /// Look `dep` up in `table` and record every technology it maps to.
    fn dep(&mut self, table: DepTable, dep: &str, evidence: impl Fn() -> String) {
        let d = dep.trim().to_lowercase();
        if d.is_empty() {
            return;
        }
        let mut seen: Vec<&str> = Vec::new();
        for (pat, name, cat) in table {
            let hit = match pat.strip_suffix('*') {
                Some(prefix) => d.starts_with(prefix),
                None => d == *pat,
            };
            if hit && !seen.contains(name) {
                seen.push(name);
                self.add(name, *cat, evidence());
            }
        }
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `line 3: Django==4.2`, trimmed to a readable length.
fn line_evidence(path: &str, line_no: usize, line: &str) -> String {
    let mut l: String = line.trim().chars().take(80).collect();
    if line.trim().chars().count() > 80 {
        l.push('…');
    }
    format!("{path} line {line_no}: {l}")
}

fn strip_comment<'a>(line: &'a str, marker: &str) -> &'a str {
    line.find(marker).map_or(line, |i| &line[..i])
}

/// The quoted strings in a line (`"a"`, `'b'`).
fn quoted(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find(['"', '\'']) {
        let q = rest[start..].chars().next().unwrap_or('"');
        let after = &rest[start + q.len_utf8()..];
        match after.find(q) {
            Some(end) => {
                out.push(&after[..end]);
                rest = &after[end + q.len_utf8()..];
            }
            None => break,
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Readers, one per manifest kind.

fn read_package_json(f: &mut Found, path: &str, contents: &str) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(contents) else {
        return;
    };
    let mut node = false;
    for section in [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ] {
        let Some(deps) = v.get(section).and_then(|d| d.as_object()) else {
            continue;
        };
        for dep in deps.keys() {
            f.dep(NPM, dep, || format!("{path} {section}.{dep}"));
            if NODE_SERVERS.contains(&dep.as_str()) {
                node = true;
                f.add("Node.js", Fw, format!("{path} {section}.{dep}"));
            }
        }
    }
    if !node && v.get("engines").and_then(|e| e.get("node")).is_some() {
        f.add("Node.js", Fw, format!("{path} engines.node"));
    }
}

/// The dependency name at the start of a TOML key line: `serde = "1"`, `serde.workspace = true`,
/// `"serde" = { ... }`.
fn toml_key(line: &str) -> Option<&str> {
    let (key, _) = line.split_once('=')?;
    let key = key.trim().trim_matches(['"', '\'']);
    let key = key.split('.').next().unwrap_or(key).trim();
    (!key.is_empty()).then_some(key)
}

/// `[dependencies]` (and dev/build/workspace/target variants) or `[dependencies.serde]`.
fn cargo_dep_section(header: &str) -> Option<Option<&str>> {
    let parts: Vec<&str> = header.split('.').collect();
    let idx = parts.iter().position(|p| {
        matches!(
            *p,
            "dependencies" | "dev-dependencies" | "build-dependencies"
        )
    })?;
    Some(parts.get(idx + 1).copied())
}

fn read_cargo_toml(f: &mut Found, path: &str, contents: &str) {
    let mut in_deps = false;
    let mut any = false;
    for (i, raw) in contents.lines().enumerate() {
        let line = strip_comment(raw, "#").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            let header = line.trim_matches(['[', ']']).trim();
            if (header == "package" || header == "workspace") && !any {
                any = true;
                f.add("Rust", Lang, format!("{path} [{header}]"));
            }
            in_deps = false;
            if let Some(sub) = cargo_dep_section(header) {
                match sub {
                    Some(name) => {
                        let name = name.trim_matches(['"', '\'']);
                        f.dep(CRATES, name, || line_evidence(path, i + 1, raw));
                    }
                    None => in_deps = true,
                }
            }
            continue;
        }
        if in_deps && let Some(key) = toml_key(line) {
            f.dep(CRATES, key, || line_evidence(path, i + 1, raw));
        }
    }
}

/// The package name of a requirement line or PEP 508 string: `Django[argon2]>=4 ; python_version`.
fn requirement_name(spec: &str) -> Option<String> {
    let s = spec.trim();
    if s.is_empty() || s.starts_with('-') || s.contains("://") {
        return None;
    }
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'))
        .unwrap_or(s.len());
    let name = s[..end].to_lowercase().replace(['_', '.'], "-");
    (!name.is_empty()).then_some(name)
}

fn read_requirements(f: &mut Found, path: &str, contents: &str) {
    f.add("Python", Lang, path.to_string());
    for (i, raw) in contents.lines().enumerate() {
        let line = strip_comment(raw, "#");
        if let Some(name) = requirement_name(line) {
            f.dep(PYPI, &name, || line_evidence(path, i + 1, raw));
        }
    }
}

/// Net `[` minus `]` outside quotes, so `"uvicorn[standard]"` does not close an array.
fn bracket_depth(s: &str) -> i32 {
    let mut depth = 0;
    let mut quote: Option<char> = None;
    for c in s.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => quote = Some(c),
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            },
        }
    }
    depth
}

fn read_pyproject(f: &mut Found, path: &str, contents: &str) {
    f.add("Python", Lang, path.to_string());
    let mut section = String::new();
    // > 0 while inside a dependency array that spans lines.
    let mut depth = 0;
    let specs = |f: &mut Found, i: usize, raw: &str, text: &str| {
        for spec in quoted(text) {
            if let Some(name) = requirement_name(spec) {
                f.dep(PYPI, &name, || line_evidence(path, i + 1, raw));
            }
        }
    };
    for (i, raw) in contents.lines().enumerate() {
        let line = strip_comment(raw, "#").trim();
        if line.is_empty() {
            continue;
        }
        if depth > 0 {
            specs(f, i, raw, line);
            depth += bracket_depth(line);
            continue;
        }
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']).trim().to_string();
            continue;
        }
        let poetry_table = section.starts_with("tool.poetry") && section.ends_with("dependencies");
        if poetry_table {
            if let Some(key) = toml_key(line)
                && key != "python"
            {
                let dep = key.to_lowercase().replace('_', "-");
                f.dep(PYPI, &dep, || line_evidence(path, i + 1, raw));
            }
            continue;
        }
        let array_section = matches!(
            section.as_str(),
            "project" | "project.optional-dependencies" | "dependency-groups"
        );
        if !array_section {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let wanted = section != "project" || key.trim() == "dependencies";
            let value = value.trim_start();
            if wanted && value.starts_with('[') {
                specs(f, i, raw, value);
                depth = bracket_depth(value).max(0);
            }
        }
    }
}

fn read_go_mod(f: &mut Found, path: &str, contents: &str) {
    let mut in_require = false;
    for (i, raw) in contents.lines().enumerate() {
        let line = strip_comment(raw, "//").trim();
        if line.starts_with("module ") {
            f.add("Go", Lang, line_evidence(path, i + 1, raw));
            continue;
        }
        if line.starts_with("require (") || line == "require(" {
            in_require = true;
            continue;
        }
        if in_require && line.starts_with(')') {
            in_require = false;
            continue;
        }
        let module = if in_require {
            line.split_whitespace().next()
        } else if let Some(rest) = line.strip_prefix("require ") {
            rest.split_whitespace().next()
        } else {
            None
        };
        if let Some(m) = module {
            f.dep(GO_MODULES, m, || line_evidence(path, i + 1, raw));
        }
    }
}

fn read_gemfile(f: &mut Found, path: &str, contents: &str) {
    f.add("Ruby", Lang, path.to_string());
    for (i, raw) in contents.lines().enumerate() {
        let line = strip_comment(raw, "#").trim();
        if let Some(rest) = line.strip_prefix("gem ")
            && let Some(name) = quoted(rest).first()
        {
            f.dep(GEMS, name, || line_evidence(path, i + 1, raw));
        }
    }
}

/// The text of every `<tag>...</tag>` on a line.
fn xml_values<'a>(line: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(s) = rest.find(&open) {
        let after = &rest[s + open.len()..];
        match after.find(&close) {
            Some(e) => {
                out.push(after[..e].trim());
                rest = &after[e + close.len()..];
            }
            None => break,
        }
    }
    out
}

fn read_pom(f: &mut Found, path: &str, contents: &str) {
    let mut kotlin = false;
    for (i, raw) in contents.lines().enumerate() {
        for v in xml_values(raw, "groupId")
            .into_iter()
            .chain(xml_values(raw, "artifactId"))
        {
            if v.starts_with("kotlin") || v.starts_with("org.jetbrains.kotlin") {
                kotlin = true;
            }
            f.dep(JVM, v, || line_evidence(path, i + 1, raw));
        }
    }
    if !kotlin {
        f.add("Java", Lang, path.to_string());
    }
}

fn read_gradle(f: &mut Found, path: &str, contents: &str) {
    let mut kotlin = false;
    for (i, raw) in contents.lines().enumerate() {
        let line = strip_comment(raw, "//").trim();
        if line.starts_with("kotlin(") || line.contains("org.jetbrains.kotlin") {
            kotlin = true;
        }
        for q in quoted(line) {
            // `group:artifact:version` dependencies and plugin ids.
            let mut parts = q.split(':');
            let group = parts.next().unwrap_or_default();
            let artifact = parts.next();
            f.dep(JVM, group, || line_evidence(path, i + 1, raw));
            if let Some(a) = artifact {
                f.dep(JVM, a, || line_evidence(path, i + 1, raw));
            }
        }
    }
    if kotlin {
        f.add("Kotlin", Lang, path.to_string());
    } else {
        f.add("Java", Lang, path.to_string());
    }
}

fn read_composer(f: &mut Found, path: &str, contents: &str) {
    f.add("PHP", Lang, path.to_string());
    let Ok(v) = serde_json::from_str::<serde_json::Value>(contents) else {
        return;
    };
    for section in ["require", "require-dev"] {
        let Some(deps) = v.get(section).and_then(|d| d.as_object()) else {
            continue;
        };
        for dep in deps.keys() {
            f.dep(COMPOSER, dep, || format!("{path} {section}.{dep}"));
        }
    }
}

/// `docker.io/library/node:20-alpine` -> `node`; `bitnami/kafka:3` -> `bitnami/kafka`.
fn image_name(image: &str) -> String {
    let image = image.trim().trim_matches(['"', '\'']);
    let no_digest = image.split('@').next().unwrap_or(image);
    let parts: Vec<&str> = no_digest.split('/').collect();
    // Drop a registry host (`docker.io`, `ghcr.io`, `host:5000`) and `library/`.
    let skip = usize::from(
        parts.len() > 1
            && (parts[0].contains('.') || parts[0].contains(':') || parts[0] == "localhost"),
    );
    let mut rest: Vec<&str> = parts.into_iter().skip(skip).collect();
    if rest.first() == Some(&"library") && rest.len() > 1 {
        rest.remove(0);
    }
    let joined = rest.join("/");
    joined.split(':').next().unwrap_or_default().to_lowercase()
}

fn read_dockerfile(f: &mut Found, path: &str, contents: &str) {
    f.add("Docker", Tool, path.to_string());
    for (i, raw) in contents.lines().enumerate() {
        let line = raw.trim();
        let Some(rest) = line
            .get(..5)
            .filter(|p| p.eq_ignore_ascii_case("from "))
            .map(|_| &line[5..])
        else {
            continue;
        };
        let image = rest.split_whitespace().find(|w| !w.starts_with("--"));
        if let Some(img) = image {
            f.dep(IMAGES, &image_name(img), || line_evidence(path, i + 1, raw));
        }
    }
}

fn read_compose(f: &mut Found, path: &str, contents: &str) {
    f.add("Docker", Tool, path.to_string());
    for (i, raw) in contents.lines().enumerate() {
        let line = strip_comment(raw, "#").trim();
        if let Some(img) = line.strip_prefix("image:") {
            f.dep(IMAGES, &image_name(img), || line_evidence(path, i + 1, raw));
        }
    }
}

fn read_workflow(f: &mut Found, path: &str, contents: &str) {
    f.add("GitHub Actions", Tool, path.to_string());
    for (i, raw) in contents.lines().enumerate() {
        let line = strip_comment(raw, "#")
            .trim()
            .trim_start_matches("- ")
            .trim();
        if let Some(uses) = line.strip_prefix("uses:") {
            let action = uses.trim().trim_matches(['"', '\'']);
            let action = action.split('@').next().unwrap_or(action);
            f.dep(ACTIONS, action, || line_evidence(path, i + 1, raw));
        }
    }
}

fn read_terraform(f: &mut Found, path: &str, contents: &str) {
    f.add("Terraform", Tool, path.to_string());
    for (i, raw) in contents.lines().enumerate() {
        let line = strip_comment(raw, "#").trim();
        let provider = line
            .strip_prefix("provider ")
            .and_then(|r| quoted(r).first().copied());
        // `required_providers { aws = { source = "hashicorp/aws" } }`
        let source = line
            .split_once("source")
            .filter(|(_, v)| v.trim_start().starts_with('='))
            .and_then(|(_, v)| quoted(v).first().copied())
            .and_then(|s| s.rsplit('/').next());
        for p in provider.into_iter().chain(source) {
            f.dep(TF_PROVIDERS, p, || line_evidence(path, i + 1, raw));
        }
    }
}

fn read_kubernetes(f: &mut Found, path: &str, contents: &str) {
    let has = |k: &str| contents.lines().any(|l| l.trim_start().starts_with(k));
    if has("apiVersion:") && has("kind:") {
        f.add("Kubernetes", Tool, path.to_string());
    }
}

fn read_prisma_schema(f: &mut Found, path: &str, contents: &str) {
    f.add("Prisma", Fw, path.to_string());
    for (i, raw) in contents.lines().enumerate() {
        let line = raw.trim();
        if let Some(v) = line.strip_prefix("provider")
            && v.trim_start().starts_with('=')
        {
            let db = match quoted(v).first().copied() {
                Some("postgresql" | "postgres") => Some(("PostgreSQL", Db)),
                Some("mysql") => Some(("MySQL", Db)),
                Some("sqlite") => Some(("SQLite", Db)),
                Some("mongodb") => Some(("MongoDB", Db)),
                _ => None,
            };
            if let Some((name, cat)) = db {
                f.add(name, cat, line_evidence(path, i + 1, raw));
            }
        }
    }
}

fn read_manifest(f: &mut Found, file: &ManifestFile) {
    let path = file.path.trim().replace('\\', "/");
    let path = path.trim_start_matches("./");
    let name = file_name(path);
    let lower = name.to_lowercase();
    let c = file.contents.as_str();
    let in_workflows = path.contains(".github/workflows/");
    let yaml = lower.ends_with(".yml") || lower.ends_with(".yaml");
    let config = |stem: &str| lower.starts_with(&format!("{stem}.config."));
    match lower.as_str() {
        "package.json" => read_package_json(f, path, c),
        "cargo.toml" => read_cargo_toml(f, path, c),
        "requirements.txt" | "requirements-dev.txt" | "dev-requirements.txt" => {
            read_requirements(f, path, c);
        }
        "pyproject.toml" => read_pyproject(f, path, c),
        "go.mod" => read_go_mod(f, path, c),
        "gemfile" => read_gemfile(f, path, c),
        "pom.xml" => read_pom(f, path, c),
        "build.gradle" | "build.gradle.kts" => read_gradle(f, path, c),
        "composer.json" => read_composer(f, path, c),
        "vercel.json" => f.add("Vercel", Tool, path.to_string()),
        "fly.toml" => f.add("Fly.io", Tool, path.to_string()),
        "netlify.toml" => f.add("Netlify", Tool, path.to_string()),
        "wrangler.toml" | "wrangler.json" | "wrangler.jsonc" => {
            f.add("Cloudflare", Tool, path.to_string());
        }
        "jenkinsfile" => f.add("Jenkins", Tool, path.to_string()),
        ".gitlab-ci.yml" => f.add("GitLab CI", Tool, path.to_string()),
        "tsconfig.json" => f.add("TypeScript", Lang, path.to_string()),
        "schema.prisma" => read_prisma_schema(f, path, c),
        "chart.yaml" => {
            f.add("Helm", Tool, path.to_string());
            f.add("Kubernetes", Tool, path.to_string());
        }
        _ if lower == "dockerfile"
            || lower.starts_with("dockerfile.")
            || lower.ends_with(".dockerfile") =>
        {
            read_dockerfile(f, path, c);
        }
        _ if (lower.starts_with("docker-compose") || lower.starts_with("compose.")) && yaml => {
            read_compose(f, path, c);
        }
        _ if in_workflows && yaml => read_workflow(f, path, c),
        _ if path.contains(".circleci/") && yaml => f.add("CircleCI", Tool, path.to_string()),
        _ if lower.ends_with(".tf") || lower == ".terraform.lock.hcl" => read_terraform(f, path, c),
        _ if lower.starts_with("requirements") && lower.ends_with(".txt") => {
            read_requirements(f, path, c);
        }
        _ if config("tailwind") => f.add("Tailwind", Fw, path.to_string()),
        _ if lower.starts_with("next.config.") => f.add("Next.js", Fw, path.to_string()),
        _ if config("vite") => f.add("Vite", Tool, path.to_string()),
        _ if config("vitest") => f.add("Vitest", Fw, path.to_string()),
        _ if config("playwright") => f.add("Playwright", Fw, path.to_string()),
        _ if config("jest") => f.add("Jest", Fw, path.to_string()),
        _ if yaml => read_kubernetes(f, path, c),
        _ => {}
    }
}

fn read_extensions(f: &mut Found, extensions: &BTreeMap<String, u32>) {
    // language -> (total files, ["*.ts", "*.tsx"])
    let mut langs: BTreeMap<&str, (u32, Vec<String>)> = BTreeMap::new();
    for (ext, count) in extensions {
        let e = ext.trim().trim_start_matches('.').to_lowercase();
        let Some((_, lang)) = EXTENSIONS.iter().find(|(x, _)| *x == e) else {
            continue;
        };
        let entry = langs.entry(lang).or_default();
        entry.0 = entry.0.saturating_add(*count);
        let pattern = format!("*.{e}");
        if !entry.1.contains(&pattern) {
            entry.1.push(pattern);
        }
    }
    for (lang, (count, patterns)) in langs {
        if count < MIN_LANGUAGE_FILES {
            continue;
        }
        let unit = if count == 1 { "file" } else { "files" };
        f.add(
            lang,
            Lang,
            format!("{} ({count} {unit})", patterns.join(", ")),
        );
    }
}

/// Technologies from manifests and from file-extension counts (`rs` -> 42).
/// Sorted by evidence strength (number of evidence lines, most first), then name. Deterministic:
/// the same input in any order gives the same result.
pub fn detect_tech(
    files: &[ManifestFile],
    extensions: &BTreeMap<String, u32>,
) -> Vec<DetectedTech> {
    let mut sorted: Vec<&ManifestFile> = files.iter().collect();
    sorted.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.contents.cmp(&b.contents))
    });
    let mut found = Found::default();
    for file in sorted {
        read_manifest(&mut found, file);
    }
    read_extensions(&mut found, extensions);
    let mut out: Vec<(usize, DetectedTech)> = found
        .techs
        .into_iter()
        .map(|(name, (category, mut evidence))| {
            let strength = evidence.len();
            evidence.truncate(MAX_EVIDENCE);
            (
                strength,
                DetectedTech {
                    name,
                    category,
                    evidence,
                },
            )
        })
        .collect();
    out.sort_by(|(sa, a), (sb, b)| {
        sb.cmp(sa)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    out.into_iter().map(|(_, t)| t).collect()
}

// ---------------------------------------------------------------------------------------------
// A connected folder's project: its name, one-line description and dates (round 4 correction,
// item 7). Pure; nv-agent reads the files and their times.
// ---------------------------------------------------------------------------------------------

/// The longest one-line description taken from a README or a manifest (characters).
pub const MAX_DESCRIPTION_CHARS: usize = 160;

/// A project's name: the README's first heading (`merge::readme_title`) when it has one, else
/// the folder name with `-`, `_` and `.` turned into spaces and each word capitalised
/// (`kelp-notes` -> `Kelp Notes`; a word already holding capitals, `iOS`, is kept as written).
pub fn project_name(folder: &str, readme: &str) -> String {
    if let Some(t) = crate::merge::readme_title(readme) {
        return t;
    }
    let words: Vec<String> = folder
        .split(['-', '_', '.', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            if w.chars().any(char::is_uppercase) {
                w.to_string()
            } else {
                let mut c = w.chars();
                c.next()
                    .map(|f| f.to_uppercase().chain(c).collect())
                    .unwrap_or_default()
            }
        })
        .collect();
    if words.is_empty() {
        folder.trim().to_string()
    } else {
        words.join(" ")
    }
}

/// `text` cut to [`MAX_DESCRIPTION_CHARS`] at a word, with `...` when cut.
fn capped(text: &str) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= MAX_DESCRIPTION_CHARS {
        return t;
    }
    let mut out = String::new();
    for w in t.split(' ') {
        if out.chars().count() + w.chars().count() + 1 > MAX_DESCRIPTION_CHARS - 3 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    format!("{}...", out.trim_end_matches([',', ';', ':', '.']))
}

/// Inline Markdown removed: `[text](url)` -> `text`, emphasis and code marks dropped.
fn plain_markdown(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find("](") {
            Some(mid) if !after[..mid].contains('[') => {
                out.push_str(&after[..mid]);
                let tail = &after[mid + 2..];
                rest = tail.find(')').map_or("", |close| &tail[close + 1..]);
            }
            _ => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.chars()
        .filter(|c| !matches!(c, '*' | '`' | '_'))
        .collect::<String>()
        .trim()
        .to_string()
}

/// The README's first paragraph after its title, as plain text and capped: headings, badges,
/// images, HTML lines, code fences, tables, lists and quotes are passed over. `None` when there
/// is none.
pub fn readme_description(readme: &str) -> Option<String> {
    let mut para: Vec<String> = Vec::new();
    let mut fence = false;
    let lines: Vec<&str> = readme.lines().take(200).collect();
    for (i, raw) in lines.iter().enumerate() {
        let l = raw.trim();
        if l.starts_with("```") || l.starts_with("~~~") {
            fence = !fence;
            if !para.is_empty() {
                break;
            }
            continue;
        }
        if fence {
            continue;
        }
        // A setext underline, and the line it underlines (a title).
        let underline =
            |s: &str| s.len() >= 3 && (s.chars().all(|c| c == '=') || s.chars().all(|c| c == '-'));
        let next_is_underline = lines.get(i + 1).is_some_and(|n| underline(n.trim()));
        let skip = l.is_empty()
            || l.starts_with('#')
            || l.starts_with("![")
            || l.starts_with("[![")
            || l.starts_with('<')
            || l.starts_with('|')
            || l.starts_with('>')
            || l.starts_with("- ")
            || l.starts_with("* ")
            || underline(l)
            || (para.is_empty() && next_is_underline);
        if skip {
            if !para.is_empty() {
                break;
            }
            continue;
        }
        let p = plain_markdown(l);
        if !p.is_empty() {
            para.push(p);
        }
    }
    let text = para.join(" ");
    (!text.trim().is_empty()).then(|| capped(&text))
}

/// A manifest's own description (`package.json` `description`, the `description = "..."` of a
/// `Cargo.toml` or `pyproject.toml`), capped; the first manifest that has one. `None` when none
/// does.
pub fn manifest_description(files: &[ManifestFile]) -> Option<String> {
    for f in files {
        let name = f
            .path
            .rsplit('/')
            .next()
            .unwrap_or(&f.path)
            .to_ascii_lowercase();
        let found = if name == "package.json" {
            serde_json::from_str::<serde_json::Value>(&f.contents)
                .ok()
                .and_then(|v| v.get("description")?.as_str().map(str::to_string))
        } else if name == "cargo.toml" || name == "pyproject.toml" {
            f.contents.lines().find_map(|line| {
                let (k, v) = line.split_once('=')?;
                if k.trim() != "description" {
                    return None;
                }
                let v = v.trim();
                let v = v.strip_prefix('"')?.strip_suffix('"')?;
                Some(v.to_string())
            })
        } else {
            None
        };
        if let Some(d) = found.filter(|d| !d.trim().is_empty()) {
            return Some(capped(&d));
        }
    }
    None
}

/// `Mar 2024 – Aug 2025` from a project's first and last change (`Mar 2024` when both are in
/// the same month; `Present` for an end within the last 60 days of `now`). Empty when either is
/// unknown.
pub fn change_dates(
    first: Option<crate::types::Timestamp>,
    last: Option<crate::types::Timestamp>,
    now: crate::types::Timestamp,
) -> String {
    const M: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let label = |t: crate::types::Timestamp| {
        let d = t.inner().date();
        format!(
            "{} {}",
            M[(u8::from(d.month()) as usize).saturating_sub(1) % 12],
            d.year()
        )
    };
    let (Some(first), Some(last)) = (first, last) else {
        return String::new();
    };
    let (first, last) = if first <= last {
        (first, last)
    } else {
        (last, first)
    };
    let end = if now.secs_since(last) < 60 * 86_400 {
        "Present".to_string()
    } else {
        label(last)
    };
    let start = label(first);
    if start == end {
        start
    } else {
        format!("{start} \u{2013} {end}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_on_a_mac_never_pops_the_developer_tools_dialog() {
        use std::path::{Path, PathBuf};
        let have =
            |list: &'static [&'static str]| move |p: &Path| list.iter().any(|x| Path::new(x) == p);
        let both = have(&["/usr/bin/git", "/opt/homebrew/bin/git"]);
        let found = git_on_path("/usr/bin:relative:/opt/homebrew/bin:/bin", &both);
        assert_eq!(
            found,
            [
                Path::new("/usr/bin").join("git"),
                Path::new("/opt/homebrew/bin").join("git")
            ]
        );
        let stub = PathBuf::from(APPLE_GIT_STUB);
        let brew = PathBuf::from("/opt/homebrew/bin/git");
        // Homebrew's git first: the stub is never asked about.
        let mut asked = 0;
        let mut ask = || {
            asked += 1;
            false
        };
        assert_eq!(
            choose_git(&[brew.clone(), stub.clone()], &mut ask),
            Some(brew.clone())
        );
        assert_eq!(asked, 0);
        // The stub first and no tools: skip it for the next one; none at all: no git.
        assert_eq!(
            choose_git(&[stub.clone(), brew.clone()], &mut || false),
            Some(brew)
        );
        assert_eq!(choose_git(std::slice::from_ref(&stub), &mut || false), None);
        assert_eq!(choose_git(&[], &mut || true), None);
        // The stub with the tools installed is a real git.
        assert_eq!(
            choose_git(std::slice::from_ref(&stub), &mut || true),
            Some(stub)
        );
        // xcode-select's answers.
        let clt = have(&["/Library/Developer/CommandLineTools/usr/bin/git"]);
        assert!(developer_tools_present(
            true,
            "/Library/Developer/CommandLineTools\n",
            &clt
        ));
        assert!(!developer_tools_present(
            false,
            "/Library/Developer/CommandLineTools\n",
            &clt
        ));
        assert!(!developer_tools_present(
            true,
            "/Applications/Xcode.app/Contents/Developer\n",
            &clt
        ));
        assert!(!developer_tools_present(true, "", &clt));
        assert!(!developer_tools_present(
            true,
            "xcode-select: error: unable to get active developer directory",
            &clt
        ));
    }

    #[test]
    fn a_folder_project_is_named_described_and_dated() {
        // The README's first heading wins.
        assert_eq!(
            project_name("kelp-notes", "# Kelp Notes\n\nText."),
            "Kelp Notes"
        );
        // Else the folder name, separators to spaces, words capitalised.
        assert_eq!(project_name("kelp-notes", ""), "Kelp Notes");
        assert_eq!(
            project_name("tide_watch.cli", "no heading here"),
            "Tide Watch Cli"
        );
        assert_eq!(project_name("iOS-reader", ""), "iOS Reader");
        // The first paragraph, markup removed; badges and headings passed over.
        let readme = "# Kelp Notes\n[![build](https://ci.example/b.svg)](https://ci.example)\n\nA **local** notes indexer for\n[Markdown](https://md.example) folders.\n\n## Install\nRun it.";
        assert_eq!(
            readme_description(readme).as_deref(),
            Some("A local notes indexer for Markdown folders.")
        );
        assert_eq!(
            readme_description("# Only a title\n\n## And a section\n"),
            None
        );
        let long = format!("# T\n\n{}", "word ".repeat(80));
        let d = readme_description(&long).unwrap();
        assert!(
            d.chars().count() <= MAX_DESCRIPTION_CHARS && d.ends_with("..."),
            "{d}"
        );
        // A manifest's description.
        let files = vec![
            ManifestFile {
                path: "Cargo.toml".into(),
                contents: "[package]\nname = \"kelp\"\ndescription = \"Notes, indexed.\"\n".into(),
            },
            ManifestFile {
                path: "web/package.json".into(),
                contents: "{\"description\": \"The web half.\"}".into(),
            },
        ];
        assert_eq!(
            manifest_description(&files).as_deref(),
            Some("Notes, indexed.")
        );
        assert_eq!(
            manifest_description(&files[1..]).as_deref(),
            Some("The web half.")
        );
        // Dates from the first and last change, month and year.
        let t = |s: &str| crate::types::Timestamp::parse(s).unwrap();
        let now = t("2026-11-20T00:00:00Z");
        assert_eq!(
            change_dates(
                Some(t("2024-03-02T00:00:00Z")),
                Some(t("2025-08-30T00:00:00Z")),
                now
            ),
            "Mar 2024 \u{2013} Aug 2025"
        );
        assert_eq!(
            change_dates(
                Some(t("2025-08-30T00:00:00Z")),
                Some(t("2024-03-02T00:00:00Z")),
                now
            ),
            "Mar 2024 \u{2013} Aug 2025"
        );
        assert_eq!(
            change_dates(
                Some(t("2026-02-01T00:00:00Z")),
                Some(t("2026-11-01T00:00:00Z")),
                now
            ),
            "Feb 2026 \u{2013} Present"
        );
        assert_eq!(change_dates(None, Some(now), now), "");
    }

    #[test]
    fn image_names() {
        assert_eq!(image_name("docker.io/library/node:20-alpine"), "node");
        assert_eq!(image_name("bitnami/kafka:3.7"), "bitnami/kafka");
        assert_eq!(image_name("postgres@sha256:abc"), "postgres");
        assert_eq!(image_name("localhost:5000/app"), "app");
        assert_eq!(image_name(""), "");
    }

    #[test]
    fn requirement_names() {
        assert_eq!(
            requirement_name("Django[argon2]>=4.2 ; python_version > '3'").as_deref(),
            Some("django")
        );
        assert_eq!(
            requirement_name("scikit_learn==1.5").as_deref(),
            Some("scikit-learn")
        );
        assert_eq!(requirement_name("-r base.txt"), None);
        assert_eq!(requirement_name("git+https://x.example/y.git"), None);
        assert_eq!(requirement_name("   "), None);
    }

    #[test]
    fn quoted_strings() {
        assert_eq!(quoted(r#"gem "rails", '~> 7'"#), vec!["rails", "~> 7"]);
        assert_eq!(quoted(r#"unterminated "abc"#), Vec::<&str>::new());
    }
}
