# Performance (P2-24)

Spec section 4 sets hard budgets. This page records how each is measured and
the latest results. Reference dataset: 20,000 patients, 400,000 entries
(one long-term patient with 2,000), synthetic names and texts.

## How to measure

| What | Command |
| --- | --- |
| Unlock, search, open card, save, full-text (fails on breach; runs in CI) | `cargo bench -p openprax-app --bench budgets` |
| Store-level micro-benchmarks | `cargo bench -p openprax-store` |
| Cold start to unlock screen | `OPENPRAX_STARTUP_PROBE=1 target/release/openprax` |
| Idle memory on the reference dataset | `OPENPRAX_BUDGETS_DIR=/tmp/ref/praxis cargo bench -p openprax-app --bench budgets`, then a config with `"data_dir": "/tmp/ref/praxis"` and `OPENPRAX_CONFIG=… OPENPRAX_STARTUP_PROBE=1 OPENPRAX_PROBE_LOGIN=bench OPENPRAX_PROBE_PASSWORD=referenz-passwort-123 target/release/openprax` |
| Installer size | size of the release artefacts (compressed) |

The probes read memory from `/proc`, so they report memory on Linux only.

## Results

Framework 13 (Linux), release build, 2026-11-06. The reference laptop
(4 cores, 8 GB, 2022) is still to be measured.

| Metric | Budget | Measured |
| --- | --- | --- |
| Cold start to unlock screen | < 1.0 s | 60–70 ms to the first frame |
| Unlock (Argon2id 64 MiB × 3 + DB open) | < 1.5 s | 78 ms |
| Patient search, slowest keystroke | < 50 ms | 1.9 ms |
| Open a Karteikarte (latest 50 of 2,000) | < 100 ms | 0.2 ms |
| Save an entry | < 30 ms | 0.3 ms |
| Full-text search, slowest query | < 300 ms | 1.0 ms |
| Input latency | < 16 ms | not measured automatically; no perceptible lag in manual use |
| Idle memory (unlocked, list and card shown, after the check at start) | < 150 MB | 146 MB (2026-12-23); 170 MB for the 12 s of the check |
| Installer size | < 40 MB | binary 67 MB, 20 MB compressed (xz) |

While the check after the start or a backup runs in the background (P3-31,
P3-32), search stays at 0.9 ms and saving at 0.3 ms. On this dataset the check
takes 12 s and a backup 16 s (2026-12-23).

Not budgeted, tracked for regressions: Karteikarte PDF with 2,000 entries
170 ms; Art. 15 export of that record 240–300 ms; access log (newest 500)
1 ms; retention review list 0.7 ms.

## What made it fast

- Patient search: a denormalised token table with the sort key and the
  blocked flag, so the search reads no other table until the final page;
  64 MiB SQLCipher page cache (decryption dominates cold reads).
- Full-text search: FTS5 trigram index over folded text, scanned newest
  first with a limit instead of ranking every hit.
- PDF fonts: only the six font files the templates use are compiled in
  (−8 MB); Typst's memo cache is cleared after each document, which keeps
  idle memory down at the cost of rendering repeat documents from scratch.
