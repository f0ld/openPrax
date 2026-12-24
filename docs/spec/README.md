# Detailed specifications of later phases

The main specification has a summary and the backlog up to Phase 4. These files
hold requirements, law, data model, screens, budgets, threats, decisions and
tickets of the phases after it.

| Phase | File |
| --- | --- |
| 5 Calendar | [phase-5-calendar.md](phase-5-calendar.md) |
| 6 Prescriptions and products | [phase-6-prescriptions.md](phase-6-prescriptions.md) |
| 7 Accounting and statistics | [phase-7-accounting.md](phase-7-accounting.md) |

Legal statements in them name their source and how certain they are. They were
written for the maintainer and are no legal or tax advice; what a lawyer, tax
adviser or data-protection officer has to confirm is marked.

## Reserved numbers

Phases 5 and 6 are built at the same time. So that they do not hand out the same
number twice:

| | Phase 5 | Phase 6 | Phase 7 |
| --- | --- | --- | --- |
| Schema version | v15 | v16 | v17 |
| ADR | 012 | 013 | 014 |
| `assumptions.md` | A-28 to A-39 | A-40 to A-49 | A-50 to A-59 |
| `legal-review.md` | L-26 to L-30 | L-31 to L-35 | L-36 to L-42 |
| `threat-model.md` | T40 to T49 | T50 to T62 | T63 to T74 |

The schema version is the position in `MIGRATIONS`. If a later phase is ready
first, the numbers are swapped before the merge; no number is left out, and no
release contains a migration that is renumbered afterwards. Everything else
takes the next number behind these ranges, for example A-60 and later.
