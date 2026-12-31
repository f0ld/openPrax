# Threat model v3 (draft)

STRIDE analysis of the single-workstation setup (Phases 1–7). First version
P0-08; reviewed for the Phase 3 changes (installers, update search, importers,
background jobs) on 2026-12-23 (P3-25), for billing and bank data (P4-20) and
for prescriptions and products (P6-19) on 2026-12-24, for the finished calendar
(P5-25) on 2026-12-27, for accounting and statistics (P7-28) on 2026-12-31.
Review each phase.

## Assets

1. Patient health data (Art. 9 DSGVO; professional confidentiality, see L-04 in `docs/legal-review.md`): master data, entries, attachments, appointments (L-26).
2. Financial records (GoBD): invoices, payments, reminders, and the numbers they carry.
3. Bank data: the practice's own account (whoever changes it gets the money), names and texts of people who paid.
4. Integrity of the treatment history (§ 630f BGB).
5. The master key, user passwords, the recovery key.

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

 bank statement (CAMT, unencrypted) ──▶ read, not stored; booked payments only
 openPrax ──▶ PDF for the viewer, CSV / DATEV / audit data, Art. 15 ZIP (unencrypted)
 openPrax ──▶ calendar file (.ics, unencrypted; times only, names if switched on)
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
| T3 | S | Colleague uses an unlocked screen | Auto-lock after idle (default 5 min, any keyboard/pointer input counts); locks before the OS sleeps (logind delay inhibitor, connected again if the bus drops it; Windows suspend callback, macOS sleep notification, ADR-005) and, as a fallback, right after waking (wall-clock check); Ctrl+L; closing the window drops the key | Done; Windows/macOS hooks still need a manual test on real machines |
| T4 | E | Reception reads clinical entries | Role checks in `openprax-app`, not in UI | Done |
| T5 | T | Editing history behind the app's back (with the key) | Append-only triggers, hash chain, row snapshots; verified after every start, on every backup and by `openprax-cli verify` | Done |
| T6 | T | Rewriting the whole chain with the key | Chain head in every backup and on every Karteikarte PDF; heads of older backups are compared with the chain at each backup, and backups that do not match are kept (ADR-006) | Done, as far as the backups and printouts are kept out of the attacker's reach |
| T7 | T | Bit rot or tampering of the file without the key | SQLCipher page HMAC; `cipher_integrity_check` | Done |
| T8 | R | User denies having opened a record | Access log, append-only and audited: opening a card, history, attachments (open/export), searches; viewer for the Inhaber, whose viewing is logged too | Done |
| T9 | D | Deleted or corrupted key slot file | Recovery key; backups include `keyslots.json`; verified backups and restore tests | Done |
| T10 | D | Two instances writing at once | Exclusive lock file | Done |
| T11 | I | Patient data in logs or crash reports | No PII in `tracing` fields; logs stay in the 0700 data dir; a test runs setup, treatment, prescriptions, sales, billing, a bank statement and the exports at TRACE and checks for names, logins, passwords, diagnoses, products, batches, bank accounts, recovery key | Done |
| T12 | I | Data leaving by email or network | No network calls except the opt-in search for new versions, which sends nothing about the practice (one place in the code: `updates_ui.rs`); encrypted PDFs only after confirmation (REQ-SEC-1/2) | By design; email in Phase 4 |
| T13 | I | Key material in swap or core dumps | Keys are zeroized on drop; background jobs hold a second copy, which locking cancels (ADR-008); no mlock yet | Open |
| T14 | T | A dependency or build tool is replaced by a harmful one | `Cargo.lock`, `cargo deny`, `cargo audit`, pinned toolchain; build actions pinned to commits; downloaded build tools checked by hash; updates wait seven days (Dependabot); a second build on a fresh machine must be identical (Linux); bill of materials per release (ADR-009) | Done in the workflow; Windows and macOS builds are not compared |
| T15 | S | Forged update notice or installer | Signed notice (SLH-DSA, minisign format) with the hash of every package, checked before anything is shown. A package is fetched only after a click, installed only if its hash is the signed one, never an older version, and only after a backup (ADR-010, ADR-015) | Active since 0.1.0-alpha.3. The first download, by hand, is only as safe as the GitHub page: the packages themselves are not signed yet (P3-16) |
| T16 | T | Swapped or altered attachment files | SHA-256 bound as AEAD associated data; hash checked on read | Done |
| T17 | I | Attachment file names reveal content | Names are keyed hashes (ADR-004) | Done |
| T18 | I | Blocked record read by staff (Art. 18 DSGVO) | Hidden from lists and searches; readable only by the Inhaber after giving a reason, which goes to the access log; no changes while blocked | Done |
| T19 | I | Deleted record survives somewhere (REQ-DS-4) | Purge removes every content row, its full-text index rows (FTS5 secure-delete) and unshared attachment files; `secure_delete` zeroes freed pages; WAL is checkpointed; backup `blobs/` is pruned once no backup lists a file. Residue: existing backups until rotated out (≤ about 12 months); free-text reasons in the access log; salted hashes in the audit log (T39) | Done; residue documented |
| T20 | I | Exported files leave the encryption | Export only after a confirmation that names the consequence; logged before the file appears, so there is no copy without an entry; file name has the patient number, not the name; never overwrites | Done |
| T21 | I | Printable recovery sheet, or an invoice opened for printing, left on disk | Written to a private temp file (0600), deleted when the key is confirmed, with the next print, on lock and on exit. What could not be deleted (viewer still open on Windows, crash) is looked for at the next start, lock and exit | Done; until then the copy stays in the user's temporary folder |
| T22 | T | Template injection through record text | Typst gets the data as JSON, never as source; the Typst world serves no files but that JSON; no packages, no system fonts | Done |
| T23 | T/D | Crafted or damaged Access file in the import | Reader in safe Rust, panics caught, opened read-only; only tables are read; fuzz target (ADR-007); every row is checked before anything is saved | Done for master data |
| T24 | T/E | A planted DLL next to the program, or a changed program file | The MSI installs into "Program Files", which only administrators can write; the C runtime is linked in | Done for the MSI and the .deb; the ZIP archive runs from any folder and has no such protection |
| T25 | D/T | The uninstaller or an update damages practice data | Installers contain program files only; the data folder is chosen in the setup and unknown to them; migrations make a backup first (ADR-003) | Done; tried by installing and uninstalling in the Release workflow |
| T26 | T | A harmful answer from the network attacks the parser | HTTPS only, 256 KiB limit, 20 s timeout, two redirects; the signature is checked over the raw bytes before the JSON is read | Done |
| T27 | I | A printed or exported compliance document reveals the practice's weak points | The documents hold no patient data; the patient notice names no technical details; temp files are private and deleted on lock | Done; storing the PDFs safely is up to the practice |
| T28 | E | A folder name with `&` runs a command when a PDF is opened on Windows | The path is always quoted for `cmd` (`start_command`) | Done, unit-tested; not tried on a real desktop |

| T39 | I | After a record was deleted, the audit log still confirms a guess of its content | The log keeps a SHA-256 of each deleted row over a random salt and the row. The salt is deleted with the row; a trigger allows no other change to the log | Done (P4-26). Residue: rows written by versions before schema v14 have no salt. To confirm a guess about them one needs the master key and every field exactly, including times to the microsecond |

### Billing and bank data (P4-20)

| # | STRIDE | Threat | Mitigation | Status |
| --- | --- | --- | --- | --- |
| T29 | T | An issued invoice is changed, renumbered or removed to hide income | Append-only triggers; numbers without gaps, enforced by the database; printed content and hash of the PDF in the audit chain (T5, T6); correction only by a Stornorechnung; the date is always today and never before the last invoice. Deleting is possible only together with the whole record, after its retention period | Done; whoever has the master key is limited by T6 only |
| T30 | T | Someone at an unlocked screen changes the practice's bank account, so patients pay to a stranger | Only the Inhaber can change it, and only with their password, which is asked for again (`Session::with_password`, enforced below the interface; good for one change). The same holds for every way to an account that could do it: one's own password, a new Inhaber, somebody becoming Inhaber, the password of another Inhaber. Audited with name and time. The next invoice, and every reminder for an older one, shows a warning with the old and the new account, who changed it and when, also to the role Abrechnung | Done (E-14); the warning ends with the first invoice that has the new account. Not covered: another account written into the free text of an invoice, or into its address, which needs no password; and accounts of the other roles, which cannot change the bank account |
| T31 | T | A forged or altered bank statement marks invoices as paid | Nothing is booked without a click; only number and amount together count as certain; a statement of another account is pointed out; each entry is booked once | Done; a CAMT file has no signature, so it is as trustworthy as the way it came |
| T32 | D/T | A crafted statement attacks the reader | Safe Rust; no DTD or external entities; at most 50 MiB unpacked, 1,000 files, 40 levels; what is unclear is an error, never a guess; fuzz target | Done |
| T33 | I | The statement holds payments of uninvolved people, also private ones | Only read; not kept; entries without an invoice stay hidden until asked for; the list is dropped on lock | Done; the downloaded file itself is up to the practice (template of the measures) |
| T34 | I | Data for the tax adviser or an audit reveals illnesses | No diagnoses in any of these files; names of services only on request; no names of patients in the DATEV file; reasons for waiving are left out; only the roles Inhaber and Abrechnung; logged before the file is written (assumptions A-20, A-21) | Done; numbers of a list of fees can still hint at a treatment. The audit data names the employee who made an entry |
| T35 | I | The role Abrechnung learns more than it needs | No entries, no attachments; diagnoses of the record are not proposed to it. It sees services and what is printed on invoices or saved in a draft; opening an invoice or the form for one is logged | Done; the lists of open invoices are not logged row by row |
| T36 | T/E | Text of a stranger (payer, purpose, recipient) acts as code | Typst gets data only (T22); the QR code gets one line per field without control characters; names that begin like a formula are escaped in the lists for spreadsheets | Done; the tables for the audit software stay literal, open them with audit software |
| T37 | R/T | openPrax is used to hide cash income | No way to record cash at all; an invoice closed as „Erledigt“ stays visible with date and name, and the documents point to the cash book | Done by design (REQ-KASSE-1) |
| T38 | I | An answer under Art. 15 names other people, for example who paid | The export dialog, the quick-start guide and the record of processing ask to check it before handing it out | Up to the practice (assumption A-26) |
| T75 | T/I | A record from the old program ends up with the wrong patient | A name that exists twice is never decided by the program; a birth date that differs forbids the import; without one, the page asks to check; entries are marked as imported and dated (P3-21) | Done; a wrong choice by the user can only be corrected entry by entry (assumption A-62) |
| T76 | T/D | A damaged or crafted print file or PDF crashes the program, or half a record passes for a whole one | Every length is checked against the file, layouts are matched field by field, a file without its end is refused, panics of the PDF library are caught; fuzz target `record_files` | Done |

### Calendar (phase 5)

| # | STRIDE | Threat | Mitigation | Status |
| --- | --- | --- | --- | --- |
| T40 | I | Names on a screen that people at the reception can read | Button and key „Namen verbergen“ for the calendar, „Heute“ and „Nachbereitung“; with hidden names „Erledigt“ opens no record; automatic lock (T3); hint about the position of the screen in the template of the measures | Done for the calendar, „Heute“ and „Nachbereitung“, also for their messages, conflicts and screen readers (P5-10, P5-16, P5-17). What the page showed is forgotten when another page is opened or openPrax locks. The hint is in the measures and in the impact assessment (P5-23). Residue: the form for a new appointment shows the full name, because nobody could be chosen otherwise |
| T41 | I | A calendar file lands in a cloud folder | By default it holds no names, types or notes, only times. Owner's decision of 2026-12-27 (E-19): the Inhaber can switch on the name of the person, nothing else, never for blocked records or blocked times; deliberate confirmation next to the warning; copies on phones cannot be called back; switching off rewrites a file that is kept at once, and a failure is reported; warning; logged, with „mit Namen“ for a file that held names; the Inhaber may have every file, a Therapeut their own, the Empfang none | Done (P5-19): the page says that the file is not encrypted. A file that is kept up to date is written after every change, whoever is signed in, and not logged again; only older files of openPrax are replaced. The test fills every field with texts that may not get out, with the option off and on. With the option on, the name is escaped and folded (T49); a data-protection officer should look at the option (A-31, A-68, A-69). The kept file is written again after each change of a name, a blocked or deleted record and the daily deletion, for every role; a failure is shown on every page (A-70) |
| T42 | I | A printed day list is left lying about | Only what is needed; note in the foot; private temporary file; logged; paper is up to the practice | Done (P5-18): what was cancelled and notes are not on it, birth date and phone only on request, a blocked record without its name |
| T43 | I | Illnesses end up in types and notes, visible to the reception | No field for a reason. The title is the name of a type and cannot be typed next to a name; the note is short | Done (P5-08, P5-12): hints next to the note, the name of a type and an absence. What people write into the note cannot be enforced (assumption A-34) |
| T44 | I | Old appointments pile up into a profile of a patient | Automatic deletion with all versions 1 to 12 months after the day (default 3), also of persons without a record; no statistics | Done (P5-09): runs once a day after a check of the data without findings. A shorter period says how many appointments it deletes and needs a second click. Backups keep them until rotated out (assumption A-37) |
| T45 | I | The calendar shows blocked or deleted patients | One function resolves names; for a blocked record it gives „Gesperrte Akte“ to every role, without title and note and without the ID or number of the patient. The name only by opening the record: Inhaber, with a reason, logged | Done (P5-07). Residue: somebody who remembers whose appointment it was still knows |
| T46 | I | Reasons for the absence of employees become known | No reason stored; colleagues see „abwesend“ | Done (P5-04) |
| T47 | R/T | The history of an appointment is changed to claim a fee, or a claim is denied | New versions only, audit chain, triggers; the day cannot change once it was missed or cancelled; when the patient cancelled is a statement by the user, stored next to the time at which it was entered | Done (P5-04, P5-07) |
| T48 | T/D | Wrong time zone or clock: appointments move, or are deleted too early | Practice time instead of the zone of the computer, with built-in zone data. The deletion compares the date with its last run; it waits or asks the Inhaber if they do not fit, and never deletes on the day of the answer (ADR-012, assumption A-39) | Done (P5-02, P5-09): the start page names both days and how many appointments would go; the answer holds only for the day asked about. Residue: a wrong date that the Inhaber confirms |
| T49 | T | Text in names or notes acts as code | Typst gets data only (T22), tested with the day list, the slip and the sheet for persons without a record. The calendar file holds no free text but the name, if names are switched on: control characters are taken out, the separators of the format are escaped and long lines are folded in one place (`ics.rs`) | Done (P5-18, P5-19, P5-22) |
| T77 | I/T | A Therapeut reads or changes appointments of the patients of colleagues | By default everybody stands in for everybody (A-32). The Inhaber can limit the Therapeuten to the calendars that are their own (E-18). The app layer decides, for every way to an appointment (`calendar_sight.rs`): views, counts, lists, card, history, series, search, paper and file. Without a calendar of their own they see none; a value of the setting that is not known counts as limited | Done, with a test for each way in the app layer and one for the pages. Residue: names, hours and absences of colleagues, and that a room or a patient is taken at a time. Records are not limited: whoever may read them reads all |
| T78 | I | The password of a provider is stolen from the computer or a copy | Only in the encrypted database (SQLCipher) and, while a request runs, in memory that is wiped; in no settings file, log, audit entry, export or debug text. An app password is recommended, which opens less than the account and can be revoked there | Done (REQ-CAL-19): a test looks for it in every file of the practice. Residue: backups hold it as well, encrypted; whoever has the login of the practice can connect elsewhere, not read it |
| T79 | I/S | The password or appointments go to somebody who is not the provider | HTTPS with the certificates of the system, no exception for a wrong certificate; redirects are not followed by the network library but checked first: same host, one below it, or a neighbour under the same domain. An address with „http“ is refused | Done, with a table of hosts as a test. Residue: an address that is mistyped, or that somebody talked the user into |
| T80 | I | Names of patients reach a provider without a contract, or stay there | Off by default and a choice for each connection, only by the Inhaber, after a warning that has to be ticked; blocked records and blocked times stay „Belegt“; in the access log and in the documents of the practice; past, cancelled and deleted appointments go from the calendar with the next run | Done. Residue: openPrax cannot check the contract or reach backups of the provider; while the computer is off, the phone shows what was |
| T81 | T/D | The answers of a provider crash openPrax, or make it delete what belongs to others | Size, depth and time of an answer are limited, entities are not expanded; only names of its own form with the mark of this practitioner are deleted; nothing of the content is read or shown but the titles of the calendars | Done, with tests |

### Prescriptions and products (P6-01)

Reviewed with the finished pages on 2026-12-24 (P6-19).

| # | STRIDE | Threat | Mitigation | Status |
| --- | --- | --- | --- | --- |
| T50 | T/R | Someone forges or alters a printed sheet | Items are numbered, on every page the space below the last one is struck through and patient, day and page number are repeated; no scanned signature; the stored PDF and its hash in the audit chain show what was issued | Done; paper can be forged. Without prescription-only medicines there is little to gain |
| T51 | T | A product has the wrong or no supply status | Default *unbekannt* with a hint on every sheet; never derived; status visible on the item; an import asks before it changes a status, and „Alle ankreuzen“ leaves out what was prescription-only before | Done; a wrong status is the practice's mistake, the pharmacy checks too |
| T52 | T | A manipulated list or CSV changes intake texts | Versions with author; every change is audited; an import shows old and new text and changes nothing without a tick, compares again before it writes and names what it left out | Someone with the Inhaber's login can do it, and it shows |
| T53 | T | A product changes between preview and issue | Compared inside the transaction; the user sees the new preview first | Done |
| T54 | I | A sheet goes to the wrong patient | Name and birth date on every page and in the preview; draft bound to the patient; a trigger refuses an entry or an earlier sheet of someone else. Opening another card, leaving the page and locking forget the sheet, its preview and what could be printed, also a preview that is still being drawn (`e2e_rx.rs`). Hits whose name begins with the typed words come first, as Enter takes the first one | Done; whether the right card is open is up to the user |
| T55 | T | An earlier sheet is repeated without thinking | Nothing is issued without its preview; changed products are named; what was switched off is left out | Done; whether the text still fits is the practitioner's decision, openPrax does not judge (REQ-RX-5) |
| T56 | I | Health data in temporary files for printing | Handled like invoices (T21) | Done; the print queue of the system is outside openPrax |
| T57 | I | The role Abrechnung infers illnesses from sold products | It sees what is on invoices, not the sheets | Accepted; needed for the invoice |
| T58 | I | The batch list shows many patients at once | Needs `ReadClinical`; the access log notes the search with the number of people, not the batch and not the names; blocked records are only counted; the list is dropped on leaving and on lock; no automatic letters | Done |
| T59 | T/D | A CSV as an attack (size, control characters, formulas) | At most 5,000 lines and the limits of the list of fees; control characters are removed; names that begin like a formula are escaped on export; fuzz target `products` | Done |
| T60 | R/T | The sale of products turns into a cash register | No cash anywhere; no field „bar bezahlt“; the database repeats it (REQ-KASSE-1) | Done by design |
| T61 | – | Slow drift into a medical device | A test for REQ-RX-5, ADR-013, the table of what is allowed in the specification of phase 6 | Done; feature requests get a no |
| T62 | I | Names of patients in the product list survive a deletion | The help of the field and the Verfahrensdokumentation say so; products are outside the record on purpose. For the same reason an unsaved product form may wait in memory over a lock, for the same account only | Up to the practice; free text cannot be checked |

### Accounting and statistics (P7-01, reviewed with P7-28)

Every measure was looked up in the code for the review.

| # | STRIDE | Threat | Mitigation | Status |
| --- | --- | --- | --- | --- |
| T63 | D/E | A crafted e-invoice or PDF attacks the reader | Safe Rust; a DTD or an unknown entity ends the reading; limits for size, depth and number of elements; fuzz target `einvoice`. A file that cannot be read is still kept as a receipt. Invoices inside a PDF are found with limits for unpacked streams, fuzz target `pdf_embedded` | Done (P7-12, P7-13) |
| T64 | S/T | A forged bill: XML and picture differ, or the bank account was exchanged | openPrax pays nothing. The data of the XML are shown readably, with a warning if its total is not on the pages of the PDF (`PICTURE_WARNING`). A changed IBAN of a known payee is **not** noticed, because IBANs are not stored | Done; residue: forged bills have to be noticed by people |
| T65 | T/R | Expenses are changed, back-dated or invented | Append-only with running numbers for receipts, day of entry next to the day of payment, reversal compared by the database, lock, audit chain. The page of the year names bookings without a receipt. After an export for DATEV, what is entered later for that period is listed | Done (P7-06 to P7-08, P7-18, P7-22) |
| T66 | I | Private debits and wages become visible to staff | Wages and withdrawals are masked in the session, with their receipts; nothing unbooked is stored. Debits are on a second side of the statement, only for `RecordExpenses`; a draft of a booking belongs to whoever typed it | Done (P7-08, P7-15). Residue: whoever reads the bank statement sees the names of all debits, and a payslip can be seen until it is booked |
| T67 | D | Originals are thrown away although the scan is unreadable | The receipt is shown as soon as it is added; backups include receipts. The Verfahrensdokumentation has a working instruction for scanning: compare first, keep the paper until the receipt is booked and backed up | Done (P7-10, P7-27); what is thrown away is decided by people |
| T68 | T | Wrong tax figures through an outdated table or an error in the program | Tables per year, tested against figures taken from the forms; no line numbers for unknown years; no figure for cases that are not covered; property tests for every split. A closed year keeps its sheet as it was; every sheet says „Vorschau, nicht geprüft“. The tests compare the register of the assets with the lines of the form | Done in the program (P7-02 to P7-04, P7-20, P7-21); a tax adviser has checked nothing yet |
| T69 | I | Receipts contain data of patients (laboratory bills) | Encrypted like attachments, readable only with `RecordExpenses`. Hint when adding and before a receipt is exported; in the audit data the files are a choice of its own, off at first | Done (P7-07, P7-10, P7-22). Residue: the names stay readable for Abrechnung, and a file taken from the receipt folder is deleted there, not overwritten |
| T70 | I | Exported year data lies unencrypted on the disk | Log entry before writing, hint in the dialog, never over another file; bookings have no field for a patient. The accounting can be exported only by the Inhaber | Done (P7-20 to P7-22, P7-25). Residue: free text can name anybody; printing is not logged |
| T71 | I | Statistics reveal individuals | REQ-STAT-1 to -3; no filter by features of patients. Paper and files get only what the `published` functions let out: no figure about fewer than 5 people, none that can be computed from others, and hidden services in alphabetical order | Done (P7-24, P7-25). Residue (A-97): totals of a month with one invoice show its amount, the title of a service can name somebody, and two files of the same year from different days can be compared |
| T72 | R | openPrax is used as a cash register through a free-text field | No way „bar“, and the database refuses it. The pages do not offer or mention cash (test `nothing_about_cash_on_the_pages`); only totals of months that are over, without any text (P7-26). The Verfahrensdokumentation says so and that single cash payments belong in no text field | Done (P7-26, P7-27); text cannot be prevented completely |
| T73 | T/E | Text from bills acts as code in PDF, CSV or DATEV | Text of an e-invoice is cut to length and freed of control characters. Typst gets text only as data; cells of the CSV files that begin like a formula are escaped (tested for year sheet and statistics); the texts for DATEV begin with the number of the booking | Done (P7-12, P7-20, P7-22, P7-25). Residue: the tables of the audit data hold texts as they were entered, because that is what an audit asks for; they are made for the software of the auditors, not for a spreadsheet |
| T74 | D | Deleting a tax year or a record removes files still used elsewhere | The database refuses to delete a file that is still in `blob_use`; tested with one file as attachment and as receipt, for records and for tax years. A year can be deleted only when it is locked and its retention is over, and stays locked afterwards | Done (P7-06, P7-23) |

## Open points

- Shortcuts depend on the keyboard focus. When the focused element disappears,
  the main window takes over (`keep_focus`), so that Ctrl+L always locks.
- mlock / disabling core dumps for key pages (T13).
- Lock before sleep: manual sleep test on Windows and macOS (T3, ADR-005).
- Reasons for opening a blocked record stay in the access log after deletion;
  the UI asks for a reason, not for personal data, but cannot enforce it (T19).
- Decide whether `keyslots.json` should get an HMAC under MK to detect slot swapping.
