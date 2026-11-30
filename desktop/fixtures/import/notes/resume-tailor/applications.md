---
type: applications
updated: 2026-11-12
---

# Applications

Every application, newest first. The tracker step reads the block below; `applications.csv`
is its export for the spreadsheet (fewer rows: the CSV is rebuilt only when sent rows change).

```json
[
  {
    "id": "app-008",
    "date": "2026-11-12",
    "company": "Lumen Foundry",
    "role": "Early Career AI Engineer",
    "type": "direct",
    "target": "targets/lumen-foundry.md",
    "draft": "drafts/WrenHalloway_LumenFoundry_2026-11-12.tex",
    "coverLetter": "drafts/WrenHalloway_LumenFoundry_2026-11-12_cl.tex",
    "coverage": 0.86,
    "status": "drafted",
    "statusUpdated": "2026-11-12",
    "notes": "Waiting on a referral before sending."
  },
  {
    "id": "app-007",
    "date": "2026-11-03",
    "company": "Saltmarsh Robotics",
    "role": "Backend Engineer, Fleet",
    "type": "portal",
    "target": "targets/saltmarsh-fleet.md",
    "draft": "drafts/WrenHalloway_Saltmarsh_2026-11-03.tex",
    "coverLetter": "",
    "coverage": 0.74,
    "status": "drafted",
    "statusUpdated": "2026-11-03",
    "notes": ""
  },
  {
    "id": "app-006",
    "date": "2026-03-18",
    "company": "Quayside Bank",
    "role": "Senior Backend Engineer",
    "type": "referral",
    "target": "targets/quayside-backend.md",
    "draft": "drafts/WrenHalloway_Quayside_2026-03-02.tex",
    "coverLetter": "drafts/WrenHalloway_Quayside_2026-03-02_cl.tex",
    "coverage": 0.91,
    "status": "interviewing",
    "statusUpdated": "2026-03-25",
    "notes": "Second round booked."
  },
  {
    "id": "app-005",
    "date": "2026-03-14",
    "company": "Brindle Labs",
    "role": "Platform Engineer",
    "type": "referral",
    "target": "https://jobs.example/brindle/123",
    "draft": "drafts/WrenHalloway_Brindle_2026-03-14.tex",
    "coverLetter": "drafts/WrenHalloway_Brindle_2026-03-14_cl.tex",
    "coverage": 0.88,
    "status": "rejected",
    "statusUpdated": "2026-04-02",
    "notes": "Referred by a friend"
  },
  {
    "id": "app-004",
    "date": "2026-02-02",
    "company": "Tern Health",
    "role": "Staff Engineer",
    "type": "portal",
    "target": "targets/tern-staff.md",
    "draft": "drafts/WrenHalloway_Tern_2026-02-02.tex",
    "coverLetter": "",
    "coverage": 0.69,
    "status": "ghosted",
    "statusUpdated": "2026-03-02",
    "notes": ""
  },
  {
    "id": "app-003",
    "date": "2026-01-09",
    "company": "Fenwick Digital",
    "role": "Site Reliability Engineer",
    "type": "portal",
    "target": "targets/fenwick-sre.md",
    "draft": "drafts/WrenHalloway_Fenwick_2026-01-09.tex",
    "coverLetter": "drafts/WrenHalloway_Fenwick_2026-01-09_cl.tex",
    "coverage": 0.8,
    "status": "applied",
    "statusUpdated": "2026-01-09",
    "notes": ""
  },
  {
    "id": "app-002",
    "date": "2025-12-01",
    "company": "Gannet Systems",
    "role": "Software Engineer",
    "type": "direct",
    "target": "targets/gannet-swe.md",
    "draft": "drafts/WrenHalloway_Gannet_2025-12-01.tex",
    "coverLetter": "",
    "coverage": 0.83,
    "status": "offer",
    "statusUpdated": "2025-12-20",
    "notes": "Declined: the team moved to Toronto."
  }
]
```

Statuses: `drafted` (not sent yet), `applied`, `interviewing`, `offer`, `rejected`, `ghosted`.
