---
status: shipped
created: 2026-02-03
role: Solo developer
period: 2023-04-15 – 2024-01-20
skills: [Rust, alerting]
tech: [Rust 1.75, Axum 0.7, PostgreSQL 15 (TimescaleDB extension), Fly.io, Expo (React Native, push)]
domains: [maritime, weather]
repo: https://github.com/wrenhalloway/tidewatch
live: https://tidewatch.example
---

# tidewatch

Tide alerts for small harbours, pushed to phones when the water passes a mark the user sets.

## Context

Gauge readings are public but nobody watches them at 3 a.m.

## What I built

A Rust service that polls the gauges, a small Postgres store, and an Expo app for the alerts.

## Accomplishments

- Runs on one small VM for 300 users.
- Alerts arrive within 30 seconds of a gauge reading.

### Resume bullets (shipped on `WrenHalloway_Brindle_2026-03-14`, 2026-03-14; harvested to [[bank]] the same day)

- Built Tidewatch, tide alerts for 300 small-harbour users on one $6 VM; alerts arrive within 30 s of a gauge reading

## Notes

- Started after a mooring line snapped at Eastern Passage.

## Stack

Rust and Axum on Fly.io, Postgres with TimescaleDB, Expo for the phone app.

## Open questions

1. Is the user count from the app store or from the database?

## Evidence

Links: github.com/wrenhalloway/tidewatch
