# ADR-008: Background check and automatic backups

- Status: Accepted
- Date: 2026-12-23
- Tickets: P3-31, P3-32

## Context

The spec asks for a check of the database and the audit chain at every start
(section 4) and for automatic backups (9.2). With 400,000 entries the check
takes 12 s and a backup 16 s, too long to make anyone wait. Only one session
holds the database, and locking has to wipe the key.

## Decision

- Both run on another thread with their own **read-only connection**, in one
  read transaction. The practice goes on writing; the job sees the state at its
  start. One job runs at a time.
- A job holds a copy of the master key. **Locking cancels it**, also before the
  computer sleeps. SQLite asks every 10,000 steps whether to stop, copying asks
  at every block. A cancelled backup leaves no file.
- **Check:** after the first unlock of each program start, then once a day. A backup
  that passed its verification counts as the day's check, because the same
  checks run on the copy. `cipher_integrity_check` is left out, since it reads
  the file past the transaction and could meet a page being written; SQLCipher
  authenticates every page that `integrity_check` reads.
- **Backups:** daily from a set hour (default 12) and when the window closes,
  only if anything changed since the newest backup in the target. The decision
  reads that backup's chain head, so a second USB drive gets its own backup.
- Automatic backups run **for every role** and are logged without a user. The
  practice must not go without one because only the reception is signed in, and
  the file is of no use without a password.
- Once there has been a backup, a **missing target is an error**, never
  created: an unmounted drive must not turn into a folder on the local disk.
- **No automatic backup after a check with findings.** After a backup that
  fails its verification, the next try is on the next day, so that faulty files
  do not pile up. Old backups are only rotated out after a good one.
- A failed backup no longer counts as the last one.

## Consequences

- Closing takes as long as the backup. The user can go back or close without.
- Closing a locked practice makes no backup: there is no key. The daily one
  catches up after the next unlock.
- Shutting the computer down may end openPrax without a backup.
- The chain check keeps only what it needs in memory. Before, it kept the key
  of every row, and idle memory rose from 125 to over 190 MB.
