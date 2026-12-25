# ADR-007: Reading Access databases of other programs

- Status: Accepted
- Date: 2026-12-23

## Context

SoliPrax keeps its data in a Microsoft Access database (reported by the
maintainer, not yet verified). Practices want to bring their records along
(P3-20, P3-21). The reader has to work on Linux, Windows and macOS without
Access, treat the file as untrusted input, and stay on the right side of legal
review L-20: read data, never the other program's code.

| Option | For | Against |
| --- | --- | --- |
| `jetdb` (Rust, MIT/Apache-2.0) | Pure Rust without `unsafe`; `.mdb` from Access 97 and `.accdb`; encrypted `.accdb` | Young (first release February 2026), one maintainer |
| mdbtools (C, GPL/LGPL) | Mature | C parser on untrusted files; hard to ship on Windows |
| ODBC with Microsoft's Access driver | Complete | Windows only, separate installation |
| Ask practices for CSV exports | No parser | Unknown whether SoliPrax can export records at all |

## Decision

Use `jetdb`, only through `openprax_app::access_db`, which

- opens files read-only and reads tables, indexes and relationships, but no
  forms, reports, macros, queries or modules;
- checks the password of old `.mdb` files itself, because `jetdb` ignores it
  (their data is not encrypted). Passwords are asked for, never worked out;
- catches panics and reports rows it cannot decode instead of dropping them;
- can write a **structure report** that contains no field contents, so that an
  unknown database can be described without passing on patient data.

## Consequences

- Tests use files written by Jackcess, an independent implementation, so an
  error in our reader cannot hide behind the same error in our writer. The
  Access 97 format is not covered: Jackcess cannot write it.
- `access` is a fuzz target; a run over 20,000 damaged files found no panic.
- 21 new crates (some in older versions next to ours), mostly the ciphers for encrypted `.accdb` files. If `jetdb` is
  abandoned, reading unencrypted tables is small enough to take over.

## Addendum (December 2026): Excel files

SoliPrax exports its patients as `.xls`, so the import reads Excel files as
well. `calamine` (MIT, pure Rust) does it for `.xls` and `.xlsx`. The same rules
apply as for `jetdb`: values only, no macros or formulas; a panic becomes an
error; a test damages the files in hundreds of ways. The alternative was a
reader of our own for the few records of BIFF8 that occur. It would have been
small, but only good for this one export.
