# SoliPrax import: format analysis (P3-04)

Status: **master data come from the export `Patientendaten.xls`** (since
December 2026). The database itself is encrypted (Access, AES-128) with a
password that is not the login of the program. It is not read: rule 5.

## The export

`Patientendaten.xls` is an Excel 97 file (BIFF8) with one sheet. Row 1 holds
headings over groups of columns, row 2 the names of the 35 columns, then follows
one row per patient, and the last row holds only their number. The structure was
found out from names of columns, forms, counts and frequent codes, without
looking at contents. The reader is `openprax_app::soliprax`; it finds columns by
name. The test file `tests/fixtures/excel/patientendaten.xls` is invented.

Unused entries in the directory of the file are filled with `FF`, for which
`calamine` (its crate `cfb`) refuses it. `openprax_app::excel` empties them in
memory first.

| Column | Becomes |
| --- | --- |
| Anrede | sex (`Frau`, `Herr`, `Herrn`); a title goes into the note |
| Name, Vorname, Geburtstag | the same; the birthday may be missing |
| Straße, Ort (`PLZ Ort`) | address; the postcode may come from `R.-PLZ/Ort` |
| Mobil, Tel. privat, Tel. geschäftlich | the first one is the phone number, the others go into the note, like Fax |
| Email | e-mail |
| Cave | warnings (red banner) |
| Versicherung | insurer, unless `unbekannt` |
| Abrechnungsart | `PKV…` private, `Beihilfe…` Beihilfe, otherwise the default; also into the note |
| R.-…, Mobil and EMail (Rech.-Empf.) | note „Rechnung an“, if it is not the patient |
| Beruf, Verwandt, Hausarzt, Kontakt, letzte Behandlung, Datenschutzerklärung, Einverständnis, OnlineRechnung | note |
| Zustand | note, unless `aktiv` (seen: `aktiv`, `Barzahler`) |
| Monat, Alter | not needed, follow from the birthday |
| anything else (Rechnungseingangstext, Rechnungsausgangstext, Kopien) | not taken over; the dialog names the columns |

Assumptions:

- `PKV…` means insured privately; practices seem to name these codes themselves.
  It only decides whether a new invoice proposes the diagnoses.
- `Einverständnis: Ja` does not say to what and since when. It is no consent in
  openPrax, only a note.
- Seen in one export only. If columns are renamed in another version, the file
  is not recognised, and the general Excel import opens.
- Patients not seen for more than ten years are taken over, too. The note names
  the last treatment, if SoliPrax does; whether to keep them is up to the
  practice.

SoliPrax also writes `Behandlungen.csv`, `Behandlungsleistungen.csv` and
`Buchungen.csv`, without names of columns. The first one names only patients who
got an invoice, without birth dates. The dialog asks for `Patientendaten.xls`
instead. They could matter for taking over open invoices later.

## The record of one patient

Two files, each for one patient. Together they hold the record; neither is
complete alone. The structure was found out like that of the export above, in
one installation. Readers: `openprax_app::soliprax_report` and
`openprax_app::soliprax_disclosure`; `openprax_app::patient_file` compares them
with the record in openPrax. The files in `tests/fixtures/soliprax` are
invented.

### „Patientenakte Nachname, Vorname.rps“: the timeline

A stored report of the printing library the program uses (DevExpress
ExpressPrinting). It begins with eight numbers of four bytes, five of them the
places of the parts: name of the report, time of saving, a picture of the
pages (nearly the whole file), title and footer, table. Values follow the way
Delphi stores them: one byte for the type, then the value.

The title is „Patientenakte Nachname, Vorname“; a birth date is not in the
file. The table has one row per entry, the newest first, with three cells:

| Cell | Content |
| --- | --- |
| `TdxReportCellString` | date (`TT.MM.JJJJ`), no time |
| `TdxReportCellImage` | category, seen: `Therapieplan`, `Spontanbericht` |
| `TdxReportCellRichEditGraphicEx` | text, once plain and once as RTF |

Any other cell, order or type, and a file without the end of the table, is
refused as a whole.

### „Auskunft …“ (PDF): everything but the dates

The answer according to Art. 15 DSGVO: a letter, then labels (`Patient:`,
`Geburtsdatum:`, `Versicherung:`, `Abrechnungsart:`, `Rechnungsemfänger:`,
`Zusatzinfo:`), then headings in bold type: Anamnese, Spontanbericht, Gelenkter
Bericht, Klinische Untersuchung, Befunde, Therapien, Medikation,
Dauerdiagnose, Journal. The timeline is called Journal here and has no dates,
so it is not taken from this file.

### What becomes of them

| From | Becomes |
| --- | --- |
| Row of the timeline | entry on its day, without a time; the kind follows from the category, whose name stays in the text |
| Heading with text | one entry, „in SoliPrax ohne Datum, Stand …“, on the day the PDF was written |
| Birth date, address, insurance (PDF) | only into empty fields |
| Abrechnungsart, invoice address (PDF) | not taken over; they come with `Patientendaten.xls` |
| Pictures in texts | „[Bild]“, and a note before the import |

- A file goes to the patient with the same name. If there are several, or none,
  the user chooses; a birth date that differs forbids it.
- An entry is recognised by patient, day, category and text. The same file
  again adds nothing, a newer one only what is new. A text that was changed in
  SoliPrax comes as a further entry; nothing in openPrax is overwritten.
- What somebody typed in already, with the same words on the same day, is not
  added.
- Services and invoices are in neither file.

The rest of this page is about the database and stays for the case that a
practice knows its password, or the vendor names it.

## Rules

They follow from legal review L-20 and the clean-room rule in
`CONTRIBUTING.md`.

1. **Licence first.** Read the licence terms of the installation used (setup
   program, help menu, contract). If they forbid analysing the data files, stop
   and ask. Note the version and the relevant clauses below.
2. **The practice agrees**, and it runs the analysis on its own computer.
3. **Real records never leave the practice.** Not the database, not a copy, not
   a screenshot, and no field contents in issues, chats or AI tools. Only the
   structure report leaves, after someone has read it through. If the
   installation holds only invented test patients, this does not apply.
4. **Data only.** Do not open forms, reports, macros, queries or modules, not
   even to look something up. What the program shows on screen while it is used
   normally may be noted in our own words.
5. **No guessed or extracted passwords.** If the file asks for one that the
   practice does not know, stop and ask the vendor in writing.
6. The product database that comes with SoliPrax is not imported.

## Steps

1. Close SoliPrax. Copy the data folder to another folder **on the same
   computer**, and work only with the copy.
2. Look for `.mdb` and `.accdb` files. Such programs often come in two files:
   one with the program and one with the data. The program file then contains
   only links, which the report says.
3. Write the report:

   ```
   openprax-cli access-struktur kopie.mdb --nach bericht.md
   ```

   It asks for the password if there is one. The report lists tables, columns,
   types, how many values are filled in and how many differ, the form of the
   values (date, RTF, PDF …) and relationships, declared or likely. It contains
   no contents.
4. Look for the tables and columns in the list below. For columns of codes, get
   the values as well. Rare values are left out, and columns with many
   different values are refused:

   ```
   openprax-cli access-struktur kopie.mdb --werte TABELLE.SPALTE --tabelle SCHLUESSELTABELLE --nach bericht2.md
   ```

5. Read the reports through for names of people, also in the names of tables
   and columns. Then pass on the reports.
6. Delete the copy.

A folder of scans or documents next to the database counts, too: note its
structure and how files are named, with invented examples.

## Questions the report has to answer

| Question | Needed for | Answer |
| --- | --- | --- |
| Version of SoliPrax, file format, password? | reader | |
| Table of patients, its key, and the patient number people use | P3-20 | |
| Codes for sex and kind of insurance | P3-20 | |
| Several addresses, phone numbers or guardians per patient? | P3-20 | |
| Table(s) of record entries, link to the patient, date and time columns | P3-21 | |
| Kinds of entries and their codes → `EntryKind` | P3-21 | |
| Text format: plain, RTF, HTML? Unusual code pages? | P3-21 | |
| Diagnoses: own table? ICD code, year of the catalogue, certainty, side | P3-21 | |
| Files: inside the database, or in a folder with a path in a column? | P3-21 | |
| Who wrote an entry: is there a column for the user? | P3-21, A-08 | |
| Are deleted or changed entries kept and marked? | P3-21 | |
| Price list: table with number, text, fee and tax? GebüH numbers or own ones? | P4-05 | |
| Services given: table, link to patient and price list, day, quantity, fee; which are billed already? | P4-06 | |
| Invoices: table, number format, state (open, paid, cancelled), and are the printed ones kept as files? They stay in SoliPrax or as PDF (8 years, § 147 AO); only what is still open might be worth taking over | P4-09, P4-11 | |
| Last invoice number of the year, to continue counting | P4-07 | |

## What is ready

- `openprax_app::access_db`: reads `.mdb` (Access 97 to 2003) and `.accdb`,
  with password; structure report (ADR-007). Tested with synthetic files in the
  formats of Access 2000 and 2010.
- Import dialog: opens Access files directly, proposes the table with the
  patients, maps columns, checks every row, imports the master data.
- `openprax_app::rtf`: plain text from RTF.
- `Store::import_records` and `Store::import_attachment`: patients, entries,
  diagnoses and files with their original dates, marked as imported, all or
  nothing, repeatable without duplicates (schema v9).

## What is missing for the database until its format is known

- The mapping from SoliPrax tables to openPrax records.
- Codes: a sex stored as 1 or 2 is refused today instead of guessed.
- Decisions for the practice: entries without a date; patients not seen for
  more than ten years (without an end of treatment, no retention period runs);
  an imported record deleted after its retention would come back if an old file
  is imported again.
