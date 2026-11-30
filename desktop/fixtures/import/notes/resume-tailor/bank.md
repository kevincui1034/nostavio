---
type: bank
updated: 2026-11-01
---

# Bank

Proven bullets, cover-letter proof points and skills lines, as data. The tailoring step reads
the block below; keep it valid JSON. Bullets are LaTeX, exactly as they shipped; each names
the `projects/` note it comes from and the draft it shipped on.

```json
{
  "themes": [
    {
      "id": "reliability",
      "triggers": ["on-call", "latency", "uptime", "incident"],
      "anchor": "Lead with the dispatch latency cut.",
      "projects": ["harborline", "tidewatch"]
    },
    {
      "id": "data",
      "triggers": ["pipeline", "kafka", "etl", "analytics"],
      "anchor": "Lead with the Kafka feed.",
      "projects": ["harborline", "kestrel", "puffin-intern"]
    }
  ],
  "bullets": [
    {
      "id": "hb-01",
      "project": "harborline",
      "themes": ["reliability"],
      "tex": "Cut p99 \\textbf{dispatch latency} from 900~ms to 210~ms by moving route scoring into a Rust worker",
      "source": "WrenHalloway_Quayside_2026-03-02",
      "template": "one-page"
    },
    {
      "id": "hb-02",
      "project": "harborline",
      "themes": ["data"],
      "tex": "Replaced nightly CSV drops with a Kafka feed --- carriers see load changes in under a minute, and billing \\& tracking read the same stream",
      "source": "WrenHalloway_Quayside_2026-03-02"
    },
    {
      "id": "ks-01",
      "project": "kestrel",
      "themes": ["data"],
      "tex": "Wrote the internal ``query cookbook'' used by 30 analysts, cutting support tickets by 40\\%",
      "source": "WrenHalloway_Brindle_2026-03-14",
      "note": "40% is the 2020 help-desk count"
    },
    {
      "id": "tw-01",
      "project": "tidewatch",
      "themes": ["reliability"],
      "tex": "Built Tidewatch, tide alerts for 300 small-harbour users on one \\$6 VM; alerts arrive within 30~s of a gauge reading",
      "source": "WrenHalloway_Brindle_2026-03-14"
    },
    {
      "id": "ll-01",
      "project": "ledgerlite",
      "themes": [],
      "tex": "Shipped rule-based bill splitting (rules such as \\texttt{rent\\_split}) for 40 households; closed issue \\#12 in a day",
      "source": "WrenHalloway_Tern_2026-02-02"
    },
    {
      "id": "pu-01",
      "project": "puffin-intern",
      "themes": ["data"],
      "tex": "Cleaned 12 years of sonar survey logs (2006--2018) into one \\textbf{PostgreSQL} table",
      "source": "WrenHalloway_Tern_2026-02-02"
    },
    {
      "id": "qn-01",
      "project": "quaynote-ios",
      "themes": [],
      "tex": "Shipped QuayNote iOS to 2,000 harbour users through TestFlight",
      "source": "WrenHalloway_Fenwick_2026-01-09"
    },
    {
      "id": "vt-01",
      "project": "volunteer-tutoring",
      "themes": [],
      "tex": "Tutored first-year students in data structures, two evenings a week",
      "source": "WrenHalloway_Fenwick_2026-01-09"
    }
  ],
  "cover": [
    {
      "id": "cv-01",
      "themes": ["reliability"],
      "skeleton": "I have run on-call for a freight dispatch system and cut its pages by half --- the fix was boring, and it held.",
      "source": "WrenHalloway_Quayside_2026-03-02"
    },
    {
      "id": "cv-02",
      "themes": ["data"],
      "skeleton": "I write things down: runbooks, \\textbf{decision records}, onboarding notes.",
      "source": "WrenHalloway_Brindle_2026-03-14"
    }
  ],
  "skills": {
    "reliability": {
      "Languages": ["Rust", "Python", "SQL"],
      "Frameworks/Libraries": ["Axum", "Tokio"],
      "Database": ["PostgreSQL", "Redis"],
      "Tools/Platforms": ["Docker", "Terraform", "GitHub Actions"]
    },
    "data": {
      "Languages": ["Python", "SQL", "TypeScript"],
      "Frameworks/Libraries": ["FastAPI", "React"],
      "Database": ["PostgreSQL", "Kafka"],
      "AI/LLM": ["pgvector", "Retrieval \\& ranking"],
      "Systems/Tools": ["Linux", "Grafana"]
    }
  }
}
```
