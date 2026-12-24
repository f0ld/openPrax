# Performance (P2-24)

Spec section 4 sets hard budgets. This page records how each is measured and
the latest results. Reference dataset: 20,000 patients, 400,000 entries
(one long-term patient with 2,000), 100,000 invoices over ten years (one
patient with 250), synthetic names and texts.

100,000 invoices are far more than a practice will write (2,000 a year would
take 50 years). What is fast here stays fast.

## How to measure

| What | Command |
| --- | --- |
| Unlock, search, open card, save, full-text, billing (fails on breach; runs in CI) | `cargo bench -p openprax-app --features demo --bench budgets` |
| The same with a PDF of its own for each invoice (4 GB, for the check and the backup) | with `OPENPRAX_BUDGETS_PDFS=100000`; `TMPDIR` and `OPENPRAX_BUDGETS_DIR` on a disk with 15 GB free |
| Calendar, with 20,000 appointments and 150,000 deleted ones (fails on breach; not in CI yet) | `cargo bench -p openprax-app --bench calendar` |
| Accounting, with 50,000 bookings and 40,000 receipts (fails on breach; not in CI yet) | `cargo bench -p openprax-app --bench accounting` |
| Store-level micro-benchmarks | `cargo bench -p openprax-store` |
| Cold start to unlock screen | `OPENPRAX_STARTUP_PROBE=1 target/release/openprax` |
| Idle memory on the reference dataset | `OPENPRAX_BUDGETS_DIR=/tmp/ref/praxis cargo bench -p openprax-app --features demo --bench budgets`, then a config in a folder of its own with `"data_dir": "/tmp/ref/praxis", "recovery_confirmed": true` (backups go beside the config) and `OPENPRAX_CONFIG=… OPENPRAX_STARTUP_PROBE=1 OPENPRAX_PROBE_LOGIN=bench OPENPRAX_PROBE_PASSWORD=referenz-passwort-123 target/release/openprax` |
| Installer size | size of the release artefacts (compressed) |

The probes read memory from `/proc`, so they report memory on Linux only.

## Results

Framework 13 (Linux), release build, 2026-12-24. The reference laptop
(4 cores, 8 GB, 2022) is still to be measured. GitHub's runners take about 2.3
times as long, so the budgets for billing leave room for that.

| Metric | Budget | Measured |
| --- | --- | --- |
| Cold start to unlock screen | < 1.0 s | 60–70 ms to the first frame |
| Unlock (Argon2id 64 MiB × 3 + DB open) | < 1.5 s | 80 ms |
| Patient search, slowest keystroke | < 50 ms | 2.0 ms |
| Open a Karteikarte (latest 50 of 2,000) | < 100 ms | 0.7 ms |
| Save an entry | < 30 ms | 0.8 ms |
| Full-text search, slowest query | < 300 ms | 1.8 ms |
| List of open invoices (1,400 of 100,000) | < 200 ms | 39 ms |
| List of all invoices of a year (10,000) | < 200 ms | 29 ms |
| List of services not billed yet | < 200 ms | 51 ms |
| Billing of a patient with 250 invoices | < 100 ms | 4 ms |
| Open an invoice | < 100 ms | 0.8 ms |
| Propose an invoice | < 100 ms | 0.3 ms |
| Issue an invoice, with its PDF | < 300 ms | 9 ms |
| Record a payment | < 30 ms | 0.6 ms |
| Match a bank statement with 500 payments | < 1.0 s | 281 ms |
| Export a year: lists, Buchungsstapel, audit data | < 1.0 s | 125–185 ms |
| Input latency | < 16 ms | not measured automatically; no perceptible lag in manual use |
| Idle memory (unlocked, list and card shown, after the check at start) | < 150 MB | 136 MB; 172 MB for a moment while unlocking (Argon2id) |
| Installer size | < 40 MB | binary 77 MB, 22 MB compressed (xz) |

While the check after the start or a backup runs in the background (P3-31,
P3-32), search stays at 1.0 ms and saving at 1.1 ms. On this dataset the check
takes 20 s. The first backup takes 92 s when each of the 100,000 invoices has a
PDF of its own, 27 s when they share 1,000.

Of the idle memory, 67 MB are graphics drivers and system libraries, 32 MB the
program file and 35 MB what openPrax allocates (6 MB of it the page cache of the
database, which can grow to 64 MB with use). After a first backup of 100,000 PDF
files, 180 MB stay in use until the program is closed: the list of files is large,
and the C library keeps what was freed.

Calendar (phase 5), on a dataset of its own: 3 practitioners, 2 rooms, 60
appointments a day kept for 12 months, 5,000 of them ahead, 20,000 patients; in
the audit log also ten years of deleted ones (225,000 versions):

| Metric | Budget | Measured |
| --- | --- | --- |
| Open a week with 300 appointments, incl. conflicts and places | < 100 ms | 0.9 ms (the first one 1.7 ms) |
| Open a month | < 100 ms | 0.6 ms |
| Book or move, incl. the conflict check; change the state | < 30 ms | 0.8 ms; 0.3 ms |
| Save a series of 52, incl. the check | < 200 ms | 15 ms |
| Conflicts while typing | < 50 ms | 0.3 ms |
| Next free time over six months | < 100 ms | 5 ms |
| Open a Karteikarte, now with appointments | < 100 ms | 0.8 ms (short record) |
| Daily deletion (60 appointments) | < 200 ms | 3 ms |

This is without drawing: there is no page yet. The check of the audit log, in
the background, takes 6 s on this dataset, where 450,000 events belong to
deleted appointments.

Accounting (phase 7), on a dataset of its own: 50,500 bookings, 5,000 of them in
the year that is read, 40,200 small receipt files, 500 assets:

| Metric | Budget | Measured |
| --- | --- | --- |
| Receipts not booked yet (200) | < 200 ms | 24 ms |
| Journal of a year (5,000 bookings) | < 200 ms | 35 ms |
| Save or undo a booking | < 30 ms | 0.3 ms |
| 500 assets with their depreciation | < 200 ms | 14 ms |
| Add a receipt of 5 MB | < 300 ms | 14 ms |
| Read an e-invoice (small) | < 200 ms | below 0.1 ms |
| Read a statement with 500 credits and 500 debits, with proposals | < 1.0 s | 26 ms |

There is no page yet, so this is without drawing, and matching the 500 credits
with invoices is not in the last figure (300 ms, see above). The budgets above
hold with the new checks of the database: recording a payment takes 0.2 ms.

Not budgeted, tracked for regressions: Karteikarte PDF with 2,000 entries and
250 invoices 350 ms; Art. 15 export of that record 480 ms; audit data of ten
years with 100,000 invoices 4.1 s; access log (newest 500) 1.2 ms; retention
review list 1.5 ms.

## What made it fast

- Patient search: a denormalised token table with the sort key and the
  blocked flag, so the search reads no other table until the final page;
  64 MiB SQLCipher page cache (decryption dominates cold reads).
- Billing (P4-21, schema v13): a row of `invoice` holds everything that was
  printed and is slow to read. The lists first pick their rows from narrow
  indexes and read only those (open invoices 450 → 39 ms, not billed yet 590 →
  51 ms). Issuing an invoice no longer reads all earlier ones: filling
  this dataset took 33 s instead of more than 8 minutes.
- Check a new index against *all* queries: one of these made SQLite sort all
  invoices to find the last one (0.3 → 306 ms).
- Full-text search: FTS5 trigram index over folded text, scanned newest
  first with a limit instead of ranking every hit.
- Background jobs have a page cache of 2 MB instead of 16 MB (P4-25). The C
  library often did not give that memory back after the check, so idle memory
  was 134 or 150 MB by chance. The check takes as long as before.
- PDF fonts: only the six font files the templates use are compiled in
  (−8 MB); Typst's memo cache is cleared after each document, which keeps
  idle memory down at the cost of rendering repeat documents from scratch.
