# Phase 7: Accounting and statistics

Details for section 8.4 of the specification. Design: [ADR-014](../adr/0014-accounting.md). What is built is ticked in section 11.

- **Nothing here is tax advice.** Points marked **[StB]** need a tax adviser before release, **[RA]** a lawyer.
- **Numbers** for the registers are in `docs/spec/README.md`.
- **Sources** were read on 24 December 2026 unless marked otherwise. Section 3.10 lists what could not be verified.

## 1. Scope

Phase 7 is done when a practice can record every receipt within a minute, sees at any time what it has earned and spent, and at the end of the year gets a sheet that names the line and the value for each field of the Anlage EÜR.

**In**

- Receipts („Belege“): scan, photo, PDF and e-invoice, with a running number and kept unchanged
- Expenses and income that do not come from invoices („Ausgaben“, „Sonstige Einnahmen“), by hand, from a receipt or from the bank statement
- Income from invoices: taken from the existing payments, never entered twice
- Assets with depreciation („Anlagen“, AfA), low-value assets, Sammelposten
- Yearly flat rates and private shares: home office, own car, telephone and similar
- „Ausfüllhilfe Anlage EÜR“ with Anlage AVEÜR: line, Kennzahl (Kz) and amount per year, as PDF and CSV
- Locking a period („Festschreiben“) and closing a year („Jahr abschließen“)
- DATEV and tax audit export extended by expenses, assets and receipts
- Statistics („Auswertung“) on revenue, services, payers, patients and expenses

**Out**

- Transmission to ELSTER (3.1), VAT returns, income tax return, trade tax, balance sheets, double-entry bookkeeping
- Payroll; only the payments are booked
- Anlage SZ, Investitionsabzugsbetrag (§ 7g Abs. 1–4 EStG), buildings, vehicles leased to others, several businesses, financial years that differ from the calendar year. The program names these cases and refers to the tax adviser (REQ-ACC-16)
- Paying bills, online banking, OCR, automatic posting without a click
- Cash register, cash receipts, TSE (REQ-KASSE-1 and -2 stay)

### 1.1 Cash book: variants

The EÜR of a practice that takes cash is incomplete without the cash income. Yet openPrax writes invoices, and that makes any cash figure in it delicate (3.2).

| | Variant | Legal position | Judgement |
| --- | --- | --- | --- |
| **A** | No cash figure at all. The year sheet has an empty row „Bareinnahmen laut Kassenbuch (von Hand ergänzen)“ and says that the profit is incomplete without it | Safe | **Build now** |
| **B** | One total per month and VAT kind, carried over from the paper cash book („Übernahme aus dem Kassenbuch“). No patient, invoice, service or free text; a scan of the cash report is required | Matches what the AEAO describes for accounting programs; not decided for a program that also invoices | **Recommended for later**, only after a written yes of a tax adviser |
| **C** | Electronic cash book with daily values, opening and closing balance | FAQ 15 allows it for a pure cash book. In a program that also records services and bills them, the exception is doubtful. The practice would also have to enter it daily, unchangeably, and show it at a Kassen-Nachschau | No |
| **D** | Recording single cash payments, with TSE | A cash register: certified TSE, DSFinV-K export, receipts, notification to the tax office; its mere presence affects every user | No (REQ-KASSE-2) |

Section 8.4 used to plan a „cash book (daily totals only)“, i.e. variant C. In a small practice a daily total often is a single payment: with one cash patient on a day, the „total“ is that patient's payment. A total per month avoids this in most cases, and it is enough for the EÜR.

Variant B cannot be a switch: a function that can be activated counts as present (FAQ 11). It is either in the program for everyone or not at all. So it is a separate ticket at the end (P7-26) that is not merged before the answer.

## 2. Requirements

Each requirement gets a test with its ID (section 9.4). Amounts below assume a practice without input VAT deduction unless stated otherwise.

**Receipts**

- **REQ-ACC-1** Every receipt is kept as the file that was received or scanned, encrypted, unchanged, with a running number per year. *Accept:* the exported file has the same SHA-256 as the original; numbers have no gaps; the same file added twice is pointed out and stored once.
- **REQ-ACC-2** Adding a receipt is a record of its own, before anything is booked (GoBD Rz. 52, 84). It cannot be deleted; it can be put aside with a reason („Aussortieren“). *Accept:* the database refuses update and delete; a receipt put aside stays findable with name, time and reason.
- **REQ-ACC-3** openPrax reads e-invoices in the syntaxes UBL and CII, also when embedded in a PDF (ZUGFeRD/Factur-X), and shows them readably. The structured part counts, not the picture. *Accept:* sample files of both syntaxes propose payee, date, amount and tax; if the PDF text does not contain the total of the XML, a warning is shown; an unreadable file is still kept as a receipt.
- **REQ-ACC-4** After 10 days without a booking, a receipt is listed as „noch nicht gebucht“ (GoBD Rz. 47, 50). *Accept:* the list and the count on the tab change on day 11.

**Bookings**

- **REQ-ACC-5** Bookings are never changed or deleted; a mistake is reversed by a second booking and entered again. *Accept:* triggers refuse update and delete; the sum of booking and reversal is zero in every total.
- **REQ-ACC-6** Income from invoices comes only from `payment`. *Accept:* the income of a year equals the sum of the payments of that year to the cent, split by VAT kind; a statement entry booked as a payment cannot be booked again as other income.
- **REQ-ACC-7** No way of payment „bar“, neither in payments nor in bookings. Ways are transfer, card, direct debit and „privat ausgelegt“. *Accept:* the CHECK constraint refuses anything else; a test searches the interface texts for a cash entry.
- **REQ-ACC-8** Costs with special recording duties (gifts, entertainment; § 4 Abs. 7 EStG) have their own categories and required fields. *Accept:* entertainment without participants and occasion cannot be booked; 100 € appear as 70 € deductible and 30 € not deductible.
- **REQ-ACC-9** Payments count in the year they are made. Regularly recurring ones that are due **and** paid from 22 December to 10 January count in the year they belong to; the program computes this, it is no choice. VAT by direct debit counts on the day it was due, even if the bank books it later. *Accept:* the VAT prepayment for December 2026 paid on 8 January 2027 counts in 2026; a transfer on 11 January counts in 2027; a direct debit due on 10 January and booked on 14 January counts in 2026.
- **REQ-ACC-10** Mixed costs are split when booking; only the business share enters the EÜR. *Accept:* a telephone bill of 50.00 € with 30 % private use yields 35.00 €; both parts are visible.
- **REQ-ACC-11** Gross or net follows the year's setting for input VAT. *Accept:* 119.00 € at 19 % yields 119.00 € in Kz 280 without deduction, and 100.00 € in Kz 280 plus 19.00 € in Kz 185 with deduction.

**Assets**

- **REQ-ACC-12** Depreciation is computed from the asset data and never stored before the year is closed. *Accept:* a couch for 1,200.00 € bought on 15 April 2026 with 10 years: 90.00 € in 2026 and 120.00 € in 2027 linear; 270.00 € and 279.00 € degressive at 30 %; the sum over the whole life is exactly the cost.
- **REQ-ACC-13** The limits for low-value assets are checked against the net price, also in practices that book gross. *Accept:* 952.00 € gross at 19 % (800.00 € net) may be written off at once, 953.00 € may not. If delivery and payment fall into different years, the item goes into the asset register, because it counts in the year of delivery.

**Year**

- **REQ-ACC-14** The year sheet maps every category to form, block and Kz; line numbers come from a table per year that is shipped as data. *Accept:* room rent appears as line 39 for 2025 and line 40 for 2026, both Kz 150; for a year without a table the sheet shows Kz only and says that the line numbers are not known yet.
- **REQ-ACC-15** openPrax transmits nothing and says so on the sheet: the Anlage EÜR has to be sent electronically, for example with „Mein ELSTER“. *Accept:* the sentence is on the page and in the PDF.
- **REQ-ACC-16** Unsupported cases are named prominently, in the program and in its description (§ 87c Abs. 2 AO). *Accept:* the year page shows a warning, not a number, for: interest above 2,050 € that is not for assets, a change of the VAT regime within the year, more than one car, missing cash income.
- **REQ-ACC-17** Every value of the sheet can be opened down to the bookings and receipts behind it. *Accept:* for each line, the sum of the listed rows equals the value.
- **REQ-ACC-18** After locking, no payment and no booking can be added with a day or a tax year in the locked period. Reopening needs a reason and is audited. *Accept:* the database refuses the insert also when it bypasses the program.
- **REQ-ACC-19** Closing a year freezes its figures, the journal behind them and the PDF. *Accept:* the closed sheet stays the same byte for byte when a later version of openPrax computes differently; a second closing adds a new row and shows the differences.
- **REQ-ACC-20** Accounting data of a year can be deleted only as a whole and only after its retention period. *Accept:* refused one day before the end, possible one day after; receipts of assets that are still written off block it.
- **REQ-ACC-21** The figures are tested before every release, and the protocol is kept for five years (§ 87c Abs. 3 AO). *Accept:* the release workflow stores the report of the test cases as a release file.

**Statistics**

- **REQ-STAT-1** Statistics are computed on demand from billing and appointment data. They never read diagnoses, entries or attachments. *Accept:* the queries run on a database in which the clinical tables are empty and give the same result.
- **REQ-STAT-2** No evaluation per staff member. *Accept:* no figure is grouped by `author_id`.
- **REQ-STAT-3** On paper and in files, groups of fewer than 5 patients appear as „unter 5“, and their amount is added to „Übrige“. *Accept:* the hidden number cannot be computed from the totals shown.
- **REQ-STAT-4** Every chart has the same numbers as a table next to it. *Accept:* the page can be used completely by keyboard and screen reader without the chart.

## 3. Law

Confidence: *high* = read in the primary source; *medium* = primary source read, application to openPrax is our interpretation; *low* = secondary source or open question.

### 3.1 EÜR and ELSTER

| Rule | Source | Confidence |
| --- | --- | --- |
| Heilpraktiker are named among the freelance professions, so there is no duty to keep accounts as a trader; profit is income minus expenses | [§ 18 Abs. 1 Nr. 1](https://www.gesetze-im-internet.de/estg/__18.html), [§ 4 Abs. 3 EStG](https://www.gesetze-im-internet.de/estg/__4.html) | high |
| Income counts when received, expenses when paid. Regularly recurring ones shortly before or after the turn of the year belong to the year they concern | [§ 11 EStG](https://www.gesetze-im-internet.de/estg/__11.html) | high |
| „Shortly“ is ten days, for the due day as well as for the payment. The instructions apply it to VAT prepayments due and paid by 10 January; with a direct debit and a covered account, the due day counts | Instructions 2026, lines 18 and 59; BFH 16 Feb 2022, X R 2/21 (read in a summary) | high for VAT; medium for other costs such as rent **[StB]** |
| The due day of VAT does not move when 10 January is a weekend; the payment still has to be made by then | BFH 27 June 2018, X R 44/16; BFH 11 Nov 2014, VIII R 34/12 (read in summaries) | medium **[StB]** |
| The Anlage EÜR must be transmitted electronically. Exemption only on request in cases of hardship | [§ 60 Abs. 4 EStDV](https://www.gesetze-im-internet.de/estdv_1955/__60.html) | high |
| Forms and line numbers | [BMF 1 Sept 2026, Anlage EÜR 2026](https://www.bundesfinanzministerium.de/Content/DE/Downloads/BMF_Schreiben/Steuerarten/Einkommensteuer/2026-09-01-anlage-EUER-2026.pdf?__blob=publicationFile&v=4), [BMF 29 Aug 2025, Anlage EÜR 2025](https://www.bundesfinanzministerium.de/Content/DE/Downloads/BMF_Schreiben/Steuerarten/Einkommensteuer/2025-08-29-anlage-EUER-2025.pdf?__blob=publicationFile) | high |

**Line numbers move every year.** A new line in 2026 moves „Waren“ from line 27 to 29 and every later line by one. The Kennzahlen stayed the same. Kz are unique only within a block, so the key is (form, block, Kz). The files of the BMF also hold the forms for partnerships (Anlagen SE, AVSE), which use the same Kz with other lines.

**ERiC**, the official C library for transmission ([licence text for release 41, published by a software maker](https://help.scopevisio.com/en/articles/467538-licence-agreement-eric-release-41); [developer page](https://www.elster.de/elsterweb/infoseite/entwickler)):

- free of charge, but binary only and only for electronic tax returns
- may be distributed only as part of one's own product; no sublicensing, no transfer of the right to third parties
- needs registration and a manufacturer ID, which can be blocked
- obliges the maker to follow minimum versions, give support and show data protection notices

These terms do not fit GPL-3.0-or-later, under which everybody may pass on and change the whole program (*medium*, **[RA]** if ever wanted). **Decision: no transmission.** „Mein ELSTER“ takes the values by hand; typing one page of figures once a year is acceptable.

**Duties of program makers.** [§ 87c AO](https://www.gesetze-im-internet.de/ao_1977/__87c.html) demands correct processing within the stated scope, a prominent note on unsupported cases, a test before every release, and test protocols kept for five years. Whether it covers a free program that only prepares figures is open (*low*, **[RA]**). REQ-ACC-16 and -21 follow it anyway, because it costs little.

### 3.2 Cash

| Rule | Source | Confidence |
| --- | --- | --- |
| Covered are „elektronische oder computergestützte Kassensysteme oder Registrierkassen“; accounting programs are expressly not | [§ 1 Abs. 1 KassenSichV](https://www.gesetze-im-internet.de/kassensichv/__1.html) | high |
| Accounting programs only take over cash income and expenses, „ggf. täglich saldiert“, that were recorded in a cash register, cash book or cash report | [AEAO zu § 146a](https://ao.bundesfinanzministerium.de/ao/2026/Abgabenordnung/Vierter-Teil/Zweiter-Abschnitt/Erster-Unterabschnitt/Paragraf-146a/inhalt.html) | high |
| A program for invoices that *can* record cash payments has a cash register function, also when it must be activated first | [BMF FAQ](https://www.bundesfinanzministerium.de/Content/DE/FAQ/FAQ-steuergerechtigkeit-belegpflicht.html), „Anwendungsbereich“ 4 and 11 | high |
| An electronic cash book is not covered if it serves „ausschließlich“ to document daily or closing values. If it also documents services „und deren Abrechnung“, it is | Same, question 15 | high for the text; **medium for openPrax**, which records services and bills them **[StB]** |
| Only the part with the cash function is affected, not the whole program | Same, question 2 | high |
| Cash income and expenses must be recorded daily; single recording also for EÜR; the balance must be checkable at any time | [§ 146 Abs. 1 AO](https://www.gesetze-im-internet.de/ao_1977/__146.html), [AEAO zu § 146](https://ao.bundesfinanzministerium.de/ao/2026/Abgabenordnung/Vierter-Teil/Zweiter-Abschnitt/Erster-Unterabschnitt/Paragraf-146/inhalt.html) Nr. 2.1, 3 | high |
| Only those obliged to keep accounts need a cash book; others may collect all cash receipts in order plus a cash report | AEAO zu § 146, Nr. 1, 3 | high |

**New law of 21 December 2026** ([BGBl. 2026 I Nr. 412](https://www.recht.bund.de/bgbl/1/2026/412/VO.html), Art. 1 to 8 read; the consolidated AO on the web does not show it yet):

- **§ 146b AO (Kassenpflicht)** also covers freelancers, with a Gesamtumsatz under § 19 Abs. 2 UStG above 100,000 € and cash turnover of 12,000 € or more; applied to periods after 31 December 2027. Exempt healing treatments do not count toward that turnover, so most practices stay outside.
- **§ 146c AO** contains the ban on advertising or distributing non-compliant cash systems commercially („gewerbsmäßig“), from 2027. It stood in § 146a Abs. 1 Satz 5 before. Whether a free open-source program acts „gewerbsmäßig“ is open; openPrax should not rely on it.
- **The Kassen-Nachschau** moves from § 146b to § 146d in 2027 and to § 146e in 2029. Our documents should name it without the number.
- **§ 147 Abs. 2 AO** is new (3.6).

**Consequence.** Without any cash figure openPrax is on safe ground. Variant B rests on the accounting-program passage of the AEAO; its restrictions (month, no reference, no text) are chosen so that a single payment cannot be recorded in a usable way. The paper cash book stays the primary record in every variant.

### 3.3 Depreciation

| Rule | Source | Confidence |
| --- | --- | --- |
| Linear; in the first year one twelfth less for each full month before the purchase | [§ 7 Abs. 1 EStG](https://www.gesetze-im-internet.de/estg/__7.html) | high |
| Degressive for movable assets bought after 30 June 2025 and before 1 January 2028: up to three times the linear rate, at most 30 %. Changing to linear is allowed, back is not | § 7 Abs. 2, 3 EStG | high |
| Electric cars bought in the same period: 75/10/5/5/3/2 % | § 7 Abs. 2a EStG | high |
| Up to 800 € net: written off at once; above 250 € in a register | [§ 6 Abs. 2 EStG](https://www.gesetze-im-internet.de/estg/__6.html) | high |
| Low-value assets and Sammelposten count in the year of purchase or delivery, not of payment; § 4 Abs. 3 Satz 3 EStG applies both rules and depreciation to the EÜR | § 6 Abs. 2, 2a, § 4 Abs. 3 Satz 3 EStG | high |
| The limits use the net price, whether or not input VAT is deducted; the limit for gifts uses the price with VAT that is not deducted | R 9b Abs. 2 EStR ([handbook 2025](https://esth.bundesfinanzministerium.de/esth/2025/A-Einkommensteuergesetz/II-Einkommen-2-24b/4a-Umsatzsteuerrechtlicher-Vorsteuerabzug-9b/Paragraf-9b/inhalt.html)) | high |
| In the year of disposal only the part of the year before it counts; the rest is deducted as remaining book value, but nothing for assets in a Sammelposten | R 7.4 Abs. 8 EStR, § 6 Abs. 2a Satz 3 EStG, instructions 2026, line 39 | high; counting full months is ours **[StB]** |
| After a change to linear the remaining value is spread over the remaining months | § 7 Abs. 3 EStG, example in [H 7.4 EStH 2025](https://esth.bundesfinanzministerium.de/esth/2025/A-Einkommensteuergesetz/II-Einkommen-2-24b/3-Gewinn-4-7i/Paragraf-7/inhalt.html) | high |
| Older degressive rates, for assets taken over: 25 % and 2.5 times the linear rate for 2020 to 2022, 20 % and twice for 1 April to 31 December 2024 | [Overview in the same handbook](https://esth.bundesfinanzministerium.de/esth/2025/B-Anhaenge/Anhang-01/I-1/inhalt.html) | high |
| Sammelposten: above 250 € to 1,000 € net, one fifth per year for five years, one choice for all such assets of a year | § 6 Abs. 2a EStG | high |
| Computers, peripherals and software: a life of one year may be assumed, fully deductible in the year of purchase; still listed in the Anlage AVEÜR. Low-value assets are not listed there | BMF 22 Feb 2022, BStBl I S. 187, as cited in the instructions 2026 | high |
| Special depreciation up to 40 % (bought before 2024: 20 %) in the year of purchase and the four after it, if the previous year's profit was at most 200,000 € and business use is at least 90 % | [§ 7g Abs. 5, 6 EStG](https://www.gesetze-im-internet.de/estg/__7g.html) | high for the text; 90 % from the instructions **[StB]** |
| An asset register is required | § 4 Abs. 3 Satz 5 EStG | high |
| Usual lives: practice furniture 10 years, electrotherapy devices 8, sterilisers 8, ultrasound 5 | [AfA table Gesundheitswesen](https://www.bundesfinanzministerium.de/Content/DE/Standardartikel/Themen/Steuern/Weitere_Steuerthemen/Betriebspruefung/AfA-Tabellen/AfA-Tabelle_Gesundheitswesen.html) (names „Praxen von Heilpraktikern“) | high |
| Car 6 years, office furniture 13, fridge 10, mobile phone 5, safe 23 | [AfA table AV](https://www.bundesfinanzministerium.de/Content/DE/Standardartikel/Themen/Steuern/Weitere_Steuerthemen/Betriebspruefung/AfA-Tabellen/Ergaenzende-AfA-Tabellen/AfA-Tabelle_AV.html) | high |

A treatment couch is not in the sector table. „Praxiseinrichtungen“ (10 years) is the obvious proposal (*medium*, **[StB]**). Lives are proposals with their source, never fixed.

### 3.4 Mixed costs, car, home office

| Rule | Source | Confidence |
| --- | --- | --- |
| Only the business share is entered | Instructions 2026 | high |
| Gifts up to 50 € per person and year; entertainment 70 % with place, day, participants, occasion and amount; meals 28 €/14 € | [§ 4 Abs. 5](https://www.gesetze-im-internet.de/estg/__4.html) EStG, instructions 2026, lines 63–65 | high |
| Home office as the centre of all work: actual costs or 1,260 € a year; otherwise 6 € per day, at most 1,260 € | § 4 Abs. 5 Nr. 6b, 6c EStG | high |
| Car in business assets, over 50 % business use: 1 % of the list price per month or a logbook; at 50 % or less the actual private share | Instructions 2026, line 20 | high for the text **[StB]** |
| Private car used for work: 0.30 € per kilometre driven | Instructions 2026, line 72 | high |
| Home to practice: 0.38 € per kilometre of distance from the first kilometre in 2026; in 2025 0.30 € for the first 20 and 0.38 € from the 21st; at most 4,500 € unless an own or provided car is used | Instructions 2025 and 2026 | high |

**Decision.** openPrax covers the simple cases: home office flat rates, private car by kilometres, commuting, meals, percentages. For a car in the business assets it stores the amount the practice or tax adviser has determined, with the method as text. It keeps no logbook: an electronic one has requirements of its own that were not researched.

### 3.5 VAT

| Rule | Source | Confidence |
| --- | --- | --- |
| Input VAT on purchases for exempt services is not deductible | [§ 15 Abs. 2 Nr. 1 UStG](https://www.gesetze-im-internet.de/ustg_1980/__15.html) | high |
| Without deduction, expenses are entered gross in their line, otherwise net, with the tax in Kz 185 | Instructions 2026, line 58 | high |
| Small business: up to 25,000 € in the previous and 100,000 € in the current year; the receipt that exceeds the limit is already taxed normally. Exempt healing treatments do not count | [§ 19 UStG](https://www.gesetze-im-internet.de/ustg_1980/__19.html), instructions 2026, line 12 | high |

**Important for almost every practice.** Kleinunternehmer enter their *complete* income in line 12 (Kz 111), with the exempt healing treatments again as a „davon“ in line 13 (Kz 119). By the wording, a practice that only does healing treatments has a Gesamtumsatz of 0 € and is therefore a Kleinunternehmer too. Its income would then belong in lines 12 and 13, not in line 16 (Kz 103). The setting „Kleinunternehmer“ from Phase 4 does not answer this, because such practices had no reason to set it. So the year page asks for it explicitly (*medium*, **[StB]**).

Partial deduction (healing and taxable services side by side) needs a split per purchase, § 15 Abs. 4 UStG. openPrax offers per line „Vorsteuer abziehbar: ja / nein / Betrag“ and computes no ratio **[StB]**.

### 3.6 Receipts, scanning, retention

| Rule | Source | Confidence |
| --- | --- | --- |
| Booking receipts 8 years, books and records 10, other documents 6; from the end of the year; not before the assessment period has ended | [§ 147 Abs. 1, 3, 4 AO](https://www.gesetze-im-internet.de/ao_1977/__147.html) | high |
| Incoming invoices 8 years | [§ 14b UStG](https://www.gesetze-im-internet.de/ustg_1980/__14b.html) | high |
| From 1 January 2027: reproductions of paper receipts must match visually, digital documents in content; available at all times and machine-readable | § 147 Abs. 2 AO as amended by BGBl. 2026 I Nr. 412, Art. 1 Nr. 6; also for older documents (Art. 5) | high |
| Paper may be destroyed after scanning, unless another rule demands the original; photos by phone are fine; no signature or time stamp needed; colour where it matters | [GoBD](https://ao.bundesfinanzministerium.de/ao/2026/Anhaenge/BMF-Schreiben-und-gleichlautende-Laendererlasse/Anhang-33/inhalt.html) (version of 14 July 2025) Rz. 130, 136–141 | high |
| The procedure must be documented: who, when, what, quality check, errors | GoBD Rz. 136 | high |
| Received electronic documents stay in the received format. For e-invoices the structured part is enough, unless the picture holds more | GoBD Rz. 119, 131 | high |
| Text from OCR must be checked and kept too | GoBD Rz. 130 | high; a reason not to build OCR |
| Non-cash transactions within ten days is harmless; booking by the end of the following month if receipts are secured before | GoBD Rz. 47, 50, 52 | high |
| Files in a folder alone are not „unchangeable“ | GoBD Rz. 110 | high; an argument for the encrypted store |

openPrax recommends keeping the originals of contracts, official documents and asset purchases. It never claims that scanning makes paper superfluous in every case **[StB]**.

**Finding for Phase 4 [StB].** `payment` rows are treated as booking receipts (8 years). The EÜR itself, its journal and the asset register may be „Aufzeichnungen“ with 10 years. The frozen journal of a closed year (REQ-ACC-19) keeps the income list without patient names, so that deleting a record does not damage the books.

### 3.7 E-invoices

- Every business in Germany must be able to receive e-invoices since 1 January 2025. There are no exceptions, not for Kleinunternehmer and not for exempt professions; the FAQ names doctors as an example. An e-mail inbox is enough ([BMF FAQ e-Rechnung](https://www.bundesfinanzministerium.de/Content/DE/FAQ/e-rechnung.html), questions 3, 8, 12). *High.*
- There is no duty to process them electronically. Reading them is therefore a convenience, but an XML without a viewer is unreadable for people, so REQ-ACC-3 is worth it.
- In hybrid files the XML counts, not the picture (question 12a). *High.*

### 3.8 Statistics and data protection

- Purpose limitation and data minimisation (Art. 5 Abs. 1 lit. b, c GDPR). Managing one's own practice is covered by „Verwaltung von Systemen und Diensten im Gesundheits- und Sozialbereich“ in [§ 22 Abs. 1 Nr. 1 lit. b BDSG](https://www.gesetze-im-internet.de/bdsg_2018/__22.html). *Medium* **[RA]**.
- [§ 6 GDNG](https://www.gesetze-im-internet.de/gdng/__6.html) allows statistics with health data, but only for institutions of professions with state-regulated training ([§ 2 Nr. 7](https://www.gesetze-im-internet.de/gdng/__2.html)). The Heilpraktiker permission is probably none. So openPrax does not rely on it. *Medium* **[RA]**.
- There is no legal minimum group size for a practice's own figures. Official labour statistics use 3 as the standard ([Bundesagentur für Arbeit](https://statistik.arbeitsagentur.de/DE/Navigation/Grundlagen/Rechtsgrundlagen/Statistische-Geheimhaltung/Statistische-Geheimhaltung-Nav.html), known only from a search summary). The 5 in REQ-STAT-3 is our own, stricter choice.
- Evaluations per employee touch [§ 26 BDSG](https://www.gesetze-im-internet.de/bdsg_2018/__26.html). Not built.

### 3.9 Needs a tax adviser before release

1. Variant B of the cash book (3.2), in writing
2. Lines 12/13 or 16 for a practice with only healing treatments (3.5)
3. The mapping of all categories (section 4.1)
4. Ten-day rule for costs other than VAT
5. Retention: 8 or 10 years for bookings, payments and the asset register
6. Depreciation test cases, § 7g Abs. 5, disposals
7. Whether „privat ausgelegt“ is acceptable for small amounts paid from the private purse
8. Accounts for expenses in SKR03/SKR04
9. Wording of the working instruction for scanning

### 3.10 Not verified

- The original ERiC contract; only a copy published by a software maker was read
- SKR03/SKR04 numbers for expenses and whether the lists may be shipped (DATEV material)
- BSI TR-03138 (RESISCAN) and the requirements for electronic logbooks
- Whether proposing categories or lines touches the Steuerberatungsgesetz; the BGH decision in L-21 concerns the law on legal services only
- The full text of the court decisions on the ten-day rule (only summaries were read), and decisions on scanned receipts
- Whether free distribution is „gewerbsmäßig“ (§ 146c AO)
- Anlage EÜR 2027: it does not exist yet; the forms of the last two years came in August and September

## 4. Data

### 4.1 Categories and lines

Categories are shipped as data in `openprax-catalogs` (`data/euer/categories.tsv`, `lines-2025.tsv`, `lines-2026.tsv`), like the Beihilfe list. The database stores only the stable key of a category. Practices cannot add categories in this version; they add their own words in „Text“.

| Key | Label | Block, Kz | Line 2025 / 2026 |
| --- | --- | --- | --- |
| `goods` | Waren und Naturheilmittel zum Weiterverkauf | 25, 100 | 27 / 29 |
| `services` | Fremdleistungen, Labor | 25, 110 | 29 / 30 |
| `staff` | Löhne, Sozialabgaben | 25, 120 | 30 / 31 |
| `low_value` | Geringwertige Wirtschaftsgüter | 25, 132 | 36 / 37 |
| `rent` | Miete und Nebenkosten der Praxis | 25, 150 | 39 / 40 |
| `telecom` | Telefon, Internet | 25, 280 | 43 / 44 |
| `travel` | Übernachtung, Reisenebenkosten | 25, 221 | 44 / 45 |
| `training` | Fortbildung | 25, 281 | 45 / 46 |
| `advice` | Steuerberatung, Rechtsberatung, Buchführung | 25, 194 | 46 / 47 |
| `equipment_rent` | Miete und Leasing von Geräten | 25, 222 | 47 / 48 |
| `repair` | Reparatur, Wartung | 25, 225 | 48 / 49 |
| `fees_insurance` | Beiträge, Gebühren, Versicherungen | 25, 223 | 49 / 50 |
| `it` | Software, laufende EDV-Kosten | 25, 228 | 50 / 51 |
| `supplies` | Arbeitsmittel, Bürobedarf, Porto, Fachliteratur | 25, 229 | 51 / 52 |
| `waste` | Entsorgung | 25, 226 | 52 / 53 |
| `shipping` | Verpackung und Transport | 25, 227 | 53 / 54 |
| `advertising` | Werbung, Website | 25, 224 | 54 / 55 |
| `interest_assets`, `interest_other` | Schuldzinsen | 25, 232 / 234 | 55, 56 / 56, 57 |
| `vat_paid` | Umsatzsteuer ans Finanzamt | 25, 186 | 58 / 59 |
| `other` | Übrige, z. B. Praxisbedarf zum Verbrauch **[StB]** | 25, 183 | 60 / 61 |
| `gifts` | Geschenke | 25, 164 / 174 | 62 / 63 |
| `entertainment` | Bewirtung | 25, 165 / 175 | 63 / 64 |
| `car_lease`, `car_fixed`, `car_other` | Kfz-Leasing; Steuer und Versicherung; sonstige Fahrtkosten | 25, 144 / 145 / 146 | 68–70 / 69–71 |
| `asset`, `pool` | Anlage; Sammelposten (only the depreciation and the input VAT count) | 25, 130, 131 / 137 | 33, 32, 37 / 34, 33, 38 |
| `income_exempt` | Sonstige Einnahmen ohne Umsatzsteuer, z. B. Zuschüsse | 20, 103 or 111 | 16 or 12 |
| `income_taxed` | Sonstige Einnahmen mit Umsatzsteuer | 20, 112 and 140, or 111 | 15 and 17, or 12 |
| `vat_refund` | Umsatzsteuer vom Finanzamt | 20, 141 | 18 |
| `asset_sale` | Verkauf einer Anlage | 20, 102 and 140, or 102 | 19 and 17 |
| `withdrawal`, `deposit` | Privatentnahme; Privateinlage: neither income nor expense | 29, 122 / 123 | 106, 107 / 107, 108 |

For goods the number moved by two, from „services“ to „car_other“ by one. The table files are checked against the forms in P7-02, and by a second person.

Yearly items without a payment (home office Kz 162/172 and 163, meals Kz 171, private car Kz 147, commuting Kz 142/176, private car use Kz 106, other private use Kz 108, further withdrawals Kz 122 and deposits Kz 123) are in `year_item`. Meals were planned as a category of bookings; but only flat rates per day are deductible, never a bill (§ 4 Abs. 5 Satz 1 Nr. 5 EStG).

**Private use.** A line can have a private part, also for low-value assets. A line for an asset or the Sammelposten cannot: the depreciation runs on the full cost, and private use is a yearly item (Kz 108). Otherwise the Anlage AVEÜR would not match the bill.

### 4.2 Tables

| Table | Content | Changes |
| --- | --- | --- |
| `receipt` | Running number, kind, original name, hash of the file | Never |
| `receipt_closing` | Put aside with a reason, or taken back | New row per decision |
| `booking`, `booking_line` | Day, payee, way; per line category, gross, tax, private part, required details | Never; a mistake is reversed by a second row |
| `booking_receipt` | Which receipts belong to a booking | Only added |
| `booking_draft` | What is being typed | Freely, not audited |
| `asset`, `asset_version` | Name, cost, method, life | New version per change, until its first year is locked |
| `asset_extra`, `asset_disposal` | Special depreciation per year; sale, scrapping, withdrawal | Never; reversed by a second row |
| `tax_year_version` | Answers for a year: small business, input VAT, GWG or Sammelposten | New version per change |
| `year_item` | Flat rates and private shares with their basis | Never; reversed by a second row |
| `period_lock` | Locked until which day, with a reason when reopened | New row per decision |
| `year_close` | Frozen figures, journal and PDF | New row per closing |

**Derived, never stored:** state of a receipt (Neu, Gebucht, Aussortiert), depreciation, book values, all totals, the content of an e-invoice (read again from the file).

### 4.3 SQL sketch

```sql
-- Schema v17 (P7-06): accounting (spec 8.4, ADR-014).
--
-- Bookings and receipts are append-only. There is no way of payment "cash"
-- (REQ-KASSE-1). Money is in cents. Income from invoices is not repeated here:
-- it is read from `payment`.

CREATE TABLE receipt (
    id          TEXT PRIMARY KEY,
    -- Counts in the order of adding, without gaps (GoBD Rz. 68, 69).
    year        INTEGER NOT NULL,
    no          INTEGER NOT NULL CHECK (no > 0),
    kind        TEXT NOT NULL CHECK (kind IN ('scan', 'file', 'e_invoice', 'own')),
    received_on TEXT NOT NULL,
    name        TEXT NOT NULL,
    sha256      TEXT NOT NULL UNIQUE REFERENCES blob (sha256),
    created_at  TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id),
    UNIQUE (year, no)
) STRICT;

CREATE TABLE receipt_closing (
    id         TEXT PRIMARY KEY,
    receipt_id TEXT NOT NULL REFERENCES receipt (id),
    kind       TEXT NOT NULL CHECK (kind IN ('discarded', 'restored')),
    reason     TEXT NOT NULL,
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id),
    CHECK (kind = 'restored' OR reason <> '')
) STRICT;
CREATE INDEX receipt_closing_receipt ON receipt_closing (receipt_id);

CREATE TABLE booking (
    id          TEXT PRIMARY KEY,
    day         TEXT NOT NULL,
    -- The year it counts in; differs from `day` only by the ten-day rule.
    tax_year    INTEGER NOT NULL,
    party       TEXT NOT NULL,
    text        TEXT NOT NULL,
    -- Positive: paid by the practice. Negative: received.
    gross       INTEGER NOT NULL CHECK (gross <> 0),
    way         TEXT NOT NULL CHECK (way IN ('transfer', 'card', 'direct_debit', 'private')),
    bank_key    TEXT NOT NULL,
    reverses_id TEXT UNIQUE REFERENCES booking (id),
    created_at  TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id),
    CHECK (way <> 'private' OR bank_key = ''),
    CHECK (tax_year = CAST(substr(day, 1, 4) AS INTEGER)
        OR (tax_year = CAST(substr(day, 1, 4) AS INTEGER) - 1 AND substr(day, 6) <= '01-10')
        OR (tax_year = CAST(substr(day, 1, 4) AS INTEGER) + 1 AND substr(day, 6) >= '12-22'))
) STRICT;
CREATE INDEX booking_year ON booking (tax_year, day);
CREATE INDEX booking_bank_key ON booking (bank_key) WHERE bank_key <> '';

CREATE TABLE booking_line (
    booking_id  TEXT NOT NULL REFERENCES booking (id),
    line        INTEGER NOT NULL CHECK (line > 0),
    category    TEXT NOT NULL CHECK (category <> ''),
    gross       INTEGER NOT NULL CHECK (gross <> 0),
    vat_percent INTEGER NOT NULL CHECK (vat_percent BETWEEN 0 AND 100),
    -- Tax contained in `gross`, and the part of it that is deducted.
    vat         INTEGER NOT NULL,
    input_tax   INTEGER NOT NULL CHECK (abs(input_tax) <= abs(vat)),
    -- Part of `gross` that is not business.
    private     INTEGER NOT NULL CHECK (abs(private) <= abs(gross)),
    -- Required details as JSON (participants, occasion, recipient).
    details     TEXT NOT NULL,
    PRIMARY KEY (booking_id, line)
) STRICT;
CREATE INDEX booking_line_category ON booking_line (category, booking_id);

CREATE TABLE booking_receipt (
    booking_id TEXT NOT NULL REFERENCES booking (id),
    receipt_id TEXT NOT NULL REFERENCES receipt (id),
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (booking_id, receipt_id)
) STRICT;
CREATE INDEX booking_receipt_receipt ON booking_receipt (receipt_id);

CREATE TABLE asset (
    id         TEXT PRIMARY KEY,
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;

CREATE TABLE asset_version (
    asset_id      TEXT NOT NULL REFERENCES asset (id),
    version       INTEGER NOT NULL CHECK (version > 0),
    -- Group of the Anlage AVEÜR.
    kind          TEXT NOT NULL CHECK (kind IN ('car', 'office', 'other', 'intangible', 'pool')),
    name          TEXT NOT NULL CHECK (name <> ''),
    booking_id    TEXT REFERENCES booking (id),
    acquired_on   TEXT NOT NULL,
    cost          INTEGER NOT NULL CHECK (cost > 0),
    method        TEXT NOT NULL CHECK (method IN
                    ('linear', 'declining', 'one_year', 'electric_car', 'pool', 'none')),
    months        INTEGER CHECK (months > 0),
    -- Percent of the declining method; year of the change to linear.
    percent       INTEGER CHECK (percent BETWEEN 1 AND 30),
    linear_from   INTEGER,
    -- Taken over from earlier books: value at the start of this year.
    opening_year  INTEGER,
    opening_value INTEGER,
    valid_from    TEXT NOT NULL,
    author_id     TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (asset_id, version),
    CHECK ((opening_year IS NULL) = (opening_value IS NULL)),
    CHECK ((method = 'declining') = (percent IS NOT NULL))
) STRICT;

-- asset_extra, asset_disposal, tax_year_version and year_item follow the same
-- pattern (append-only, `reverses_id` or versions).

CREATE TABLE period_lock (
    id           TEXT PRIMARY KEY,
    locked_until TEXT NOT NULL,
    reason       TEXT NOT NULL,
    created_at   TEXT NOT NULL,
    author_id    TEXT NOT NULL REFERENCES user (id)
) STRICT;

CREATE VIEW locked_until AS
SELECT coalesce((SELECT locked_until FROM period_lock ORDER BY rowid DESC LIMIT 1), '') AS day;

CREATE TABLE year_close (
    id             TEXT PRIMARY KEY,
    tax_year       INTEGER NOT NULL,
    content        TEXT NOT NULL,
    journal_sha256 TEXT NOT NULL REFERENCES blob (sha256),
    pdf_sha256     TEXT NOT NULL REFERENCES blob (sha256),
    created_at     TEXT NOT NULL,
    author_id      TEXT NOT NULL REFERENCES user (id)
) STRICT;

-- --- Rules -----------------------------------------------------------------

CREATE TRIGGER period_lock_back_needs_reason BEFORE INSERT ON period_lock
WHEN NEW.locked_until < (SELECT day FROM locked_until) AND NEW.reason = ''
BEGIN SELECT RAISE(ABORT, 'reopening a period needs a reason'); END;

CREATE TRIGGER booking_period_open BEFORE INSERT ON booking
WHEN NEW.day <= (SELECT day FROM locked_until)
  OR NEW.tax_year || '-12-31' <= (SELECT day FROM locked_until)
BEGIN SELECT RAISE(ABORT, 'the period is locked'); END;

CREATE TRIGGER payment_period_open BEFORE INSERT ON payment
WHEN NEW.day <= (SELECT day FROM locked_until)
BEGIN SELECT RAISE(ABORT, 'the period is locked'); END;

CREATE TRIGGER booking_reverses_the_same BEFORE INSERT ON booking
WHEN NEW.reverses_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM booking b WHERE b.id = NEW.reverses_id AND b.reverses_id IS NULL
      AND b.gross = -NEW.gross AND b.day = NEW.day AND b.tax_year = NEW.tax_year AND b.way = NEW.way)
BEGIN SELECT RAISE(ABORT, 'a reversal mirrors one booking'); END;

-- One entry of a bank statement is either a payment or a booking, once.
CREATE TRIGGER booking_bank_entry_once BEFORE INSERT ON booking
WHEN NEW.bank_key <> '' AND (
    EXISTS (SELECT 1 FROM booking b WHERE b.bank_key = NEW.bank_key
              AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id))
 OR EXISTS (SELECT 1 FROM payment p WHERE p.bank_key = NEW.bank_key
              AND NOT EXISTS (SELECT 1 FROM payment r WHERE r.reverses_id = p.id)))
BEGIN SELECT RAISE(ABORT, 'the bank entry is already booked'); END;

-- --- Append-only, deletion of a whole tax year ------------------------------

CREATE TABLE book_purge_guard (tax_year INTEGER PRIMARY KEY) STRICT;

CREATE TRIGGER booking_no_update BEFORE UPDATE ON booking
BEGIN SELECT RAISE(ABORT, 'booking is append-only'); END;
CREATE TRIGGER booking_no_delete BEFORE DELETE ON booking
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard WHERE tax_year = OLD.tax_year)
BEGIN SELECT RAISE(ABORT, 'booking is append-only'); END;
-- … the same pair for every table above.

DROP VIEW blob_use;          -- plus receipt.sha256, year_close.journal_sha256 and .pdf_sha256
DROP TRIGGER blob_no_delete; -- also allowed with a row in book_purge_guard
```

The part above was run in an empty in-memory SQLite 3.51 with stub tables for `user`, `blob` and `payment`: ten-day rule, lock, reversal, double bank entries and guarded deletion behave as described. It was not run against the real schema.

Notes for the implementation:

- **A payment needs the mirror of `booking_bank_entry_once`**: a statement entry that was booked as other income must not become a payment. One entry may still pay several invoices, so the check only looks at `booking`.
- **`gross` of a booking equals the sum of its lines.** SQLite cannot check this per row; the store does, and the audit check of the background job verifies it.
- **Dropping `blob_use`** needs `blob_no_delete` dropped first and created again afterwards.
- **Numbers of receipts** get the same kind of trigger as `invoice_number_follows`.
- **Audit:** one entry in `SNAPSHOTS` per audited table; lines nested in the booking as with invoices; versions with the key `"<id>:<version>"`. Drafts and guards are not audited.
- **Locking and purging do not collide:** the lock only refuses inserts.

### 4.4 Income from existing payments

For each payment of the year, `divide` (from `bookkeeping.rs`) splits the amount by VAT kind. Then:

| Setting of the year | healing | standard, reduced | small_business | Excess, reminder costs |
| --- | --- | --- | --- | --- |
| Kleinunternehmer | Kz 111, also in 119 | not expected: warning | Kz 111 | Kz 111, also in 119 |
| Normal taxation | Kz 103 | net Kz 112, tax Kz 140 | not expected: warning | Kz 103 |

The last column is an assumption **[StB]**. A change of the regime within a year is not computed (REQ-ACC-16).

### 4.5 Bank statement

Today only credits are returned, everything else is counted (assumption A-19). Phase 7 changes this:

- `camt.rs` returns debits too: day, amount, payee, reference, key. The payee is the creditor, not the own account.
- **The rule stays: only what is booked is stored.** An unbooked debit is never written anywhere, not even as a hash. It therefore appears again when the same statement is read again.
- Debits appear in a section of their own, only for people with `RecordExpenses`. They start collapsed behind „12 Abbuchungen anzeigen“, because a mixed account also shows private life.
- Category and private share are proposed from the last booking with the same payee. That is a query, not a stored rule.
- A receipt is proposed when amount and payee match, or the amount and a date within 30 days.
- Credits that fit no invoice can be booked as other income or as a refund (negative expense).
- Changes to the Verfahrensdokumentation and to A-19 are part of P7-27.

### 4.6 Retention

- `RecordClass::Books` (10 years) for bookings, assets, locks, closings; `BookingRecord` (8 years) for receipts.
- **Everything of a tax year is deleted together**, after the longest period. Deleting receipts two years earlier would leave bookings without proof. The period starts at the end of the year in which the last booking was entered or the year was closed, whichever is later.
- A year stays as long as one of its assets is still written off, plus the period.
- Deleting is always a decision of the Inhaber on the page „Fristen“, with the note that an open tax assessment extends the period.
- Purging a patient does not touch accounting. The journal in `year_close` holds date, invoice number, amounts and VAT kind, but no names.

### 4.7 DATEV and tax audit export

- The Buchungsstapel gets one row per booking line, expense account against bank or private account. The accounts per category are entered on the settings page, as the ten accounts of Phase 4 are. **They are empty at first:** the SKR03/SKR04 numbers for expenses could not be verified. Without them the export of expenses is refused with a list of the missing accounts, while the export of invoices works as before.
- The tax audit data gets tables for bookings, lines, receipts, assets, depreciation and locks. Receipt files are added only on request, named by their number.
- Private parts are exported as amounts, without the reason.

## 5. Statistics

All figures are computed when the page opens, for a chosen year and the year before.

| Figure | Basis | For |
| --- | --- | --- |
| Einnahmen je Monat | Payments by day, stacked by VAT kind | Inhaber, Abrechnung |
| Rechnungen je Monat | Issued minus cancelled | Same |
| Offene Posten nach Alter | Not due, up to 30, 60, 90 days, older | Same |
| Zahlungsdauer | Median days from invoice to full payment, per quarter | Same |
| Leistungen | Number and amount per service, the 20 most frequent, the rest as „Übrige“ | Inhaber |
| Kostenträger | Revenue per kind of insurance | Inhaber |
| Neue und wiederkehrende Patienten | Per month; new = first performed service ever | Inhaber |
| Ausgaben je Kategorie, vorläufiges Ergebnis | Bookings and depreciation so far | Inhaber |

Limits that must be visible on the page:

- The kind of insurance is the one of today, not of the day of the invoice.
- Deleting records after their retention period changes earlier years. The closed year sheet does not change.
- After an import, „new“ patients are wrong for the first months, because earlier treatments are missing.
- „Vorläufiges Ergebnis“ is not the taxable profit and has no cash income.

**Not built:** diagnoses, age, sex, place of residence, success of treatments, rankings of patients, figures per employee, comparison with other practices, forecasts.

**Charts in Slint.** Slint has no chart element. A small component `BarChart` draws up to 24 bars as `Rectangle` in a fixed height; the lengths are computed in Rust as numbers from 0 to 1. Lines with `Path` are not needed; the project does not use `Path` yet, so it would have to be tried first.

- Next to it a table with the same numbers. The chart is hidden from screen readers, the table is not.
- Series differ by pattern or label, not only by colour. Colours come from the existing palette; new ones must be added to the reviewed list of `a11y_check.rs`.
- Labels are texts in fixed boxes with `overflow: elide`; at 200 % only every second month is labelled.

## 6. Screens and keyboard

Two new entries in the navigation: „Buchhaltung“ and „Auswertung“. They appear only with the right for them.

| Tab of „Buchhaltung“ | Content |
| --- | --- |
| „Belege“ | Left: list with number, date, name, state; filter „Noch nicht gebucht (3)“. Right: preview and the form „Ausgabe buchen“ |
| „Buchungen“ | Journal of a period; search by payee, category, amount; „Zurücknehmen“; „Sonstige Einnahme“ |
| „Anlagen“ | List with cost, book value and depreciation of the year; „Verkauft oder ausgemustert“ |
| „Jahr“ | Questions of the year, checks, lines of the Anlage EÜR, „Festschreiben“, „Jahr abschließen“, PDF and CSV |

The bank statement stays where it is („Rechnungen“, tab „Kontoauszug“) and gets the section „Abbuchungen“. So one file is read once, for both directions.

**Workflows**

- **Record a receipt.** Drop a file, choose one, or scan into the watched folder (`scan_inbox.rs`, with a second folder for receipts). *Accept:* a PDF bill is booked in under 60 s without the mouse; an e-invoice from a known payee in under 15 s.
- **Expense without a receipt.** „Eigenbeleg erstellen“ makes a small PDF with reason, amount and name. *Accept:* it gets a receipt number like any other.
- **Bank statement.** For each debit: category, private share, receipt, „Buchen“. *Accept:* ten debits from known payees in under two minutes; nothing is booked by opening the file.
- **Purchase of an asset.** When the category is „Anlage“, or a net price above 800 € is entered for equipment, the form asks for method and life and shows the depreciation of the first years. *Accept:* the asset appears without a second form.
- **End of the year.** The tab „Jahr“ lists what is missing: receipts not booked, bookings without a receipt, questions not answered, cash income to add by hand. *Accept:* each item opens the place where it is solved; the sheet can be printed with open items, but then says so.
- **Close.** Shows the difference to the last closing, asks once, writes figures, journal and PDF in one transaction. *Accept:* a failure leaves nothing behind.

**Keyboard.** `Ctrl+Shift+E` „Ausgabe buchen“ and the commands „Beleg hinzufügen“, „Buchungen“, „Anlagen“, „Jahr“, „Auswertung“ in the palette; to be checked against the shortcuts of Phases 5 and 6. In the form: `Ctrl+Enter` books and moves to the next receipt, `Esc` returns to the list, arrow keys choose in lists. Amounts accept „1.234,56“ and simple sums such as „12,50+3“.

**Rules for Slint** (from Phases 2–4)

- A text in nested layouts reports the wrong height when it wraps. Every row therefore sets its height explicitly, for example `height: max(2.4rem, text.preferred-height + 0.8rem)`, and long texts in lists are elided.
- `TextEdit` gets a fixed height; lists get `padding-right: 18px` for the scroll bar.
- Below `Screen.narrow` preview and form stand below each other.
- All sizes in `rem`; screenshots at 100, 150 and 200 % for every tab (P7-30).
- Click targets are `Pressable`; every input has an `accessible-label`.

## 7. Rights

New permissions in `role.rs`:

| Permission | Allows | Inhaber | Abrechnung | Therapeut | Empfang |
| --- | --- | --- | --- | --- | --- |
| `RecordExpenses` | Receipts, bookings, debits of the bank statement | yes | yes | no | no |
| `Accounting` | Year page, assets, locking, closing, exports with expenses, bookings of the category „Löhne“ and of private withdrawals | yes | no | no | no |
| `Statistics` | All figures of section 5 | yes | no | no | no |

- With `Billing` alone, a person sees only the first four figures of section 5.
- A person without `Accounting` sees bookings for wages as „nur für den Inhaber“, without payee and amount. The bank section shows debits only by name and amount until booked, so wages may be visible there. The page says so, and the practice can keep the statement import to the Inhaber.
- Opening a receipt is not logged per view. Exports are logged before the file is written, as in Phase 4.

## 8. Performance

Reference data on top of the 100,000 invoices: 50,000 bookings with 60,000 lines over ten years, 40,000 receipts (6 GB), 500 assets. A practice with 40 expenses a month would need 100 years for that.

| Metric | Budget |
| --- | --- |
| List of receipts not booked yet; journal of a year (5,000 bookings) | < 200 ms |
| Open a receipt of 1 MB with preview | < 300 ms |
| Save a booking | < 30 ms |
| Add a receipt of 5 MB (encrypt, hash, store) | < 300 ms |
| Read an e-invoice, also from a PDF | < 200 ms |
| Read a statement with 500 credits and 500 debits, with proposals | < 1.0 s |
| Year sheet from 10,000 payments and 5,000 bookings | < 1.0 s |
| Statistics page, year and previous year | < 1.0 s |
| Close a year with journal and PDF | < 2.0 s |
| Export a year with expenses, without receipt files | < 1.0 s |

The year sheet and the statistics run in the background, with the page usable meanwhile. The existing budgets for payments must hold with the two new triggers.

These budgets are proposals; nothing was measured. For comparison: exporting a year of invoices takes 125–185 ms today (`docs/performance.md`).

## 9. Threats

For `docs/security/threat-model.md`, heading „Accounting (P7-28)“, T63 to T74.

| # | STRIDE | Threat | Mitigation |
| --- | --- | --- | --- |
| T63 | D/E | A crafted e-invoice or PDF attacks the reader | Safe Rust; no DTD, no external entities; limits as for CAMT (50 MiB, depth 40); limits for unpacked streams; fuzz targets `einvoice` and `pdf_embedded`; reading fails without losing the file |
| T64 | S/T | A forged bill: XML and picture differ, or the bank account was exchanged | The XML is shown readably, differences in the total are pointed out; openPrax pays nothing; a changed IBAN of a known payee is **not** detected in this version, because IBANs are not stored |
| T65 | T/R | Expenses are changed, back-dated or invented | Append-only, running numbers, day of entry next to day of payment, lock, audit chain; bookings without a receipt are listed |
| T66 | I | Private debits and wages become visible to staff | Collapsed section, `RecordExpenses`, nothing unbooked is stored; wages only for `Accounting`. The remaining gap is named in section 7 |
| T67 | D | Originals are thrown away although the scan is unreadable | Preview before saving, note on what to keep, working instruction in the Verfahrensdokumentation; backups include receipts |
| T68 | T | Wrong tax figures through an outdated table or an error in the program | Tables per year with source; no line numbers for unknown years; test cases checked by a tax adviser; frozen results; „keine Steuerberatung“ on the sheet |
| T69 | I | Receipts contain data of patients (laboratory bills) | Encrypted like attachments; hint when adding; not part of the statistics; the export of receipt files is a separate choice with a warning |
| T70 | I | Exported year data lies unencrypted on the disk | Log entry before writing, hint in the dialog, no names of patients in the journal |
| T71 | I | Statistics reveal individuals | REQ-STAT-1 to -3; no filter by patient features |
| T72 | R | openPrax is used as a cash register through a free-text field | No way „bar“; hint in the form; the declaration in the documentation says that cash must not be entered as text. It cannot be prevented completely |
| T73 | T/E | Text from bills acts as code in PDF, CSV or DATEV | The protections of T36 apply to the new files, with tests |
| T74 | D | Deleting a tax year removes files still used elsewhere | `blob_use` is checked by the database; test with one file as attachment and as receipt |

## 10. Decisions for the owner

Work continues with the assumption meanwhile.

| # | Question | Recommendation | Assumption meanwhile |
| --- | --- | --- | --- |
| 1 | Cash income in the EÜR: not at all (A), or monthly totals from the paper cash book (B)? | B, but only with a written yes of a tax adviser | **A**. P7-26 is not merged |
| 2 | Drop the cash book planned in 8.4 (daily totals)? | Yes | Yes |
| 3 | Transmission to ELSTER? | No, help for filling in only | No |
| 4 | May the role Abrechnung record expenses? | Yes, without wages and year page | Yes |
| 5 | Should Abrechnung see statistics? | Only the four billing figures | Same |
| 6 | Should private debits be hidden permanently, by storing a hash? | No, nothing unbooked is stored | Not stored |
| 7 | Own categories for practices? | Not in the first version; the mapping would no longer be checked | Shipped categories only |
| 8 | Car in the business assets: compute 1 % rule and logbook? | No, enter the amount of the tax adviser | Entry by hand |
| 9 | Keep receipts 10 instead of 8 years, together with the bookings? | Yes, simpler and consistent; reason noted in the record of processing | 10 years, together |
| 10 | Who maintains the table of lines every autumn? | A yearly ticket after publication of the forms (August/September), checked by two people | Yearly ticket |
| 11 | Pay a tax adviser for the test cases and the mapping? | Yes; without it, release only as „Vorschau“ | Built, marked „Vorschau“ |
| 12 | Read e-invoices with an own reader or a library? | Own reader (below) | Own reader |

**On 12.** Needed are about 15 fields, read-only. `quick-xml` is already used for bank statements. `hayro-syntax` 0.7.2 is already in `Cargo.lock` through the PDF preview; it exposes the document's object table, so embedded files should be reachable (seen in its source, not tried). Alternatives on crates.io: `en16931-formats` 0.15.0 (MIT/Apache-2.0, Rust 1.88, brings `lopdf` and `roxmltree`; its version numbers rise quickly) and `einvoice-pdf` 0.4.0 (MIT, needs Rust 1.99; openPrax has 1.92). None of these libraries was tested or reviewed.

**Other assumptions to record**

- The calendar year is the tax year, and there is one business.
- A booking belongs to exactly one bank entry; collective debits are split into lines.
- Fees that a card provider keeps back are booked by hand.
- Suppliers are free text, not master data.
- The practice keeps the bank statement file itself (A-27 stays).

## 11. Backlog

Each ticket 2–8 hours, in build order. „Shared“ names files that several tickets change; those tickets should not run at the same time. Every ticket that changes something visible also touches `CHANGELOG.md` (one line, conflicts are trivial).

**Foundations**

- [x] **P7-01** Decisions and law: ADR-014, corrections in sections 2, 3.6 and 8.4, assumptions, legal review, question list for the tax adviser.
- [x] **P7-02** Categories and lines 2025 and 2026 as data, with a test against the figures of the forms.
- [x] **P7-03** Depreciation as pure functions: linear, degressive with change, one year, electric car, Sammelposten, special depreciation, disposal.
- [x] **P7-04** Year rules as pure functions: ten days, private share, entertainment, gifts, home office, kilometres, meals.
- [ ] **P7-05** Permissions `RecordExpenses`, `Accounting`, `Statistics`.
- [ ] **P7-06** Schema v17 with triggers, audit snapshots, `blob_use`, purge guard and lock on payments.

**Receipts and bookings**

- [ ] **P7-07** Store and session: receipts, numbers, putting aside, own receipts.
- [ ] **P7-08** Store and session: bookings with lines, drafts, reversal, bank entry only once.
- [ ] **P7-09** Page shell „Buchhaltung“ with empty tabs, navigation, commands, shortcuts.
- [ ] **P7-10** Tab „Belege“ with preview, drop, watched folder and booking form.
- [ ] **P7-11** Tab „Buchungen“ with search, reversal and other income.
- [ ] **P7-12** Read e-invoices (UBL, CII) with fuzz target.
- [ ] **P7-13** E-invoices embedded in PDF; readable view; warning on differences.
- [ ] **P7-14** Debits in the bank statement reader, extended fuzz target.
- [ ] **P7-15** Match debits with receipts and earlier bookings; section „Abbuchungen“.

**Assets and year**

- [ ] **P7-16** Store and session: assets, special depreciation, disposal, opening values.
- [ ] **P7-17** Tab „Anlagen“ and the question when booking a purchase.
- [ ] **P7-18** Year calculation: income from payments, expenses, depreciation, year items, list of open points.
- [ ] **P7-19** Tab „Jahr“ with questions, lines and the rows behind each value.
- [ ] **P7-20** PDF „Ausfüllhilfe Anlage EÜR“ with Anlage AVEÜR and asset register; CSV.
- [ ] **P7-21** Lock, reopen, close with frozen journal.
- [ ] **P7-22** DATEV and tax audit export with expenses, assets and, on request, receipt files.
- [ ] **P7-23** Retention and deletion of a tax year.

**Statistics**

- [ ] **P7-24** Queries and small-number rule.
- [ ] **P7-25** Page „Auswertung“ with `BarChart`, tables, PDF and CSV.

**Behind Legal review**

- [ ] **P7-26** Monthly totals from the cash book (variant B). Only after a written yes; otherwise closed.

**Compliance and gate**

- [ ] **P7-27** Documents of the practice: accounting, working instruction for scanning, bank debits, declaration on cash, record of processing, DSFA; quick-start guide, known problems.
- [ ] **P7-28** Threat model review for accounting and statistics.
- [ ] **P7-29** Budgets with the reference data; demo data for a full year.
- [ ] **P7-30** End-to-end test of a year; screenshots at 100, 150 and 200 %; accessibility check.
- [ ] **P7-31** Review by a tax adviser (3.9), test cases signed off.
- [ ] **P7-32** Release, with the protocol of the test cases.

| Ticket | Files | Needs | Parallel with | Shared |
| --- | --- | --- | --- | --- |
| P7-01 | `docs/`, spec | – | P7-02 to -05 | spec, `assumptions.md` |
| P7-02 | `openprax-catalogs/data/euer/`, `src/` | – | P7-01, -03 to -05, -12, -14 | – |
| P7-03 | `openprax-domain/src/depreciation.rs` | – | same | – |
| P7-04 | `openprax-domain/src/tax_year.rs` | – | same | – |
| P7-05 | `openprax-domain/src/role.rs`, app tests | – | same | **role.rs** |
| P7-06 | `openprax-store/src/migrations/v017_accounting.sql`, `migrate.rs`, `audit.rs`, `purge.rs` | P7-01 | P7-03, -04, -12, -14 | **migrations, audit, purge** |
| P7-07 | store `receipts.rs`, app `receipts.rs` | P7-05, -06 | P7-09, -12, -14, -16 | `lib.rs` of store and app |
| P7-08 | store `bookings.rs`, app `accounting.rs`, `openprax-domain` | P7-02, -04, -06 | P7-07, -09, -16 | `lib.rs` of store and app |
| P7-09 | `ui/accounting.slint`, `src/accounting.rs`, shell | P7-05 | P7-07, -08 | **main.rs, shell.slint, commands.rs** |
| P7-10 | `ui/accounting/receipts.slint`, `src/scan_inbox.rs` | P7-07, -08, -09 | P7-17, -24 | `scan_inbox.rs` |
| P7-11 | `ui/accounting/bookings.slint` | P7-08, -09 | P7-10, -17 | – |
| P7-12 | app `einvoice.rs`, `fuzz/` | – | all | `Cargo.toml` of fuzz |
| P7-13 | app `einvoice.rs`, `openprax-docs/src/preview.rs` | P7-07, -12 | P7-11, -16 | `Cargo.toml` |
| P7-14 | app `camt.rs`, `fuzz/` | – | all | `camt.rs` |
| P7-15 | app `bank_import.rs`, `ui/billing.slint` | P7-08, -14 | P7-17, -18 | **billing.slint** |
| P7-16 | store `assets.rs`, app `assets.rs` | P7-03, -06 | P7-07, -08 | `lib.rs` of store and app |
| P7-17 | `ui/accounting/assets.slint` | P7-09, -16 | P7-10, -11 | – |
| P7-18 | app `tax_year.rs`, store `ledger.rs` | P7-02, -04, -08, -16 | P7-10, -11, -17 | **ledger.rs** |
| P7-19 | `ui/accounting/year.slint` | P7-09, -18 | P7-20, -22 | – |
| P7-20 | `openprax-docs/templates/euer.typ`, docs `src/` | P7-18 | P7-19, -22 | – |
| P7-21 | store `year_close.rs`, app, `year.slint` | P7-19, -20 | P7-24 | `year.slint` |
| P7-22 | app `bookkeeping.rs`, store `ledger.rs` | P7-18 | P7-19, -20 | **export, ledger.rs** |
| P7-23 | store `purge.rs`, `retention.rs`, page „Fristen“ | P7-07, -16, -21 | P7-25 | **purge, retention** |
| P7-24 | store `statistics.rs`, app `statistics.rs` | P7-05 | all except -07, -08, -16 | `lib.rs` of store and app |
| P7-25 | `ui/statistics.slint`, `ui/chart.slint` | P7-24; expenses need P7-08 | P7-22, -23 | **main.rs, shell.slint, commands.rs** |
| P7-26 | migration of its own, `tax_year.rs`, `year.slint` | P7-21, decision 1 | – | **migrations, audit, purge** |
| P7-27 | `openprax-docs/templates/`, `docs/` | P7-15, -21 | P7-28, -29 | – |
| P7-28 | `docs/security/threat-model.md` | P7-23, -25 | P7-27, -29 | – |
| P7-29 | `benches/budgets.rs`, `demo.rs`, `docs/performance.md` | P7-22, -25 | P7-27, -28 | `budgets.rs`, `demo.rs` |
| P7-30 | `e2e.rs`, xtask | P7-21, -25 | P7-28 | `e2e.rs` |
| P7-31 | `docs/legal-review.md` | P7-20, -22, -27 | – | – |
| P7-32 | `CHANGELOG.md`, release notes | all | – | `CHANGELOG.md` |

**Notes on order**

- One page file per tab (`ui/accounting/*.slint`) keeps the interface tickets apart. P7-09 creates them all, so that later tickets do not touch the shell.
- There is one migration for the whole phase (P7-06). Later changes to the schema go into it as long as nothing is released.
- P7-02, -03, -04, -12, -14 and -24 can start at once, also while Phases 5 and 6 are still being built. They need no migration and no shell.
- P7-05 (`role.rs`) and P7-06 (migration number, `blob_use`) must be aligned with Phases 5 and 6: both phases may also change the roles and add files.
- The order allows a useful smaller release after P7-15: receipts, bookings and bank without the year sheet.
