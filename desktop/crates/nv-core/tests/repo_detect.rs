//! Technologies from fictional manifests and extension counts.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::collections::BTreeMap;

use nv_core::*;

fn file(path: &str, contents: &str) -> ManifestFile {
    ManifestFile {
        path: path.into(),
        contents: contents.into(),
    }
}

fn detect(files: &[ManifestFile]) -> Vec<DetectedTech> {
    detect_tech(files, &BTreeMap::new())
}

fn names(t: &[DetectedTech]) -> Vec<&str> {
    t.iter().map(|t| t.name.as_str()).collect()
}

fn find<'a>(t: &'a [DetectedTech], name: &str) -> &'a DetectedTech {
    t.iter()
        .find(|x| x.name == name)
        .unwrap_or_else(|| panic!("{name} not found in {:?}", names(t)))
}

fn has(t: &[DetectedTech], name: &str) -> bool {
    t.iter().any(|x| x.name == name)
}

#[test]
fn package_json() {
    let t = detect(&[file(
        "web/package.json",
        r#"{
          "name": "sample-web",
          "dependencies": { "react": "^19.0.0", "next": "16.0.0", "@prisma/client": "6", "express": "5", "left-pad": "1" },
          "devDependencies": { "typescript": "5.9", "tailwindcss": "4", "vite": "7", "jest": "30", "@playwright/test": "1.50", "@sentry/nextjs": "9" }
        }"#,
    )]);
    for n in [
        "React",
        "Next.js",
        "Prisma",
        "Express",
        "Node.js",
        "TypeScript",
        "Tailwind",
        "Vite",
        "Jest",
        "Playwright",
        "Sentry",
    ] {
        assert!(has(&t, n), "{n} in {:?}", names(&t));
    }
    assert!(!t.iter().any(|x| x.name.to_lowercase().contains("pad")));
    assert_eq!(
        find(&t, "React").category,
        SkillCategory::FrameworksLibraries
    );
    assert_eq!(find(&t, "TypeScript").category, SkillCategory::Languages);
    assert_eq!(find(&t, "Vite").category, SkillCategory::ToolsPlatforms);
    assert_eq!(
        find(&t, "Vite").evidence,
        vec!["web/package.json devDependencies.vite".to_string()]
    );
}

#[test]
fn cargo_toml() {
    let t = detect(&[file(
        "Cargo.toml",
        r#"
[package]
name = "sample"   # a comment with tokio in it

[dependencies]
tokio = { version = "1", features = ["full"] }
serde.workspace = true
"axum" = "0.8"
rusqlite = "0.3"

[dev-dependencies]
tempfile = "3"

[target.'cfg(windows)'.dependencies]
tonic = "0.12"

[dependencies.sqlx]
version = "0.8"
"#,
    )]);
    for n in ["Rust", "Tokio", "Serde", "Axum", "SQLite", "gRPC", "SQLx"] {
        assert!(has(&t, n), "{n} in {:?}", names(&t));
    }
    assert_eq!(
        find(&t, "Tokio").evidence,
        vec![r#"Cargo.toml line 6: tokio = { version = "1", features = ["full"] }"#.to_string()]
    );
    assert_eq!(find(&t, "SQLite").category, SkillCategory::Database);
    // `name` and `version` keys are not dependencies.
    assert_eq!(t.len(), 7, "{:?}", names(&t));
}

#[test]
fn requirements_txt() {
    let t = detect(&[file(
        "requirements.txt",
        "# pinned\nDjango[argon2]==5.1\npsycopg2-binary>=2.9 ; python_version > '3.10'\n-r base.txt\nscikit_learn\ngit+https://code.example/x.git\nnumpy  # numbers\n",
    )]);
    for n in ["Python", "Django", "PostgreSQL", "scikit-learn", "NumPy"] {
        assert!(has(&t, n), "{n} in {:?}", names(&t));
    }
    assert_eq!(
        find(&t, "Django").evidence,
        vec!["requirements.txt line 2: Django[argon2]==5.1".to_string()]
    );
}

#[test]
fn pyproject_toml() {
    let t = detect(&[file(
        "service/pyproject.toml",
        r#"
[project]
name = "sample"
dependencies = [
  "fastapi>=0.115",
  "uvicorn[standard]>=0.30",
  "pydantic",
]

[project.optional-dependencies]
ml = ["torch", "pandas"]

[tool.poetry.group.dev.dependencies]
pytest = "^8"
python = "^3.12"
"#,
    )]);
    for n in [
        "Python", "FastAPI", "Pydantic", "PyTorch", "pandas", "pytest",
    ] {
        assert!(has(&t, n), "{n} in {:?}", names(&t));
    }
}

#[test]
fn go_mod() {
    let t = detect(&[file(
        "go.mod",
        "module code.example/sample\n\ngo 1.24\n\nrequire (\n\tgithub.com/gin-gonic/gin v1.10.0\n\tgithub.com/jackc/pgx/v5 v5.7.0 // indirect\n)\n\nrequire google.golang.org/grpc v1.70.0\n",
    )]);
    for n in ["Go", "Gin", "PostgreSQL", "gRPC"] {
        assert!(has(&t, n), "{n} in {:?}", names(&t));
    }
}

#[test]
fn gemfile() {
    let t = detect(&[file(
        "Gemfile",
        "source 'https://rubygems.example'\ngem 'rails', '~> 8.0'\ngem \"pg\"\n# gem 'redis'\ngem 'sidekiq'\n",
    )]);
    for n in ["Ruby", "Rails", "PostgreSQL", "Sidekiq"] {
        assert!(has(&t, n), "{n} in {:?}", names(&t));
    }
    assert!(!has(&t, "Redis"), "commented out");
}

#[test]
fn pom_and_gradle() {
    let t = detect(&[file(
        "pom.xml",
        "<project>\n<dependencies>\n<dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-web</artifactId></dependency>\n<dependency><groupId>org.postgresql</groupId><artifactId>postgresql</artifactId></dependency>\n</dependencies>\n</project>",
    )]);
    for n in ["Java", "Spring Boot", "Spring", "PostgreSQL"] {
        assert!(has(&t, n), "{n} in {:?}", names(&t));
    }
    let t = detect(&[file(
        "app/build.gradle.kts",
        "plugins {\n  kotlin(\"jvm\") version \"2.1.0\"\n  id(\"org.springframework.boot\") version \"3.4.0\"\n}\ndependencies {\n  implementation(\"org.apache.kafka:kafka-clients:3.9.0\")\n}\n",
    )]);
    for n in ["Kotlin", "Spring Boot", "Kafka"] {
        assert!(has(&t, n), "{n} in {:?}", names(&t));
    }
    assert!(!has(&t, "Java"));
}

#[test]
fn composer_json() {
    let t = detect(&[file(
        "composer.json",
        r#"{"require": {"php": "^8.3", "laravel/framework": "^11.0"}, "require-dev": {"phpunit/phpunit": "^11"}}"#,
    )]);
    for n in ["PHP", "Laravel", "PHPUnit"] {
        assert!(has(&t, n), "{n} in {:?}", names(&t));
    }
}

#[test]
fn docker_files() {
    let t = detect(&[
        file(
            "Dockerfile",
            "FROM --platform=linux/amd64 docker.io/library/node:22-alpine AS build\nRUN npm ci\nFROM nginx:1.27\n",
        ),
        file(
            "docker-compose.yml",
            "services:\n  db:\n    image: postgres:17\n  cache:\n    image: \"redis:7\"\n",
        ),
    ]);
    for n in ["Docker", "Node.js", "Nginx", "PostgreSQL", "Redis"] {
        assert!(has(&t, n), "{n} in {:?}", names(&t));
    }
    // Docker is shown by two files.
    assert_eq!(find(&t, "Docker").evidence.len(), 2);
    assert_eq!(t[0].name, "Docker", "the strongest evidence sorts first");
}

#[test]
fn ci_and_hosting() {
    let t = detect(&[
        file(
            ".github/workflows/ci.yml",
            "jobs:\n  build:\n    steps:\n      - uses: actions/checkout@v4\n      - uses: aws-actions/configure-aws-credentials@v4\n",
        ),
        file("vercel.json", "{}"),
        file("deploy/fly.toml", "app = 'sample'"),
        file(
            "infra/main.tf",
            "terraform {\n  required_providers {\n    cloudflare = { source = \"cloudflare/cloudflare\" }\n  }\n}\nprovider \"aws\" {\n  region = \"us-west-2\"\n}\n",
        ),
        file(
            "k8s/deploy.yaml",
            "apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: sample\n",
        ),
    ]);
    for n in [
        "GitHub Actions",
        "AWS",
        "Vercel",
        "Fly.io",
        "Terraform",
        "Cloudflare",
        "Kubernetes",
    ] {
        assert!(has(&t, n), "{n} in {:?}", names(&t));
    }
    assert_eq!(find(&t, "AWS").evidence.len(), 2, "workflow and terraform");
}

#[test]
fn languages_from_extensions_ignore_tiny_counts() {
    let mut ext = BTreeMap::new();
    ext.insert("rs".to_string(), 42);
    ext.insert(".ts".to_string(), 30);
    ext.insert("TSX".to_string(), 12);
    ext.insert("sh".to_string(), 1);
    ext.insert("png".to_string(), 99);
    ext.insert("py".to_string(), 2);
    let t = detect_tech(&[], &ext);
    assert_eq!(names(&t), vec!["Rust", "TypeScript"]);
    assert_eq!(
        find(&t, "Rust").evidence,
        vec!["*.rs (42 files)".to_string()]
    );
    assert_eq!(
        find(&t, "TypeScript").evidence,
        vec!["*.ts, *.tsx (42 files)".to_string()]
    );
}

#[test]
fn ordering_is_by_strength_then_name_and_independent_of_input_order() {
    let a = file(
        "a/package.json",
        r#"{"dependencies":{"react":"1","redis":"1"}}"#,
    );
    let b = file("b/package.json", r#"{"dependencies":{"react":"1"}}"#);
    let c = file(
        "Cargo.toml",
        "[package]\nname='x'\n[dependencies]\nredis='1'\n",
    );
    let mut ext = BTreeMap::new();
    ext.insert("rs".to_string(), 5);
    let one = detect_tech(&[a.clone(), b.clone(), c.clone()], &ext);
    let two = detect_tech(&[c, b, a], &ext);
    assert_eq!(one, two);
    // React: 2 files; Redis: 2 files; Rust: 2 (Cargo.toml and *.rs). Ties break by name.
    assert_eq!(names(&one), vec!["React", "Redis", "Rust"]);
}

#[test]
fn malformed_manifests_never_panic() {
    let junk = [
        "",
        "{",
        "[[[",
        "\"",
        "]]]",
        "FROM",
        "from ",
        "gem '",
        "require (",
        "provider \"",
        "dependencies = [\"unterminated",
        "<artifactId>spring-boot",
        "\u{feff}{\"dependencies\": 5}",
        "é = \"x\"\n[dependencies]\né = 1\n",
        "image:",
        "uses:",
    ];
    let names = [
        "package.json",
        "Cargo.toml",
        "requirements.txt",
        "pyproject.toml",
        "go.mod",
        "Gemfile",
        "pom.xml",
        "build.gradle",
        "composer.json",
        "Dockerfile",
        "docker-compose.yml",
        ".github/workflows/x.yml",
        "main.tf",
        "x.yaml",
        "schema.prisma",
        "",
        "/",
        "weird\\path\\Cargo.toml",
    ];
    for n in names {
        for j in junk {
            let _ = detect(&[file(n, j)]);
        }
    }
    // A malformed package.json yields nothing; it is not guessed at.
    assert!(detect(&[file("package.json", "{\"dependencies\": {\"react\": ")]).is_empty());
    let mut ext = BTreeMap::new();
    ext.insert(String::new(), u32::MAX);
    ext.insert("ts".to_string(), u32::MAX);
    ext.insert("tsx".to_string(), u32::MAX);
    let t = detect_tech(&[], &ext);
    assert_eq!(names_of(&t), vec!["TypeScript"]);
}

fn names_of(t: &[DetectedTech]) -> Vec<&str> {
    names(t)
}
