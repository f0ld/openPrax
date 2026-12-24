# Contributing to openPrax

Thank you for helping. Code, issues and docs are in English; UI text is German.

## Ground rules

- **Clean room.** Never copy code, screenshots, texts, product databases or trademarks
  from other practice software (e.g. SoliPrax). Importing a user's own data is fine.
- **No patient data.** Never put real patient data in issues, logs, test fixtures or
  screenshots. Use synthetic data: `cargo xtask fake-data` writes the reference dataset
  (20,000 patients, 400,000 entries, seed 42) to `dev-data/`.
- **No decision support.** Features that compute or suggest diagnoses, doses,
  interactions or therapies are out of scope (REQ-MDR-2). Propose an ADR first.
- **No `unsafe`** in openPrax crates (`unsafe_code = "forbid"`). The only
  exception is the OS sleep hook in `openprax-ui/src/power.rs` (ADR-005).

## Workflow

1. Pick a ticket from section 11 of the spec, or open an issue.
2. Keep pull requests small (2–8 hours of work) and include tests.
3. Compliance tests are named after their requirement, e.g. `req_doc_2_original_preserved`.
4. Before pushing: `cargo fmt --all`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`.
5. Add user-visible changes to `CHANGELOG.md` (German, written for practitioners).

Importers have `cargo-fuzz` targets in `fuzz/`. Run one with
`cd fuzz && cargo +nightly fuzz run csv corpus/csv seeds/csv`, or all with
`fuzz/run-all.sh 60`. The Fuzz workflow runs them side by side, for 1 h weekly
and for 5 minutes on pull requests that touch an importer. A new importer gets
a target in `fuzz/Cargo.toml` and a line under `paths` in the workflow.

## Architecture

The UI depends on `openprax-app`, which depends on domain and storage; the domain
depends on nothing. Business rules live in testable crates, never in the UI.
Significant decisions are recorded in `docs/adr/`.

By contributing you agree that your contribution is licensed under GPL-3.0-or-later.
