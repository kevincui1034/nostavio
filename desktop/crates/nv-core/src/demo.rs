//! One fictional workspace built in code: the window's demo mode, tests in every crate, and
//! screenshots. Everything here is invented: the person, employers, projects, numbers. Every
//! URL uses a reserved `.example` domain.
//!
//! The clock is fixed at [`demo_now`] so ages and screenshots are stable.

#![allow(clippy::type_complexity)] // hand-written data tables

use std::collections::BTreeMap;

use crate::matcher::coverage;
use crate::tailor::doc_text;
use crate::types::*;

#[path = "demo_catalog.rs"]
mod catalog;
pub use catalog::DemoJob;

/// Round 5: past applications, the applied-before job, two chats.
#[path = "demo_round5.rs"]
mod round5;
pub use round5::{DEMO_TRACKER_FILE, DemoChat, agents, applied_before};

/// A large synthetic catalog (the store's scale test, the sandbox's `--sandbox-jobs`).
#[path = "demo_synthetic.rs"]
pub mod synthetic;

/// The demo's "now": 2026-11-20T09:00:00Z.
pub const DEMO_NOW_UNIX: i64 = 1_795_165_200;

/// The fixed demo clock.
pub fn demo_now() -> Timestamp {
    Timestamp::from_unix(DEMO_NOW_UNIX)
}

fn ago_mins(m: i64) -> Timestamp {
    demo_now().add_secs(-60 * m)
}

fn ago_days(d: i64) -> Timestamp {
    demo_now().add_secs(-86_400 * d)
}

/// The newest résumé file the demo bank was imported from.
pub const DEMO_RESUME_FILE: &str = "junomarsh_resume.pdf";

/// Everything the demo needs, as the store would hold it.
#[derive(Debug, Clone, PartialEq)]
pub struct DemoWorkspace {
    pub now: Timestamp,
    pub view: WorkspaceView,
    pub settings: Settings,
    pub postings: Vec<Posting>,
    /// The ranking the host would have cached for `roles.list` (hand-written, not computed).
    pub ranked: Vec<RankedPosting>,
    /// When the feed last refreshed.
    pub feed_updated: Timestamp,
    pub applications: Vec<Application>,
    pub versions: Vec<ResumeVersion>,
    pub grants: Vec<Grant>,
    pub devices: Vec<Device>,
    pub repos: Vec<RepoSource>,
    pub usage: UsageSummary,

    // Round 3 (`nostavio-jobs-portals-build.md`): the jobs catalog, tracking and portals.
    /// Postings beyond `postings` (the Jobs page's catalog): more roles across 12 companies, on
    /// Greenhouse, Lever, Ashby and the three gated families. Every URL is `.example`.
    pub catalog: Vec<Posting>,
    /// One catalog row per posting in `postings` and `catalog`, as the store's `jobs` table
    /// holds it (facts, score, rule, closed). Scores come from `rank` (illustrative).
    pub jobs: Vec<DemoJob>,
    pub companies: Vec<CompanyInfo>,
    pub boards: Vec<BoardStatus>,
    pub marks: Vec<JobMarks>,
    /// When the user last looked at the Jobs page (`jobs.seen`): later first sightings are new.
    pub jobs_seen: Timestamp,
    /// One row per application; every outcome appears.
    pub tracking: Vec<Tracking>,
    pub snapshots: Vec<PostingSnapshot>,
    pub portal_notes: Vec<PortalNote>,
    pub sessions: Vec<PortalSession>,

    // Round 5 (`nostavio-round5-build.md` §2.3, §2.6).
    /// Past applications from an imported tracker (`history`), newest import first. The first
    /// matches one open catalog job, whose card carries `applied_before`.
    pub history: Vec<PastApplication>,
    /// Two chats with their items, most recently updated first.
    pub chats: Vec<DemoChat>,
}

impl DemoWorkspace {
    pub fn application(&self, id: &str) -> Option<&Application> {
        self.applications.iter().find(|a| a.id == id)
    }

    pub fn version(&self, id: &str) -> Option<&ResumeVersion> {
        self.versions.iter().find(|v| v.id == id)
    }

    /// A posting from `postings` or `catalog`.
    pub fn posting(&self, key: &PostingKey) -> Option<&Posting> {
        self.postings
            .iter()
            .chain(&self.catalog)
            .find(|p| &p.key == key)
    }

    /// The catalog row of a posting.
    pub fn job(&self, key: &PostingKey) -> Option<&DemoJob> {
        self.jobs.iter().find(|j| &j.card.key == key)
    }

    /// The tracking row of an application.
    pub fn tracking_of(&self, application_id: &str) -> Option<&Tracking> {
        self.tracking
            .iter()
            .find(|t| t.application_id == application_id)
    }
}

/// Build the demo workspace. Deterministic.
pub fn workspace() -> DemoWorkspace {
    let identity = identity();
    let notes = notes();
    let skills = skills();
    let bank = bank(&notes);
    let library = library();
    let view = WorkspaceView {
        identity,
        profile: profile(),
        voice: Voice {
            bans: vec![
                "em dashes".into(),
                "canned enthusiasm".into(),
                "passionate, synergy, leverage".into(),
            ],
            notes: "Plain and specific. Lead with what was built and what changed.".into(),
        },
        notes,
        bank,
        skills,
        library,
        // Round 4: the import history, newest first.
        resume_imports: vec![
            ResumeImport {
                file_name: DEMO_RESUME_FILE.into(),
                imported_at: ago_days(12),
                notes_added: 0,
                bullets_added: 1,
            },
            ResumeImport {
                file_name: "junomarsh_resume_2025.pdf".into(),
                imported_at: ago_days(60),
                notes_added: 2,
                bullets_added: 10,
            },
        ],
    };
    let settings = settings();
    let postings = postings();
    let catalog = catalog::postings();
    let versions = versions(&view);
    let mut applications = applications(&view, &postings, &versions);
    applications.extend(catalog::applications(&view, &catalog, &versions));
    let ranked = ranked(&postings);
    let usage = usage_summary(&applications, settings.usage_budget_tokens);
    let r3 = catalog::build(&view, &settings, &postings, &catalog, &applications);
    let history = round5::history(&r3.jobs);
    DemoWorkspace {
        now: demo_now(),
        view,
        settings,
        postings,
        ranked,
        feed_updated: ago_mins(120),
        applications,
        versions,
        grants: vec![Grant {
            id: "grant-thursday".into(),
            name: "Thursday batch".into(),
            application_ids: vec!["app-loomstack".into()],
            created: ago_mins(180),
            expires: Some(demo_now().add_secs(86_400)),
            revoked: false,
        }],
        devices: vec![Device {
            id: "dev-iphone".into(),
            name: "Juno's iPhone".into(),
            kind: DeviceKind::Iphone,
            public_key: "6m7Qp0tFJm3zq2h0b3ZpY3Rpb25hbC1kZW1vLWtleS0wMDE=".into(),
            paired_at: ago_days(9),
            last_seen: Some(ago_mins(14)),
            revoked: false,
        }],
        repos: vec![
            RepoSource {
                id: "repo-tidewatch".into(),
                source: "https://code.example/juno-marsh/tidewatch.git".into(),
                kind: RepoKind::Github,
                note_id: "tidewatch".into(),
                added: ago_days(21),
                last_synced: Some(ago_days(2)),
                head: "4f1c9a2".into(),
            },
            RepoSource {
                id: "repo-ledgerline".into(),
                source: "C:\\Users\\demo\\code\\ledgerline".into(),
                kind: RepoKind::Local,
                note_id: "ledgerline".into(),
                added: ago_days(21),
                last_synced: Some(ago_days(5)),
                head: "b83e017".into(),
            },
        ],
        usage,
        catalog,
        jobs: r3.jobs,
        companies: r3.companies,
        boards: r3.boards,
        marks: r3.marks,
        jobs_seen: r3.jobs_seen,
        tracking: r3.tracking,
        snapshots: r3.snapshots,
        portal_notes: r3.portal_notes,
        sessions: r3.sessions,
        history,
        chats: round5::chats(),
    }
}

fn identity() -> Identity {
    Identity {
        name: "Juno Marsh".into(),
        prefix: "junomarsh".into(),
        phone: "555-0187".into(),
        email: "juno@marsh.example".into(),
        website: "marsh.example".into(),
        linkedin: "linkedin.example/in/juno-marsh".into(),
        github: "code.example/juno-marsh".into(),
        location: "Tacoma, WA".into(),
        education: vec![Education {
            school: "Puget Sound Polytechnic".into(),
            degree: "B.S. in Computer Science".into(),
            dates: "2017 – 2021".into(),
            location: "Tacoma, WA".into(),
            field_of_study: strings(&["Computer Science", "Computer Engineering", "Engineering"]),
            country: "United States".into(),
        }],
        coursework: vec![
            "Distributed Systems".into(),
            "Operating Systems".into(),
            "Databases".into(),
            "Networks".into(),
            "Compilers".into(),
        ],
        self_intro:
            "Platform engineer who likes fast deploys, quiet pagers and numbers that prove both."
                .into(),
        experiences: vec![
            ExperienceEntry {
                id: "brightwater".into(),
                company: "Brightwater Freight".into(),
                title: "Software Engineer, Platform".into(),
                dates: "Mar 2023 – Present".into(),
                location: "Seattle, WA".into(),
                link: "brightwater.example".into(),
            },
            ExperienceEntry {
                id: "quillmark".into(),
                company: "Quillmark".into(),
                title: "Backend Engineer".into(),
                dates: "Jul 2021 – Feb 2023".into(),
                location: "Remote".into(),
                link: "quillmark.example".into(),
            },
        ],
        centerpiece: "brightwater".into(),
        address: MailingAddress {
            line1: "1450 Harbor View Rd".into(),
            line2: "Apt 3".into(),
            city: "Tacoma".into(),
            region: "WA".into(),
            postal_code: "98402".into(),
            country: "United States".into(),
        },
        phone_device: Some(PhoneDevice::Mobile),
        languages: vec![
            LanguageSkill {
                language: "English".into(),
                spoken: LanguageLevel::Native,
                written: LanguageLevel::Native,
            },
            LanguageSkill {
                language: "Spanish".into(),
                spoken: LanguageLevel::Conversational,
                written: LanguageLevel::Basic,
            },
        ],
    }
}

fn profile() -> ApplicationProfile {
    ApplicationProfile {
        work_authorization: "Authorized to work in the United States".into(),
        sponsorship_now: "no".into(),
        sponsorship_future: "no".into(),
        clearance: "none".into(),
        over18: "yes".into(),
        relocate: "yes".into(),
        work_mode: "any".into(),
        // start_date deliberately unset: the demo shows how a missing fact becomes a need.
        gender: "prefer not to say".into(),
        race: "prefer not to say".into(),
        veteran: "prefer not to say".into(),
        disability: "prefer not to say".into(),
        hear_about: "Company careers page".into(),
        references: "available on request".into(),
        // The forms profile (round 3). Fictional throughout.
        salary_rule: Some(SalaryRule {
            figure: Some(175_000),
            low: Some(160_000),
            high: Some(195_000),
            currency: "USD".into(),
        }),
        start_rule: Some(StartRule::WeeksAfterOffer(2)),
        hear_about_order: strings(&["Company website", "Job board", "Other"]),
        location_order: strings(&["Seattle, WA", "Tacoma, WA", "Remote"]),
        work_permit: vec![CountryFact {
            country: "United States".into(),
            answer: PermitAnswer::Yes,
        }],
        // Round 4: a standing `Not applicable` (a citizen holds no residence permit).
        residence_permit: vec![CountryFact {
            country: "United States".into(),
            answer: PermitAnswer::NotApplicable,
        }],
        citizenship: vec![CountryFact {
            country: "United States".into(),
            answer: PermitAnswer::Yes,
        }],
        legal: vec![
            StandingAnswer {
                id: "legal-noncompete".into(),
                topic: "Non-compete agreement".into(),
                answer: "No".into(),
            },
            StandingAnswer {
                id: "legal-relatives".into(),
                topic: "Relatives employed by the company".into(),
                answer: "No".into(),
            },
        ],
        rating_rule: Some(SelfRatingRule {
            default: Some(Rung::Working),
            overrides: vec![
                RatingOverride {
                    subject: "Kubernetes".into(),
                    rung: Rung::Advanced,
                },
                RatingOverride {
                    subject: "Rust".into(),
                    rung: Rung::Advanced,
                },
            ],
            keep_prefilled: true,
        }),
        worked_before: WorkedBefore {
            default: Some(false),
            employers: strings(&["Brightwater Freight", "Quillmark"]),
        },
        ..ApplicationProfile::default()
    }
}

/// A confirmed bullet; its origin is set from its note's source (`with_origins`).
fn bullet(id: &str, text: &str) -> NoteBullet {
    NoteBullet {
        id: id.into(),
        text: text.into(),
        verified: true,
        confirmed: true,
        origin: BulletOrigin::User,
    }
}

/// Round 4: a proposed bullet (not yet confirmed, so held back like a `(verify)` one).
fn proposed(id: &str, text: &str, origin: BulletOrigin) -> NoteBullet {
    NoteBullet {
        id: id.into(),
        text: text.into(),
        verified: false,
        confirmed: false,
        origin,
    }
}

fn repo_origin(source_id: &str) -> BulletOrigin {
    BulletOrigin::Repo {
        source_id: source_id.into(),
    }
}

/// Every bullet still marked `User` takes its note's origin: the résumé file for an imported
/// note, the repository for a repository's note, the user for a described one.
fn with_origins(mut notes: Vec<ProjectNote>) -> Vec<ProjectNote> {
    for n in &mut notes {
        let origin = match n.source.kind {
            SourceKind::Import => BulletOrigin::Resume {
                file: DEMO_RESUME_FILE.into(),
            },
            SourceKind::Github | SourceKind::Local => repo_origin(&format!("repo-{}", n.id)),
            SourceKind::Manual => BulletOrigin::User,
        };
        for b in &mut n.bullets {
            if b.origin == BulletOrigin::User {
                b.origin = origin.clone();
            }
        }
    }
    notes
}

fn strings(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|s| s.to_string()).collect()
}

fn notes() -> Vec<ProjectNote> {
    with_origins(vec![
        ProjectNote {
            id: "brightwater".into(),
            name: "Brightwater Freight".into(),
            kind: NoteKind::Job,
            role: "Software Engineer, Platform".into(),
            dates: "Mar 2023 – Present".into(),
            link: "brightwater.example".into(),
            summary: "Regional freight network. Platform team of five owning deploys, streaming and observability for 40 services.".into(),
            skills: strings(&["platform engineering", "streaming", "observability", "performance"]),
            tech: strings(&["Rust", "Go", "Kubernetes", "Terraform", "AWS", "PostgreSQL", "Kafka", "gRPC", "Prometheus", "Grafana", "OpenTelemetry", "GitHub Actions", "Docker"]),
            domains: strings(&["logistics", "infrastructure", "platform"]),
            bullets: vec![
                bullet("bw-deploys", "Moved 40 services from hand-run scripts to a **Kubernetes** platform managed with **Terraform**, cutting a typical deploy from 25 minutes to 4."),
                bullet("bw-kafka", "Built a **Kafka** ingestion path in **Go** for 9M shipment events a day, with replay from **PostgreSQL** checkpoints so a bad deploy loses no data."),
                bullet("bw-otel", "Rolled out **OpenTelemetry** tracing and **Prometheus** alerts across the platform, taking median time to find a failing service from 50 minutes to 8."),
                bullet("bw-rust", "Rewrote the route-pricing service in **Rust** with **gRPC**, dropping p99 latency from 310ms to 45ms on the same hardware."),
                bullet("bw-ci", "Cut **GitHub Actions** CI time from 22 to 7 minutes with build caching and test sharding across 14 repositories."),
                NoteBullet {
                    id: "bw-oncall".into(),
                    text: "Led the on-call rotation for 6 engineers and wrote runbooks for every paging alert.".into(),
                    verified: false,
                    confirmed: true,
                    origin: BulletOrigin::User,
                },
            ],
            source: NoteSource {
                kind: SourceKind::Import,
                reference: "imported resume".into(),
                last_synced: Some(ago_days(21)),
            },
        },
        ProjectNote {
            id: "quillmark".into(),
            name: "Quillmark".into(),
            kind: NoteKind::Job,
            role: "Backend Engineer".into(),
            dates: "Jul 2021 – Feb 2023".into(),
            link: "quillmark.example".into(),
            summary: "Document collaboration startup. Backend team of eight; owned sharing, exports and the database.".into(),
            skills: strings(&["api design", "caching", "migrations"]),
            tech: strings(&["Python", "Django", "PostgreSQL", "Redis", "Celery", "Docker", "AWS", "REST APIs", "TypeScript", "React"]),
            domains: strings(&["saas", "b2b"]),
            bullets: vec![
                bullet("qm-api", "Designed the public **REST APIs** for document sharing in **Python** and **Django**, serving 1,200 customer integrations."),
                bullet("qm-redis", "Added a **Redis** cache and **Celery** job queue that took exports for large workspaces from 90 seconds to 6."),
                bullet("qm-migrate", "Planned and ran a zero-downtime **PostgreSQL** 11 to 14 upgrade for a 2 TB database."),
                bullet("qm-react", "Built the admin console in **TypeScript** and **React**, used daily by the 30-person support team."),
                // Round 4: proposed by the newest import, not confirmed yet.
                proposed("qm-loadtests", "Wrote load tests for the export service and ran them nightly against staging.", BulletOrigin::Resume { file: DEMO_RESUME_FILE.into() }),
            ],
            source: NoteSource {
                kind: SourceKind::Import,
                reference: "imported resume".into(),
                last_synced: Some(ago_days(21)),
            },
        },
        ProjectNote {
            id: "tidewatch".into(),
            name: "Tidewatch".into(),
            kind: NoteKind::Project,
            role: "Creator".into(),
            dates: "2025".into(),
            link: "code.example/juno-marsh/tidewatch".into(),
            summary: "Open-source log tailer with structured queries over local logs.".into(),
            skills: strings(&["systems programming", "indexing", "open source"]),
            tech: strings(&["Rust", "Tokio", "SQLite", "Axum", "WebAssembly"]),
            domains: strings(&["developer tools", "observability"]),
            bullets: vec![
                bullet("tw-core", "Wrote a **Rust** and **Tokio** log tailer that indexes 50K lines a second into **SQLite** and answers structured queries in under 20ms."),
                bullet("tw-users", "Grew it to 600 stars and 14 outside contributors in its first year as open source."),
            ],
            source: NoteSource {
                kind: SourceKind::Github,
                reference: "code.example/juno-marsh/tidewatch".into(),
                last_synced: Some(ago_days(2)),
            },
        },
        ProjectNote {
            id: "ledgerline".into(),
            name: "Ledgerline".into(),
            kind: NoteKind::Project,
            role: "Creator".into(),
            dates: "2024".into(),
            link: "code.example/juno-marsh/ledgerline".into(),
            summary: "Double-entry ledger service with generated clients.".into(),
            skills: strings(&["correctness", "api design"]),
            tech: strings(&["Go", "PostgreSQL", "gRPC", "Docker", "Protocol Buffers"]),
            domains: strings(&["fintech", "payments"]),
            bullets: vec![
                bullet("ll-core", "Built a double-entry ledger service in **Go** on **PostgreSQL** with serializable transactions and a 3,000-case property test suite."),
                bullet("ll-grpc", "Exposed it over **gRPC** and REST with generated clients for **TypeScript** and **Python**."),
                // Round 4: proposed by the repository scan, not confirmed yet.
                proposed("ll-idem", "Added an idempotency-key table so a retried transfer posts exactly once.", repo_origin("repo-ledgerline")),
                proposed("ll-audit", "Wrote an append-only audit log that replays any account to a past balance.", repo_origin("repo-ledgerline")),
            ],
            source: NoteSource {
                kind: SourceKind::Local,
                reference: "C:\\Users\\demo\\code\\ledgerline".into(),
                last_synced: Some(ago_days(5)),
            },
        },
        ProjectNote {
            id: "harbor-map".into(),
            name: "Harbor Map".into(),
            kind: NoteKind::Project,
            role: "Creator".into(),
            dates: "2023".into(),
            link: "harbormap.example".into(),
            summary: "Ferry times app for Puget Sound commuters.".into(),
            skills: strings(&["mobile", "offline"]),
            tech: strings(&["TypeScript", "React Native", "Next.js", "Node.js", "GraphQL"]),
            domains: strings(&["mobile", "consumer"]),
            bullets: vec![
                bullet("hm-app", "Shipped a **React Native** ferry-times app backed by a **Node.js** **GraphQL** API, used by 3,400 commuters a month."),
                bullet("hm-web", "Added a **Next.js** web version with offline caching that loads in under one second on 3G."),
            ],
            source: NoteSource {
                kind: SourceKind::Manual,
                reference: "described by user".into(),
                last_synced: None,
            },
        },
    ])
}

fn skill(name: &str, cat: SkillCategory, sources: Vec<SkillSource>, aliases: &[&str]) -> Skill {
    Skill {
        id: crate::skills::skill_id(name),
        name: name.into(),
        aliases: strings(aliases),
        category: cat,
        sources,
        confirmed: true,
    }
}

fn skills() -> Vec<Skill> {
    use SkillCategory::*;
    let r = || vec![SkillSource::Resume];
    let u = || vec![SkillSource::User];
    let repo = |n: &str| SkillSource::Repo { note_id: n.into() };
    let mut out = vec![
        skill(
            "Rust",
            Languages,
            vec![SkillSource::Resume, repo("tidewatch")],
            &[],
        ),
        skill(
            "Go",
            Languages,
            vec![SkillSource::Resume, repo("ledgerline")],
            &["Golang"],
        ),
        skill("Python", Languages, r(), &[]),
        skill("TypeScript", Languages, r(), &["TS"]),
        skill("SQL", Languages, r(), &[]),
        skill("Django", FrameworksLibraries, r(), &[]),
        skill("React", FrameworksLibraries, r(), &["React.js"]),
        skill("React Native", FrameworksLibraries, r(), &["React-Native"]),
        skill("Next.js", FrameworksLibraries, u(), &["NextJS"]),
        skill("Node.js", FrameworksLibraries, r(), &["Node"]),
        skill("GraphQL", FrameworksLibraries, u(), &[]),
        skill(
            "Tokio",
            FrameworksLibraries,
            vec![repo("tidewatch"), SkillSource::User],
            &[],
        ),
        skill("PostgreSQL", Database, r(), &["Postgres"]),
        skill("Kafka", Database, r(), &["Apache Kafka"]),
        skill("Redis", Database, r(), &[]),
        skill(
            "SQLite",
            Database,
            vec![repo("tidewatch"), SkillSource::User],
            &[],
        ),
        skill("Kubernetes", ToolsPlatforms, r(), &["K8s"]),
        skill("Terraform", ToolsPlatforms, r(), &[]),
        skill("AWS", ToolsPlatforms, r(), &["Amazon Web Services"]),
        skill("Docker", ToolsPlatforms, r(), &[]),
        skill("gRPC", ToolsPlatforms, r(), &[]),
        skill("REST APIs", ToolsPlatforms, r(), &["REST"]),
        skill("Prometheus", ToolsPlatforms, r(), &[]),
        skill("Grafana", ToolsPlatforms, u(), &[]),
        skill("OpenTelemetry", ToolsPlatforms, r(), &["OTel"]),
        skill("GitHub Actions", ToolsPlatforms, r(), &[]),
    ];
    // Proposed by repository scans; not used until the user confirms them.
    for (name, cat, note) in [
        ("Axum", FrameworksLibraries, "tidewatch"),
        ("WebAssembly", Languages, "tidewatch"),
        ("Protocol Buffers", ToolsPlatforms, "ledgerline"),
        ("Helm", ToolsPlatforms, "ledgerline"),
    ] {
        out.push(Skill {
            confirmed: false,
            ..skill(name, cat, vec![repo(note)], &[])
        });
    }
    out
}

fn bank(notes: &[ProjectNote]) -> Bank {
    let theme = |id: &str, triggers: &[&str], anchor: &str, projects: &[&str]| Theme {
        id: id.into(),
        triggers: strings(triggers),
        anchor: anchor.into(),
        projects: strings(projects),
    };
    let themes = vec![
        theme(
            "platform-infra",
            &[
                "kubernetes",
                "terraform",
                "aws",
                "platform",
                "infrastructure",
                "deploy",
                "docker",
                "devops",
            ],
            "Lead with the 25-to-4-minute deploy number.",
            &["brightwater"],
        ),
        theme(
            "streaming-data",
            &[
                "kafka",
                "streaming",
                "event",
                "postgresql",
                "postgres",
                "database",
                "data pipeline",
            ],
            "Kafka path with replay; pair with the Postgres upgrade.",
            &["brightwater", "quillmark"],
        ),
        theme(
            "backend-apis",
            &[
                "api", "rest", "grpc", "backend", "python", "django", "go", "service",
            ],
            "Quillmark's public API, then Ledgerline.",
            &["quillmark", "ledgerline"],
        ),
        theme(
            "observability",
            &[
                "opentelemetry",
                "prometheus",
                "grafana",
                "observability",
                "monitoring",
                "tracing",
                "alerting",
                "reliability",
                "sre",
            ],
            "50 to 8 minutes to find a failing service.",
            &["brightwater", "tidewatch"],
        ),
        theme(
            "systems-rust",
            &["rust", "latency", "performance", "tokio", "systems"],
            "The pricing rewrite: 310ms to 45ms.",
            &["brightwater", "tidewatch"],
        ),
        theme(
            "frontend-web",
            &["react", "typescript", "next.js", "frontend", "web"],
            "Admin console, then Harbor Map web.",
            &["quillmark", "harbor-map"],
        ),
        theme(
            "mobile",
            &["react native", "mobile", "ios", "android"],
            "Harbor Map is the only shipped mobile work.",
            &["harbor-map"],
        ),
        theme(
            "devtools",
            &[
                "developer tools",
                "ci/cd",
                "github actions",
                "open source",
                "cli",
                "tooling",
            ],
            "CI from 22 to 7 minutes; Tidewatch stars.",
            &["brightwater", "tidewatch"],
        ),
    ];
    let banked: &[(&str, &[&str], &[&str])] = &[
        (
            "bw-deploys",
            &["platform-infra"],
            &["Kubernetes", "Terraform"],
        ),
        (
            "bw-kafka",
            &["streaming-data", "backend-apis"],
            &["Kafka", "Go", "PostgreSQL"],
        ),
        (
            "bw-otel",
            &["observability"],
            &["OpenTelemetry", "Prometheus"],
        ),
        (
            "bw-rust",
            &["systems-rust", "backend-apis"],
            &["Rust", "gRPC"],
        ),
        ("bw-ci", &["devtools"], &["GitHub Actions", "CI/CD"]),
        (
            "qm-api",
            &["backend-apis"],
            &["REST APIs", "Python", "Django"],
        ),
        ("qm-redis", &["backend-apis", "streaming-data"], &["Redis"]),
        ("qm-migrate", &["streaming-data"], &["PostgreSQL"]),
        ("qm-react", &["frontend-web"], &["TypeScript", "React"]),
        (
            "tw-core",
            &["systems-rust", "devtools"],
            &["Rust", "Tokio", "SQLite"],
        ),
        ("tw-users", &["devtools"], &["open source"]),
        (
            "ll-core",
            &["backend-apis", "streaming-data"],
            &["Go", "PostgreSQL"],
        ),
        (
            "ll-grpc",
            &["backend-apis"],
            &["gRPC", "TypeScript", "Python"],
        ),
        (
            "hm-app",
            &["mobile", "frontend-web"],
            &["React Native", "Node.js", "GraphQL"],
        ),
    ];
    let bullets = banked
        .iter()
        .filter_map(|(id, themes, kws)| {
            let (note, b) = notes
                .iter()
                .find_map(|n| n.bullets.iter().find(|b| b.id == *id).map(|b| (n, b)))?;
            Some(BankBullet {
                id: (*id).into(),
                project: note.id.clone(),
                themes: strings(themes),
                text: b.text.clone(),
                source: "import".into(),
                template: "jake".into(),
                keywords: strings(kws),
            })
        })
        .collect();
    let cover = vec![
        CoverPoint {
            id: "cover-deploys".into(),
            themes: strings(&["platform-infra", "devtools"]),
            skeleton: "At Brightwater Freight I moved 40 services onto a Kubernetes platform and took a typical deploy from 25 minutes to 4.".into(),
            source: "import".into(),
        },
        CoverPoint {
            id: "cover-latency".into(),
            themes: strings(&["systems-rust", "backend-apis"]),
            skeleton: "I rewrote a pricing service in Rust and dropped p99 latency from 310ms to 45ms on the same hardware.".into(),
            source: "import".into(),
        },
        CoverPoint {
            id: "cover-observability".into(),
            themes: strings(&["observability"]),
            skeleton: "Tracing and alerting I rolled out took the time to find a failing service from 50 minutes to 8.".into(),
            source: "import".into(),
        },
    ];
    let mut skills_map: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    let mut put = |theme: &str, cat: SkillCategory, items: &[&str]| {
        skills_map
            .entry(theme.into())
            .or_default()
            .insert(cat.label().into(), strings(items));
    };
    put(
        "platform-infra",
        SkillCategory::ToolsPlatforms,
        &["Kubernetes", "Terraform", "AWS", "Docker"],
    );
    put(
        "streaming-data",
        SkillCategory::Database,
        &["Kafka", "PostgreSQL", "Redis"],
    );
    put("backend-apis", SkillCategory::Languages, &["Go", "Python"]);
    put(
        "backend-apis",
        SkillCategory::FrameworksLibraries,
        &["Django"],
    );
    put(
        "observability",
        SkillCategory::ToolsPlatforms,
        &["OpenTelemetry", "Prometheus", "Grafana"],
    );
    put("systems-rust", SkillCategory::Languages, &["Rust"]);
    put(
        "frontend-web",
        SkillCategory::FrameworksLibraries,
        &["React", "Next.js"],
    );
    put(
        "mobile",
        SkillCategory::FrameworksLibraries,
        &["React Native"],
    );
    put(
        "devtools",
        SkillCategory::ToolsPlatforms,
        &["GitHub Actions"],
    );
    Bank {
        themes,
        bullets,
        cover,
        skills: skills_map,
    }
}

fn library() -> Vec<LibraryAnswer> {
    let a = |id: &str, q: &str, ans: &str, scope: AnswerScope, kind: AnswerKind| LibraryAnswer {
        id: id.into(),
        question_norm: crate::text::norm(q)
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == ' ')
            .collect::<String>()
            .trim()
            .to_string(),
        question: q.into(),
        answer: ans.into(),
        scope,
        kind,
        confirmed: true,
    };
    vec![
        a(
            "ans-auth-us",
            "Are you legally authorized to work in the United States?",
            "Yes",
            AnswerScope::Country("United States".into()),
            AnswerKind::Fact,
        ),
        a(
            "ans-sponsor",
            "Will you now or in the future require sponsorship?",
            "No",
            AnswerScope::Country("United States".into()),
            AnswerKind::Fact,
        ),
        a(
            "ans-auth-de",
            "Do you have the right to work in Germany?",
            "No; I would need a work visa",
            AnswerScope::Country("Germany".into()),
            AnswerKind::Fact,
        ),
        a(
            "ans-hear",
            "How did you hear about us?",
            "Company careers page",
            AnswerScope::Global,
            AnswerKind::Fact,
        ),
        a(
            "ans-notice",
            "What is your notice period?",
            "Two weeks",
            AnswerScope::Global,
            AnswerKind::Fact,
        ),
        a(
            "ans-why-saltmarsh",
            "Why do you want to work at Saltmarsh Energy?",
            "Grid data is the kind of streaming problem I have worked on for three years, and I would like that work to cut emissions rather than shipping costs.",
            AnswerScope::Employer("Saltmarsh Energy".into()),
            AnswerKind::Narrative,
        ),
    ]
}

fn settings() -> Settings {
    let board = |portal: Portal, b: &str, company: &str| BoardRef {
        portal,
        board: b.into(),
        company: company.into(),
        domain: Some(format!("{b}.example")),
    };
    Settings {
        usage_budget_tokens: Some(150_000),
        preferences: Preferences {
            direction: Direction::Same,
            roles: strings(&["Platform Engineer", "Backend Engineer"]),
            locations: strings(&["Seattle, WA", "Tacoma, WA"]),
            work_modes: vec![WorkMode::Remote, WorkMode::Hybrid],
            relocate: true,
            salary_min: Some(150_000),
            currency: Currency::Usd,
            // Round 4: the country rule keeps only postings in these (the Lever board's posting is
            // in Berlin, and the sandbox applies to it).
            authorized_in: strings(&["United States", "Germany"]),
            needs_sponsorship: false,
            // Round 4: chosen by the user (not inferred).
            levels: vec![Seniority::Mid, Seniority::Senior],
        },
        boards: vec![
            board(Portal::Greenhouse, "fernway", "Fernway"),
            board(Portal::Greenhouse, "northcove", "Northcove Health"),
            board(Portal::Greenhouse, "saltmarsh", "Saltmarsh Energy"),
            board(Portal::Lever, "halden", "Halden"),
            board(Portal::Lever, "pinecrest", "Pinecrest Logistics"),
            board(Portal::Ashby, "loomstack", "Loomstack"),
            board(Portal::Ashby, "kestrelpay", "Kestrel Pay"),
            board(Portal::Ashby, "ombra", "Ombra Studio"),
            board(Portal::Greenhouse, "glasswing", "Glasswing Analytics"),
        ],
        ..Settings::default()
    }
}

struct PostingSeed {
    portal: Portal,
    board: &'static str,
    id: &'static str,
    company: &'static str,
    role: &'static str,
    location: &'static str,
    mode: Option<WorkMode>,
    posted_days: i64,
    comp: Option<(&'static str, u64, u64)>,
    must: &'static [&'static str],
    nice: &'static [&'static str],
}

fn posting_seeds() -> Vec<PostingSeed> {
    vec![
        PostingSeed {
            portal: Portal::Greenhouse,
            board: "fernway",
            id: "4012345",
            company: "Fernway",
            role: "Senior Platform Engineer",
            location: "Remote (US)",
            mode: Some(WorkMode::Remote),
            posted_days: 1,
            comp: Some(("$165K – $195K", 165_000, 195_000)),
            must: &[
                "5+ years running production Kubernetes on AWS",
                "Infrastructure as code with Terraform or Pulumi",
                "Strong Go or Rust",
                "Kafka and PostgreSQL at scale",
                "Observability with OpenTelemetry, Prometheus or Datadog",
            ],
            nice: &[
                "Envoy or another service mesh",
                "gRPC service design",
                "GitHub Actions and CI/CD ownership",
                "Docker image hardening",
                "REST APIs for internal platforms",
            ],
        },
        PostingSeed {
            portal: Portal::Lever,
            board: "halden",
            id: "8c1f2a90-halden-be",
            company: "Halden",
            role: "Backend Engineer",
            location: "Berlin, Germany",
            mode: Some(WorkMode::Hybrid),
            posted_days: 3,
            comp: Some(("€80K – €95K", 80_000, 95_000)),
            must: &[
                "Production Python or Go",
                "PostgreSQL schema design",
                "REST APIs and gRPC",
            ],
            nice: &["Kafka", "Kubernetes"],
        },
        PostingSeed {
            portal: Portal::Greenhouse,
            board: "northcove",
            id: "5550120",
            company: "Northcove Health",
            role: "Software Engineer, Infrastructure",
            location: "Seattle, WA",
            mode: Some(WorkMode::Hybrid),
            posted_days: 2,
            comp: Some(("$150K – $180K", 150_000, 180_000)),
            must: &[
                "Terraform and AWS",
                "Kubernetes operations",
                "Linux fundamentals",
            ],
            nice: &["HIPAA environments", "Prometheus and Grafana"],
        },
        PostingSeed {
            portal: Portal::Ashby,
            board: "loomstack",
            id: "a7d3-rust-devtools",
            company: "Loomstack",
            role: "Rust Engineer, Developer Tools",
            location: "Remote",
            mode: Some(WorkMode::Remote),
            posted_days: 5,
            comp: Some(("$170K – $200K", 170_000, 200_000)),
            must: &[
                "Rust in production",
                "Tokio and async I/O",
                "SQLite or embedded storage",
            ],
            nice: &["WebAssembly", "open source maintenance"],
        },
        PostingSeed {
            portal: Portal::Lever,
            board: "pinecrest",
            id: "2b9e-sre",
            company: "Pinecrest Logistics",
            role: "Site Reliability Engineer",
            location: "Portland, OR",
            mode: Some(WorkMode::Onsite),
            posted_days: 9,
            comp: None,
            must: &[
                "On-call experience",
                "Kubernetes and Docker",
                "Prometheus alerting",
            ],
            nice: &["Go", "Terraform"],
        },
        PostingSeed {
            portal: Portal::Greenhouse,
            board: "saltmarsh",
            id: "6100200",
            company: "Saltmarsh Energy",
            role: "Data Platform Engineer",
            location: "Remote (US)",
            mode: Some(WorkMode::Remote),
            posted_days: 14,
            comp: Some(("$155K – $185K", 155_000, 185_000)),
            must: &[
                "Kafka or another streaming platform",
                "PostgreSQL",
                "Python or Go",
            ],
            nice: &["Snowflake", "Airflow"],
        },
        PostingSeed {
            portal: Portal::Ashby,
            board: "kestrelpay",
            id: "f00d-payments-be",
            company: "Kestrel Pay",
            role: "Backend Engineer, Payments",
            location: "New York, NY",
            mode: Some(WorkMode::Hybrid),
            posted_days: 4,
            comp: Some(("$160K – $190K", 160_000, 190_000)),
            must: &[
                "Go services in production",
                "PostgreSQL with serializable transactions",
                "gRPC",
            ],
            nice: &["Ledgers or double-entry accounting", "Kafka"],
        },
        PostingSeed {
            portal: Portal::Ashby,
            board: "ombra",
            id: "c0de-fullstack",
            company: "Ombra Studio",
            role: "Full-Stack Engineer",
            location: "Remote (EU)",
            mode: Some(WorkMode::Remote),
            posted_days: 20,
            comp: None,
            must: &["TypeScript and React", "Node.js APIs"],
            nice: &["Next.js", "GraphQL"],
        },
        PostingSeed {
            portal: Portal::Greenhouse,
            board: "glasswing",
            id: "7300410",
            company: "Glasswing Analytics",
            role: "Platform Engineer, Data Infrastructure",
            location: "Tacoma, WA",
            mode: Some(WorkMode::Hybrid),
            posted_days: 1,
            comp: Some(("$150K – $175K", 150_000, 175_000)),
            must: &[
                "Kubernetes and Terraform",
                "Go services in production",
                "PostgreSQL",
            ],
            nice: &["Kafka", "OpenTelemetry"],
        },
    ]
}

fn postings() -> Vec<Posting> {
    posting_seeds()
        .into_iter()
        .map(|s| {
            let key = PostingKey::new(s.portal, s.board, s.id);
            let url = format!("https://careers.{}.example/jobs/{}", s.board, s.id);
            let mut description = format!(
                "{} is hiring a {} ({}).\n\nWhat you'll need:\n",
                s.company, s.role, s.location
            );
            for m in s.must {
                description.push_str(&format!("- {m}\n"));
            }
            description.push_str("\nNice to have:\n");
            for n in s.nice {
                description.push_str(&format!("- {n}\n"));
            }
            let questions = if s.portal == Portal::Greenhouse {
                vec![
                    FormQuestion {
                        id: "resume".into(),
                        label: "Resume/CV".into(),
                        required: true,
                        kind: FormQuestionType::File,
                        options: vec![],
                    },
                    FormQuestion {
                        id: "question_1001".into(),
                        label: "Are you legally authorized to work in the United States?".into(),
                        required: true,
                        kind: FormQuestionType::Select,
                        options: strings(&["Yes", "No"]),
                    },
                    FormQuestion {
                        id: "question_1002".into(),
                        label: "Earliest start date?".into(),
                        required: true,
                        kind: FormQuestionType::Text,
                        options: vec![],
                    },
                ]
            } else {
                Vec::new()
            };
            Posting {
                key,
                company: s.company.into(),
                role: s.role.into(),
                location: s.location.into(),
                work_mode: s.mode,
                posted: Some(ago_days(s.posted_days)),
                comp: s.comp.map(|(display, low, high)| Comp {
                    display: display.into(),
                    low: Some(low),
                    high: Some(high),
                    currency: Some(if display.starts_with('€') {
                        Currency::Eur
                    } else {
                        Currency::Usd
                    }),
                }),
                apply_url: format!("{url}/apply"),
                url,
                description,
                questions_known: s.portal == Portal::Greenhouse,
                questions,
                fetched_at: ago_mins(120),
                ..Posting::default()
            }
        })
        .collect()
}

fn ranked(postings: &[Posting]) -> Vec<RankedPosting> {
    // Hand-written so demo mode never depends on unfinished engine code.
    let meta: &[(&str, u8, f64, &[&str], &[&str], &[&str])] = &[
        (
            "fernway",
            4,
            88.0,
            &["Title match", "Remote", "Kubernetes"],
            &[
                "Kubernetes",
                "Terraform",
                "AWS",
                "Go",
                "Rust",
                "Kafka",
                "PostgreSQL",
                "OpenTelemetry",
            ],
            &["Pulumi"],
        ),
        (
            "loomstack",
            4,
            81.0,
            &["Remote", "Rust", "Tokio"],
            &["Rust", "Tokio", "SQLite"],
            &[],
        ),
        (
            "kestrelpay",
            3,
            72.5,
            &["Title match", "Hybrid", "Go"],
            &["Go", "PostgreSQL", "gRPC"],
            &[],
        ),
        (
            "saltmarsh",
            3,
            68.0,
            &["Remote", "Kafka"],
            &["Kafka", "PostgreSQL", "Python", "Go"],
            &[],
        ),
        (
            "northcove",
            3,
            64.0,
            &["Seattle", "Terraform"],
            &["Terraform", "AWS", "Kubernetes"],
            &["Linux"],
        ),
        (
            "halden",
            2,
            52.0,
            &["Title match", "Hybrid"],
            &["Python", "Go", "PostgreSQL", "REST APIs", "gRPC"],
            &[],
        ),
        (
            "ombra",
            2,
            41.0,
            &["Remote", "TypeScript"],
            &["TypeScript", "React", "Node.js"],
            &[],
        ),
        (
            "pinecrest",
            1,
            30.0,
            &["Kubernetes"],
            &["Kubernetes", "Docker", "Prometheus"],
            &["On-call"],
        ),
    ];
    meta.iter()
        .filter_map(|(board, fit, score, reasons, have, missing)| {
            let p = postings.iter().find(|p| p.key.board == *board)?;
            Some(RankedPosting {
                posting: p.clone(),
                fit: *fit,
                score: *score,
                reasons: strings(reasons),
                overlap: SkillOverlap {
                    have: have
                        .iter()
                        .map(|h| SkillHit {
                            skill_id: crate::skills::skill_id(h),
                            spelled: (*h).into(),
                        })
                        .collect(),
                    missing_must: strings(missing),
                    missing_nice: Vec::new(),
                },
                flags: Vec::new(),
                age_days: p
                    .posted
                    .map(|t| (demo_now().secs_since(t) / 86_400).max(0) as u32),
            })
        })
        .collect()
}

fn entry(view: &WorkspaceView, note_id: &str, bullet_ids: &[&str]) -> ResumeEntry {
    let note = view.note(note_id);
    let job = view.identity.experiences.iter().find(|e| e.id == note_id);
    let bullets = bullet_ids
        .iter()
        .filter_map(|bid| {
            let b = note?.bullets.iter().find(|b| b.id == *bid)?;
            let banked = view.bank.bullets.iter().find(|x| x.id == *bid);
            Some(ResumeBullet {
                id: b.id.clone(),
                text: b.text.clone(),
                note_id: note_id.into(),
                bank_id: banked.map(|x| x.id.clone()),
            })
        })
        .collect();
    match (job, note) {
        (Some(j), _) => ResumeEntry {
            note_id: note_id.into(),
            heading: j.company.clone(),
            sub: j.title.clone(),
            dates: j.dates.clone(),
            location: j.location.clone(),
            link: j.link.clone(),
            bullets,
        },
        (None, Some(n)) => ResumeEntry {
            note_id: note_id.into(),
            heading: n.name.clone(),
            sub: n.role.clone(),
            dates: n.dates.clone(),
            location: String::new(),
            link: n.link.clone(),
            bullets,
        },
        (None, None) => ResumeEntry::default(),
    }
}

fn doc(
    view: &WorkspaceView,
    experience: Vec<ResumeEntry>,
    projects: Vec<ResumeEntry>,
    skills: &[(SkillCategory, &[&str])],
) -> ResumeDoc {
    let id = &view.identity;
    let mut education: Vec<ResumeEducation> =
        id.education.iter().map(ResumeEducation::from).collect();
    if let Some(first) = education.first_mut() {
        first.coursework = id.coursework.iter().take(3).cloned().collect();
    }
    ResumeDoc {
        name: id.name.clone(),
        contact: [&id.phone, &id.email, &id.website, &id.linkedin, &id.github]
            .into_iter()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect(),
        education,
        experience,
        projects,
        skills: skills
            .iter()
            .map(|(c, items)| SkillLine {
                category: c.label().into(),
                items: strings(items),
            })
            .collect(),
    }
}

fn versions(view: &WorkspaceView) -> Vec<ResumeVersion> {
    use SkillCategory::*;
    let platform = doc(
        view,
        vec![
            entry(
                view,
                "brightwater",
                &["bw-deploys", "bw-kafka", "bw-otel", "bw-rust"],
            ),
            entry(view, "quillmark", &["qm-migrate", "qm-redis", "qm-api"]),
        ],
        vec![
            entry(view, "tidewatch", &["tw-core"]),
            entry(view, "ledgerline", &["ll-core"]),
        ],
        &[
            (Languages, &["Go", "Rust", "Python", "SQL"]),
            (FrameworksLibraries, &["Tokio", "Django"]),
            (Database, &["PostgreSQL", "Kafka", "Redis", "SQLite"]),
            (
                ToolsPlatforms,
                &[
                    "Kubernetes",
                    "Terraform",
                    "AWS",
                    "Docker",
                    "gRPC",
                    "Prometheus",
                    "OpenTelemetry",
                    "GitHub Actions",
                ],
            ),
        ],
    );
    let backend = doc(
        view,
        vec![
            entry(view, "brightwater", &["bw-kafka", "bw-rust", "bw-ci"]),
            entry(
                view,
                "quillmark",
                &["qm-api", "qm-redis", "qm-migrate", "qm-react"],
            ),
        ],
        vec![
            entry(view, "ledgerline", &["ll-core", "ll-grpc"]),
            entry(view, "harbor-map", &["hm-app"]),
        ],
        &[
            (Languages, &["Go", "Python", "TypeScript", "Rust", "SQL"]),
            (
                FrameworksLibraries,
                &["Django", "React", "Node.js", "GraphQL"],
            ),
            (Database, &["PostgreSQL", "Redis", "Kafka"]),
            (
                ToolsPlatforms,
                &["gRPC", "REST APIs", "Docker", "AWS", "GitHub Actions"],
            ),
        ],
    );
    let make = |id: &str, doc: ResumeDoc, created_days: i64, step: TailorStep| {
        let bullet_ids = doc
            .experience
            .iter()
            .chain(doc.projects.iter())
            .flat_map(|e| e.bullets.iter().map(|b| b.id.clone()))
            .collect();
        let covered = doc
            .skills
            .iter()
            .flat_map(|s| s.items.iter().cloned())
            .collect();
        ResumeVersion {
            id: id.into(),
            created: ago_days(created_days),
            template: "jake".into(),
            bullet_ids,
            covered,
            approved_at: Some(ago_days(created_days).add_secs(1_800)),
            stale: false,
            pdf_path: Some(format!("versions/{id}.pdf")),
            pdf_sha256: Some(format!("{:0>64}", id.len())),
            checks: DraftChecks {
                ats_clean: true,
                strays: Vec::new(),
                pages: Some(1),
                fits_one_page: Some(true),
                unverified: 1,
                coverage: None,
                fill: None,
            },
            step,
            doc,
        }
    };
    let infra = doc(
        view,
        vec![
            entry(view, "brightwater", &["bw-deploys", "bw-kafka", "bw-otel"]),
            entry(view, "quillmark", &["qm-migrate", "qm-api", "qm-redis"]),
        ],
        vec![entry(view, "tidewatch", &["tw-core"])],
        &[
            (Languages, &["Go", "Python", "SQL"]),
            (Database, &["PostgreSQL", "Kafka", "Redis"]),
            (
                ToolsPlatforms,
                &["Kubernetes", "Terraform", "AWS", "Docker", "OpenTelemetry"],
            ),
        ],
    );
    // Assembled 15 minutes ago and waiting for its one approval (`app-glasswing`).
    let mut waiting = make("v-glasswing", infra, 0, TailorStep::Assemble);
    waiting.created = ago_mins(15);
    waiting.approved_at = None;
    vec![
        make("v-platform", platform, 6, TailorStep::Assemble),
        make("v-backend", backend, 4, TailorStep::GapFill),
        waiting,
    ]
}

fn log(at: Timestamp, stage: Stage, op: &str, summary: &str) -> LogEntry {
    LogEntry {
        at,
        stage: Some(stage),
        op: op.into(),
        summary: summary.into(),
        bullets: Vec::new(),
    }
}

fn step_usage(input: u64, output: u64, cache_read: u64, turns: u32) -> StepUsage {
    StepUsage {
        input,
        output,
        cache_read,
        cache_write: 0,
        turns,
    }
}

fn applications(
    view: &WorkspaceView,
    postings: &[Posting],
    versions: &[ResumeVersion],
) -> Vec<Application> {
    let aliases = AliasTable::with_skills(&view.skills);
    let posting = |board: &str| postings.iter().find(|p| p.key.board == board);
    let mut out = Vec::new();
    // (app id, board, status, stage, version, step, minutes ago)
    let rows: &[(
        &str,
        &str,
        AppStatus,
        Stage,
        Option<&str>,
        Option<TailorStep>,
        i64,
    )] = &[
        (
            "app-fernway",
            "fernway",
            AppStatus::NeedsYou,
            Stage::Fill,
            Some("v-platform"),
            Some(TailorStep::Reuse),
            2,
        ),
        (
            "app-halden",
            "halden",
            AppStatus::Queued,
            Stage::Read,
            None,
            None,
            60,
        ),
        (
            "app-northcove",
            "northcove",
            AppStatus::Working,
            Stage::Tailor,
            None,
            None,
            9,
        ),
        (
            "app-kestrel",
            "kestrelpay",
            AppStatus::ReadyToSubmit,
            Stage::Submit,
            Some("v-backend"),
            Some(TailorStep::Reuse),
            35,
        ),
        (
            "app-loomstack",
            "loomstack",
            AppStatus::Submitting,
            Stage::Submit,
            Some("v-platform"),
            Some(TailorStep::Reuse),
            50,
        ),
        (
            "app-saltmarsh",
            "saltmarsh",
            AppStatus::Submitted,
            Stage::Submit,
            Some("v-platform"),
            Some(TailorStep::Assemble),
            60 * 26,
        ),
        (
            "app-pinecrest",
            "pinecrest",
            AppStatus::Uncertain,
            Stage::Submit,
            Some("v-platform"),
            Some(TailorStep::Reuse),
            60 * 50,
        ),
        (
            "app-ombra",
            "ombra",
            AppStatus::Stopped,
            Stage::Read,
            None,
            None,
            60 * 72,
        ),
        (
            "app-glasswing",
            "glasswing",
            AppStatus::NeedsYou,
            Stage::Tailor,
            Some("v-glasswing"),
            Some(TailorStep::Assemble),
            15,
        ),
    ];
    for (id, board, status, stage, version_id, step, mins) in rows {
        let Some(p) = posting(board) else { continue };
        let created = ago_mins(*mins + 30);
        let updated = ago_mins(*mins);
        let version = version_id.and_then(|v| versions.iter().find(|x| x.id == v));
        // Keywords: the posting's requirement lines' known terms (a hand stand-in for `target_keywords`).
        let keywords: Vec<String> = crate::lexicon::all_terms()
            .map(|(t, _)| t.to_string())
            .filter(|t| crate::text::hits(&p.description, t))
            .chain(
                ["Pulumi", "Envoy", "Datadog"]
                    .iter()
                    .filter(|t| *board == "fernway" && crate::text::hits(&p.description, t))
                    .map(|t| t.to_string()),
            )
            .fold(Vec::<String>::new(), |mut acc, k| {
                if !acc.iter().any(|a| a.eq_ignore_ascii_case(&k)) {
                    acc.push(k);
                }
                acc
            });
        let cov = version.map(|v| coverage(&keywords, &doc_text(&v.doc), &aliases));
        let gaps = cov.as_ref().map(|c| c.missing.clone()).unwrap_or_default();
        let mut app = Application {
            id: (*id).into(),
            posting: p.key.clone(),
            company: p.company.clone(),
            role: p.role.clone(),
            location: p.location.clone(),
            url: p.url.clone(),
            status: *status,
            stage: *stage,
            version_id: version_id.map(String::from),
            tailor_step: *step,
            overlay: KeywordOverlay::default(),
            coverage: cov,
            gaps,
            needs: Vec::new(),
            answers: Vec::new(),
            cover_letter: None,
            log: vec![log(
                created,
                Stage::Read,
                "read",
                "Posting read from the public board.",
            )],
            proof: None,
            usage: Usage::default(),
            stop_reason: None,
            grant_id: None,
            created,
            updated,
            ..Application::default()
        };
        if version.is_some() {
            app.log.push(log(
                created.add_secs(40),
                Stage::Tailor,
                "tailor",
                match step {
                    Some(TailorStep::Reuse) => "Reused an approved version; no AI.",
                    _ => "Assembled a new version from the bank; no AI.",
                },
            ));
        }
        let answer = |q: &str, a: &str, source: RowSource, section: FillSection| Answer {
            question: q.into(),
            answer: a.into(),
            words: a.split_whitespace().count() as u32,
            confidence: Confidence::Ok,
            submitted: false,
            field_ref: None,
            library_id: None,
            source,
            section,
            rule: None,
            rule_note: None,
            options: Vec::new(),
        };
        let resume =
            |file: &str| answer("Resume/CV", file, RowSource::Draft, FillSection::Documents);
        let authorized = || {
            answer(
                "Are you legally authorized to work in the United States?",
                "Yes",
                RowSource::Profile,
                FillSection::Eligibility,
            )
        };
        match *id {
            "app-fernway" => {
                app.needs.push(Need {
                    id: "need-fernway-start".into(),
                    kind: NeedKind::Question,
                    prompt: "Earliest start date?".into(),
                    field_label: Some("Earliest start date?".into()),
                    options: Vec::new(),
                    created: updated,
                    ..Need::default()
                });
                app.answers = vec![resume("junomarsh_platform.pdf"), authorized()];
                app.usage
                    .add("fill", step_usage(12_400, 1_900, 26_000, 6), Some(0.11));
                app.log.push(log(
                    updated,
                    Stage::Fill,
                    "fill",
                    "Filled 14 of 15 fields by code; one needs you.",
                ));
            }
            "app-glasswing" => {
                app.needs.push(Need {
                    id: "need-glasswing-version".into(),
                    kind: NeedKind::ApproveVersion,
                    prompt: "Approve the new résumé version?".into(),
                    created: updated,
                    version_id: Some("v-glasswing".into()),
                    ..Need::default()
                });
                app.log.push(log(
                    updated,
                    Stage::Tailor,
                    "render",
                    "Rendered a new version for approval.",
                ));
            }
            "app-halden" => app.queue_position = Some(1),
            "app-northcove" => {
                app.log.push(log(
                    updated,
                    Stage::Tailor,
                    "tailor",
                    "Assembling from 9 bank bullets.",
                ));
            }
            "app-kestrel" => {
                app.needs.push(Need {
                    id: "need-kestrel-submit".into(),
                    kind: NeedKind::ApproveSubmit,
                    prompt: "Submit to Kestrel Pay?".into(),
                    field_label: None,
                    options: Vec::new(),
                    created: updated,
                    ..Need::default()
                });
                app.answers = vec![
                    answer(
                        "Resume",
                        "junomarsh_backend.pdf",
                        RowSource::Draft,
                        FillSection::Documents,
                    ),
                    answer(
                        "LinkedIn",
                        "linkedin.example/in/juno-marsh",
                        RowSource::Identity,
                        FillSection::Contact,
                    ),
                ];
                app.usage
                    .add("fill", step_usage(21_000, 3_100, 40_000, 9), Some(0.19));
                app.log.push(log(
                    updated,
                    Stage::Fill,
                    "agent",
                    "Agent placed 3 fields code could not.",
                ));
            }
            "app-loomstack" => {
                app.grant_id = Some("grant-thursday".into());
                app.grant_name = Some("Thursday batch".into());
                app.usage
                    .add("fill", step_usage(15_800, 2_200, 31_000, 7), Some(0.14));
                app.log.push(log(
                    updated,
                    Stage::Submit,
                    "submit",
                    "Submit allowed by the Thursday batch.",
                ));
            }
            "app-saltmarsh" => {
                app.usage
                    .add("coverHook", step_usage(2_100, 300, 0, 1), Some(0.01));
                app.usage
                    .add("fill", step_usage(18_200, 2_600, 35_000, 8), Some(0.16));
                let answers = vec![
                    Answer {
                        submitted: true,
                        ..resume("junomarsh_platform.pdf")
                    },
                    Answer {
                        submitted: true,
                        ..authorized()
                    },
                    Answer {
                        submitted: true,
                        ..answer(
                            "Earliest start date?",
                            "Two weeks after an offer",
                            RowSource::User,
                            FillSection::Logistics,
                        )
                    },
                ];
                app.answers = answers.clone();
                app.proof = Some(Proof {
                    confirmation_id: Some("SME-20931".into()),
                    submitted_at: updated,
                    host: "careers.saltmarsh.example".into(),
                    resume_file: "junomarsh_platform.pdf".into(),
                    answers,
                    fingerprint: "3b7e1f0c9a2d4e6f8a1b3c5d7e9f0a2b4c6d8e0f1a3b5c7d9e1f3a5b7c9d1e3f"
                        .into(),
                    headline: "Thanks for applying to Saltmarsh Energy".into(),
                    signal: ConfirmSignal::Page,
                });
                app.log.push(log(
                    updated,
                    Stage::Submit,
                    "submit",
                    "Confirmed by the site: application SME-20931.",
                ));
            }
            "app-pinecrest" => {
                app.usage
                    .add("fill", step_usage(19_500, 2_400, 30_000, 8), Some(0.17));
                app.log.push(log(
                    updated,
                    Stage::Submit,
                    "submit",
                    "Host restarted after the submit intent; no confirmation seen.",
                ));
            }
            "app-ombra" => {
                app.stop_reason = Some("Posting closed".into());
                app.stop_code = Some(StopCode::PostingClosed);
                app.log.push(log(
                    updated,
                    Stage::Read,
                    "read",
                    "The board reports the posting as closed.",
                ));
            }
            _ => {}
        }
        out.push(app);
    }
    out
}

fn usage_summary(apps: &[Application], budget: Option<u64>) -> UsageSummary {
    // The 30-day window, as the store counts it: applications created since then.
    let since = ago_days(30);
    let apps: Vec<&Application> = apps.iter().filter(|a| a.created >= since).collect();
    let mut total = Usage::default();
    let mut per_app: Vec<u64> = Vec::new();
    for a in &apps {
        for (step, u) in &a.usage.by_step {
            total.add(step, *u, None);
        }
        if let Some(c) = a.usage.cost_usd {
            total.cost_usd = Some(total.cost_usd.unwrap_or(0.0) + c);
        }
        if a.version_id.is_some() {
            per_app.push(a.usage.total_tokens());
        }
    }
    per_app.sort_unstable();
    let median = per_app.get(per_app.len() / 2).copied().unwrap_or(0);
    UsageSummary {
        since,
        total,
        applications: apps.len() as u32,
        no_ai_applications: apps
            .iter()
            .filter(|a| a.tailor_step.is_some_and(|s| !s.used_ai()))
            .count() as u32,
        median_tokens_per_application: median,
        budget_tokens: budget,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_is_complete_and_fictional() {
        let ws = workspace();
        assert_eq!(ws.view.notes.len(), 5);
        assert_eq!(
            ws.view
                .notes
                .iter()
                .filter(|n| n.kind == NoteKind::Project)
                .count(),
            3
        );
        assert_eq!(ws.view.bank.bullets.len(), 14);
        assert_eq!(ws.view.skills.len(), 30);
        assert!(ws.view.skills.iter().any(|s| !s.confirmed));
        assert_eq!(ws.postings.len(), 9);
        // Glasswing was added by link, not from the ranking.
        assert_eq!(ws.ranked.len(), 8);
        assert_eq!(ws.versions.iter().filter(|v| v.is_approved()).count(), 2);
        assert_eq!(ws.devices.len(), 1);
        for status in AppStatus::ALL {
            assert!(
                ws.applications.iter().any(|a| a.status == status),
                "{status:?} missing"
            );
        }
        for p in &ws.postings {
            assert!(p.url.contains(".example/"), "{}", p.url);
        }
        assert!(ws.usage.total.total_tokens() > 0);
    }

    #[test]
    fn demo_is_deterministic() {
        assert_eq!(workspace(), workspace());
    }

    #[test]
    fn demo_coverage_is_counted() {
        let ws = workspace();
        let fernway = ws.application("app-fernway").unwrap();
        let cov = fernway.coverage.as_ref().unwrap();
        assert!(cov.total() >= 10, "{cov:?}");
        assert!(!cov.missing.is_empty());
    }
}
