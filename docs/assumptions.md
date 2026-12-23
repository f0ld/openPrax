# Assumptions and open uncertainties

openPrax is built while some questions are still open. Where we had to decide
without a confirmed answer, the decision, the reason and what would change if
we are wrong are written down here, so they can be reviewed later. Legal
questions are in [`legal-review.md`](legal-review.md) (L-xx); this list refers
to them. None of this is legal advice.

Status: **open** (nobody qualified has confirmed it), **confirmed** or
**revised** (with date and source).

| ID | Since | We assume | Because | If wrong | Who can confirm | Status |
| --- | --- | --- | --- | --- | --- | --- |
| A-01 | 2026-12-23 | Chain heads in backups and on PDF printouts are enough as external anchors; no qualified timestamp (eIDAS) is needed. | § 630f BGB asks that changes stay recognisable (L-01). | Offer an optional timestamp service, which needs network access and an opt-in. | Lawyer | open |
| A-02 | 2026-12-23 | Backups whose chain head no longer matches may be kept until the practice decides, even though they can contain a record that was deleted after its retention period. | They may be the only evidence of a manipulation; the user is told which files they are. | Rotate them out like the others, or ask for a decision after a set time. | Data-protection officer | open |
| A-03 | 2026-12-23 | The chain head on a PDF handed to a patient is not personal data and tells them nothing about other patients. | It is one SHA-256 value over the whole log and cannot be reversed. | Print it only on the practice's own copies. | Data-protection officer | open |
| A-04 | 2026-12-23 | Hybrid ML-KEM-768 with X25519 as implemented by the `age` crate is a sound choice for backups. | It is the crate's recommended type and stays at least as strong as X25519 if ML-KEM fails. We have not reviewed the implementation. | Change the recipient type; the container version allows it. | Security reviewer | open |
| A-05 | 2026-12-23 | SoliPrax keeps its data in a Microsoft Access database. | Reported by the maintainer; not verified, no public documentation found. | The reader is of no use for SoliPrax; look for an export. | Structure report (P3-04) | open |
| A-06 | 2026-12-23 | The structure report of a practice's database may leave the practice. It holds names of tables and columns, numbers and forms of values, no contents. | Without contents it does not relate to a person; the user is told to look through the names first. | Analyse only on site or with test patients. | Data-protection officer | open |
| A-07 | 2026-12-23 | The retention period of imported records runs from their original dates, not from the day of the import. A file without a date counts from the import. | § 630f Abs. 3 BGB counts from the end of treatment; an import documents nothing new. Without a date, longer is the safe side. | Count from the import: records are kept up to ten years longer. | Lawyer, data-protection officer | open |
| A-08 | 2026-12-23 | An imported entry may have the importing user as author, as long as it is marked „importiert aus …“ and shows the original date and the time of the import. | The importing user is the one who put it into this record (REQ-DOC-1, REQ-DOC-2). | Store the author named in the old program as well. | Lawyer | open |
| A-09 | 2026-12-23 | A record may be kept longer only one by one, by the Inhaber, with a reason and at most 30 years ahead. The reason is part of an Art. 15 export. | Claims for injury end after 30 years at the latest (§ 199 Abs. 2 BGB); a general extension would not be necessary (Art. 17 Abs. 3 lit. e DSGVO). The reason is data about the patient. | Allow a practice-wide period, or leave the reason out of the export where a legal dispute would suffer (§ 29 BDSG). | Lawyer | open |
| A-10 | 2026-12-23 | The wording of the five templates (patient notice, records, measures, impact assessment, Verfahrensdokumentation) is right and complete enough for a practice to start from. | Written from the law and the legal review; not based on a published template and not checked by anyone qualified. Each says so. | Correct the text; an approved patient notice then turns into a draft again by itself. | Lawyer, data-protection officer | open |
| A-11 | 2026-12-23 | The data-protection authority of the state is responsible for the practice (in Bavaria the BayLDA). | List of the Datenschutzkonferenz, read on 2026-12-23; it names the private sector only for Bavaria. The federal government plans to move supervision of companies to the BfDI. | The practice edits the text; update `authority.rs`. | Data-protection officer | open |
| A-12 | 2026-12-23 | Taking an invoice off the list of open items as „Erledigt“, without amount, day or way of payment, is not a cash register function. | It records no payment; a cash book with daily totals is harmless too (BMF FAQ, „Anwendungsbereich“ 15). No statement on this exact case found. | Remove the state; the practice would write off such invoices. | Tax advisor | open |
| A-13 | 2026-12-23 | Invoices may stay as long as the treatment record, usually longer than their own 8 years. | They belong to the same treatment and the record has to stay anyway. | Delete or anonymise invoices on their own after 8 years. | Data-protection officer, tax advisor | open |
| A-14 | 2026-12-23 | Invoices and open items of a blocked record stay visible to the roles that write invoices. | Bookkeeping duties and claims continue (Art. 17 Abs. 3, Art. 18 Abs. 2 DSGVO). | Hide them and show only number and amount. | Data-protection officer | open |
| A-15 | 2026-12-23 | The role Abrechnung may see which services were given, but gets no diagnoses proposed from the record. | Services are needed for the invoice; the diagnosis is needed only for some and is the most sensitive part. | Propose the diagnoses, with an access-log entry. | Practitioners, data-protection officer | open |
| A-16 | 2026-12-23 | Costs and interest from reminders need not be chased once the amount of the invoice is paid. Interest is counted from 30 days after the due date and offered from 1 € on. | The practice may waive them. § 286 Abs. 3 BGB sets the default at the latest 30 days after due date and receipt; an earlier default through the reminder is not claimed. | Keep the invoice open until the costs are paid, or count from the reminder. | Tax advisor, lawyer | open |
| A-17 | 2026-12-23 | A payment on a cancelled invoice may be moved to the corrected one: undone there, recorded here with its original day. | Both rows stay visible, so the change can be followed (GoBD). | Record a refund and a new payment instead. | Tax advisor | open |
| A-18 | 2026-12-23 | Bank statements follow annex 3 of the DFÜ-Abkommen (camt.052 and camt.053, versions 2 and 8), also when downloaded from online banking and packed in a ZIP. | The annex describes the exchange by EBICS; banks say that they use the same format for downloads. Not tried with a real file. | Adapt the reader to the file of the bank. | Practitioners with a real statement | open |
| A-19 | 2026-12-23 | Payer and reference of a booked payment may be kept with the invoice; everything else on the statement is only shown and never stored. | It proves the payment and is needed if money has to go back (Art. 6 Abs. 1 lit. c DSGVO, § 147 AO). Other payments are nobody's business here. | Keep only day and amount. | Data-protection officer, tax advisor | open |

## Gaps between the specification and the code

Found on 2026-12-23. Until they are closed, nobody should be told otherwise.

| Statement | Actual state | Ticket |
| --- | --- | --- |
| Legal review L-11: the access log is kept as long as the record. | It is never deleted, not even with the record. | P3-33 |
