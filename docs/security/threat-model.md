# Threat model v2 (draft)

STRIDE analysis of the single-workstation setup (Phases 1–3). First version
P0-08; reviewed for the Phase 3 changes (installers, update search, importers,
background jobs) on 2026-12-23 (P3-25). Review each phase.

## Assets

1. Patient health data (Art. 9 DSGVO; professional confidentiality, see L-04 in `docs/legal-review.md`): master data, entries, attachments.
2. Financial records (GoBD): invoices, payments (Phase 4+).
3. Integrity of the treatment history (§ 630f BGB).
4. The master key, user passwords, the recovery key.

## Data flow

```
 user ──keyboard──▶ openprax-ui ──▶ openprax-app (permissions, session)
                                        │
                                        ▼
                                  openprax-store ──▶ praxis.opdb (SQLCipher)
                                        │        ──▶ keyslots.json (wrapped MK)
                                        │        ──▶ attachments/ (sealed blobs)
                                        ▼
                                  backups/ ──▶ USB / network share (encrypted)
```

Trust boundary 1: the OS user account (data dir is mode 0700; on Windows it lies
in the local part of the user profile. A folder chosen elsewhere inherits the
rights of its parent, and only the encryption protects it).
Trust boundary 2: the master key (everything at rest is encrypted under it).
Trust boundary 3: the machine (backups and exports leave it).

## Threats and mitigations

| # | STRIDE | Threat | Mitigation | Status |
| --- | --- | --- | --- | --- |
| T1 | I | Stolen laptop or disk | SQLCipher AES-256, sealed attachments, encrypted backups (REQ-DS-1) | Done |
| T2 | I | Password guessing on a stolen copy | Argon2id 64 MiB × 3 per guess; minimum length 10 | Done |
| T3 | S | Colleague uses an unlocked screen | Auto-lock after idle (default 5 min, any keyboard/pointer input counts); locks before the OS sleeps (logind delay inhibitor, Windows suspend callback, macOS sleep notification, ADR-005) and, as a fallback, right after waking (wall-clock check); Ctrl+L; closing the window drops the key | Done; Windows/macOS hooks still need a manual test on real machines |
| T4 | E | Reception reads clinical entries | Role checks in `openprax-app`, not in UI | Done |
| T5 | T | Editing history behind the app's back (with the key) | Append-only triggers, hash chain, row snapshots; verified after every start, on every backup and by `openprax-cli verify` | Done |
| T6 | T | Rewriting the whole chain with the key | Chain head in every backup and on every Karteikarte PDF; heads of older backups are compared with the chain at each backup, and backups that do not match are kept (ADR-006) | Done, as far as the backups and printouts are kept out of the attacker's reach |
| T7 | T | Bit rot or tampering of the file without the key | SQLCipher page HMAC; `cipher_integrity_check` | Done |
| T8 | R | User denies having opened a record | Access log, append-only and audited: opening a card, history, attachments (open/export), searches; viewer for the Inhaber, whose viewing is logged too | Done |
| T9 | D | Deleted or corrupted key slot file | Recovery key; backups include `keyslots.json`; verified backups and restore tests | Done |
| T10 | D | Two instances writing at once | Exclusive lock file | Done |
| T11 | I | Patient data in logs or crash reports | No PII in `tracing` fields; logs stay in the 0700 data dir; test runs all P1 workflows at TRACE and checks for names, logins, passwords, recovery key | Done |
| T12 | I | Data leaving by email or network | No network calls except the opt-in search for new versions, which sends nothing about the practice (one place in the code: `updates_ui.rs`); encrypted PDFs only after confirmation (REQ-SEC-1/2) | By design; email in Phase 4 |
| T13 | I | Key material in swap or core dumps | Keys are zeroized on drop; background jobs hold a second copy, which locking cancels (ADR-008); no mlock yet | Open |
| T14 | T | A dependency or build tool is replaced by a harmful one | `Cargo.lock`, `cargo deny`, `cargo audit`, pinned toolchain; build actions pinned to commits; downloaded build tools checked by hash; updates wait seven days (Renovate); a second build on a fresh machine must be identical (Linux); bill of materials per release (ADR-009) | Done in the workflow; Renovate not installed yet; Windows and macOS builds are not compared |
| T15 | S | Forged update notice or installer | Signed notice (SLH-DSA, minisign format) with the hash of every package, checked before anything is shown; nothing is downloaded or installed by itself (ADR-010) | Built; inactive until the release key exists (P3-16). Until then nobody can tell a forged download from a real one, except by comparing builds |
| T16 | T | Swapped or altered attachment files | SHA-256 bound as AEAD associated data; hash checked on read | Done |
| T17 | I | Attachment file names reveal content | Names are keyed hashes (ADR-004) | Done |
| T18 | I | Blocked record read by staff (Art. 18 DSGVO) | Hidden from lists and searches; readable only by the Inhaber after giving a reason, which goes to the access log; no changes while blocked | Done |
| T19 | I | Deleted record survives somewhere (REQ-DS-4) | Purge removes every content row, its full-text index rows (FTS5 secure-delete) and unshared attachment files; `secure_delete` zeroes freed pages; WAL is checkpointed; backup `blobs/` is pruned once no backup lists a file. Residue: existing backups until rotated out (≤ about 12 months); free-text reasons in the access log | Done; residue documented |
| T20 | I | Exported PDFs leave the encryption | Export only after a confirmation that names the consequence; logged; file name has the patient number, not the name; never overwrites | Done |
| T21 | I | Printable recovery sheet left on disk | Written to a private temp file (0600), deleted when the key is confirmed, on lock and on exit | Done; a viewer that still holds the file open (Windows) can keep it |
| T22 | T | Template injection through record text | Typst gets the data as JSON, never as source; the Typst world serves no files but that JSON; no packages, no system fonts | Done |
| T23 | T/D | Crafted or damaged Access file in the import | Reader in safe Rust, panics caught, opened read-only; only tables are read; fuzz target (ADR-007); every row is checked before anything is saved | Done for master data |
| T24 | T/E | A planted DLL next to the program, or a changed program file | The MSI installs into "Program Files", which only administrators can write; the C runtime is linked in | Done for the MSI and the .deb; the ZIP archive runs from any folder and has no such protection |
| T25 | D/T | The uninstaller or an update damages practice data | Installers contain program files only; the data folder is chosen in the setup and unknown to them; migrations make a backup first (ADR-003) | Done; tried by installing and uninstalling in the Release workflow |
| T26 | T | A harmful answer from the network attacks the parser | HTTPS only, 256 KiB limit, 20 s timeout, two redirects; the signature is checked over the raw bytes before the JSON is read | Done |
| T27 | I | A printed or exported compliance document reveals the practice's weak points | The documents hold no patient data; the patient notice names no technical details; temp files are private and deleted on lock | Done; storing the PDFs safely is up to the practice |
| T28 | E | A folder name with `&` runs a command when a PDF is opened on Windows | The path is always quoted for `cmd` (`start_command`) | Done, unit-tested; not tried on a real desktop |

## Open points

- Shortcuts depend on the keyboard focus. When the focused element disappears,
  the main window takes over (`keep_focus`), so that Ctrl+L always locks.
- mlock / disabling core dumps for key pages (T13).
- Lock before sleep: manual sleep test on Windows and macOS (T3, ADR-005).
- Reasons for opening a blocked record stay in the access log after deletion;
  the UI asks for a reason, not for personal data, but cannot enforce it (T19).
- Decide whether `keyslots.json` should get an HMAC under MK to detect slot swapping.
