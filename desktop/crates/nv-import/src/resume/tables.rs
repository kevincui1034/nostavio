//! The résumé reader's word tables. Plain data, kept apart from the code that reads them.
//!
//! The heading table is a rule the user can edit (`RULES`, `resumeHeadings`); the others are
//! the reader's own cues for telling an employer from a title, a school from a degree, and a
//! skills line's label from its items.

use nv_core::{ResumeSection, SkillCategory};

/// Heading words and the section each starts (compared ignoring case, `&`/`and`, and the
/// punctuation around them). English first, then the common German, French, Spanish,
/// Portuguese and Dutch headings.
#[rustfmt::skip]
pub const HEADINGS: &[(&str, ResumeSection)] = {
    use ResumeSection::*;
    &[
        ("contact", Contact), ("contact information", Contact), ("contact info", Contact),
        ("contact details", Contact), ("personal details", Contact),
        ("personal information", Contact), ("kontakt", Contact), ("coordonnées", Contact),
        ("contacto", Contact),

        ("summary", Summary), ("professional summary", Summary), ("profile", Summary),
        ("professional profile", Summary), ("about", Summary), ("about me", Summary),
        ("objective", Summary), ("career objective", Summary), ("career summary", Summary),
        ("executive summary", Summary), ("overview", Summary), ("personal statement", Summary),
        ("summary of qualifications", Summary), ("qualifications summary", Summary),
        ("profil", Summary), ("perfil", Summary), ("profiel", Summary),

        ("experience", Experience), ("work experience", Experience),
        ("professional experience", Experience), ("relevant experience", Experience),
        ("employment", Experience), ("employment history", Experience),
        ("work history", Experience), ("career history", Experience),
        ("professional history", Experience), ("clinical experience", Experience),
        ("teaching experience", Experience), ("sales experience", Experience),
        ("leadership experience", Experience), ("volunteer experience", Experience),
        ("volunteer work", Experience), ("volunteering", Experience),
        ("internships", Experience), ("internship experience", Experience),
        ("research experience", Experience), ("industry experience", Experience),
        ("berufserfahrung", Experience), ("expérience professionnelle", Experience),
        ("expériences professionnelles", Experience), ("experiencia", Experience),
        ("experiencia laboral", Experience), ("experiencia profesional", Experience),
        ("experiência profissional", Experience), ("werkervaring", Experience),

        ("education", Education), ("education and training", Education),
        ("academic background", Education), ("academic history", Education),
        ("academic qualifications", Education), ("educational background", Education),
        ("education history", Education), ("training", Education),
        ("ausbildung", Education), ("bildung", Education), ("formation", Education),
        ("educación", Education), ("formación", Education), ("formação", Education),
        ("opleiding", Education),

        ("projects", Projects), ("selected projects", Projects),
        ("personal projects", Projects), ("key projects", Projects),
        ("academic projects", Projects), ("side projects", Projects),
        ("notable projects", Projects), ("open source", Projects),
        ("open source projects", Projects), ("portfolio", Projects), ("projekte", Projects),
        ("projets", Projects), ("proyectos", Projects), ("projetos", Projects),

        ("skills", Skills), ("technical skills", Skills), ("core skills", Skills),
        ("key skills", Skills), ("core competencies", Skills), ("competencies", Skills),
        ("areas of expertise", Skills), ("expertise", Skills), ("skills and tools", Skills),
        ("tools and technologies", Skills), ("technologies", Skills), ("tech stack", Skills),
        ("skills summary", Skills), ("clinical skills", Skills), ("teaching skills", Skills),
        ("professional skills", Skills), ("skills and abilities", Skills),
        ("skills and qualifications", Skills), ("kenntnisse", Skills), ("fähigkeiten", Skills),
        ("compétences", Skills), ("habilidades", Skills), ("competências", Skills),
        ("vaardigheden", Skills),

        ("certifications", Certifications), ("certificates", Certifications),
        ("licenses", Certifications), ("licenses and certifications", Certifications),
        ("certifications and licenses", Certifications), ("licensure", Certifications),
        ("credentials", Certifications), ("zertifikate", Certifications),

        ("languages", Languages), ("language skills", Languages),
        ("spoken languages", Languages), ("sprachen", Languages), ("langues", Languages),
        ("idiomas", Languages),

        ("references", Other), ("interests", Other), ("hobbies", Other),
        ("hobbies and interests", Other), ("awards", Other), ("honors", Other),
        ("honours", Other), ("awards and honors", Other), ("honors and awards", Other),
        ("publications", Other), ("activities", Other), ("extracurricular activities", Other),
        ("memberships", Other), ("professional memberships", Other), ("affiliations", Other),
        ("professional affiliations", Other), ("additional information", Other),
        ("achievements", Other), ("presentations", Other), ("conferences", Other),
        ("leadership", Other), ("community involvement", Other),
    ]
};

/// Words that mark a job title (one token, lower case, dots dropped).
#[rustfmt::skip]
pub const TITLE_WORDS: &[&str] = &[
    "engineer", "developer", "programmer", "architect", "scientist", "analyst", "manager",
    "director", "lead", "head", "chief", "officer", "president", "vp", "founder", "cofounder",
    "owner", "partner", "consultant", "specialist", "coordinator", "administrator", "assistant",
    "associate", "intern", "trainee", "apprentice", "nurse", "rn", "lpn", "cna", "np",
    "technician", "technologist", "therapist", "physician", "pharmacist", "aide", "caregiver",
    "teacher", "educator", "instructor", "tutor", "professor", "lecturer", "substitute",
    "counselor", "counsellor", "librarian", "paraprofessional", "paraeducator",
    "representative", "rep", "executive", "recruiter", "generalist", "advisor", "adviser",
    "accountant", "bookkeeper", "clerk", "cashier", "designer", "writer", "editor", "producer",
    "researcher", "fellow", "volunteer", "supervisor", "superintendent", "foreman", "operator",
    "agent", "buyer", "planner", "strategist", "marketer", "secretary", "receptionist",
    "server", "chef", "cook", "barista", "driver", "mechanic", "electrician", "attendant",
    "mentor", "coach", "principal", "dean", "chair", "paralegal", "attorney", "lawyer",
    "auditor", "controller", "treasurer", "steward", "medic", "paramedic", "emt",
    "hygienist", "midwife", "dietitian", "sonographer", "phlebotomist", "scheduler",
    "dispatcher", "sales", "hr", "sdr", "bdr", "ae", "cto", "ceo", "cfo", "coo", "svp", "evp",
    "avp", "staff", "senior", "sr", "junior", "jr", "registered", "charge", "practitioner",
];

/// Words that mark an employer or an organisation.
#[rustfmt::skip]
pub const ORG_WORDS: &[&str] = &[
    "inc", "llc", "ltd", "corp", "corporation", "company", "co", "group", "labs", "lab",
    "systems", "solutions", "technologies", "technology", "software", "studio", "studios",
    "partners", "holdings", "industries", "enterprises", "services", "consulting", "agency",
    "bank", "capital", "ventures", "foundation", "institute", "university", "college", "school",
    "schools", "academy", "district", "hospital", "health", "healthcare", "medical", "clinic",
    "clinics", "center", "centre", "pharmacy", "county", "department", "ministry", "council",
    "association", "society", "network", "media", "press", "retail", "store", "stores",
    "logistics", "freight", "airlines", "motors", "energy", "insurance", "financial",
    "finance", "realty", "homes", "gmbh", "ag", "plc", "llp", "elementary", "unified", "isd",
    "usd", "church", "museum", "library", "works", "cooperative", "collective", "trust",
    "authority", "commission", "office", "bureau", "council", "board", "nhs", "trust",
    "supply", "foods", "brands", "markets", "outfitters", "co-op", "coop", "hotel", "hotels",
    "resort", "restaurant", "cafe", "bakery", "fitness", "wellness", "dental", "care",
    "pediatrics", "orthopedics", "cardiology", "rehabilitation", "hospice", "nursing",
    "staffing", "recruiting", "people", "talent", "analytics", "data", "cloud", "digital",
    "robotics", "biosciences", "therapeutics", "pharma", "devices", "manufacturing",
    "distribution", "shipping", "transit", "rail", "utilities", "water", "power",
    "instruments", "electronics", "aerospace", "motors", "tools", "supplies", "imports",
    "exports", "trading", "communications", "telecom", "wireless", "games", "entertainment",
    "publishing", "foods", "farms", "dairy", "brewing", "coffee", "kitchen", "salon", "spa",
];

/// Words that mark a school.
#[rustfmt::skip]
pub const SCHOOL_WORDS: &[&str] = &[
    "university", "college", "school", "institute", "academy", "polytechnic", "conservatory",
    "seminary", "universität", "université", "universidad", "universidade", "hochschule",
    "universiteit", "campus", "ecole", "école", "lyceum", "gymnasium",
];

/// Words (dots and apostrophes dropped, lower case) that mark a degree.
#[rustfmt::skip]
pub const DEGREE_WORDS: &[&str] = &[
    "bachelor", "bachelors", "master", "masters", "associate", "associates", "doctor",
    "doctorate", "phd", "md", "mba", "msc", "bsc", "ba", "bs", "ma", "ms", "meng", "beng",
    "bfa", "mfa", "med", "bed", "bsn", "msn", "adn", "dnp", "jd", "llb", "llm", "diploma",
    "ged", "aas", "aa", "as", "btech", "mtech", "hnd", "pgce", "postgraduate", "mphil", "edd",
    "mpa", "mph", "msw", "bba", "bcom", "mcom", "abitur", "licence", "licenciatura",
];

/// Labels in front of a skills line (`Languages:`) and the category each means. A label
/// not listed here is still read as a label; its items get the lexicon's category.
#[rustfmt::skip]
pub const SKILL_LABELS: &[(&str, SkillCategory)] = {
    use SkillCategory::*;
    &[
        ("languages", Languages), ("programming languages", Languages), ("programming", Languages),
        ("coding", Languages), ("languages and frameworks", Languages),
        ("frameworks", FrameworksLibraries), ("libraries", FrameworksLibraries),
        ("frameworks and libraries", FrameworksLibraries), ("frameworks/libraries", FrameworksLibraries),
        ("libraries and frameworks", FrameworksLibraries), ("web", FrameworksLibraries),
        ("frontend", FrameworksLibraries), ("backend", FrameworksLibraries),
        ("databases", Database), ("database", Database), ("data stores", Database),
        ("datastores", Database), ("data", Database), ("storage", Database),
        ("databases and messaging", Database),
        ("tools", ToolsPlatforms), ("platforms", ToolsPlatforms),
        ("tools and platforms", ToolsPlatforms), ("cloud", ToolsPlatforms),
        ("devops", ToolsPlatforms), ("infrastructure", ToolsPlatforms),
        ("cloud and devops", ToolsPlatforms), ("software", ToolsPlatforms),
        ("developer tools", ToolsPlatforms), ("technologies", ToolsPlatforms),
        ("tools and technologies", ToolsPlatforms), ("systems", ToolsPlatforms),
    ]
};

/// Spoken languages, so a `Languages:` line of them is read as languages a person speaks and
/// not as programming languages.
#[rustfmt::skip]
pub const SPOKEN_LANGUAGES: &[&str] = &[
    "english", "spanish", "french", "german", "mandarin", "chinese", "cantonese", "japanese",
    "korean", "portuguese", "italian", "arabic", "hindi", "urdu", "bengali", "punjabi",
    "tagalog", "filipino", "vietnamese", "russian", "polish", "dutch", "swedish", "norwegian",
    "danish", "finnish", "greek", "turkish", "hebrew", "persian", "farsi", "swahili",
    "ukrainian", "romanian", "czech", "hungarian", "thai", "indonesian", "malay", "tamil",
    "telugu", "gujarati", "marathi", "asl", "american sign language", "sign language",
    "yoruba", "igbo", "amharic", "somali", "haitian creole", "creole", "catalan", "irish",
    "welsh", "icelandic", "serbian", "croatian", "bulgarian", "slovak", "lithuanian",
    "latvian", "estonian", "nepali", "sinhala", "khmer", "lao", "burmese", "hmong", "pashto",
    "kurdish", "armenian", "georgian", "albanian", "basque", "galician", "maltese", "latin",
];

/// Labels of a contact piece (`Email:`), dropped before the piece is read.
#[rustfmt::skip]
pub const CONTACT_LABELS: &[&str] = &[
    "email", "e-mail", "e", "mail", "phone", "tel", "telephone", "mobile", "cell", "m", "p",
    "t", "linkedin", "github", "web", "website", "portfolio", "site", "location", "address",
    "based in", "home",
];

/// Words that make a header piece a place on their own.
pub const REMOTE_WORDS: &[&str] = &["remote", "hybrid", "on-site", "onsite", "remote-first"];

/// Lines that name the coursework of a degree.
pub const COURSEWORK_LABELS: &[&str] = &[
    "relevant coursework",
    "coursework",
    "selected coursework",
    "key coursework",
    "courses",
    "relevant courses",
];
