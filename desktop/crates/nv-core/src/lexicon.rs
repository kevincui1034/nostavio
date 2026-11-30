//! A plain lexicon of technical terms, grouped the way the résumé's skills section is grouped.
//! Used for zero-AI keyword extraction from postings and repositories (port of `lexicon.ts`).
//!
//! Data ported from `lexicon.ts`, extended with a few infrastructure terms and the list of
//! terms that are also English words.
//!
//! Round 4 (`nostavio-port-fixes.md` §3.1): these tables are the built-in vocabulary, the only
//! source of posting keywords besides the user's own skills and `MatchRules::extra_keywords`.
//! A word is never a keyword because of its capitals or its place in a list. Every table here is
//! plain data, kept apart from the code that reads it, so a later round can let the user edit
//! it: [`LANGUAGES`], [`FRAMEWORKS`], [`DATABASES`], [`TOOLS`] (the vocabulary), [`SPELLINGS`]
//! (other ways a posting writes a vocabulary term), [`CASE_SENSITIVE`], [`DOMAIN_TERMS`]
//! (subjects, never skills), [`STOP_WORDS`] and [`MONTHS`] (never skills).

use crate::types::SkillCategory;

/// Programming languages.
#[rustfmt::skip]
pub const LANGUAGES: &[&str] = &[
    "TypeScript", "JavaScript", "Python", "Java", "Go", "Rust", "C++", "C#", "C", "Ruby", "PHP",
    "Swift", "Kotlin", "Scala", "SQL", "HTML", "CSS", "Bash", "PowerShell", "R", "Dart", "Elixir",
    "Objective-C", "MATLAB", "Lua", "Haskell", "Zig", "Clojure", "Perl", "OCaml", "WebAssembly",
];

/// Frameworks and libraries. Round 4 adds the machine-learning libraries the port test missed.
#[rustfmt::skip]
pub const FRAMEWORKS: &[&str] = &[
    "React", "Next.js", "Vue", "Angular", "Svelte", "Node.js", "Express", "NestJS", "Django",
    "Flask", "FastAPI", "Rails", "Spring", "Spring Boot", ".NET", "Laravel", "React Native", "Expo",
    "SwiftUI", "Flutter", "Tailwind", "Redux", "GraphQL", "tRPC", "Prisma", "Drizzle", "PyTorch",
    "TensorFlow", "scikit-learn", "pandas", "NumPy", "LangChain", "Hugging Face", "Playwright",
    "Jest", "Vitest", "Cypress", "Three.js", "D3", "Electron", "Remix", "Astro", "htmx", "Pydantic",
    "Celery", "Tokio", "Axum", "Actix", "Deno", "Bun", "Kotlin Multiplatform", "Jetpack Compose",
    // Round 4: machine learning.
    "JAX", "Keras", "XGBoost", "LangGraph", "LlamaIndex", "vLLM", "CUDA", "ONNX",
    // Round 5: what the project finder's dependency table names (`nv-import` data).
    "Nuxt", "Fastify", "Gin", "Ktor", "Quarkus", "Micronaut", "Hibernate", "JUnit", "Mockito",
    "pytest", "RSpec", "Sinatra", "Sidekiq", "Symfony", "PHPUnit", "Blazor", "ASP.NET Core",
    "Entity Framework", "xUnit", "NUnit", "SQLAlchemy", "Sequelize", "TypeORM", "SciPy",
    "Matplotlib", "Polars", "Plotly", "OpenCV", "spaCy", "NLTK", "LightGBM", "Streamlit", "Gradio",
    "Dask", "Selenium", "Puppeteer", "Storybook", "RxJS", "jQuery", "Material UI", "Bootstrap",
    "Ionic", "Tauri", "Gatsby",
];

/// Databases, queues and data stores. Round 4 adds vector databases.
#[rustfmt::skip]
pub const DATABASES: &[&str] = &[
    "PostgreSQL", "Postgres", "MySQL", "SQLite", "MongoDB", "Redis", "DynamoDB", "Supabase",
    "Firebase", "Elasticsearch", "Snowflake", "BigQuery", "Cassandra", "Neo4j", "ClickHouse",
    "pgvector", "Kafka", "RabbitMQ", "CockroachDB", "Pinecone", "Kinesis", "SQS",
    // Round 4.
    "vector databases", "Weaviate", "Qdrant", "Milvus", "FAISS",
    // Round 5 (the project finder's dependency table).
    "MariaDB", "Memcached", "SQL Server", "DuckDB", "OpenSearch", "InfluxDB",
];

/// Tools, platforms and practices. Round 4 adds the language-model work the port test missed
/// (`ML`, embeddings, fine-tuning, evaluation of models). Plain `evaluation` is not added: it is
/// an everyday word (`performance evaluation`); `evals`, `model evaluation` and
/// `LLM evaluation` are.
#[rustfmt::skip]
pub const TOOLS: &[&str] = &[
    "AWS", "GCP", "Azure", "Docker", "Kubernetes", "Terraform", "Git", "GitHub", "GitHub Actions",
    "CI/CD", "Linux", "Vercel", "Cloudflare", "Stripe", "Sentry", "PostHog", "Datadog", "Figma",
    "Jira", "REST", "REST APIs", "gRPC", "OAuth", "WebSockets", "Airflow", "dbt", "Spark",
    "Tableau", "Looker", "Grafana", "Prometheus", "Nginx", "Lambda", "S3", "EC2", "Jenkins",
    "Ansible", "Claude", "OpenAI", "LLM", "RAG", "Inngest", "Webpack", "Vite", "OpenTelemetry",
    "Pulumi", "Helm", "Envoy", "Istio", "Argo CD", "CloudFormation", "Bazel", "Protocol Buffers",
    "OpenAPI", "Splunk", "PagerDuty", "New Relic",
    // Round 4: machine learning and language models.
    "ML", "MLOps", "embeddings", "fine-tuning", "prompt engineering", "evals", "model evaluation",
    "LLM evaluation",
    // Round 5: what the project finder's dependency and marker tables name (`nv-import` data).
    "Android", "Gradle", "Maven", "Babel", "ESLint", "esbuild", "Rollup", "Turborepo", "Netlify",
    "Heroku", "Fly.io", "GitLab CI", "CircleCI", "Jupyter", "Twilio", "SendGrid", "Auth0",
    "Algolia", "Shopify", "MLflow", "CMake", "Mapbox",
];

/// Other ways a posting writes a vocabulary term: (as written, the vocabulary term). A posting
/// keyword found this way keeps the posting's spelling (`Golang`); the alias table
/// ([`crate::text`]) says it is the same skill as the term.
#[rustfmt::skip]
pub const SPELLINGS: &[(&str, &str)] = &[
    ("Golang", "Go"), ("JS", "JavaScript"), ("k8s", "Kubernetes"), ("NodeJS", "Node.js"),
    ("Nextjs", "Next.js"), ("large language model", "LLM"), ("vector database", "vector databases"),
    ("vector store", "vector databases"), ("fine tuning", "fine-tuning"),
    ("finetuning", "fine-tuning"), ("embedding models", "embeddings"),
    ("retrieval-augmented generation", "RAG"), ("retrieval augmented generation", "RAG"),
];

/// Terms that are also ordinary English words (or single letters). In free text they count only
/// when spelled with the lexicon's own capitals, so "the rest of the team" is not `REST` and
/// "go further" is not `Go`.
#[rustfmt::skip]
pub const CASE_SENSITIVE: &[&str] = &[
    "C", "R", "Go", "REST", "Express", "Spring", "Rails", "Swift", "Lambda", "Spark", "Tailwind",
    "Expo", "Remix", "Astro", "Dart", "Bash", "Ruby", "Helm", "Bun", "Envoy", "Looker", "Electron",
    "Jest", "Flutter", "Drizzle", "Cypress", "Claude",
    // Round 4.
    "ML", "RAG", "JS", "JAX",
    // Round 5.
    "Gin", "Hibernate", "Bootstrap", "Ionic", "Maven", "Babel", "Rollup", "Storybook", "Selenium",
    "Puppeteer",
];

/// Topics: the domains a posting is about or a person has worked in, not skills (round 4
/// correction, item 6). The vocabulary is split in two: SKILLS are the four tables above
/// ([`LANGUAGES`], [`FRAMEWORKS`], [`DATABASES`], [`TOOLS`]: tools, languages, frameworks and
/// methods a person can list on a résumé), TOPICS are this table. A topic in a posting
/// (`infrastructure`, `observability`, `distributed systems`):
///
/// - still ranks bullets and entries for the résumé (a bullet about observability work is a
///   good one for an observability posting), and is read into `Target::domains`;
/// - is never a required or a preferred skill, never `MISSING`, never counted in a résumé's
///   keyword coverage, never a gap, and is not bolded (bold goes on skills only, §3.4.6);
/// - is never offered as a skill to confirm (a résumé import's proposed skills skip topics).
///
/// Compared ignoring case. A user may still confirm a skill spelled like a topic; it is then
/// listed in the skills section like any of their skills, and still never counts as required.
#[rustfmt::skip]
pub const TOPICS: &[&str] = &[
    // Industries.
    "fintech", "payments", "healthcare", "health tech", "e-commerce", "marketplace",
    "education", "edtech", "gaming", "logistics", "climate", "robotics", "saas", "b2b",
    "consumer", "billing", "insurtech", "biotech", "adtech", "supply chain", "telecom",
    "automotive", "aerospace",
    // Kinds of software and fields of work.
    "developer tools", "devtools", "infrastructure", "cloud infrastructure",
    "data infrastructure", "machine learning", "ai", "artificial intelligence", "generative ai",
    "data engineering", "analytics", "security", "cybersecurity", "mobile", "accessibility",
    "design systems", "observability", "search", "real-time", "growth", "platform",
    "distributed systems", "computer vision", "nlp", "scalability", "high availability",
];

/// The topics under their round-4 name (kept so callers compile unchanged).
pub const DOMAIN_TERMS: &[&str] = TOPICS;

/// Words that are never posting keywords, whatever else says so (a user skill, a curated keyword
/// line): generic words a posting uses about any work. Compared ignoring case. Month names
/// ([`MONTHS`]) and place names (the country, state and city tables in [`crate::geo`]) are stop
/// words too. `MatchRules::extra_keywords` is the user's own word and overrides this list.
#[rustfmt::skip]
pub const STOP_WORDS: &[&str] = &[
    "code", "coding", "ui", "ux", "api", "apis", "tool", "tools", "tooling", "system", "systems",
    "software", "platforms", "technology", "technologies", "tech", "stack", "application",
    "applications", "app", "apps", "product", "products", "service", "services", "experience",
    "engineering", "engineer", "engineers", "development", "developer", "developers", "team",
    "teams", "work", "solutions", "computer science", "bachelor", "degree", "years", "senior",
    "junior", "staff", "principal", "lead", "remote", "hybrid", "onsite", "on-site",
];

/// Month names and their short forms: never keywords.
#[rustfmt::skip]
pub const MONTHS: &[&str] = &[
    "january", "february", "march", "april", "may", "june", "july", "august", "september",
    "october", "november", "december", "jan", "feb", "mar", "apr", "jun", "jul", "aug", "sep",
    "sept", "oct", "nov", "dec",
];

/// Every term with its category, in category order.
pub fn all_terms() -> impl Iterator<Item = (&'static str, SkillCategory)> {
    let groups: [(&'static [&'static str], SkillCategory); 4] = [
        (LANGUAGES, SkillCategory::Languages),
        (FRAMEWORKS, SkillCategory::FrameworksLibraries),
        (DATABASES, SkillCategory::Database),
        (TOOLS, SkillCategory::ToolsPlatforms),
    ];
    groups
        .into_iter()
        .flat_map(|(terms, cat)| terms.iter().map(move |t| (*t, cat)))
}

/// `term` is in [`CASE_SENSITIVE`].
pub fn is_case_sensitive(term: &str) -> bool {
    CASE_SENSITIVE.contains(&term)
}

/// The [`CASE_SENSITIVE`] spelling of `term` when it is one of them in any case (`go` -> `Go`).
pub fn case_sensitive_form(term: &str) -> Option<&'static str> {
    let t = term.trim();
    CASE_SENSITIVE
        .iter()
        .find(|c| c.eq_ignore_ascii_case(t))
        .copied()
}

/// `term` is one of the topics in force (case-insensitive): [`TOPICS`] less the ones the user
/// removed, plus the ones the user added (Settings, `RULES`; `crate::tables`). A subject, not a
/// skill.
pub fn is_topic(term: &str) -> bool {
    let t = term.trim().to_lowercase();
    match crate::tables::current() {
        None => TOPICS.iter().any(|d| *d == t),
        Some(tb) => tb.topic_added(&t) || (!tb.topic_removed(&t) && TOPICS.iter().any(|d| *d == t)),
    }
}

/// The topics in force, lower case: [`TOPICS`] less the user's removals, plus the user's
/// additions (what a posting's topics are read with).
pub fn topics() -> Vec<String> {
    let mut out: Vec<String> = TOPICS.iter().map(|t| t.to_string()).collect();
    if let Some(tb) = crate::tables::current() {
        out.retain(|t| !tb.topic_removed(t));
        for t in &tb.topic_add {
            if !out.contains(t) {
                out.push(t.clone());
            }
        }
    }
    out
}

/// The other spellings in force: [`SPELLINGS`] less the pairs the user removed, plus the
/// user's added aliases (Settings, `RULES`; `crate::tables`), as (as written, the term).
pub fn spellings() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = SPELLINGS
        .iter()
        .map(|(a, s)| (a.to_string(), s.to_string()))
        .collect();
    if let Some(tb) = crate::tables::current() {
        out.retain(|(a, s)| !tb.alias_removed(a, s));
        for (a, s) in &tb.alias_add {
            if !out
                .iter()
                .any(|(x, y)| x.eq_ignore_ascii_case(a) && y.eq_ignore_ascii_case(s))
            {
                out.push((a.clone(), s.clone()));
            }
        }
    }
    out
}

/// [`is_topic`] under its round-4 name.
pub fn is_domain(term: &str) -> bool {
    is_topic(term)
}

/// `term` is a skill of the built-in vocabulary (one of the four skill tables, or another
/// spelling of one of their terms), never a topic.
pub fn is_skill_term(term: &str) -> bool {
    category_of(term).is_some()
}

/// `term` is a built-in stop word: in [`STOP_WORDS`], a month ([`MONTHS`]), or a place (a
/// country, a US state, a city the geography tables know). Ignores case and surrounding
/// punctuation.
pub fn is_stop_word(term: &str) -> bool {
    let t = term
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    if t.is_empty() {
        return true;
    }
    STOP_WORDS.contains(&t.as_str())
        || MONTHS.contains(&t.as_str())
        || crate::geo::is_place_name(&t)
}

/// The category of a known term (case-insensitive), else `None`. A [`SPELLINGS`] form has its
/// term's category.
pub fn category_of(term: &str) -> Option<SkillCategory> {
    let t = term.trim().to_lowercase();
    if let Some(tb) = crate::tables::current() {
        // A user's alias has its skill's category; a removed spelling has none of its own.
        if let Some((_, s)) = tb.alias_add.iter().find(|(a, _)| a.to_lowercase() == t) {
            return CATEGORIES.get(s.to_lowercase().as_str()).copied();
        }
        if SPELLINGS
            .iter()
            .any(|(a, s)| a.to_lowercase() == t && tb.alias_removed(a, s))
        {
            return None;
        }
    }
    CATEGORIES.get(t.as_str()).copied()
}

/// Every term and spelling in lower case with its category (the first table that lists it wins,
/// as a scan in category order would), built once.
static CATEGORIES: std::sync::LazyLock<std::collections::HashMap<String, SkillCategory>> =
    std::sync::LazyLock::new(|| {
        let mut m = std::collections::HashMap::new();
        for (t, c) in all_terms() {
            m.entry(t.to_lowercase()).or_insert(c);
        }
        for (s, of) in SPELLINGS {
            if let Some(c) = m.get(&of.to_lowercase()).copied() {
                m.entry(s.to_lowercase()).or_insert(c);
            }
        }
        m
    });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories() {
        assert_eq!(category_of("rust"), Some(SkillCategory::Languages));
        assert_eq!(category_of("PostgreSQL"), Some(SkillCategory::Database));
        assert_eq!(
            category_of("kubernetes"),
            Some(SkillCategory::ToolsPlatforms)
        );
        assert_eq!(category_of("cooking"), None);
        assert_eq!(category_of("Golang"), Some(SkillCategory::Languages));
        assert!(is_domain("Fintech"));
        assert!(!is_domain("Rust"));
        assert!(is_case_sensitive("Go"));
        assert_eq!(case_sensitive_form("go"), Some("Go"));
    }

    #[test]
    fn stop_words_cover_generic_words_months_and_places() {
        for w in [
            "Code", "UI", "APIs", "tools", "Systems", "software", "March", "Berlin",
        ] {
            assert!(is_stop_word(w), "{w}");
        }
        for w in ["Rust", "Kafka", "Go", "PyTorch"] {
            assert!(!is_stop_word(w), "{w}");
        }
    }

    /// Round 4 correction: the vocabulary splits into skills and topics, with nothing in both.
    #[test]
    fn skills_and_topics_are_disjoint() {
        for t in TOPICS {
            assert!(!is_skill_term(t), "{t} is a topic and a skill");
            assert_eq!(*t, t.to_lowercase(), "{t}");
        }
        for w in [
            "infrastructure",
            "Observability",
            "distributed systems",
            "fintech",
        ] {
            assert!(is_topic(w), "{w}");
        }
        for w in ["LLM", "RAG", "Kubernetes", "OpenTelemetry", "PostgreSQL"] {
            assert!(!is_topic(w) && is_skill_term(w), "{w}");
        }
    }

    #[test]
    fn every_spelling_points_at_a_vocabulary_term() {
        for (spelled, term) in SPELLINGS {
            assert!(
                all_terms().any(|(t, _)| t == *term),
                "{spelled} -> {term} is not a term"
            );
        }
        for c in CASE_SENSITIVE {
            assert!(
                all_terms().any(|(t, _)| t == *c) || SPELLINGS.iter().any(|(s, _)| s == c),
                "{c}"
            );
        }
    }
}
