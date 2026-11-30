// Role suggestions for 05 NEXT, from the résumé (round 4, D9). Pure; nothing is looked up
// anywhere. The résumé gives two signals: the titles the person has held, and their skills,
// which point to role families through the small table below (React, TypeScript, Node →
// Full-Stack Engineer, Frontend Engineer; PyTorch, pandas → Machine Learning Engineer, Data
// Scientist; recruiting, HRIS → HR Generalist, Recruiter). Only families the résumé points to
// are offered, never unrelated ones:
//
//   `same`       the titles held, then the titles of the families the résumé points to;
//   `step-up`    the newest title a level up, then those families' senior titles;
//   `different`  the families next to them (adjacent work), not the ones already pointed to.
//
// Suggestions are offered, never chosen for the user. Tested in roles.test.ts.

import type { BankSnapshot, Direction } from "../host/gen";
import { cleanText } from "./prefs";

export const MAX_SUGGESTIONS = 6;

export type FamilyKey =
  | "frontend"
  | "fullstack"
  | "backend"
  | "platform"
  | "mobile"
  | "ml"
  | "data"
  | "design"
  | "product"
  | "marketing"
  | "sales"
  | "finance"
  | "hr"
  | "operations"
  | "support"
  | "healthcare"
  | "education";

type Family = {
  /** Titles of this kind of work, the most common first. */
  same: string[];
  /** A level or two up. */
  up: string[];
  /** Skills that point here (lower case; a skill or one of its aliases matches exactly). */
  skills: string[];
  /** A held title that names this family. */
  title: RegExp;
  /** Adjacent families (`Something different`). */
  near: FamilyKey[];
};

/** The table. Order breaks ties (the first listed wins). */
export const FAMILIES: Record<FamilyKey, Family> = {
  frontend: {
    same: ["Frontend Engineer", "UI Engineer", "Web Developer"],
    up: ["Senior Frontend Engineer", "Staff Frontend Engineer", "Frontend Lead"],
    skills: ["react", "typescript", "javascript", "vue", "vue.js", "angular", "svelte", "css", "html", "next.js", "redux", "tailwind", "sass", "webpack", "vite"],
    title: /\b(front[- ]?end|ui engineer|web developer)\b/i,
    near: ["fullstack", "design", "mobile"],
  },
  fullstack: {
    same: ["Full-Stack Engineer", "Software Engineer"],
    up: ["Senior Full-Stack Engineer", "Staff Software Engineer", "Engineering Lead"],
    skills: ["node.js", "node", "react", "typescript", "next.js", "express", "graphql", "django", "ruby on rails", "rails", "laravel"],
    title: /\b(full[- ]?stack|software (engineer|developer)|developer|programmer)\b/i,
    near: ["frontend", "backend", "product"],
  },
  backend: {
    same: ["Backend Engineer", "Software Engineer", "API Engineer"],
    up: ["Senior Backend Engineer", "Staff Engineer", "Engineering Lead"],
    skills: ["go", "golang", "rust", "java", "kotlin", "c#", ".net", "spring", "python", "django", "flask", "fastapi", "postgresql", "postgres", "mysql", "kafka", "redis", "grpc", "rest apis", "microservices", "scala", "elixir", "c++", "tokio", "axum"],
    title: /\b(back[- ]?end|api|server)\b/i,
    near: ["platform", "data", "fullstack"],
  },
  platform: {
    same: ["Platform Engineer", "Site Reliability Engineer", "DevOps Engineer", "Infrastructure Engineer"],
    up: ["Senior Platform Engineer", "Staff Site Reliability Engineer", "Infrastructure Lead"],
    skills: ["kubernetes", "terraform", "aws", "gcp", "azure", "docker", "helm", "prometheus", "grafana", "opentelemetry", "ansible", "github actions", "ci/cd", "linux", "jenkins", "argo cd"],
    title: /\b(platform|sre|site reliability|devops|infrastructure|cloud|systems engineer)\b/i,
    near: ["backend", "data", "operations"],
  },
  mobile: {
    same: ["Mobile Engineer", "iOS Engineer", "Android Engineer"],
    up: ["Senior Mobile Engineer", "Mobile Lead"],
    skills: ["swift", "swiftui", "kotlin", "react native", "flutter", "dart", "ios", "android", "objective-c", "jetpack compose"],
    title: /\b(mobile|ios|android)\b/i,
    near: ["frontend", "fullstack", "design"],
  },
  ml: {
    same: ["Machine Learning Engineer", "Data Scientist", "Applied Scientist"],
    up: ["Senior Machine Learning Engineer", "Staff Machine Learning Engineer", "Lead Data Scientist"],
    skills: ["pytorch", "tensorflow", "scikit-learn", "sklearn", "pandas", "numpy", "keras", "machine learning", "ml", "deep learning", "nlp", "computer vision", "llm", "llms", "hugging face", "transformers", "xgboost", "statistics", "fine-tuning", "rag", "embeddings"],
    title: /\b(machine learning|ml|data scien|scientist|ai engineer)\b/i,
    near: ["data", "backend", "product"],
  },
  data: {
    same: ["Data Analyst", "Data Engineer", "Analytics Engineer"],
    up: ["Senior Data Analyst", "Senior Data Engineer", "Analytics Manager"],
    skills: ["sql", "spark", "airflow", "dbt", "snowflake", "bigquery", "redshift", "tableau", "power bi", "looker", "excel", "r", "etl", "data modeling", "pandas", "databricks"],
    title: /\b(data|analyst|analytics|bi)\b/i,
    near: ["ml", "backend", "finance"],
  },
  design: {
    same: ["Product Designer", "UX Designer", "UI Designer"],
    up: ["Senior Product Designer", "Design Lead", "Head of Design"],
    skills: ["figma", "sketch", "adobe xd", "illustrator", "photoshop", "prototyping", "wireframing", "user research", "usability testing", "design systems", "interaction design", "invision"],
    title: /\b(design|designer|ux|ui\/ux|ux\/ui)\b/i,
    near: ["product", "frontend", "marketing"],
  },
  product: {
    same: ["Product Manager", "Product Owner", "Technical Product Manager"],
    up: ["Senior Product Manager", "Group Product Manager", "Head of Product"],
    skills: ["product management", "roadmapping", "product strategy", "user stories", "a/b testing", "product discovery", "jira", "agile", "scrum", "okrs"],
    title: /\b(product manager|product owner|product lead|apm)\b/i,
    near: ["design", "data", "operations"],
  },
  marketing: {
    same: ["Marketing Manager", "Growth Marketer", "Content Marketing Manager"],
    up: ["Senior Marketing Manager", "Head of Marketing", "Marketing Director"],
    skills: ["seo", "sem", "google analytics", "hubspot", "content marketing", "social media", "email marketing", "mailchimp", "copywriting", "google ads", "brand strategy", "marketing automation"],
    title: /\b(marketing|marketer|growth|seo|content|brand|communications|copywriter)\b/i,
    near: ["sales", "product", "design"],
  },
  sales: {
    same: ["Account Executive", "Sales Development Representative", "Account Manager"],
    up: ["Senior Account Executive", "Sales Manager", "Head of Sales"],
    skills: ["salesforce", "crm", "prospecting", "cold calling", "account management", "negotiation", "pipeline management", "lead generation", "b2b sales", "closing"],
    title: /\b(sales|account executive|account manager|business development|sdr|bdr)\b/i,
    near: ["marketing", "support", "operations"],
  },
  finance: {
    same: ["Financial Analyst", "Accountant", "FP&A Analyst"],
    up: ["Senior Financial Analyst", "Finance Manager", "Controller"],
    skills: ["financial modeling", "fp&a", "accounting", "quickbooks", "budgeting", "forecasting", "gaap", "ifrs", "audit", "reconciliation", "accounts payable", "accounts receivable", "netsuite", "xero"],
    title: /\b(financ|accountant|accounting|fp&a|controller|bookkeeper|auditor|treasury)\b/i,
    near: ["data", "operations", "sales"],
  },
  hr: {
    same: ["HR Generalist", "Recruiter", "People Operations Specialist"],
    up: ["HR Manager", "Senior Recruiter", "Head of People"],
    skills: ["recruiting", "onboarding", "hris", "workday", "bamboohr", "payroll", "employee relations", "benefits administration", "talent acquisition", "applicant tracking", "ats", "performance management", "sourcing"],
    title: /\b(hr|human resources|recruit|talent|people (operations|partner)|people ops)\b/i,
    near: ["operations", "support", "education"],
  },
  operations: {
    same: ["Operations Manager", "Operations Analyst", "Program Manager"],
    up: ["Senior Operations Manager", "Director of Operations", "Head of Operations"],
    skills: ["supply chain", "logistics", "inventory management", "procurement", "lean", "six sigma", "process improvement", "vendor management", "project management", "erp"],
    title: /\b(operations|ops|program manager|project manager|supply chain|logistics)\b/i,
    near: ["product", "finance", "hr"],
  },
  support: {
    same: ["Customer Support Specialist", "Customer Success Manager", "Support Engineer"],
    up: ["Support Team Lead", "Customer Success Lead", "Head of Support"],
    skills: ["zendesk", "intercom", "freshdesk", "customer support", "customer service", "ticketing", "customer success", "troubleshooting", "help desk", "live chat"],
    title: /\b(support|customer success|customer service|help desk|service desk)\b/i,
    near: ["sales", "operations", "hr"],
  },
  healthcare: {
    same: ["Registered Nurse", "Clinical Coordinator", "Medical Assistant"],
    up: ["Charge Nurse", "Nurse Manager", "Clinical Manager"],
    skills: ["patient care", "ehr", "epic", "cerner", "clinical documentation", "nursing", "hipaa", "cpr", "bls", "phlebotomy", "medical coding", "triage", "vital signs"],
    title: /\b(nurse|nursing|clinical|medical|patient|health|physician|therapist|pharmac)\b/i,
    near: ["operations", "support", "education"],
  },
  education: {
    same: ["Instructional Designer", "Teacher", "Curriculum Developer"],
    up: ["Lead Teacher", "Head of Department", "Education Program Manager"],
    skills: ["curriculum development", "lesson planning", "classroom management", "tutoring", "instructional design", "lms", "canvas", "moodle", "teaching", "e-learning", "assessment design"],
    title: /\b(teacher|teaching|tutor|instructor|educator|lecturer|curriculum|instructional)\b/i,
    near: ["hr", "design", "support"],
  },
};

const KEYS = Object.keys(FAMILIES) as FamilyKey[];

/** What the résumé says: the titles held (newest first) and every skill name and alias. */
export type ResumeSignals = { titles: string[]; skills: string[] };

export function signalsOf(bank: BankSnapshot | null): ResumeSignals {
  if (!bank) return { titles: [], skills: [] };
  const titles = bank.view.identity.experiences.map((e) => cleanText(e.title)).filter(Boolean);
  const skills = bank.view.skills.flatMap((s) => [s.name, ...s.aliases]);
  return { titles, skills };
}

/** How strongly the résumé points to each family: a held title 3 (the newest 4), a skill 1. */
export function familyScores(signals: ResumeSignals): Map<FamilyKey, number> {
  const have = new Set(signals.skills.map((s) => s.trim().toLowerCase()).filter(Boolean));
  const scores = new Map<FamilyKey, number>();
  for (const key of KEYS) {
    const f = FAMILIES[key];
    let score = 0;
    signals.titles.forEach((t, i) => {
      if (f.title.test(t)) score += i === 0 ? 4 : 3;
    });
    // Each skill once, whatever spelling matched.
    score += new Set(f.skills.filter((s) => have.has(s))).size;
    if (score > 0) scores.set(key, score);
  }
  return scores;
}

/**
 * The families the résumé points to, strongest first: any named by a held title, and any with
 * at least two skills (one skill alone is not a direction), at most three.
 */
export function familiesOf(signals: ResumeSignals): FamilyKey[] {
  const scores = familyScores(signals);
  const named = new Set(KEYS.filter((k) => signals.titles.some((t) => FAMILIES[k].title.test(t))));
  return [...scores.entries()]
    .filter(([k, s]) => named.has(k) || s >= 2)
    .sort((a, b) => b[1] - a[1] || KEYS.indexOf(a[0]) - KEYS.indexOf(b[0]))
    .slice(0, 3)
    .map(([k]) => k);
}

/* ------------------------------------------------------------------ */
/* Titles and levels                                                  */
/* ------------------------------------------------------------------ */

const LEVEL_WORDS: [RegExp, number, string][] = [
  [/^(junior|jr\.?)\s+/i, 0, "Junior"],
  [/^(senior|sr\.?)\s+/i, 2, "Senior"],
  [/^(lead)\s+/i, 3, "Lead"],
  [/^(staff)\s+/i, 3, "Staff"],
  [/^(principal)\s+/i, 3, "Principal"],
  [/^(head of)\s+/i, 4, "Head of"],
  [/^(director of)\s+/i, 4, "Director of"],
];

/** `Senior Backend Engineer, Payments` → base `Backend Engineer`, level 2. */
function parse(title: string): { title: string; base: string; level: number } {
  const clean = cleanText(title);
  let base = cleanText(clean.split(",")[0] ?? "");
  let level = 1;
  for (const [re, lvl] of LEVEL_WORDS) {
    if (re.test(base)) {
      base = base.replace(re, "");
      level = lvl;
      break;
    }
  }
  if (level === 1 && /\b(manager|director|head)\b/i.test(base)) level = 4;
  else if (level === 1 && /\blead\b/i.test(base)) level = 3;
  return { title: clean, base, level };
}

/** The newest title a level up (`Backend Engineer` → `Senior Backend Engineer`, `Lead …`). */
function stepUp(title: string): string[] {
  const p = parse(title);
  if (!p.base) return [];
  if (p.level <= 1) return [`Senior ${p.base}`, `Lead ${p.base}`];
  if (p.level === 2) return [`Staff ${p.base}`, `Lead ${p.base}`];
  if (p.level === 3) return [`Principal ${p.base}`];
  return [];
}

function unique(list: string[], max = MAX_SUGGESTIONS): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const item of list) {
    const key = item.toLowerCase();
    if (!item || seen.has(key)) continue;
    seen.add(key);
    out.push(item);
    if (out.length >= max) break;
  }
  return out;
}

/** Up to six titles for the direction (see the head of this file); empty with no signals. */
export function suggestRoles(signals: ResumeSignals, direction: Direction): string[] {
  const families = familiesOf(signals);
  const held = unique(signals.titles, 3);

  if (direction === "same") {
    const picks = [...held];
    for (let i = 0; i < 3; i++) for (const k of families) if (FAMILIES[k].same[i]) picks.push(FAMILIES[k].same[i]);
    return unique(picks);
  }

  if (direction === "step-up") {
    const picks = signals.titles[0] ? stepUp(signals.titles[0]) : [];
    for (let i = 0; i < 3; i++) for (const k of families) if (FAMILIES[k].up[i]) picks.push(FAMILIES[k].up[i]);
    const now = new Set(held.map((t) => t.toLowerCase()));
    return unique(picks.filter((t) => !now.has(t.toLowerCase())));
  }

  // Something different: the families next to the ones the résumé points to.
  const near: FamilyKey[] = [];
  for (const k of families) for (const n of FAMILIES[k].near) if (!families.includes(n) && !near.includes(n)) near.push(n);
  const picks: string[] = [];
  for (let i = 0; i < 2; i++) for (const k of near) if (FAMILIES[k].same[i]) picks.push(FAMILIES[k].same[i]);
  const own = new Set(families.flatMap((k) => FAMILIES[k].same.map((t) => t.toLowerCase())));
  return unique(picks.filter((t) => !own.has(t.toLowerCase())));
}
