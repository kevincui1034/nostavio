//! The dependency-to-skill table and each manifest reader on its awkward forms: the table's
//! size per ecosystem, every skill in the vocabulary, nothing guessed from a name.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use nv_core::{DependencySkill, Ecosystem, EffectiveRules};
use nv_import::ImportError;
use nv_import::deps::{
    bad_data_lines, builtin_dependency_skills, builtin_marker_skills, builtin_rules,
    dependencies_of, manifest_info, skills_of_manifest, skills_of_markers,
};

fn skills(file: &str, text: &str) -> Vec<String> {
    skills_of_manifest(file, text, &builtin_rules()).unwrap()
}

fn sorted<S: AsRef<str>>(v: Vec<S>) -> Vec<String> {
    let mut v: Vec<String> = v.iter().map(|s| s.as_ref().to_string()).collect();
    v.sort();
    v
}

fn names(file: &str, text: &str) -> Vec<String> {
    dependencies_of(file, text)
        .unwrap()
        .into_iter()
        .map(|(_, n)| n)
        .collect()
}

#[test]
fn the_table_is_large_and_spelled_as_the_vocabulary() {
    let deps = builtin_dependency_skills();
    let markers = builtin_marker_skills();
    assert!(bad_data_lines().is_empty(), "{:?}", bad_data_lines());
    let mut per: BTreeMap<String, usize> = BTreeMap::new();
    for d in &deps {
        *per.entry(format!("{:?}", d.ecosystem)).or_default() += 1;
        assert!(
            nv_core::lexicon::is_skill_term(&d.skill),
            "{} -> {} is not in the vocabulary",
            d.pattern,
            d.skill
        );
    }
    for m in &markers {
        assert!(
            nv_core::lexicon::is_skill_term(&m.skill),
            "{} -> {} is not in the vocabulary",
            m.marker,
            m.skill
        );
    }
    assert!(deps.len() >= 400, "{}", deps.len());
    assert_eq!(per.len(), 10, "{per:?}");
    for (eco, n) in &per {
        assert!(*n >= 25, "{eco}: {n}");
    }
    eprintln!(
        "dependency table: {} entries {per:?}; marker table: {} entries",
        deps.len(),
        markers.len()
    );
    // No rule twice.
    let mut seen = std::collections::HashSet::new();
    for d in &deps {
        assert!(
            seen.insert((d.ecosystem, d.pattern.to_lowercase(), d.skill.clone())),
            "{d:?} twice"
        );
    }
}

#[test]
fn npm_and_composer() {
    let pkg = r#"{ "dependencies": { "next": "15", "@aws-sdk/client-s3": "3" },
        "devDependencies": { "vitest": "2" }, "peerDependencies": { "react": "*" },
        "optionalDependencies": { "left-pad-fictional": "1" } }"#;
    let s = skills("package.json", pkg);
    assert_eq!(
        sorted(s),
        sorted(vec!["Next.js", "AWS", "S3", "Vitest", "React"])
    );
    assert!(matches!(
        skills_of_manifest("package.json", "{ not json", &builtin_rules()),
        Err(ImportError::Unreadable(_))
    ));
    let composer = r#"{ "require": { "php": ">=8", "ext-json": "*", "laravel/framework": "^11",
        "symfony/console": "^7" }, "require-dev": { "phpunit/phpunit": "^11" } }"#;
    assert_eq!(
        sorted(names("composer.json", composer)),
        sorted(vec![
            "laravel/framework",
            "symfony/console",
            "phpunit/phpunit"
        ])
    );
    assert_eq!(
        sorted(skills("composer.json", composer)),
        sorted(vec!["Laravel", "Symfony", "PHPUnit"])
    );
}

#[test]
fn python_requirements_grammar() {
    let req = "# comment\n-r base.txt\n-c constraints.txt\n--extra-index-url https://x.example/simple\n\
        Django[argon2,bcrypt]>=4.2,<5 ; python_version >= \"3.10\"\n\
        psycopg2_binary==2.9.9 \\\n    --hash=sha256:00\n\
        torch @ https://download.example.org/torch-2.5-cp312.whl\n\
        -e git+https://git.example.org/x/kelp.git@main#egg=celery\n\
        https://files.example.org/numpy-2.0.tar.gz\n\
        ./vendor/local_pkg\n\
        Flask  # trailing comment\n\
        unknown-package-xyz==1.0\n";
    assert_eq!(
        names("requirements.txt", req),
        vec![
            "Django",
            "psycopg2_binary",
            "torch",
            "celery",
            "Flask",
            "unknown-package-xyz"
        ]
    );
    assert_eq!(
        skills("requirements.txt", req),
        vec!["Django", "PostgreSQL", "PyTorch", "Celery", "Flask"]
    );
    // Other requirements file names.
    assert!(!skills("requirements-dev.txt", "pytest\n").is_empty());
    assert!(!skills("requirements/prod.txt", "redis\n").is_empty());
}

#[test]
fn pyproject_pipfile_setup_and_conda() {
    let pyproject = r#"
[project]
name = "kelp"
description = "Field notes"
dependencies = ["fastapi[standard]>=0.115", "SQLAlchemy>=2 ; python_version>='3.11'"]
[project.optional-dependencies]
ml = ["scikit-learn"]
[dependency-groups]
dev = ["pytest>=8", {include-group = "ml"}]
[tool.poetry.dependencies]
python = "^3.11"
Pandas = "^2"
[tool.poetry.group.docs.dependencies]
mkdocs = "*"
"#;
    assert_eq!(
        skills("pyproject.toml", pyproject),
        vec!["FastAPI", "SQLAlchemy", "scikit-learn", "pytest", "pandas"]
    );
    let info = manifest_info("pyproject.toml", pyproject);
    assert_eq!(info.name.as_deref(), Some("kelp"));
    assert_eq!(info.description.as_deref(), Some("Field notes"));
    assert!(matches!(
        dependencies_of("pyproject.toml", "[project\nname="),
        Err(ImportError::Unreadable(_))
    ));
    let pipfile = "[packages]\ndjango = \"*\"\npsycopg = {extras=[\"binary\"], version=\">=3\"}\n[dev-packages]\npytest-django = \"*\"\n";
    assert_eq!(
        skills("Pipfile", pipfile),
        vec!["Django", "PostgreSQL", "pytest"]
    );
    let setup = "setup(name='x', install_requires=['flask>=3', \"celery[redis]; python_version>='3.10'\"],\n  extras_require={'ml': ['xgboost'], 'aws': ['boto3']})";
    assert_eq!(
        skills("setup.py", setup),
        vec!["Flask", "Celery", "XGBoost", "AWS"]
    );
    let cfg = "[metadata]\nname = x\n[options]\ninstall_requires =\n    numpy>=1.26\n    pandas\n[options.extras_require]\nplot =\n    matplotlib\n";
    assert_eq!(
        skills("setup.cfg", cfg),
        vec!["NumPy", "pandas", "Matplotlib"]
    );
    let conda = "name: p\ndependencies:\n  - python=3.12\n  - conda-forge::numpy>=1.26\n  - pip\n  - pip:\n    - torch==2.5\n    - scikit-learn[all]\n";
    assert_eq!(
        skills("environment.yml", conda),
        vec!["NumPy", "PyTorch", "scikit-learn"]
    );
}

#[test]
fn cargo_toml_forms() {
    let cargo = r#"
[package]
name = "ledger"
description = "A ledger"
[dependencies]
axum = "0.7"
db = { package = "rusqlite", version = "0.32" }
[dependencies.tokio]
version = "1"
[dev-dependencies]
fictional_crate = "1"
[build-dependencies]
tonic-build = "0.12"
[target.'cfg(unix)'.dependencies]
tokio-postgres = "0.7"
[workspace.dependencies]
aws_sdk_s3 = "1"
"#;
    let n = names("Cargo.toml", cargo);
    assert!(n.contains(&"rusqlite".to_string()) && !n.contains(&"db".to_string()));
    // TOML tables may come back sorted: compare as sets.
    assert_eq!(
        sorted(skills("Cargo.toml", cargo)),
        sorted(vec!["Axum", "SQLite", "Tokio", "PostgreSQL", "AWS", "S3"])
    );
    assert_eq!(
        manifest_info("Cargo.toml", cargo).name.as_deref(),
        Some("ledger")
    );
}

#[test]
fn go_mod_forms() {
    let gomod = "module example.com/harbor/v2\n\ngo 1.23\n\nrequire (\n\tgithub.com/jackc/pgx/v5 v5.7.1\n\tgithub.com/Azure/azure-sdk-for-go/sdk/azcore v1.0.0 // azure\n\tgolang.org/x/sync v0.10.0 // indirect\n)\n\nrequire github.com/gin-gonic/gin v1.10.0\nrequire github.com/stripe/stripe-go/v81 v81.0.0 // indirect\nreplace github.com/lib/pq => ../pq\n";
    assert_eq!(
        names("go.mod", gomod),
        vec![
            "github.com/jackc/pgx/v5",
            "github.com/Azure/azure-sdk-for-go/sdk/azcore",
            "github.com/gin-gonic/gin"
        ]
    );
    assert_eq!(skills("go.mod", gomod), vec!["PostgreSQL", "Azure", "Gin"]);
    assert_eq!(
        manifest_info("go.mod", gomod).name.as_deref(),
        Some("harbor")
    );
}

#[test]
fn maven_and_gradle_forms() {
    let pom = r#"<?xml version="1.0"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
  <parent><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-parent</artifactId></parent>
  <name>Orchard</name>
  <dependencies>
    <!-- <dependency><groupId>redis.clients</groupId><artifactId>jedis</artifactId></dependency> -->
    <dependency><groupId>org.postgresql</groupId><artifactId>postgresql</artifactId></dependency>
    <dependency><groupId>com.fictional</groupId><artifactId>x</artifactId></dependency>
  </dependencies>
  <build><plugins><plugin><artifactId>maven-surefire-plugin</artifactId></plugin></plugins></build>
</project>"#;
    assert_eq!(skills("pom.xml", pom), vec!["Spring Boot", "PostgreSQL"]);
    assert_eq!(
        manifest_info("pom.xml", pom).name.as_deref(),
        Some("Orchard")
    );
    assert!(matches!(
        dependencies_of("pom.xml", "<project><dependency>"),
        Err(ImportError::Unreadable(_))
    ));
    let groovy = "plugins {\n  id 'org.springframework.boot' version '3.4.1'\n}\napply plugin: 'com.android.library'\nrepositories { maven { url 'https://repo.example.com/m2' } }\ndependencies {\n  implementation 'org.hibernate.orm:hibernate-core:6.6.4'\n  implementation group: 'com.mysql', name: 'mysql-connector-j', version: '9.1.0'\n  // implementation 'redis.clients:jedis:5.0'\n  /* testImplementation 'org.mockito:mockito-core:5' */\n  implementation platform('software.amazon.awssdk:bom:2.29.0')\n}\n";
    assert_eq!(
        skills("build.gradle", groovy),
        vec!["Spring Boot", "Android", "Hibernate", "MySQL", "AWS"]
    );
    let kts = "plugins {\n    kotlin(\"multiplatform\") version \"2.1.0\"\n    id(\"io.ktor.plugin\") version \"3.0.0\"\n}\ndependencies {\n    implementation(\"io.ktor:ktor-server-core:3.0.0\")\n    testImplementation(kotlin(\"test\"))\n    implementation(libs.some.alias)\n}\n";
    assert_eq!(
        skills("build.gradle.kts", kts),
        vec!["Kotlin Multiplatform", "Kotlin", "Ktor"]
    );
    let catalog = "[libraries]\ncore = { module = \"androidx.core:core-ktx\", version = \"1.15.0\" }\nui = { group = \"androidx.compose.ui\", name = \"ui\" }\njunit = \"junit:junit:4.13.2\"\n[plugins]\nboot = { id = \"org.springframework.boot\", version = \"3.4\" }\nquarkus = \"io.quarkus:3.17\"\n";
    assert_eq!(
        sorted(skills("gradle/libs.versions.toml", catalog)),
        sorted(vec![
            "Android",
            "Jetpack Compose",
            "JUnit",
            "Spring Boot",
            "Quarkus"
        ])
    );
}

#[test]
fn nuget_forms() {
    let csproj = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <ItemGroup>
    <PackageReference Include="Npgsql.EntityFrameworkCore.PostgreSQL" Version="9.0.2" />
    <PackageReference Include="xunit"><Version>2.9.2</Version></PackageReference>
    <PackageReference Update="Swashbuckle.AspNetCore" Version="7" />
    <PackageReference Include="Fictional.Thing" Version="1" />
  </ItemGroup>
</Project>"#;
    assert_eq!(
        skills("Api.csproj", csproj),
        vec!["ASP.NET Core", "PostgreSQL", "xUnit", "OpenAPI"]
    );
    let props = "<Project><ItemGroup><PackageVersion Include=\"StackExchange.Redis\" Version=\"2.8\" /></ItemGroup></Project>";
    assert_eq!(skills("Directory.Packages.props", props), vec!["Redis"]);
    let config = "<?xml version=\"1.0\"?><packages><package id=\"EntityFramework\" version=\"6.4.4\" /><package id=\"NUnit\" version=\"3.14\" /></packages>";
    assert_eq!(
        skills("packages.config", config),
        vec!["Entity Framework", "NUnit"]
    );
    // An F# project with a BOM.
    let fsproj = "\u{feff}<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><PackageReference Include=\"Npgsql\" Version=\"9\" /></ItemGroup></Project>";
    assert_eq!(skills("Tally.fsproj", fsproj), vec!["PostgreSQL"]);
}

#[test]
fn ruby_pub_and_hex_forms() {
    let gemfile = "source 'https://rubygems.org'\ngem \"rails\", \"~> 8.0\"\ngem 'pg' # db\ngem(\"sidekiq\")\n# gem \"redis\"\ngems = 1\ngroup :test do\n  gem \"rspec-rails\"\nend\n";
    assert_eq!(
        names("Gemfile", gemfile),
        vec!["rails", "pg", "sidekiq", "rspec-rails"]
    );
    assert_eq!(
        skills("Gemfile", gemfile),
        vec!["Rails", "PostgreSQL", "Sidekiq", "RSpec"]
    );
    let gemspec = "Gem::Specification.new do |spec|\n  spec.add_dependency \"redis\", \">= 4\"\n  spec.add_development_dependency 'rspec'\nend\n";
    assert_eq!(skills("pantry.gemspec", gemspec), vec!["Redis", "RSpec"]);
    let pubspec = "name: sketch\ndescription: Sketches.\ndependencies:\n  flutter:\n    sdk: flutter\n  firebase_auth: ^5.0.0\n  http: ^1.2.0\ndev_dependencies:\n  flutter_test:\n    sdk: flutter\ndependency_overrides:\n  sqflite: 2.0.0\n";
    assert_eq!(skills("pubspec.yaml", pubspec), vec!["Flutter", "Firebase"]);
    assert_eq!(
        manifest_info("pubspec.yaml", pubspec)
            .description
            .as_deref(),
        Some("Sketches.")
    );
    let mix = "defmodule X.MixProject do\n  def project, do: [app: :beacon, deps: deps()]\n  def start(_, _), do: {:ok, self()}\n  defp deps do\n    [\n      {:phoenix, \"~> 1.7\"},\n      {:postgrex, \">= 0.0.0\"},\n      # {:redix, \"~> 1.5\"},\n      {:ex_aws_s3, \"~> 2.5\"}\n    ]\n  end\nend\n";
    assert_eq!(
        names("mix.exs", mix),
        vec!["phoenix", "postgrex", "ex_aws_s3"]
    );
    assert_eq!(skills("mix.exs", mix), vec!["PostgreSQL", "AWS", "S3"]);
    assert_eq!(
        manifest_info("mix.exs", mix).name.as_deref(),
        Some("beacon")
    );
}

#[test]
fn nothing_is_guessed_and_unknown_files_are_refused() {
    // Names that look like skills are not skills unless the table says so.
    let pkg = r#"{ "dependencies": { "react-like-fictional": "1", "postgres-ish": "1", "my-django": "1" } }"#;
    assert!(skills("package.json", pkg).is_empty());
    assert!(matches!(
        skills_of_manifest("notes.md", "# hi", &builtin_rules()),
        Err(ImportError::Unsupported(_))
    ));
    // With an empty table nothing is named at all.
    assert!(
        skills_of_manifest(
            "package.json",
            r#"{"dependencies":{"next":"1"}}"#,
            &EffectiveRules::default()
        )
        .unwrap()
        .is_empty()
    );
    // The user's own rule (a later round's RULES page) is honoured like a built-in one.
    let mut rules = builtin_rules();
    rules.dependency_skills.push(DependencySkill {
        ecosystem: Ecosystem::Npm,
        pattern: "react-like-*".to_string(),
        skill: "React".to_string(),
    });
    assert_eq!(
        skills_of_manifest("package.json", pkg, &rules).unwrap(),
        vec!["React"]
    );
}

#[test]
fn marker_skills() {
    let paths: Vec<String> = [
        "Dockerfile",
        "docker-compose.dev.yml",
        ".github/workflows/ci.yml",
        "infra/main.tf",
        "deploy/k8s/",
        "deploy/k8s/app.yaml",
        "apps/web/prisma/schema.prisma",
        "supabase/config.toml",
        "notebooks/explore.ipynb",
        "vercel.json",
        ".gitlab-ci.yml",
        "charts/bar.js",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let s = skills_of_markers(&paths, &builtin_rules());
    for want in [
        "Docker",
        "GitHub Actions",
        "Terraform",
        "Kubernetes",
        "Prisma",
        "Supabase",
        "Jupyter",
        "Vercel",
        "GitLab CI",
    ] {
        assert!(s.contains(&want.to_string()), "{want}: {s:?}");
    }
    assert!(!s.contains(&"Helm".to_string()));
}
