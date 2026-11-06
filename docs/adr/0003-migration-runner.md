# ADR-003: Own migration runner

- Status: Accepted
- Date: 2026-11-04

## Context

Spec 5.2 names `rusqlite_migration` (alternative `refinery`). We need forward-only,
embedded migrations plus a hook that takes an encrypted backup *before* an existing
database is migrated (spec 9.5), and `migrate --dry-run`.

## Decision

Use a ~40-line runner in `openprax-store::migrate`, built on SQLite's `user_version`
like `rusqlite_migration`. Migrations are embedded SQL files (`migrations/vNNN_*.sql`),
each applied in its own transaction. A pre-upgrade hook receives the open
connection and writes a keyed backup with the online backup API.

## Consequences

No version coupling between `rusqlite` and a migration crate. If rollback or
programmatic migrations become necessary, revisit.
