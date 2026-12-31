# Glossary (P0-07)

German domain terms and their English names in code. UI text uses the German term;
identifiers, issues and docs use the English one.

| German (UI / law) | English (code) | Notes |
| --- | --- | --- |
| Praxis | `practice` | One practice = one data directory |
| Inhaber/in | `Role::Inhaber` | Practice owner; role names stay German in code |
| Therapeut/in | `Role::Therapeut` | |
| Empfang | `Role::Empfang` | Reception |
| Abrechnung | `Role::Abrechnung` | Billing staff |
| Patient/in | `patient` | Stable identity; master data in `patient_version` |
| Stammdaten | master data, `patient_version` | Versioned, append-only |
| Status (Aktiv, Inaktiv, Verstorben) | `PatientStatus` | Organisational only; „Inaktiv“ is computed on reading, from the last contact and the coming appointments, never stored |
| Letzter Kontakt | `last_contact` | Last entry or service that was not withdrawn, else the day the record was created |
| Verstorben | `patient_deceased` | Set and taken back by hand; changes no retention period |
| Karteikarte | `PatientRecord` | UI term for the record |
| Behandlungsakte | treatment record, `RecordClass::TreatmentRecord` | Legal term since 6 Feb 2026 (§ 630f BGB) |
| Eintrag | `Entry` / `entry` | One documented item on the Karteikarte |
| Eintragsart | `EntryKind` | Anamnese, Befund, Diagnose, Therapie, Verlauf, … |
| Korrektur / Änderung | correction, new `entry_version` | Never overwrites (REQ-DOC-2) |
| Behandlungsfall | `treatment_case` | Optional episode grouping |
| Behandlungsende | `treatment_end` | Starts the 10-year retention period |
| Aufbewahrungsfrist | retention period, `RetentionRule` | Data, not code |
| Verlängerung (der Aufbewahrung) | `RetentionExtension` | One record, with a reason, at most 30 years ahead |
| Aufbewahrungsstatus | `RetentionState` | Aktiv, Abgeschlossen, Gesperrt, Löschbar, Gelöscht |
| Sperrung | blocking, `RetentionState::Gesperrt` | Restricted processing (Art. 18/17 DSGVO) |
| Löschung | purge, `Op::Purge` | Only after retention ends; leaves a tombstone |
| Aufklärung | `EntryKind::Aufklaerung` | Informed-consent talk (§ 630e BGB) |
| Einwilligung | `consent` | |
| Datenschutz-Unterlagen | `ComplianceDoc` | Templates filled with the practice's data (P3-22 to P3-24) |
| Freigabe (der Patienteninformation) | `NoticeStatus::Approved` | Holds for exactly one wording |
| Anhang | `attachment` | Encrypted blob, named by SHA-256 |
| Textbaustein | `snippet` | `#shortcut` expansion |
| Zugriffsprotokoll | `access_log` | Who opened or exported what (REQ-DS-2) |
| Änderungsprotokoll | audit log, `audit_event` | Hash chain (spec 6.2) |
| Kettenkopf | chain head | Newest audit hash; called „Prüfwert des Änderungsprotokolls“ on PDFs |
| Notfallschlüssel | recovery key, `RecoveryKey` | Printed once at setup |
| Hauptschlüssel | master key, `MasterKey` | Encrypts all data |
| Schlüsselfach | key slot, `KeySlot` | Master key wrapped by a password or recovery key |
| Sicherung | backup | |
| Wiederherstellung | restore | |
| Rechnung | `Invoice` | Phase 4 |
| Storno | cancellation, `Cancellation` | Phase 4 (REQ-GOBD-1) |
| Leistung | service, `Service` | Phase 4 |
| GebüH | `gebueh` | Gebührenverzeichnis für Heilpraktiker |
| Preise aus | `FeeList`, proposed fee list | Where the prices come from while recording: price list, Beihilfe or an imported list; the last one used is proposed per patient |
| Mahnung | dunning letter, `Dunning` | Phase 4 |
| Termin | `Appointment` | Phase 5 |
| Kalender | calendar | The page with day, week, month and list; no appointment is part of the Behandlungsakte |
| Terminart | `AppointmentType` | Sets the length and the proposed services; its name is the title |
| Sperrzeit | blocked time, `Block` | Time without appointments (lunch, course, leave); „Belegt“ in the calendar file |
| Abwesenheit | absence | A person is away on some days; appointments in it are warned about |
| Serie | series | Repeated appointments with a preview; changes for „nur dieser Termin“ or „dieser und alle folgenden“ |
| Nachbereitung | follow-up, `follow_up` | Past appointments that are still open, or done without an entry or a service |
| Versäumter Termin | missed appointment | „nicht erschienen“ or cancelled late (24 hours, adjustable); a fact, never an invoice |
| Löschfrist (der Termine) | appointment deletion period | 3 months after the day by default, 1 to 12; kept longer only for a claim |
| Person ohne Akte | contact, `Contact` | Name and phone only; becomes a patient later or goes with the last appointment |
| Namen verbergen | hide names | Screen only; the calendar file is set separately |
| Kalenderdatei | calendar file, `.ics` | Times and „Belegt“; names only if the Inhaber switches them on (E-19, A-31) |
| Kalender auf dem Handy | calendar at a provider, `CalendarLink` | CalDAV, one way; times only unless names are chosen (REQ-CAL-19) |
| Tagesliste | day list | Printout of a day; only what is needed |
| Terminzettel | appointment slip | For the patient to take along |
| Rezept (Blatt) | sheet, `Sheet`; tables `prescription…` | Phase 6: a Privatrezept or an Empfehlung |
| Privatrezept | `SheetKind::Prescription` | Addressed to the pharmacy |
| Empfehlung | `SheetKind::Recommendation` | Addressed to the patient; no Verordnung for insurer or tax office |
| Rezeptur | `SheetItem::composition` | Prepared by the pharmacy |
| Produkt, Mittel | product, `Product` | An item of the practice's own list |
| Abgabe | supply status, `Supply` | Set by the practice, never derived |
| verschreibungspflichtig | prescription-only, `Supply::Rx` | § 48 AMG |
| PZN (Pharmazentralnummer) | `pzn` | 8 digits, the last one a check digit |
| Charge, Ch.-B. | batch, `batch` | Optional, for recalls |
| Mittel angewendet | applied product, `batch::applied_line` | A line of text in an entry `Medikation` |
| Mittel verkauft | sale, `Sale`; table `performed_product` | Off by default; a performed service with VAT |
| Berufsbezeichnung | profession, `user_profession` | Per account, else the one of the practice |
| Zurückziehen (eines Rezepts) | withdrawal, `prescription_withdrawal` | The sheet stays readable |
| Kassenbuch | cash book | Phase 7 |
| EÜR | module `euer` (Einnahmenüberschussrechnung) | Phase 7; lines and categories as data of the form |
| Beleg | receipt, `Receipt` | The file as it came in, with a running number |
| Eigenbeleg | own receipt, `OwnReceipt` | Written by the practice, because there is no bill |
| Buchung | booking, `BookingData`, `StoredBooking`; in the calendar `Booking` | An expense or other income, never a payment of an invoice |
| Storno einer Buchung | reversal, `reverse_booking` | A second booking with the opposite amounts |
| Anlage (Gegenstand) | asset, `AssetData` | What is written off over years; the form is „Anlage EÜR“ |
| Abschreibung (AfA) | depreciation, `Schedule` | Computed, never stored |
| Sammelposten, GWG | `AssetKind::Pool`, `AssetKind::LowValue` | § 6 Abs. 2, 2a EStG |
| E-Rechnung | `EInvoice` | UBL or CII; the XML is the bill |
| Verfahrensdokumentation | procedure documentation | GoBD template (REQ-GOBD-5) |
