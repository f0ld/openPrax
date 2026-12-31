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
| Calendar, with 20,000 appointments and 150,000 deleted ones, incl. series, blocked times, missed ones and people without a record (fails on breach; not in CI yet) | `cargo bench -p openprax-app --bench calendar` |
| The same calendar as data for others (invented names, seed 42): patients, entries and `appointments.jsonl` | `cargo xtask fake-data --out dev-data` |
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
| Idle memory with the week view open (100 appointments of one practitioner; calendar dataset below) | < 150 MB | **147–148 MB, little room left** (2026-12-27, P5-24) |
| Installer size | < 40 MB | binary 83 MB, 24 MB compressed (xz), 2026-12-27 |

While the check after the start or a backup runs in the background (P3-31,
P3-32), search stays at 1.0 ms and saving at 1.1 ms. On this dataset the check
takes 20 s. The first backup takes 92 s when each of the 100,000 invoices has a
PDF of its own, 27 s when they share 1,000.

Of the idle memory (136 MB, 2026-12-24), 67 MB are graphics drivers and system libraries, 32 MB the
program file and 35 MB what openPrax allocates (6 MB of it the page cache of the
database, which can grow to 64 MB with use). After a first backup of 100,000 PDF
files, 180 MB stay in use until the program is closed: the list of files is large,
and the C library keeps what was freed.

Calendar (phase 5), on a dataset of its own (`benches/calendar.rs`): 3
practitioners, 2 rooms, 20 appointments per practitioner and day (60 a day),
250 working days kept (12 months) and 84 ahead, so 5,040 upcoming; 20,000
patients; in the audit log also ten years of deleted ones (225,000 versions).
The mix is not uniform: one in 40 is a blocked time, one in 12 is for somebody
without a record, half of the past ones are done and three in ten of the
others missed or cancelled (patient and practice), the rest planned (so more
than 10,000 earlier ones are unfinished). 40 series of 26 weekly dates come on
top, after the working hours. `cargo xtask fake-data` writes the same kind of
calendar as `appointments.jsonl` (seed 42: 21,080 lines, with invented names
from the lists of the other data).

Measured with `cargo bench -p openprax-app --bench calendar` on the release
build, Framework 13 (Linux), 2026-12-27. Each figure is the median of 9 runs
(5 for the series and the lists, 1 for the first week and the check of the
log), through the session, without drawing. Setup takes 52 s.

| Metric | Budget | Measured |
| --- | --- | --- |
| Open the first week with 300 appointments, incl. conflicts and places | < 100 ms | 2.2 ms |
| Open a week | < 100 ms | 0.9 ms |
| Open a day (60 appointments) | < 100 ms | 0.2 ms |
| Open a month | < 100 ms | 0.7 ms |
| Conflicts while typing | < 50 ms | 0.3 ms |
| Book, incl. the conflict check | < 30 ms | 0.7 ms |
| Move, incl. the conflict check | < 30 ms | 0.5 ms |
| Change the state | < 30 ms | 0.2 ms |
| Preview of a series of 52 (the check of 52 dates) | – | 4.1 ms |
| Save a series of 52, incl. the check, one transaction | < 200 ms | 13.6 ms |
| Next free time, ten hours free nowhere (all days of 3.5 months looked at) | < 100 ms | 3.6 ms |
| Next free time over six months | < 100 ms | 4.0 ms |
| Open a Karteikarte, now with „Termine“ | < 100 ms | 0.7 ms (short record) |
| List of open ends (10,493 of them), REQ-CAL-12 | < 200 ms | 33.9 ms |
| List of missed or late cancelled appointments (4,008) | < 200 ms | 28.0 ms |
| Day list as PDF (60 appointments) | < 300 ms | 10.2 ms |
| Daily deletion (60 appointments) | < 200 ms | 3.5 ms |

The spec has no budget for the two lists; the 200 ms of the lists of billing
apply. The list of missed appointments is the slowest of the calendar: its
query has no index to use for the state, so it reads the versions in the order
of the days (`SCAN v USING INDEX appointment_day`). „Booked at“ comes from one
second query over the versions of exactly these appointments (by primary key),
not from one history per row: it took 117 ms with 4,008 reads before and 28.0
ms with two queries (2026-12-27, same dataset). It grows with the number of
appointments kept. A narrower index would need a schema change (v15 is final).

The check of the whole audit log, in the background, takes 5.1 s on this
dataset, where 450,000 events belong to deleted appointments.

Idle memory on this dataset, release build, five runs: 143–144 MB with list and
card shown, 147–148 MB with the week of today; at most 170 MB for a moment while
unlocking. Before the changes of P5-24 it was 151–155 and 156–159 MB. The week
view itself needs 4 MB; the rest came with the growth of the program and with
what is read after unlocking. To repeat it (the dates of the dataset are fixed,
so „today“ has to be before October 2027):

```sh
OPENPRAX_BUDGETS_DIR=/tmp/kalender cargo bench -p openprax-app --bench calendar
echo '{"data_dir": "/tmp/kalender", "recovery_confirmed": true}' > /tmp/probe.json
OPENPRAX_CONFIG=/tmp/probe.json OPENPRAX_STARTUP_PROBE=1 OPENPRAX_PROBE_CALENDAR=1 \
  OPENPRAX_PROBE_LOGIN=bench OPENPRAX_PROBE_PASSWORD=referenz-passwort-123 \
  target/release/openprax
```

Not measured here: drawing the page.

Accounting (phase 7), on a dataset of its own: 50,500 bookings, 5,500 of them in
the year that is read, 40,200 small receipt files, 500 assets:

| Metric | Budget | Measured |
| --- | --- | --- |
| Receipts not booked yet (200) | < 200 ms | 24 ms |
| Journal of a year (5,500 bookings) | < 200 ms | 33 ms |
| Save or undo a booking | < 30 ms | 0.3 ms |
| 500 assets with their depreciation | < 200 ms | 12 ms |
| Figures of a year for the Anlage EÜR (5,500 bookings, 500 assets) | < 500 ms | 67 ms |
| The same with 10,000 payments of invoices | < 1.0 s | 112 ms |
| Page „Auswertung“, a year and the one before, 100,000 invoices | < 1.0 s | 751 ms |
| The same as PDF | < 2.0 s | 771 ms |
| Files for DATEV of a year, with expenses | < 1.0 s | 361 ms |
| Audit data of a year, with the accounting | < 1.0 s | 540 ms |
| The same with the files of 5,000 small receipts | < 5.0 s | 745 ms |
| Year sheet with the register of 500 assets as PDF | < 2.0 s | 235 ms |
| Close a year with journal and PDF | < 2.0 s | 247 ms |
| Add a receipt of 5 MB | < 300 ms | 14 ms |
| Read an e-invoice (small) | < 200 ms | below 0.1 ms |
| Read a statement with 500 credits and 500 debits, with proposals | < 1.0 s | 26 ms |

This is without drawing the pages, and matching the 500 credits with invoices is
not in the last figure (300 ms, see above). The page „Auswertung“ is computed in
the background. The machines of the CI are up to 1.8 times slower than this
laptop, so its limit there is 1.8 s. The budgets above hold with the new checks
of the database: recording a payment takes 0.2 ms.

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
- Idle memory with the calendar (P5-24), 10 MB less: the code of the pages is
  compiled for size (`openprax-ui` with `opt-level = "s"`, 12 MB less on disk;
  the time to the first frame stays the same), the log keeps room for 4,096
  waiting lines instead of 128,000, and the start page counts the open ends of
  earlier days without loading them.
- PDF fonts: only the six font files the templates use are compiled in
  (−8 MB); Typst's memo cache is cleared after each document, which keeps
  idle memory down at the cost of rendering repeat documents from scratch.
- Page „Auswertung“: invoices and payments of a year are loaded once for all
  figures, the open invoices once for both years (1,126 → 751 ms).
