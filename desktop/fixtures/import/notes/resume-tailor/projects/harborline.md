---
status: active
created: 2026-01-10
role: Software Engineer II
period: Jun 2021 – Present
skills: [distributed systems, on-call, data pipelines]
tech: [Rust 1.82, Kafka 3.7, PostgreSQL 16, Kubernetes (EKS, two clusters), Axum]
domains: [logistics, freight]
repo: none (internal). Described by user 2026-01-10 from memory and the team wiki.
---

# harborline

Regional freight dispatch: matching loads to carriers across the Maritimes.

## Context

Harborline runs dispatch for about 200 carriers. The old matcher was a nightly batch job from
2012, and it was the bottleneck every winter.

## What I built

I rewrote route scoring as a Rust worker beside the old service, then moved the carrier feed
off CSV drops onto Kafka. I also own the on-call rotation's runbooks.

## Accomplishments

- **Security hardening.** Rotated every carrier API key into the vault and added scoped tokens per carrier.
- Moved carrier billing onto the dispatch feed (verify)
- The rewrite took three quarters. We started with shadow traffic for six weeks, comparing old
  and new scores per load and paging me on every mismatch above 5%, which was noisy at first
  because the old scorer rounded distances to the nearest kilometre and the new one did not,
  so the first fortnight was mostly an argument about rounding with the product lead. Then we
  flipped carriers over region by region, Cape Breton last, because its gravel roads broke the
  distance model twice.
  - shadow traffic: six weeks
  - regions: five, Cape Breton last
- Cut p99 dispatch latency from 900 ms to 210 ms by moving route scoring into a Rust worker

### Resume bullets (shipped on `WrenHalloway_Quayside_2026-03-02`, 2026-03-02; harvested to [[bank]] the same day)

- Cut p99 **dispatch latency** from 900 ms to 210 ms by moving route scoring into a Rust worker
- Ran the on-call rotation for 18 months and halved the pages per week with runbooks and alert budgets

## On-call

- Wrote 14 runbooks; the median page now closes in 11 minutes.
- Paging policy: wake someone only for carrier-facing failures.

## Stack

Rust, Kafka, PostgreSQL, Kubernetes. Grafana for the dashboards.

## Open questions (ask before using)

1. Can the carrier count be said publicly?
2. Was the 40% figure for the winter peak or the whole year?

## Evidence

Metrics: p99 from the Grafana board, 2025-02-14 export.
Links: none public.

The latency numbers come from the board, not from memory.
