# ADR 0001 — Decisions live in knowledge.md

**Status:** accepted · 2026-11-30

## Context

This project makes a lot of load-bearing decisions early (language, renderer split,
packaging, what Windows cannot do) and will run across many sessions and probably many
machines. Re-deriving them is expensive and produces drift.

## Decision

`knowledge.md` §12 is the decision log and the single source of truth. New decisions are
appended there with a date and a reason. This `docs/adr/` directory is for decisions that
need more than a table row — a full ADR links back to its row.

## Consequences

- Any session starts by reading `knowledge.md`, then `plan.md`.
- A reversed decision is struck through in the log, not deleted, so the reasoning
  survives (see row 14: Windows 10 support, added and dropped the same day).
