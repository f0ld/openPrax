# openPrax — Technical Specification & Development Roadmap

Nov 4, 2026 · f0ld

## 1. Summary

openPrax is a free, open-source (GPL-3.0-or-later) practice management program for German Heilpraktiker. It is written in Rust, runs offline on Linux, Windows and macOS, and targets feature parity with SoliPrax. The first release is the electronic Karteikarte (patient record); billing, appointments, prescriptions and accounting follow in later phases.

**Product principles**

1. **Local-first and private by default.** All data stays in one encrypted file on the practice computer. No cloud, no telemetry, no account with us.
2. **Compliance is built into the design.** Retention, tamper-evident history and GoBD numbering are enforced by the data layer, not left to user discipline.
3. **Fast and keyboard-driven.** Every common action is reachable without the mouse, and every screen meets a hard performance budget (section 4).
4. **German first.** UI, documents and terminology are German; the code, issues and this spec are in English.
5. **Your data is yours.** Open formats, full export at any time, documented schema.

**Non-goals**

- No statutory health insurance (GKV/KV) billing, Telematikinfrastruktur, eGK or KBV certification. Heilpraktiker bill privately, so none of this applies.
- No diagnostic or therapeutic decision support (no dosage calculators, interaction checks or diagnosis suggestions). This keeps openPrax outside the Medical Device Regulation (section 3.7).
- No hosted SaaS in v1. A self-hosted multi-workstation mode comes in Phase 8.
- No billing-agency (Abrechnungsstelle) integration in v1.

**Naming and clean-room rule.** The project is called openPrax. A TMview search on 2026-11-04 found no registered or pending "openPrax" mark. psyprax GmbH holds the EU mark "4prax" in software classes 9 and 42, so do a professional clearance check before investing in branding. Never copy SoliPrax code, screenshots, texts, product database or trademarks; importing a user's own data from SoliPrax is fine.

**Disclaimer.** This spec reflects research as of November 2026 and is not legal or tax advice. Every item marked *Legal review* must be confirmed by a lawyer, a tax advisor (Steuerberater) and a data-protection officer before the first production release. Each practice remains the controller (Verantwortlicher) of its own data.

## 2. Feature parity with SoliPrax

SoliPrax is a Windows-only, on-premises program for Heilpraktiker. It costs from €29/year in its base version, with paid add-ons for accounting, dunning and extensions ([SoftGuide](https://www.softguide.de/programm/soliprax-abrechnungssoftware-fuer-heilpraktiker), [heise download](https://www.heise.de/download/product/soliprax-42010)). openPrax matches its feature set module by module, in the order below.

| Module | SoliPrax (public listing) | openPrax phase | Notes |
| --- | --- | --- | --- |
| Patient master data and record | Patient management, electronic patient file | **Phase 2 (MVP)** | Karteikarte with tamper-evident history, attachments, ICD-10-GM, search |
| Backup, archive, password protection | Included | Phase 1 | Encrypted DB, encrypted backups, user accounts |
| Billing per GebüH 85 + own services | Included; 6 preset billing types, standard phrases | Phase 4 | Invoice numbering, cancellation (Storno), PDF, email |
| Payments, open items, dunning | Open items included; dunning letters paid add-on | Phase 4 | 3-level dunning, all free |
| Calendar and appointments | Included; online booking extra | Phase 5 | Online booking is out of scope for v1 |
| Prescriptions (Rezepte) | Included, with sponsored product database | Phase 6 | User-maintained product list, no sponsored data |
| Accounting (EÜR, Kassenbuch, AfA) | Paid add-on | Phase 7 | EÜR and AfA with DATEV and GoBD export; no Kassenbuch, see 3.6 |
| TSE for cash income | Optional extra | Not planned | Would make openPrax a cash register; see 3.6 |
| Statistics | Included | Phase 7 | Revenue, patients, services |
| Staff, multi-user, network | Included | Phase 8 | Roles in Phase 1, network mode in Phase 8 |
| Diagnoses catalogue | 72,000+ diagnoses incl. ICD-10 | Phase 2 | Official ICD-10-GM from BfArM |
| Platforms | Windows; Mac via Parallels | All phases | Native Linux, Windows, macOS |

openPrax adds things SoliPrax does not advertise: native Linux and macOS builds, a documented open data format, an Art. 15 DSGVO patient export, and a migration assistant from SoliPrax (Phase 3).

## 3. Regulatory and compliance requirements

openPrax must satisfy eight legal areas. Each requirement below has an ID (REQ-x) that tests and tickets reference. The practice, not the project, is legally responsible; openPrax must make compliance the default and make non-compliance hard.

### 3.1 Treatment documentation — §§ 630f–630h BGB

Heilpraktiker are treating persons under § 630a BGB and must document treatment in a record kept for 10 years after treatment ends ([§ 630f overview](https://nexvyra.de/fakten/dokumentationspflicht-630f-bgb)). Since 6 Feb 2026 the law calls this record the *Behandlungsakte* instead of *Patientenakte*; the duties are unchanged. Use "Behandlungsakte" in legal texts and keep "Karteikarte" as the familiar UI term.

- **REQ-DOC-1** Entries are recorded with author and timestamp, close in time to the treatment.
- **REQ-DOC-2** Corrections never overwrite. The original text and the date of every change stay visible, and the history is tamper-evident (§ 630f Abs. 1 S. 2–3).
- **REQ-DOC-3** Each patient has a *Behandlungsende* date; the retention period runs 10 years from it. Records cannot be deleted before that, even on request.
- **REQ-DOC-4** Export the full record (PDF + machine-readable JSON) for the patient's right of access (§ 630g BGB, Art. 15 DSGVO).
- **REQ-DOC-5** Record Aufklärung and consent as dated, typed entries with optional signed scans (§ 630e).

### 3.2 Data protection — DSGVO / BDSG

Treatment data is special-category health data under Art. 9 DSGVO; the legal basis is Art. 9 Abs. 2 lit. h.

- **REQ-DS-1** Encryption at rest of the database, attachments and backups (Art. 32).
- **REQ-DS-2** User accounts with roles, auto-lock after inactivity, and an access log of who opened which record.
- **REQ-DS-3** Privacy by default (Art. 25): no telemetry, no network calls except an opt-in update check.
- **REQ-DS-4** Right to erasure (Art. 17) is implemented as *Sperrung* (restricted processing) while retention runs, then deletion with a deletion log entry.
- **REQ-DS-5** Ship templates for the practice's records of processing (Art. 30), TOMs and data-protection impact assessment (Art. 35), and the patient information notice (Art. 13).

### 3.3 Professional confidentiality

Heilpraktiker are probably not covered by § 203 StGB, because the profession needs no state-regulated training; their duty of confidentiality follows from the treatment contract and data-protection law, and they have no right to refuse testimony (§ 53 StPO). See L-04 in `docs/legal-review.md`. The requirements below apply either way.

- **REQ-SEC-1** No patient data ever leaves the practice through openPrax without an explicit user action.
- **REQ-SEC-2** Emailed documents are sent only as encrypted PDFs (AES-256, password sent on a second channel), and only after a confirmation dialog.
- **REQ-SEC-3** Support works on anonymized data only. Remote support access is not a feature.

### 3.4 Bookkeeping integrity — GoBD, §§ 146, 147 AO

- **REQ-GOBD-1** Invoices and payments are immutable once issued. Corrections are made by cancellation (Storno) plus a new document.
- **REQ-GOBD-2** Invoice numbers are unique per series. openPrax also keeps them gap-free: the law does not ask for that ([UStAE 14.5 Abs. 10](https://www.bundesfinanzministerium.de/Content/DE/Downloads/BMF_Schreiben/Steuerarten/Umsatzsteuer/Umsatzsteuer-Anwendungserlass/Umsatzsteuer-Anwendungserlass-aktuell.pdf?__blob=publicationFile)), but auditors look for gaps (GoBD Rz. 40), and without gaps there is nothing to explain. The Inhaber can continue with a higher number, with a reason that is part of the audit data (A-61).
- **REQ-GOBD-3** Retention: booking records (invoices, receipts) 8 years, also for older documents whose period had not ended on 31 Dec 2024 ([§ 147 AO](https://www.gesetze-im-internet.de/ao_1977/__147.html), [Art. 97 § 19a EGAO](https://www.gesetze-im-internet.de/aoeg_1977/art_97__19a.html)); books and annual statements 10 years, business letters 6 years. Make periods configurable data, not code.
- **REQ-GOBD-4** Data export for tax audits (*Datenzugriff*, Z3): CSV + index.xml in the GDPdU/IDEA description standard.
- **REQ-GOBD-5** Ship a *Verfahrensdokumentation* template that the practice completes.

### 3.5 Invoices — UStG and GebüH

- **REQ-INV-1** Every invoice carries the [§ 14 Abs. 4 UStG](https://www.gesetze-im-internet.de/ustg_1980/__14.html) fields: names and addresses, tax number, date, sequential number, service description and date, amounts by tax rate, tax or the reason for the exemption. The law asks for them only towards businesses (UStAE 14.5 Abs. 1); openPrax uses them for private patients too, because insurers need nearly all of them. Insurers and the Beihilfe also want the diagnosis, a date and a number for every service, and the treated person if someone else pays.
- **REQ-INV-2** Healing treatments are VAT-exempt under § 4 Nr. 14 UStG and the invoice must say so ([sevdesk guide](https://sevdesk.de/ratgeber/buchhaltung-finanzen/rechnungen/rechnung-als-heilpraktiker/)). Product sales or wellness services can be taxable, so the VAT rate is set per line.
- **REQ-INV-3** Support Kleinunternehmer, by the day of the service (A-60; § 19 UStG, [§ 34a UStDV](https://www.gesetze-im-internet.de/ustdv_1980/__34a.html)). Small-amount invoices up to and including €250 ([§ 33 UStDV](https://www.gesetze-im-internet.de/ustdv_1980/__33.html)) may leave fields out; openPrax prints the full set, so they need no layout of their own. VAT is never shown on an exempt line (§ 14c UStG).
- **REQ-INV-4** No e-invoices for patients: exempt § 4 Nr. 14 services and B2C invoices are outside the duty ([BMF FAQ](https://www.bundesfinanzministerium.de/Content/DE/FAQ/e-rechnung.html)). A practice must be able to *receive* them since 1 Jan 2025 (an e-mail inbox is enough) and keep the original file. From 2028 it must *issue* them for taxable services over €250 to businesses (lectures, room letting) unless it is a Kleinunternehmer; ZUGFeRD output is planned for that.
- **REQ-INV-5** Line items carry the number of a fee schedule and the practice's own fee. Insurers reimburse up to the GebüH range, the federal Beihilfe up to its own, different maximum, so there are two separate hints when a fee is higher.

### 3.6 Cash registers — KassenSichV, § 146a AO

An invoicing program that *can* record cash payments has a cash register function. It then needs a certified TSE, and it may not even be distributed without a way to connect one. A function that is only switched off counts as well; the program must be unable to do it, and its documentation must say so ([BMF FAQ on § 146a AO, „Anwendungsbereich“, questions 4 and 11](https://www.bundesfinanzministerium.de/Content/DE/FAQ/FAQ-steuergerechtigkeit-belegpflicht.html), 30 Oct 2026).

- **REQ-KASSE-1** openPrax has **no cash register function**, neither hidden nor optional. Payments are recorded only as transfer, card or direct debit; the database refuses anything else. There are no cash receipts, vouchers or patient credit accounts. Cash is booked in the practice's separate cash book.
- **REQ-KASSE-2** A TSE-backed cash module would have to be a separate program, because its mere presence would affect every user. Not planned before v1.0.
- **REQ-KASSE-3** The Verfahrensdokumentation contains a statement that this version cannot record cash payments.

The duty to use an electronic cash register ([§ 146b AO, BGBl. 2026 I Nr. 412](https://www.recht.bund.de/bgbl/1/2026/412/VO.html), from 1 Jan 2028 at the earliest) starts above €100,000 of turnover under § 19 Abs. 2 UStG, which leaves out exempt treatments, and not below €12,000 in cash. Few practices will reach that. The same law moves the ban on distributing non-compliant cash systems commercially to § 146c AO, and the Kassen-Nachschau gets a new number in 2027 and again in 2029; documents name it without one.

### 3.7 Medical Device Regulation (EU 2017/745)

Software qualifies as a medical device only through a diagnostic or therapeutic intended purpose; purely administrative and documentation software does not.

- **REQ-MDR-1** The intended purpose (*Zweckbestimmung*) is stated in the README and About dialog: administration, documentation and billing only.
- **REQ-MDR-2** No features that compute or suggest diagnoses, doses, interactions or therapies. Any such proposal requires an architecture decision record and *Legal review*.

### 3.8 Catalogues and third-party content

- **REQ-CAT-1** ICD-10-GM comes from BfArM free of charge, but downloading it creates a usage contract ([BfArM](https://www.bfarm.de/EN/Code-systems/Classifications/ICD/ICD-10-GM/_node.html)). Until redistribution is cleared, the app imports the user's own BfArM download on first run.
- **REQ-CAT-2** The GebüH is published by the German Heilpraktiker associations and no licence is stated, so openPrax does not ship it; a practice can import its own list (*Legal review* L-14). What ships instead is the list of the federal Beihilfe ([Anlage 2 BBhV](https://www.gesetze-im-internet.de/bbhv/anlage_2.html)): numbers, texts and maximum amounts are part of a regulation and free of copyright (§ 5 Abs. 1 UrhG). It must never be called GebüH: numbers and amounts differ in places.
- **REQ-CAT-3** Heilpraktiker may not prescribe prescription-only medicines (§ 48 AMG). An item the practice has flagged *verschreibungspflichtig* is refused on a „Privatrezept“; on an „Empfehlung“ it is printed with a fixed sentence that a doctor has to prescribe it (REQ-RX-4, assumption A-45).

## 4. Non-functional requirements

"Fast and intuitive" is defined as the hard budgets below. CI benchmarks fail the build when a budget is exceeded on the reference dataset: 20,000 patients, 400,000 record entries, 5 GB of attachments, 100,000 invoices.

| Metric | Budget | Measured on |
| --- | --- | --- |
| Cold start to unlock screen | < 1.0 s | Reference laptop, SSD |
| Unlock (Argon2id + DB open) | < 1.5 s | Same |
| Patient search, results while typing | < 50 ms per keystroke | 20,000 patients |
| Open a Karteikarte (latest 50 entries) | < 100 ms | 400,000 entries total |
| Save an entry | < 30 ms | Same |
| Full-text search across all records | < 300 ms | Same |
| Open a list of invoices or of services not billed yet | < 200 ms | 100,000 invoices |
| Open an invoice, propose one, billing on the Karteikarte | < 100 ms | Same |
| Issue an invoice, with its PDF | < 300 ms | Same |
| Record a payment | < 30 ms | Same |
| Match a bank statement (500 payments), export a year | < 1.0 s | Same |
| Input latency (keypress to glyph) | < 16 ms (one frame at 60 Hz) | Any screen |
| Idle memory | < 150 MB | Same |
| Installer size | < 40 MB | Per platform |

The reference machine is a mid-range 2022 laptop (4 cores, 8 GB RAM, SSD). Development benchmarks also run on the maintainer's Framework 13.

**UX principles**

1. **One screen per job.** A patient's card shows master data, timeline and quick entry at once, without tabs inside tabs.
2. **Keyboard first.** Ctrl+K opens a global command palette for patients and actions. Every frequent action has a shortcut, shown in tooltips.
3. **Never lose input.** Drafts autosave every 2 s locally and survive crashes.
4. **Plain German.** UI copy avoids jargon; legal terms appear only where the law uses them.
5. **Safe defaults.** Destructive or legally relevant actions (Storno, Sperrung, export) need a confirmation that states the consequence.
6. **Validated with users.** Each phase ends with a usability test of at least 3 practising Heilpraktiker (task success ≥ 90%, SUS score ≥ 75).

**Accessibility.** Keyboard reachability of every control, screen-reader labels (via AccessKit), contrast of at least WCAG 2.2 AA, and scalable font sizes (100–200%). Light and dark themes.

**Platforms.** Linux x86\_64 (AppImage, Flatpak, .deb), Windows 10/11 x64 (MSI), macOS 13+ universal (signed and notarized .dmg). ARM64 builds for Linux and Windows in Phase 3.

**Reliability.** No data loss on power failure (SQLite WAL with `synchronous=FULL`). Database integrity and the audit chain are verified at every start (P3-31) and on every backup after it is written.

## 5. Architecture and tech stack

openPrax is one native Rust desktop binary built from a Cargo workspace of layered crates. The UI depends on application services, services depend on the domain and storage, and the domain depends on nothing. All business rules live in Rust crates that can be tested without a UI.

### 5.1 Workspace crates

| Crate | Responsibility | Depends on |
| --- | --- | --- |
| `openprax-domain` | Entities, value objects, validation, retention rules, invoice rules. No I/O. | — |
| `openprax-crypto` | Argon2id key derivation, key wrapping, recovery key, backup encryption | domain |
| `openprax-store` | SQLCipher database, migrations, repositories, audit hash chain, FTS5 search | domain, crypto |
| `openprax-docs` | PDF rendering of records, invoices and letters from Typst templates | domain |
| `openprax-catalogs` | ICD-10-GM importer, GebüH data, Textbausteine | domain, store |
| `openprax-app` | Application services (use cases), session, permissions, view models | all above |
| `openprax-ui` | Slint UI, keyboard shortcuts, command palette | app |
| `openprax-cli` | Admin CLI: backup, restore, verify, export, import | app |
| `xtask` | Build, packaging, release, benchmark tooling | — |

### 5.2 Technology choices

| Concern | Choice | Why | Alternative |
| --- | --- | --- | --- |
| Language | Rust stable, edition 2024, MSRV pinned | Memory safety, speed, one binary | — |
| GUI | **Slint** (GPLv3 licence option) | Native rendering, declarative `.slint` markup, small binary, AccessKit accessibility, no web engine | Tauri 2 + Svelte (better for complex forms, but uneven WebKitGTK on Linux) |
| Database | SQLite via `rusqlite` with bundled **SQLCipher** | Single encrypted file, zero admin, FTS5 full-text search, proven durability | — |
| Migrations | `rusqlite_migration`, forward-only, embedded | Upgrades run automatically after a backup | `refinery` |
| Password hashing / KDF | `argon2` (Argon2id, 64 MiB, 3 passes) | Current OWASP recommendation | — |
| Backup encryption | `age` crate (ML-KEM-768 + X25519 hybrid, ADR-006) | Simple, audited format | — |
| PDF | `typst` as a library | Excellent typography; templates editable by users | `printpdf` |
| Dates, money | `jiff` for time zones, integer cents for money (`i64`) | No floating-point currency bugs | `chrono`, `rust_decimal` |
| Errors, logging | `thiserror`, `anyhow` (app only), `tracing` with local file logs, no PII | Structured diagnostics | — |
| Serialization | `serde`, JSON for exports | Open, documented formats | — |
| Packaging | `cargo-dist` or `cargo-packager`, AppImage, Flatpak, cargo-wix MSI, dmg | Native installers per OS | — |
| Auto-update | Opt-in, signed (Velopack or minisign-verified download) | Never silent | Manual download |

**Decision record ADR-001 (GUI framework).** Slint is chosen provisionally. In Phase 0, spend one week building the same patient-search screen and a 2,000-row timeline in Slint and in Tauri 2. Decide on measured input latency, accessibility and developer speed, and record the outcome as ADR-001. The layering in 5.1 keeps the cost of switching limited to `openprax-ui`.

### 5.3 Runtime layout

- One practice = one data directory: `praxis.opdb` (SQLCipher database), `attachments/` (encrypted blobs named by SHA-256), `backups/`, `logs/`.
- The app runs one writer. Phase 8 adds a small sync server for multiple workstations; until then, opening the same database from two machines is blocked by a lock file.
- Attachments are encrypted with a per-file key that is wrapped by the database master key. They are deduplicated by content hash.

## 6. Data model

All clinical and financial facts are stored append-only: a change writes a new version row and never updates or deletes the old one. Every write also appends to a hash-chained audit log, so any tampering with the database file breaks the chain and is detected at the next start.

### 6.1 Core tables (Phase 1–2)

| Table | Key columns | Notes |
| --- | --- | --- |
| `practice` | name, owner, address, tax\_number, Heilpraktiker-Erlaubnis authority, logo | One row; used on documents |
| `practice_detail` | key, value, updated\_at, author\_id | Answers the practice's documents need (P3-22): contact, authority, recipients, approval of the patient notice |
| `user` | id, display\_name, role, password\_hash (Argon2id), active, created\_at | Roles: Inhaber, Therapeut, Empfang, Abrechnung |
| `patient` | id (UUIDv7), patient\_no, status, created\_at | Stable identity only |
| `patient_version` | patient\_id, version, surname, given\_names, birth\_date, sex, address, phone, email, insurance\_kind, insurer, billing\_recipient\_id, notes, valid\_from, author\_id | Master-data history (append-only) |
| `treatment_case` | id, patient\_id, title, opened\_at, closed\_at | Optional episode grouping; Behandlungsende = last closed case |
| `entry` | id (UUIDv7), patient\_id, case\_id, kind, created\_at, author\_id, current\_version | Kinds: Anamnese, Befund, Diagnose, Therapie, Verlauf, Medikation, Aufklärung, Einwilligung, Notiz, Brief |
| `entry_version` | entry\_id, version, body (Markdown subset), structured\_json, valid\_from, author\_id, reason | Corrections keep every prior version (REQ-DOC-2) |
| `diagnosis` | entry\_id, icd\_code, icd\_version, text, certainty (V/G/Z/A), laterality | ICD-10-GM plus free text |
| `attachment` | id, patient\_id, entry\_id, filename, mime, sha256, size, imported\_at | Blob stored encrypted on disk |
| `consent` | patient\_id, kind, granted\_at, revoked\_at, document\_id | Email contact, reminders, data sharing |
| `snippet` | shortcut, text, owner\_id | Textbausteine |
| `retention` | patient\_id, treatment\_end, retain\_until, state | States below |
| `retention_extension` | id, patient\_id, until, reason, created\_at, author\_id | Decisions to keep one record longer (6.3); an empty `until` takes one back |
| `access_log` | user\_id, patient\_id, action, at | Who viewed or exported what (REQ-DS-2) |
| `audit_event` | seq, at, user\_id, table, row\_id, op, payload\_hash, prev\_hash, hash | Hash chain (6.2) |

Money is stored as integer cents. All timestamps are UTC with a separate local-time display. IDs are UUIDv7, so they sort by creation time and never collide across workstations in Phase 8.

### 6.2 Audit hash chain

Each `audit_event.hash` = SHA-256(`prev_hash` ‖ `seq` ‖ `at` ‖ `user_id` ‖ `table` ‖ `row_id` ‖ `op` ‖ `payload_hash`). The newest hash (the *chain head*) is stored in every backup and printed on every Karteikarte PDF, so copies exist outside the database (ADR-006). Verification walks the chain and recomputes each `payload_hash` from the stored rows. `payload_hash` = SHA-256(`salt` ‖ the row as JSON), with a random `salt` per event (schema v14) that is deleted together with the row. It is not part of `hash`, so the chain stays whole, and what remains of a deleted row confirms no guess about it. This gives tamper evidence for REQ-DOC-2 and REQ-GOBD-1; it does not stop someone with the key from rewriting everything, which is why the external copy of the chain head matters.

Database triggers reject `UPDATE` and `DELETE` on version tables and on `audit_event`. The only exception is the retention purge (6.3), which runs in a dedicated, logged transaction.

### 6.3 Retention states

1. **Aktiv** — treatment ongoing.
2. **Abgeschlossen** — Behandlungsende set; `retain_until` = end + 10 years (records) or the longest applicable period of linked financial documents (8 or 10 years per REQ-GOBD-3).
3. **Gesperrt** — erasure requested or retention required only; hidden from normal lists, readable only by the Inhaber role with a logged reason.
4. **Löschbar** — `retain_until` passed; shown on a yearly review list. Deletion needs an explicit confirmation by the Inhaber.
5. **Gelöscht** — content purged; a tombstone keeps patient\_no, the deletion date and the user, but no personal data.

Retention periods live in a versioned `retention_rule` table, so a law change is a data update, not a code change.

The Inhaber may extend the period of a single record with a mandatory reason, at most 30 years ahead (§ 199 Abs. 2 BGB). `retain_until` is then the later of both dates, so an extension never shortens the legal period. There is no practice-wide extension: keeping everything longer is not necessary and so not allowed (legal review L-03).

## 7. Module spec: Patient cards (Karteikarte) — MVP

The MVP (v0.1) lets one Heilpraktiker run all patient documentation in openPrax, with no billing yet. It is done when a practitioner can work a full day of 10 patients in it faster than on paper or in SoliPrax, and an export reproduces every record completely.

### 7.1 Screens

1. **Setup wizard** (first run): practice data, Inhaber account and password, printed recovery key (Notfallschlüssel) with a mandatory confirmation, data directory, backup target, optional ICD-10-GM import.
2. **Unlock screen**: user and password; auto-lock after a configurable idle time (default 5 min).
3. **Home**: today's recently opened patients, a search field with focus on start, and the command palette (Ctrl+K).
4. **Patient list**: incremental search by name, birth date (`12.03.1980` or `1980`), patient number or phone; filter by status; sorted by last contact.
5. **Patient card** (the main screen), three zones:
   - Header: name, age, birth date, insurance kind, warnings (allergy or intolerance notes as a red banner), status, Behandlungsende.
   - Left column: master data (editable form with history), cases, consents, attachments.
   - Centre: chronological timeline of entries, newest at the bottom, with a quick-entry box pinned below.
6. **Entry editor**: kind selector, date (defaults to now), Markdown-lite text with snippet expansion, ICD picker for diagnoses, attachment drop zone.
7. **History view**: every version of an entry or of master data, with diffs, authors and timestamps.
8. **Export dialog**: Karteikarte PDF, Art. 15 export (PDF + JSON + attachments as a ZIP), date range.
9. **Settings**: practice, users and roles, snippets, backup schedule, retention review, theme and font size.

### 7.2 Key workflows and acceptance criteria

**New patient.** Ctrl+N opens a form with only surname, given name and birth date required. A duplicate check warns on matching name + birth date. *Accept:* saved in < 30 ms, appears in search immediately.

**Quick entry.** On the card, typing in the quick-entry box and pressing Ctrl+Enter saves a Verlauf entry. A prefix such as `A:`, `B:`, `D:`, `T:` sets the kind (Anamnese, Befund, Diagnose, Therapie). Typing `#` plus a shortcut expands a snippet. *Accept:* a 3-line entry takes < 10 s for a trained user; the entry shows author and time.

**Correcting an entry.** Edit opens the editor with the current text. Saving asks for an optional reason and creates a new version. The timeline shows „geändert am …“ with a link to the original. *Accept:* no API exists that removes a prior version; a test proves the original is still readable and the audit chain verifies.

**Diagnosis with ICD.** In a Diagnose entry, typing text or a code searches ICD-10-GM (code and title, accent- and umlaut-tolerant) in < 50 ms. Free-text diagnoses without a code are allowed, as is common in naturopathy. *Accept:* the code, catalogue version and text are stored together.

**Attachments.** Drag files onto the card or an entry, or scan from a folder that is watched. PDFs and images get an inline preview. *Accept:* the file is encrypted on disk; its SHA-256 matches after export.

**Closing treatment.** „Behandlung abschließen“ sets the Behandlungsende and shows the retention date. Reopening is allowed and logged.

**Patient access request.** Export → Art. 15 produces a ZIP with a readable PDF, a JSON file following the published schema, and all attachments, and writes an access-log entry. *Accept:* JSON validates against `schema/patient-export-v3.json`.

**Search everything.** Ctrl+Shift+F searches all entries (FTS5, German stemming via unicode61 + custom umlaut folding). Results open the card at the matching entry.

### 7.3 MVP scope boundaries

In scope: everything above, one workstation, multiple users taking turns, backup and restore, CSV import of patient master data. Out of scope until later phases: invoices, calendar, prescriptions, letters with templates (only plain PDF export), email sending, SoliPrax import (Phase 3).

## 8. Later modules

Each later module gets its own detailed spec section, like section 7, written at the start of its phase. The essentials are fixed here so that the Phase 1 data model does not block them.

### 8.1 Billing (Phase 4)

v0.5 is done when a practice can record services during the treatment, send a correct invoice in under a minute, see who has not paid, and hand its tax adviser a complete export. Decisions and reasons: [ADR-011](docs/adr/0011-billing.md).

**Terms.** A *service* is an item of the practice's own price list. A *performed service* is one service for one patient on one day. A *draft* can change at any time; an *invoice* never does.

**Data (schema v12, indexes in v13).** Money is in cents, quantities are whole numbers.

| Table | Content | Changes |
| --- | --- | --- |
| `service`, `service_version` | The practice's price list: number, text, fee, VAT kind, active | New version per change |
| `fee_schedule`, `fee_schedule_item` | Lists to compare with: Beihilfe (shipped), GebüH (imported) | Replaced as a whole |
| `performed_service`, `performed_service_version` | Date, number, text, quantity, fee, VAT kind | New version per change, until it is on an invoice |
| `invoice_draft` | Recipient, chosen services, diagnoses, texts | Freely, not audited |
| `invoice`, `invoice_line` | Everything as printed, the number, the hash of the PDF | Never |
| `payment` | Day, amount, way (transfer, card, direct debit), reference | Never; a mistake is reversed by a second row |
| `invoice_closing` | Not pursued any further, with the kind of reason | New row per decision |
| `dunning` | Level, day, fee, interest, the hash of the PDF | Never |

**States** are derived, never stored: Entwurf → Offen → Teilweise bezahlt → Bezahlt; Überfällig (due date passed); Storniert; Erledigt (closed without a full payment).

**Key workflows and acceptance criteria**

- **Record services.** On the card, by number or text, several at once, with the last visit's services as a proposal. *Accept:* three services in under 10 s without the mouse.
- **Create an invoice.** From the services not yet on an invoice; recipient, period and diagnoses can be changed; the preview is the later PDF. *Accept:* the issued PDF stays the same byte for byte after every later change to patient, practice or price list; two invoices can never get the same number; a failure while issuing uses up no number.
- **Cancel (Storno).** A document of its own with its own number, a reference to number and date of the original, and negative amounts. The services are free again. The word „Gutschrift“ is not used: in VAT law it means something else (UStAE 14.3). *Accept:* the original is unchanged and still readable.
- **Diagnoses on the invoice** are chosen per invoice, because insurers need them but not every patient wants them shown. They never appear in lists or exports.
- **Payments** by hand or from a bank statement (CAMT.053). An invoice number in the reference and the amount propose the match; nothing is booked without confirmation.
- **Dunning** in three levels with letters. The first reminder never costs anything; fees are 0 € unless the practice sets the cost of paper and postage ([BGH VIII ZR 95/18](https://gesetze.co/urteile/VIII_ZR_95-18)). Every invoice carries the notice consumers need for default after 30 days (§ 286 Abs. 3 BGB).
- **Exports:** invoice journal as CSV, Buchungsstapel for DATEV, data for a tax audit (Z3). None contains diagnoses.
- **Cost information** (§ 630c Abs. 3 BGB): a printable estimate and fee agreement, noted on the card.

**Rights.** The roles Inhaber and Abrechnung write invoices; Therapeut also records services. The role Abrechnung sees services, but no entries: it gets no diagnoses proposed from the record.

**Retention.** Invoices are kept 8 years from the end of the year. A record can only be deleted when the periods of the treatment record and of all its invoices and payments have ended.

**Not in v0.5:** cash (3.6), e-invoices (REQ-INV-4), billing centres, instalment plans, sale of goods from stock.

### 8.2 Calendar (Phase 5)

Details, tickets and decisions: [`docs/spec/phase-5-calendar.md`](docs/spec/phase-5-calendar.md).

- Day, week and month views; rooms and practitioners as resources; recurring series; opening hours and holidays (German public holidays per Bundesland).
- Appointment opens the patient card; a completed appointment proposes services for billing.
- Times are wall-clock times of the practice, overlaps only cause a warning, and every change is a new version.
- Past appointments are not part of the treatment record. They are deleted automatically, by default after 3 months.
- iCalendar export (read-only file) with times and „Belegt“ only; the Inhaber can switch on the name of the person (owner's decision of 2026-12-27, off by default, see phase 5 spec REQ-CAL-14). Reminders by email or SMS only with recorded consent (Phase 5b).

### 8.3 Prescriptions and products (Phase 6)

Details, tickets and decisions: [`docs/spec/phase-6-prescriptions.md`](docs/spec/phase-6-prescriptions.md).

- **Products:** a list kept by the practice (name, PZN, maker, form, package, „Abgabe“, intake text), versioned. The app ships none and guesses nothing.
- **Sheets:** „Privatrezept“ for the pharmacy and „Empfehlung“ for the patient, on A6, A5 or A4, from the list, as free text or as a Rezeptur. The preview is the later PDF; an issued sheet never changes, printing again opens the stored file. *Accept:* a sheet in under 30 seconds, an earlier one repeated in under 10 seconds without the mouse.
- **The one rule** concerns the product alone: prescription-only items (REQ-CAT-3). No doses, interactions or proposals (REQ-MDR-2, [ADR-013](docs/adr/0013-prescriptions.md)).
- **On the card** every sheet writes an entry of kind `Medikation`. It can be withdrawn with a reason and stays readable.
- **Applied products** can be noted with their batch number and found by it.
- **Selling products** is off by default: 7 % or 19 % VAT, only what may be sold outside pharmacies.
- **Rights:** Inhaber and Therapeut issue and see sheets. Abrechnung sees only what was sold.

### 8.4 Accounting and statistics (Phase 7)

Details, tickets and decisions: [`docs/spec/phase-7-accounting.md`](docs/spec/phase-7-accounting.md), design: [ADR-014](docs/adr/0014-accounting.md).

- EÜR (Einnahmen-Überschuss-Rechnung), expense receipts with attachments and e-invoices, AfA list, private-share calculation, export for DATEV.
- **No cash book,** also not of daily totals. Cash income is added by hand on the printed year sheet: a program that also writes invoices would otherwise be a cash register (REQ-KASSE-1). Monthly totals from a paper cash book only after a written yes of a tax adviser.
- **Year-end summary** with line, Kennzahl and amount of the Anlage EÜR, as a help for filling it in. openPrax transmits nothing to ELSTER.
- **No figure where a case is not covered:** openPrax names the case and refers to the tax adviser.
- **Rights:** Inhaber everything, Abrechnung records expenses but sees neither wages nor the year page.
- Statistics: revenue by month, service and payer type; new versus returning patients.

### 8.5 Multi-workstation (Phase 8)

- `openprax-server`: a small daemon on a practice PC or NAS, holding the SQLCipher database and exposing a mutual-TLS gRPC or HTTP API on the LAN only.
- Clients keep a read cache for speed; writes go through the server. Conflicts are rare because data is append-only; master-data edits use optimistic versioning.
- The single-workstation mode stays the default.

## 9. Security, backup, testing and releases

### 9.1 Key management

1. At setup, openPrax generates a random 256-bit **master key** (MK) that encrypts the database and wraps the attachment keys.
2. Each user's password is stretched with Argon2id into a key-encryption key that wraps a copy of MK. Changing a password rewraps; it never re-encrypts the data.
3. A **recovery key** (24-word or 32-character code) also wraps MK. It is printed once at setup with instructions to store it in the practice safe. Without a password and without the recovery key, the data is unrecoverable by design, and the UI says so plainly.
4. Optional: store the unlocked key in the OS keychain (Windows Credential Manager, macOS Keychain, Secret Service) for quick unlock on a single-user machine, only with an explicit opt-in.

### 9.2 Backup and restore

- Automatic encrypted backup (`age`) when the app closes and daily at a set time (P3-32), using SQLite's online backup API plus changed attachments.
- Retention: 7 daily, 4 weekly, 12 monthly copies. Targets: a local folder, a USB drive or a network share. Cloud targets only as already-encrypted files.
- Each backup is verified after writing (decrypt, integrity check, chain verification) and the result is shown in the status bar.
- „Wiederherstellung testen“ restores into a temporary directory to prove backups work; the UI nags if no test ran in 90 days.

### 9.3 Secure development

- `cargo-deny` (licences, advisories, banned crates) and `cargo-audit` in CI; dependency updates via Dependabot weekly.
- No `unsafe` outside vetted dependencies (`#![forbid(unsafe_code)]` in own crates). Sole exception: the Windows and macOS sleep notifications in `openprax-ui` (ADR-005).
- CycloneDX SBOM attached to every release; reproducible builds checked in CI.
- Releases signed with minisign; Windows binaries signed (SignPath Foundation offers free signing for OSS); macOS signed and notarized (Apple Developer Program, about €99/year).
- Threat model (STRIDE) in `docs/security/threat-model.md`, reviewed each phase. Vulnerability reporting via `SECURITY.md`.
- No patient data in logs, crash reports or test fixtures. Synthetic test data comes from a seeded generator (`xtask fake-data`).

### 9.4 Testing strategy

| Layer | Tooling | Target |
| --- | --- | --- |
| Domain rules | Unit tests, `proptest` | 90% line coverage in `openprax-domain` |
| Storage | Integration tests on real SQLCipher files; migration tests from every released schema | Every migration tested |
| Compliance | One test per REQ-ID (e.g. `req_doc_2_original_preserved`) | 100% of REQs covered |
| Documents | `insta` snapshot tests of rendered PDFs (text layer) | All templates |
| Importers | `cargo-fuzz` on ICD, CSV and SoliPrax importers | No panics in 1 h of fuzzing |
| UI | Slint testing backend; scripted end-to-end flows | Main workflows of section 7.2 |
| Performance | `criterion` benchmarks against section 4 budgets | CI fails on regression > 10% |
| Usability | Moderated tests with 3–5 Heilpraktiker per phase | Task success ≥ 90%, SUS ≥ 75 |

CI runs on GitHub Actions for all three platforms on every pull request.

### 9.5 Release process

- Semantic versioning. 0.x releases are explicitly marked as not yet for production patient data; 1.0 requires the *Legal review* items closed.
- Channels: nightly, beta, stable. Stable releases at most monthly, with a German changelog for practitioners.
- Schema migrations always create a backup first and can be tested with `openprax-cli migrate --dry-run`.
- Long-term support: each stable release receives security fixes for 12 months.

## 10. Roadmap and milestones

The patient-card MVP (v0.1) is planned for 2 May 2027 and v1.0 with full SoliPrax parity for 30 July 2028. The plan assumes about 12 hours per week from 16 November 2026. Dates are targets: a phase ends when its exit criteria are met, not when the calendar says so.

&#91;embedded content: openPrax roadmap · 9 phases, 4 release gates\]

P2 is highlighted because it is the first release practitioners can use; everything before it is groundwork, and everything after it adds modules on the same core.

**Exit criteria per gate**

1. **P0 done** — repo, licence, CI on 3 OSes green; ADR-001 (GUI) decided by measurement; legal-review list sent to advisors; glossary and threat model drafted.
2. **P1 done** — encrypted DB, users and roles, audit chain with `verify` command, backup and tested restore, all REQ-DS-1/2 and REQ-DOC-2 tests green.
3. **v0.1 alpha (end of P2)** — every workflow in 7.2 passes its acceptance criteria; performance budgets met on the reference dataset; one Heilpraktiker uses it with synthetic patients for a week.
4. **v0.2 beta (end of P3)** — signed installers on all 3 OSes; usability test with ≥ 3 Heilpraktiker (SUS ≥ 75); SoliPrax/CSV import; DSFA, TOM and Verfahrensdokumentation templates; *Legal review* of the documentation module closed. First real-data pilot practices.
5. **v0.5 billing (end of P4)** — GoBD-compliant invoices, Storno, payments, dunning, Z3 and DATEV exports; tax-advisor review passed.
6. **v1.0 (end of P8)** — all parity modules shipped; all *Legal review* items closed; 3 practices running openPrax in production for ≥ 3 months; 12-month security support committed.

**Effort estimate.** About 85 weeks × 12 h ≈ 1,000 hours to v1.0, roughly 40% of it on P0–P3. Additional contributors shorten P4–P8 most, because those modules are independent of each other once the core is stable.

## 11. Work-through backlog (Phases 0–4)

The tickets of Phases 5 to 7 are in [`docs/spec/`](docs/spec/README.md).

Work through these tickets in order; each is sized at 2–8 hours and ends with a merged pull request with tests. A ticket is done when its tests pass on all 3 OSes, the relevant REQ tests are green, and user-visible changes are in the changelog.

### Phase 0 — Foundations (4 weeks)

- [x] **P0-01** Create GitHub org/repo `openprax`, GPL-3.0-or-later `LICENSE`, `README` with intended purpose (REQ-MDR-1), `CONTRIBUTING`, `CODE_OF_CONDUCT`, `SECURITY.md`.
- [x] **P0-02** Cargo workspace with the 9 crates of 5.1 as empty skeletons; `rust-toolchain.toml`; `#![forbid(unsafe_code)]`; clippy pedantic config.
- [x] **P0-03** CI: build, test, clippy, rustfmt, cargo-deny, cargo-audit on Linux, Windows, macOS.
- [x] **P0-04** `xtask fake-data`: seeded generator for 20,000 synthetic patients and 400,000 entries (German names, addresses, plausible texts).
- [x] **P0-05** GUI spike in Slint: patient search list + scrolling 2,000-entry timeline; measure input latency and memory.
- [x] **P0-06** Same spike in Tauri 2 + Svelte; write ADR-001 with measurements and decide.
- [x] **P0-07** Domain glossary (German term → English code name), e.g. Karteikarte = `PatientRecord`, Eintrag = `Entry`, Behandlungsende = `treatment_end`.
- [x] **P0-08** Threat model v1 (STRIDE) and data-flow diagram in `docs/security/`.
- [ ] **P0-09** Legal-review list: every *Legal review* item of section 3, with the questions to ask a lawyer, tax advisor and data-protection officer. Send it out. Moved to P3-01.
- [ ] **P0-10** Interview 3 Heilpraktiker about their daily documentation; record pain points with SoliPrax or paper. Moved to P3-02.

### Phase 1 — Secure core (8 weeks)

- [x] **P1-01** `openprax-crypto`: master key generation, Argon2id KEK, key wrap/unwrap, recovery key encoding; property tests.
- [x] **P1-02** `openprax-store`: open/create SQLCipher DB, pragma setup (WAL, `synchronous=FULL`, `foreign_keys`), lock file against second writer.
- [x] **P1-03** Migration framework with forward-only migrations and a pre-migration backup hook.
- [x] **P1-04** Schema v1: `practice`, `user`, `audit_event`, `access_log`, `retention_rule`.
- [x] **P1-05** Audit hash chain: append API, triggers blocking UPDATE/DELETE, `verify` routine; tamper tests that flip one byte and expect detection.
- [x] **P1-06** Users and roles: create, password change (rewrap), deactivate; permission checks in `openprax-app`.
- [x] **P1-07** Session: unlock, auto-lock on idle, lock on OS sleep.
- [x] **P1-08** Encrypted attachment store: put/get by SHA-256, per-file keys, dedup.
- [x] **P1-09** Backup: online backup + `age` encryption, rotation (7/4/12), verification after write.
- [x] **P1-10** Restore and „Wiederherstellung testen“ into a temp directory.
- [x] **P1-11** `openprax-cli`: `init`, `backup`, `restore`, `verify`, `migrate --dry-run`.
- [x] **P1-12** UI shell: unlock screen, setup wizard with recovery-key printout, main window frame, theme, font scaling.
- [x] **P1-13** Logging with `tracing` to local files; a test that asserts no patient fields appear in logs.

### Phase 2 — Karteikarte MVP (12 weeks)

- [x] **P2-01** Schema v2: `patient`, `patient_version`, `treatment_case`, `entry`, `entry_version`, `diagnosis`, `attachment`, `consent`, `snippet`, `retention`.
- [x] **P2-02** Domain: patient master data validation (names, birth date, German postcode, phone, email).
- [x] **P2-03** Patient create/edit with version history and duplicate warning.
- [x] **P2-04** Patient search: prefix index on names, birth-date parsing, patient number; benchmark < 50 ms.
- [x] **P2-05** Patient list screen with filters and keyboard navigation.
- [x] **P2-06** Patient card layout: header with warnings, left column, timeline.
- [x] **P2-07** Timeline virtualization for long records; benchmark open < 100 ms.
- [x] **P2-08** Quick entry with kind prefixes and Ctrl+Enter.
- [x] **P2-09** Entry editor with Markdown-lite rendering and autosaved drafts.
- [x] **P2-10** Entry correction flow: new version, reason, „geändert am“ marker, history view with diff.
- [x] **P2-11** Snippets (Textbausteine): management screen and `#shortcut` expansion.
- [x] **P2-12** ICD-10-GM importer for the BfArM ClaML/CSV download; fuzz target.
- [x] **P2-13** Diagnosis picker with umlaut-tolerant search; free-text diagnoses; certainty flags.
- [x] **P2-14** Attachments: drag and drop, preview for PDF and images, watched scan folder.
- [x] **P2-15** Consents: record, revoke, show on card.
- [x] **P2-16** Full-text search with FTS5 over entries; jump to hit.
- [x] **P2-17** Command palette (Ctrl+K) and shortcut map; shortcut help overlay.
- [x] **P2-18** Treatment end, retention states and yearly review list (6.3).
- [x] **P2-19** Sperrung and deletion flow with tombstones; REQ-DS-4 tests.
- [x] **P2-20** Access log on open and export; viewer for the Inhaber role.
- [x] **P2-21** `openprax-docs`: Typst template for the Karteikarte PDF.
- [x] **P2-22** Art. 15 export (PDF + JSON + attachments ZIP); publish `schema/patient-export-v1.json`.
- [x] **P2-23** CSV import of patient master data with a column-mapping dialog.
- [x] **P2-24** Performance pass against all section 4 budgets on the reference dataset.
- [x] **P2-25** Accessibility pass: keyboard-only run-through, screen-reader labels, contrast check.
- [x] **P2-26** Release v0.1 alpha: unsigned builds, German quick-start guide, known-issues list.

### Phase 3 — Beta: installers, import, compliance templates (12 weeks)

Phase 3 ends with the v0.2 beta gate (section 10). Tickets P3-01 to P3-04 depend on people outside the project and have long lead times, so start them in the first week and work on the rest while waiting.

**Start early (external lead time)**

- [x] **P3-01** Legal-review list (carries over P0-09): `docs/legal-review.md` with every *Legal review* item of section 3 and 12.1 and the questions for lawyer, tax advisor and data-protection officer. Send it out; the documentation-module items (3.1–3.3, REQ-CAT-1) must be answered before v0.2.
- [ ] **P3-02** Practitioner contacts (carries over P0-10): interview 3 Heilpraktiker, find one to use v0.1 with synthetic patients for a week (v0.1 gate), and line up 3–5 for the P3-27 usability test.
- [ ] **P3-03** Signing accounts: apply to SignPath Foundation (Windows) and the Apple Developer Program; generate the minisign key pair and store all secrets as GitHub Actions secrets.
- [ ] **P3-04** SoliPrax data spike: get a trial installation and a user's permission for a sample, document the export and file formats in `docs/import/soliprax.md`, and answer the open question in 12.1. Prepared: steps and rules in `docs/import/soliprax.md`, reader and structure report (ADR-007).

**Close alpha gaps** (`docs/bekannte-probleme.md`)

- [x] **P3-05** Native file dialogs (open, save, choose folder) for attachments, exports, imports and backup targets; typed paths stay as a fallback.
- [x] **P3-06** In-app PDF preview for attachments (first pages rendered to images); an ADR if the renderer adds a native dependency.
- [x] **P3-07** User management screen for the Inhaber: create, assign role, reset password, deactivate; same permission checks as `openprax-cli`.
- [x] **P3-08** ICD-10-GM importer for the BfArM TXT format; extend the `icd` fuzz target.
- [x] **P3-09** Layout at 150–200% font size: fix clipped areas on all screens; screenshot tests at 100/150/200%.
- [x] **P3-10** Lock before OS sleep where the OS reports it (Windows power broadcast, macOS sleep notification, logind inhibitor on Linux).
- [x] **P3-11** UI end-to-end tests with the Slint testing backend for the workflows of 7.2 (spec 9.4).
- [x] **P3-12** `cargo-fuzz` target for the CSV importer (spec 9.4).

**Installers and release pipeline**

- [x] **P3-13** Linux packages: AppImage and .deb with desktop entry and icon; Flatpak manifest.
- [x] **P3-14** Windows MSI via `cargo-wix` with Start-menu entry and icon. Built in the release workflow on 2026-12-23; not yet installed on a real PC.
- [x] **P3-15** macOS .dmg with app bundle icon. Built in the release workflow on 2026-12-23; not yet opened on a real Mac.
- [ ] **P3-16** Signing in the release workflow: SignPath for Windows, codesign + notarization for macOS, minisign signatures for all artifacts; publish the public key in `SECURITY.md`. The release key and a reserve exist since 2026-12-25; they sign the update notice, which holds the hash of every package. SignPath and Apple are open.
- [ ] **P3-17** Supply chain: CycloneDX SBOM per release, Dependabot weekly updates, reproducible-build check in CI (spec 9.3). SBOM and reproducible build (linux-x86_64) work since 2026-12-24; Dependabot instead of Renovate since 2026-12-27 (no access for another app).
- [x] **P3-18** ARM64 builds for Linux and Windows (section 4). Built in the release workflow on 2026-12-24; not yet run on such a device.
- [x] **P3-19** Opt-in update check with signature verification (REQ-DS-3); ADR choosing Velopack or a minisign-verified download. Built as a signed notice without a download (ADR-010); active since 0.1.0-alpha.3.
- [ ] **P3-34** Update with one click (REQ-DS-3): notice on the start page, download, check against the signed hash, backup, replace, restart (ADR-015). Built for AppImage and MSI, .deb and .dmg are opened for installing. Active since 0.1.0-alpha.3. Open: a first update on a real Windows PC and a real Mac.

**SoliPrax import** (needs P3-04)

- [x] **P3-20** SoliPrax patient master data importer: parser for the formats found in P3-04, reusing the P2-23 column-mapping dialog; dry-run report; fuzz target. Reads the export `Patientendaten.xls`; other Excel, CSV and Access files go through the mapping dialog.
- [x] **P3-21** SoliPrax record import: entries keep their original dates, are marked „importiert“ and are authored by the importing user (REQ-DOC-1/2 tests). Reads the two files SoliPrax writes for one patient: the timeline (`.rps`) and the report according to Art. 15 DSGVO (PDF), one by one or a folder; compares them with the record and adds what is missing. Diagnoses come as text; the files hold no attachments, services or invoices.

**Compliance templates** (REQ-DS-5, REQ-GOBD-5)

- [x] **P3-22** Typst templates prefilled with practice data: records of processing (Art. 30), TOMs and DSFA (Art. 35).
- [x] **P3-23** Patient information notice (Art. 13) as a printable template; record on the card that it was handed out.
- [x] **P3-24** Verfahrensdokumentation template for the documentation module, extended in Phase 4 for billing.

**From the legal review** (`docs/legal-review.md`)

- [x] **P3-29** Chain-head anchoring (L-01): write the audit chain head hash into every backup manifest and every PDF export; `verify` reports when an older anchor no longer matches the chain.
- [x] **P3-30** Retention extension (L-03): extend a patient's retention deadline case by case with a mandatory reason, logged in the audit chain and shown on the card.

**Gaps found in review** (`docs/assumptions.md`)

- [x] **P3-31** Verify database and audit chain after every start in the background (about 13 s on the reference dataset, so not before the first screen); show findings on the start page and log the result.
- [x] **P3-32** Automatic backup when the app closes and daily (spec 9.2), with a visible warning when the target is missing or the last backup is too old.
- [ ] **P3-33** Delete the access log of a record together with the record, or keep it for a set time without a link to the person (legal review L-11; needs the answer of the data-protection officer).

**Gate**

- [ ] **P3-25** Threat model review for Phase 3 changes (installers, signing, update check, importers). Done on 2026-12-23 for everything but signing (P3-16) and the SoliPrax mapping (P3-20/21).
- [ ] **P3-26** Measure all section 4 budgets on the reference laptop; update `docs/performance.md`.
- [ ] **P3-27** Moderated usability test with ≥ 3 Heilpraktiker (task success ≥ 90%, SUS ≥ 75); fix the findings.
- [ ] **P3-28** Release v0.2 beta: signed installers on all 3 OSes, migration test from 0.1 data, German changelog, updated quick-start guide and known-issues list.

### Phase 4 — Billing (v0.5)

Started on 23 Dec 2026, before the Phase 3 gate: the parts of Phase 3 still open wait for people outside the project.

**Foundations**

- [x] **P4-01** Check the rules against primary sources, correct sections 3.4–3.6, ADR-011, this ticket list.
- [x] **P4-02** Domain: VAT kinds and rates, totals per rate, invoice numbers, states, reading amounts typed in German.
- [x] **P4-03** Fee schedules: ship the Beihilfe list, import a list of the practice's own (GebüH) as CSV.
- [x] **P4-04** Schema v12 with triggers, audit snapshots and the link to retention and deletion.
- [x] **P4-05** Price list of the practice: take over from a fee schedule, own services, fees, hints above the maximum amounts.
- [x] **P4-06** Record services on the card.

**Invoices**

- [x] **P4-07** Draft, preview and issue: number, frozen data and PDF in one transaction.
- [x] **P4-08** Invoice template (window envelope, insurers' fields, exemption texts, payment QR code).
- [x] **P4-09** Pages „Rechnungen“ and „Rechnung schreiben“.
- [x] **P4-10** Storno.

**Payments**

- [x] **P4-11** Payments by hand, open items, „Erledigt“.
- [x] **P4-12** Bank statement import (CAMT.053) with proposed matches.
- [x] **P4-13** Dunning letters in three levels, default interest from a table of base rates.

**Exports and compliance**

- [x] **P4-14** Invoice journal as CSV.
- [x] **P4-15** Data for tax audits (Z3: CSV with index.xml).
- [x] **P4-16** Buchungsstapel for DATEV.
- [x] **P4-17** Cost information with fee agreement (§ 630c Abs. 3 BGB), printable price list (§ 12 PAngV).
- [x] **P4-18** Verfahrensdokumentation, patient notice, records of processing and DSFA extended for billing; statement on REQ-KASSE-3.
- [x] **P4-19** Invoices in the Art. 15 export (schema v2) and in the record PDF.

**Gate**

- [x] **P4-20** Threat model review for billing and bank data.
- [x] **P4-21** Performance budgets with 100,000 invoices on the reference dataset.
- [x] **P4-25** Idle memory below 150 MB again: 136 MB. After a first backup of 100,000 files 180 MB instead of 215 MB; giving back the rest would need `malloc_trim`, which is `unsafe`.
- [x] **P4-26** Random salt in the payload hashes of the audit log, deleted with the row (threat model T39, schema v14). The check no longer keeps deleted rows in memory, and a file that comes back with another patient after a deletion is no false alarm any more.
- [x] **P4-27** Findings of two internal reviews before the merge (money and law, privacy and UI): 17 defects, each fixed with a test.
- [ ] **P4-22** Review by a tax adviser (L-15 to L-17, exports, Verfahrensdokumentation).
- [ ] **P4-23** Usability test of the billing workflows.
- [ ] **P4-24** Release v0.5.

## 12. Open questions, risks and sources

### 12.1 Open questions (Legal review)

- [x] Does recording a cash payment against an invoice (without a cash drawer) already make openPrax an electronic recording system under § 146a AO? Yes (BMF FAQ, section 3.6). Still open for the tax advisor: is „Erledigt“ without amount and way of payment harmless?
- [ ] May the GebüH numbers, titles and fee ranges be redistributed in an open-source app? Ask the DDH associations.
- [ ] Do the BfArM ICD-10-GM usage terms allow bundling the catalogue in GPL releases?
- [ ] Is the hash-chain design sufficient as tamper evidence under § 630f Abs. 1 S. 3 BGB and the GoBD? Lawyer + tax advisor.
- [ ] Which DSFA template and TOM list should ship, and does the project need its own data-protection statement for the website? Data-protection officer.
- [x] Can SoliPrax data be exported in a usable format (CSV, database file)? Master data yes, as Excel file (`docs/import/soliprax.md`). Record entries yes, one patient at a time (P3-21); services and invoices no.

### 12.2 Risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| One maintainer, part-time | Slips, project stalls | Small tickets; recruit 1–2 contributors at v0.1; documented architecture |
| Liability for data loss or legal errors | Practices harmed, reputational damage | GPL no-warranty clause; tested backups; *Legal review* gates; clear 0.x „not for production“ label until v0.2 |
| Lost password and recovery key | Practice loses all records | Forced recovery-key confirmation at setup; yearly reminder to check it |
| Slint gaps for complex forms and tables | UI work slows | ADR-001 spike in P0; UI layer isolated so it can be replaced |
| Low adoption (switching cost from SoliPrax) | Little impact | SoliPrax import in P3; pilot with associations and Heilpraktiker schools |
| Law changes (retention periods, KassenSichV, e-invoicing) | Rework | Rules as data; yearly compliance review each January |
| Code-signing costs | Install warnings on Windows and macOS | SignPath Foundation for Windows; Apple Developer fee covered by donations |

### 12.3 Sources

As of 4 November 2026.

- [SoliPrax on SoftGuide](https://www.softguide.de/programm/soliprax-abrechnungssoftware-fuer-heilpraktiker) — features, price, platform
- [SoliPrax on heise download](https://www.heise.de/download/product/soliprax-42010) — diagnoses catalogue, modules
- [§ 630f BGB overview (nexvyra)](https://nexvyra.de/fakten/dokumentationspflicht-630f-bgb) — 10-year retention, tamper-evident history, „Behandlungsakte“ since Feb 2026
- [IHK Karlsruhe: BEG IV](https://www.ihk.de/karlsruhe/fachthemen/steuerrecht/aktuelles/neuer-inhalt4-buerokratieentlastungsgesetz-6347138) — 8-year retention for booking records
- [IWW: TSE in practice software](https://www.iww.de/pfb/steuergestaltung/betriebspruefung-in-der-zahnarztpraxis-zertifizierte-technische-sicherheitseinrichtung-ztse-und-verfahrensdokumentation-f144326) and [IFK: registration duty for practice cash modules](https://www.ifk.de/print/pdf/node/16831)
- [sevdesk: Heilpraktiker invoices](https://sevdesk.de/ratgeber/buchhaltung-finanzen/rechnungen/rechnung-als-heilpraktiker/) — § 4 Nr. 14 UStG note, GebüH
- [E-invoicing for healthcare professions](https://kostenlose-erechnung.de/ratgeber/e-rechnung-arzt-physio-heilberufe/) — exemption for § 4 Nr. 14 services
- [BfArM: ICD-10-GM](https://www.bfarm.de/EN/Code-systems/Classifications/ICD/ICD-10-GM/_node.html) — free download, usage contract
- [Forvis Mazars: MDR software classification](https://www.forvismazars.com/de/en/who-we-are/news/press-media/newsletters/newsletter-healthcare/newsletter-healthcare-3-2025/klassifizierung-medizinischer-software) — intended purpose decides
- TMview trademark search for „openprax“ and „open prax“, run 4 Nov 2026
