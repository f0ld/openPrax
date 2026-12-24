# Legal review (P3-01)

As of 11 November 2026. **This is the maintainer's own assessment, not legal or tax advice.** It goes to a lawyer, a tax advisor and a data-protection officer for confirmation before v0.2. The detailed reasoning, sources and questions for them are kept outside the repository. Decisions made while answers are open are listed in [`assumptions.md`](assumptions.md).

Confidence: **high** = clear wording or settled view; **medium** = defensible, other views exist; **low** = thin sources, must be checked.

| ID | Question | Result | Confidence | Consequence for openPrax |
| --- | --- | --- | --- | --- |
| L-01 | Is versioning plus the audit hash chain enough for § 630f Abs. 1 BGB and GoBD immutability? | Yes. The law asks that changes stay recognisable, not for a qualified timestamp (BGH VI ZR 84/19). A hash chain cannot prove that the key holder did not rebuild the whole database. | medium–high | Chain head is in every backup and on every Karteikarte PDF as an external anchor (P3-29, done; assumption A-01). |
| L-02 | Does the law now say „Behandlungsakte“? | Unverified; no effect on the product. | low | None. |
| L-03 | Retention period | 10 years after treatment end is right. Longer retention only case by case, with a reason (Art. 17 Abs. 3 lit. e DSGVO; § 199 Abs. 2 BGB). | high / medium | Per-patient retention extension with mandatory reason, at most 30 years ahead (P3-30, done; assumption A-09). |
| L-04 | Does § 203 StGB apply to Heilpraktiker? | Probably **not**: the profession has no state-regulated training. Confidentiality follows from the treatment contract and data-protection law; no right to refuse testimony (§ 53 StPO). | medium–high | Spec 3.3 renamed to „Professional confidentiality“; REQ-SEC-1..3 unchanged. Patient notice makes no promise about seizure protection. |
| L-05 | Legal basis | Art. 9 Abs. 2 lit. h DSGVO with § 22 Abs. 1 Nr. 1 lit. b BDSG; consent not recommended as the main basis. | medium | Patient notice template (P3-23, done) names lit. h. |
| L-06 | Records of processing (Art. 30) | Mandatory, the < 250 employees exception does not apply to health data. | high | Template (P3-22, done); part B is for what the practice does outside openPrax. |
| L-07 | DSFA (Art. 35) | Not mandatory for a single practice (recital 91). Where it is mandatory, the practice needs a data-protection officer regardless of its size (§ 38 Abs. 1 S. 2 BDSG). | medium–high | Threshold check and voluntary assessment as separate parts of the template (P3-22, done). |
| L-08 | TOMs (Art. 32) | Template following the SDM; openPrax covers the technical part. | high | Template (P3-22, done). |
| L-09 | Erasure during retention | Restriction (Sperrung) per Art. 17 Abs. 3 lit. b / Art. 18; deleted records remain in rotating backups for up to a year. | high | Already built; described in the TOM template. |
| L-10 | Art. 15 copy | First copy free, full record (CJEU C-307/22). | high | Already built. |
| L-11 | Other data protection | No processor relationship; update check sends the IP address to GitHub, so opt-in only; access log is employee data, kept as long as the record. | high / medium | P3-19 dialog text; VVT template entry. |
| L-12 | Medical device? | No: administration and documentation only (MDCG 2019-11). | high | Keep REQ-MDR-2. |
| L-13 | Ship ICD-10-GM? | Original BfArM files must not be redistributed; a derived „added-value“ dataset is probably allowed, but not under the GPL. | medium | Keep user import (REQ-CAT-1), add BfArM TXT import (P3-08); ask BfArM in writing. |
| L-14 | Ship the GebüH? | Not an official work; the whole list may be a protected database (§ 87a UrhG). | medium | Phase 4: import only until the associations agree in writing. |
| L-15 | Does recording a cash payment trigger § 146a AO? | Risky: the test is whether the system *can* record cash transactions. | medium | REQ-KASSE-1 stays; Phase 4 marks cash invoices „ausgeglichen – bar, siehe Kassenbuch“ without amount. Ask tax advisor. |
| L-16 | GoBD retention periods | 8/10/6 years per BEG IV, kept as data. | high | None. |
| L-17 | VAT and e-invoicing | § 4 Nr. 14 UStG exemption; B2C and exempt services need no e-invoice. | medium–high | Phase 4. |
| L-18 | Liability | Free software: liability for intent and gross negligence only (§ 521 BGB). EU Product Liability Directive 2024/2853 and CRA exempt FOSS outside a commercial activity; donations are fine, paid support is not. | medium | No paid support or sales until clarified; consider a non-profit association before the real-data pilot. |
| L-19 | Trademark „openPrax“ vs. „4prax“ | Likelihood of confusion probably low („prax“ is descriptive). | low | Professional clearance before branding. |
| L-20 | SoliPrax import | Reading the practice's own data files is fine; no decompiling; check the licence terms of the installation used (GeschGehG § 3); analyse only test patients, or pass on only a structure report without contents; never work around a password. | medium | Constraints for P3-04 and P3-20/21. |
| L-21 | Are templates legal services? | No (BGH I ZR 113/20 „Smartlaw“). | high | Every template carries „Muster – keine Rechtsberatung“; the patient notice only until the practice has approved its text. |
| L-22 | Verfahrensdokumentation | GoBD Rz. 151 ff.; openPrax supplies the technical system part. | high | Template (P3-24, done). |
| L-23 | Patient notice (Art. 13) | Information, not consent: no signature, the date goes on the card. No promise about seizure or testimony (L-04). | medium–high | Template (P3-23, done); a draft until the Inhaber approves it. |
