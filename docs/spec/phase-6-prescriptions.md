# Phase 6: Prescriptions, recommendations, products

Details for section 8.3 of the specification. Law was read on 24 December 2026. Not legal or tax advice. What is built is ticked in 10.1.

How to read it: **high / medium / low** is the confidence in a legal statement. "Lawyer", "DPO" (data-protection officer) and "tax adviser" mark who has to confirm it. Numbers for the registers are in `docs/spec/README.md`.

---

## 1. Scope

The phase is done when a practice can print a correct Privatrezept or a recommendation in under 30 seconds, repeat an earlier one in under 10 seconds without the mouse, and see on the card what was prescribed.

**Terms.** A *product* is an item of the practice's own list. A *sheet* is one printed page of kind „Privatrezept“ (addressed to the pharmacy) or „Empfehlung“ (addressed to the patient). A *draft* can change at any time; an *issued* sheet never does. An *applied product* was used on the patient in the practice. A *sold product* is on an invoice.

**In**

- Product list kept by the practice, with versions and CSV import.
- Both kinds of sheet, on A6, A5 and A4, from the list or as free text, including a Rezeptur (composition and directions for the pharmacy).
- Rx rule for items the practice flagged as prescription-only.
- Repeating an earlier sheet; default intake text per product; existing text snippets (`#kürzel`).
- Entry of kind `Medikation` on the card for every sheet; withdrawing a sheet.
- „Mittel angewendet“: applied products with a batch number on the card; search by batch.
- Optional, off by default: sold products as services with 19 % or 7 % VAT on invoices.
- Patient export, record PDF, deletion after retention, compliance documents.

**Out**

- Calculating or proposing doses, ranges, durations or end dates; checks for interactions, allergies, age, pregnancy, duplicates; products proposed for a diagnosis (REQ-MDR-2).
- A product list shipped with the app; download of product data; a guess at the supply status.
- „Grünes Rezept“, Kassenrezept, E-Rezept, BtM-Rezept.
- Stock keeping, purchase prices, orders, expiry dates, barcode scanner, cash (REQ-KASSE-1).
- Register of own preparations under § 13 AMG (only a hint and the `Medikation` entry).
- A field for a pharmacy, sponsored products, links to shops.
- Medication plan. It invites interaction checks and needs a decision of its own.

---

## 2. Requirements

Each gets one test that names the ID.

| ID | Requirement | Accept |
| --- | --- | --- |
| **REQ-RX-1** | The practice keeps its own product list. Every change is a new version, nothing is deleted, items can be switched off. The app ships no products. | After name, PZN and intake text change, the old version is still readable and an old sheet reprints byte for byte. A new database has 0 products. |
| **REQ-RX-2** | The PZN is optional. 7 digits get a leading zero. A wrong check digit gives a hint, not a refusal. | A valid PZN gives no hint, one with two digits swapped does. Letters are refused. |
| **REQ-RX-3** | Every product has one supply status („Abgabe“), set by the practice: *unbekannt* (default), *kein Arzneimittel*, *freiverkäuflich*, *apothekenpflichtig*, *verschreibungspflichtig*. The app never derives it from name or PZN. | A new or imported product without a status is *unbekannt*. No code path sets another value without user input or a mapped CSV column. |
| **REQ-RX-4** | An item flagged *verschreibungspflichtig* cannot go on a „Privatrezept“. On an „Empfehlung“ it is allowed only with a fixed printed sentence that a doctor has to prescribe it. *Unbekannt* and free text show a neutral hint in the form. (Stricter than REQ-CAT-3, see decision 1.) | Issuing is refused in the store, not only in the form. The sentence is in the PDF text and cannot be edited. |
| **REQ-RX-5** | No calculation and no comparison with patient data. The rule check takes products only. | A test calls the check for two very different patients with the same products and gets the same hints. The function's signature has no patient, entry or diagnosis type. Product search returns the same order for every diagnosis. |
| **REQ-RX-6** | A sheet carries the fields of section 3.3. If the practice's name, profession, address or phone or the patient's birth date is missing, the form names the missing field and does not issue. | One test per mandatory field: remove it, issuing fails, no row, blob or entry is written. |
| **REQ-RX-7** | Issuing is one transaction: products unchanged since the preview, PDF, blob, rows, card entry, audit, draft removed. The sheet is dated on the day it is issued; the day cannot be chosen (A-49). | An error injected at each step leaves the database unchanged. If a product, the patient, the practice or the day changed after the preview, the user sees the new preview first. |
| **REQ-RX-8** | The preview is the later PDF. „Erneut drucken“ opens the stored file. | Preview and issued PDF have the same SHA-256 for the same day. Reprinting after a change of patient, practice or product gives the same hash. |
| **REQ-RX-9** | An earlier sheet of the same patient can be repeated. Quantity and intake text are copied and stay editable. What the product is (name, PZN, maker, form, package, „Abgabe“) comes from the present list, and every difference is named. Products switched off since are left out and named. Nothing is issued without the user seeing the preview. | Card → repeat → issue in under 10 s, keyboard only. A repeat of a product flagged Rx since then is refused on a Privatrezept. |
| **REQ-RX-10** | The intake text is the practitioner's own text. A product's default text is copied unchanged. | The text on the sheet equals the text in the field, character for character, after `#kürzel` expansion. |
| **REQ-RX-11** | Each issued sheet writes one entry of kind `Medikation` with kind, date, items, quantities and intake texts. A sheet can be withdrawn with a reason; it stays readable and is marked „Zurückgezogen“. | The entry is found by full-text search for the product name. After withdrawal the entry has a new version that says so, and version 1 is unchanged. |
| **REQ-RX-12** | A6, A5 and A4. Text that does not fit goes to a second page that repeats sender, patient, date and „Seite 2 von 2“. Nothing is cut off. | 12 items with 300 characters each on A6: every word is in the PDF text, every page has patient and date. |
| **REQ-RX-13** | A product list can be imported from CSV with a preview. Changed intake texts are listed one by one. The import adds versions only where something changed and deletes nothing. | Importing the same file twice adds nothing the second time. 5,001 rows are refused with the limit named. |
| **REQ-RX-14** | Applied products can be noted with a batch number („Ch.-B.“). A batch search lists the patients who got it and is written to the access log. | A batch entered on three cards, two applied and one sold, finds all three patients. Without `ReadClinical` the search is refused. |
| **REQ-RX-15** | Selling products is a practice setting, off by default. A sold product becomes a performed service with 19 % or 7 %, never „Heilbehandlung“. Items that are *apothekenpflichtig*, *verschreibungspflichtig* or *unbekannt* cannot have a price. | The database refuses a price for these statuses and the VAT kind `healing`. The existing invoice tests pass unchanged with a product line at 7 %. |
| **REQ-RX-16** | Rights as in section 6. | One test per role and action. |
| **REQ-RX-17** | Sheets, withdrawals and sold products are in the Art. 15 export and in the record PDF, and are removed with the record after retention. | The export validates against schema v3. After deletion no row, blob or full-text hit of the patient is left. |
| **REQ-RX-18** | No pharmacy field, no advertising, no ranking other than alphabetical or by last use for this patient. | No such field in schema, template or export. |
| **REQ-RX-19** | All of it works with the keyboard alone and at 100, 150 and 200 % font size. | The accessibility check covers both pages; no text overlaps or disappears at 200 %. |

---

## 3. Law

### 3.1 What a Heilpraktiker may prescribe

| Statement | Source | Confidence | Confirm |
| --- | --- | --- | --- |
| Prescription-only medicines may be supplied only on a prescription by a doctor, dentist or vet. A Heilpraktiker (HP) cannot prescribe them. | [§ 48 Abs. 1 AMG](https://www.gesetze-im-internet.de/amg_1976/__48.html) | high | – |
| The same holds for narcotics and for medical cannabis. | [§ 13 Abs. 1 BtMG](https://www.gesetze-im-internet.de/btmg_1981/__13.html), [§ 3 MedCanG](https://www.gesetze-im-internet.de/medcang/__3.html) | high | – |
| Whether a substance is Rx depends on strength and use. Homeopathic preparations from D4 dilution up are exempt (§ 5 AMVV); Anlage 1 exempts procaine and lidocaine up to 2 % without other active ingredients for injections into healthy skin in „Neuraltherapie“. So a name or PZN alone does not settle it, and the app must not guess. | [§ 5](https://www.gesetze-im-internet.de/amvv/__5.html), [Anlage 1 AMVV](https://www.gesetze-im-internet.de/amvv/anlage_1.html) | high; both entries read in the original | – |
| Pharmacies may act on an HP's sheet for non-Rx medicines: they carry out prescriptions of persons „die zur Ausübung der Heilkunde … berechtigt sind“, and must clarify unclear ones first. A Rezeptur follows such a prescription too. | [§ 17 Abs. 4 and 5](https://www.gesetze-im-internet.de/apobetro_1987/__17.html), [§ 7 Abs. 1 ApBetrO](https://www.gesetze-im-internet.de/apobetro_1987/__7.html) | high | – |
| Tax law treats an HP's sheet as a „Verordnung“ for medical expenses. | [§ 64 Abs. 1 Nr. 1 EStDV](https://www.gesetze-im-internet.de/estdv_1955/__64.html) | high | – |
| Private insurers' model terms require medicines to be „verordnet“ by a doctor or, unless the tariff says otherwise, an HP, and bought in a pharmacy. | [MB/KK 2009 § 4 Abs. 2 and 3](https://www.pkv.de/fileadmin/user_upload/PKV/3_PDFs/ABV_und_MB/MB-KK.pdf) | high for the model terms; tariffs differ | – |
| The federal Beihilfe pays medicines only if a doctor or dentist prescribed them or if they were used up during a treatment. | [§ 22 Abs. 1 BBhV](https://www.gesetze-im-internet.de/bbhv/__22.html) | high for the wording, medium for the consequence for HP | – |
| The tax authorities say that prescriptions of HP are „durchweg Privatrezepte“ and that a „Behandlungsempfehlung“ is not enough as a Verordnung. | [UStAE 4.14.1 Abs. 5a](https://www.bundesfinanzministerium.de/Content/DE/Downloads/BMF_Schreiben/Steuerarten/Umsatzsteuer/Umsatzsteuer-Anwendungserlass/Umsatzsteuer-Anwendungserlass-aktuell.pdf?__blob=publicationFile) (VAT context) | high | – |

**Consequence:** the two kinds of sheet are not cosmetic. „Privatrezept“ can matter for insurer and tax return, „Empfehlung“ does not. The form says this in one sentence.

**Wording.** [DocCheck](https://flexikon.doccheck.com/de/Privatrezept) says HP may write Privatrezepte and no form is prescribed; [Barmer](https://www.barmer.de/gesundheit-verstehen/medizin/medikamente/wer-darf-arzneimittel-verschreiben-1058526) says HP may not issue „Rezepte“. The UStAE wording supports „Privatrezept“. → **Lawyer** (decision 2).

**„Grünes Rezept“** was made in 2004 by KBV, DAV, BAH and BPI for doctors ([BPI](https://www.bpi.de/fileadmin_website/user_upload/Downloads/Publikationen/sonstige/BPI-Grunes-Rezept.pdf)). No source found that HP may use it; trademark status not checked. openPrax does not use the name, the colour or the layout.

**HP limited to psychotherapy or physiotherapy.** Whether they may write a Privatrezept for medicines was **not verified**. The module can be switched off per practice; the manual says so. → **Lawyer**

### 3.2 Documentation duty

- § 630f Abs. 2 BGB requires therapies and their effects in the record ([text](https://www.gesetze-im-internet.de/bgb/__630f.html)). A prescription is part of the therapy, hence the entry per sheet. (high) Retention is that of the record, 10 years after the end of treatment (§ 630f Abs. 3).
- **Batch numbers.** Duties found only for blood products ([§ 14 TFG](https://www.gesetze-im-internet.de/tfg/__14.html)) and vaccines ([§ 22 IfSG](https://www.gesetze-im-internet.de/ifsg/__22.html)). None found for other medicines given by an HP. The field is optional and exists for recalls. (medium: absence of a duty is hard to prove) → **Lawyer or health authority**

### 3.3 What is on the sheet

No rule was found that prescribes the content of an HP's sheet. [§ 2 AMVV](https://www.gesetze-im-internet.de/amvv/__2.html) formally covers Rx prescriptions of doctors; pharmacies are used to it, so it is the benchmark. Read in full: beyond the table it asks for a period of validity, but three months apply if none is given (Abs. 5), so none is printed.

| Field | „Privatrezept“ | „Empfehlung“ |
| --- | --- | --- |
| Practice, name of the person who signs, profession („Heilpraktiker/in“), address, phone | yes | yes |
| Day of issue, always the present day | yes | yes |
| Patient: first and last name, birth date | yes | yes |
| Patient address | optional, off | no |
| Item: name, strength and form, package, PZN if known, maker, number of packs | yes | yes, number optional |
| Rezeptur: composition by kind and amount | yes | no |
| Intake text | yes; if empty a hint. For a Rezeptur mandatory: § 2 Abs. 1 Nr. 4a AMVV asks for directions for use, and the pharmacy has to print them on the container (§ 14 Abs. 1 Nr. 4 ApBetrO) | yes; if empty a hint |
| Signature line and space for a stamp | yes | yes |
| Fixed sentence for Rx items | not applicable (refused) | yes |
| Diagnosis | no | no |
| Running number | no; no rule asks for one | no |

- The professional title belongs on printed matter under the associations' code [BOH Art. 9, 10](https://www.bdh-online.de/wp-content/uploads/2015/08/Berufsordnung-Heilpraktiker_2015_210x297_20150814.pdf), and Art. 16 wants the association's stamp on prescriptions, hence the empty space. The BOH binds members only. (medium)
- The sheet is signed by hand. A scanned signature is not offered, because it makes forging easier.
- The diagnosis is left out because the pharmacy does not need it (Art. 5 Abs. 1 lit. c DSGVO). → **DPO** to confirm, together with birth date on the „Empfehlung“.

### 3.4 Where the medical-device line runs

- [CJEU C-329/16 *Snitem*](http://publications.europa.eu/resource/celex/62016CJ0329) (7 December 2017), para. 25 and 34: software that matches **patient data** with the medicines to be prescribed, to find contraindications, interactions or overdoses, is a medical device for that function. Para. 26: software that only archives, collects and transmits data is not, nor is one that only names the generic or only points to the contraindications the manufacturer lists in the leaflet. Read in the original (German text). (high; decided under the old Directive 93/42)
- A later judgment, C-427/24 of 2 July 2026, repeats para. 26 under the MDR according to [secondary reports](https://www.osborneclarke.com/insights/cjeu-judgment-redraws-perimeter-eu-medical-device-rules). Judgment itself not read. (medium)
- [MDCG 2019-11 rev. 1](https://health.ec.europa.eu/document/download/b45335c5-1679-4c71-a91c-fc7a4d37f12b_en) (June 2025): storage, communication and simple search do not make a device; analysing patient-specific data for alerts, or suggesting doses, does. If it were a device, rule 11 would put it in class IIa or higher. (high)

| Allowed | Not allowed |
| --- | --- |
| Hint because the **product** is flagged Rx by the user | Hint because of age, pregnancy, allergy, diagnosis or another product |
| Copy the practice's own intake text | Compute, scale, convert or check a dose, also „mg pro kg“ |
| Show the patient's existing „Warnhinweise“ unchanged on the page, as on every page of the card | Compare a warning with an item, highlight a match, block because of it |
| Sort by name or by last use for this patient | Rank or propose products for a diagnosis or symptom |
| List who got a batch | „Reicht bis …“, reminders to stop or renew, duplicates of an active substance |
| Mark on repeating that the **product data** changed | Mark that the text is unusual for this patient |

The Rx rule is an administrative hint about supply law, not about the patient (in line with L-12). Any step to the right column needs an ADR and a legal review (REQ-MDR-2). → **Lawyer** to confirm the Rx hint and the batch list.

### 3.5 Product data

- The PZN is assigned by IFA GmbH and printed on the pack. IFA licenses its database (more than 700,000 articles), partly through ABDATA ([IFA](https://www.ifaffm.de/de/ifa-gmbh/ifa-datenbank.html), [data users](https://www.ifaffm.de/de/ifa-fuer-datenbezieher/ifa_informationsdienste_rohdaten/interesse-am-datenbezug.html)). Lauer-Taxe is a licensed product built on such data (from general knowledge, not checked).
- **A user may type names and PZNs from packs.** Single facts are not protected; the database right covers substantial parts and repeated systematic extraction ([§ 87b UrhG](https://www.gesetze-im-internet.de/urhg/__87b.html)). (medium–high) No statement of IFA on this case was found.
- **The project must not ship a list** taken from IFA, ABDA, Lauer-Taxe or a web shop. (high) It must also not host or collect lists of users.
- **Import from other software** depends on that software's licence. The import page says: „Importieren Sie nur Listen, die Sie nutzen dürfen.“ (medium) → **Lawyer**
- **Open sources.** The BfArM runs the reference database for finished medicines (§ 31b SGB V). Its [technical documentation](https://www.bfarm.de/SharedDocs/Downloads/DE/Arzneimittel/Zulassung/amInformationen/Referenzdatenbank/Technische-Dokumentation.pdf?__blob=publicationFile) (v1.02, 29 January 2025) shows files keyed by PZN with medicine name, form, active ingredient and strength, but no supply status. Commercial users get it on request by e-mail ([BfArM](https://www.bfarm.de/DE/Arzneimittel/Arzneimittelinformationen/Referenzdatenbank/_node.html)). **No licence for redistribution was found**, and fees are possible (§ 31b Abs. 4). It holds finished medicines only, so no supplements. Searching AMIce has been free since February 2025 ([Ärzteblatt](https://www.aerzteblatt.de/nachrichten/157230/BfArM-erweitert-oeffentlichen-Zugang-zu-Arzneimittel-und-Zulassungsdaten)); no reuse terms were found there either. → ask the BfArM in writing; not part of this phase.
- Matching names against AMVV Anlage 1 is not built: it would look like a check and be wrong whenever strength or use decides.

### 3.6 Selling products

| Statement | Source | Confidence | Confirm |
| --- | --- | --- | --- |
| *Apothekenpflichtige* medicines may be sold to patients only by pharmacies; on prescription only pharmacies may supply. | [§ 43 AMG](https://www.gesetze-im-internet.de/amg_1976/__43.html) | high | – |
| Freely sold medicines (§ 44 AMG, for example Heilerde, certain teas) need proof of expert knowledge in retail. | [§ 50 AMG](https://www.gesetze-im-internet.de/amg_1976/__50.html) | high | Authority |
| Selling goods such as supplements is a trade and has to be registered. The GewO excepts the health professions and the sale of medicines, not the sale of supplements. | [§ 14](https://www.gesetze-im-internet.de/gewo/__14.html), [§ 6 GewO](https://www.gesetze-im-internet.de/gewo/__6.html) | medium: own reading | Tax adviser, trade office |
| Solid supplements 7 % (Anlage 2 Nr. 33), drinkable liquid ones 19 %, medicines 19 %. | [§ 12](https://www.gesetze-im-internet.de/ustg_1980/__12.html), [Anlage 2 UStG](https://www.gesetze-im-internet.de/ustg_1980/anlage_2.html), [BFH VII R 35/09](https://www.rechtslupe.de/steuerrecht/ust/umsatzsteuer-fuer-trinkbare-nahrungsergaenzungsmittel-319271) | high / medium for the single product | Tax adviser |
| Medicines used during a treatment and needed for it can share its VAT exemption. They stay part of the service, not a sold product. | UStAE 4.14.1 Abs. 4 (see 3.1) | high | Tax adviser |
| *Abfärbung*: in a **partnership** (GbR, PartG) commercial income turns all income into trade income; the BFH ignores up to 3 % of net turnover and €24,500 a year. | [§ 15 Abs. 3 Nr. 1 EStG](https://www.gesetze-im-internet.de/estg/__15.html), [BFH VIII R 6/12](https://www.otto-schmidt.de/news/steuerrecht/bagatellgrenze-fur-die-abfarbewirkung-von-geringfugigen-gewerblichen-einkunften-2015-02-11.html) | high | Tax adviser |
| A **sole practitioner** has a second, commercial activity to be kept apart in the books. | Secondary only, for example [gewerbeanmeldung.de](https://www.gewerbeanmeldung.de/gewerbe-anmelden/heilpraktiker) | medium | Tax adviser |

The app picks no VAT rate and gives no advice; it asks the user to choose and shows one short hint with „Bitte mit der Steuerberatung klären“. Kleinunternehmer are handled by the existing `small_business` line kind.

**Not checked:** unit prices (PAngV) for goods in the practice; the seller's duties under the new product liability law in force since 9 December 2026 according to chambers of commerce ([IHK Hannover](https://www.ihk.de/hannover/hauptnavigation/recht/wirtschafts-und-wettbewerbsrecht2/wettbewerbsrecht/neues-produkthaftungsgesetz-ab-dezember-was-aendert-sich--6966802)); rules for distributors of supplements and medical devices.

**No kickbacks.** Agreements with pharmacies on sending prescriptions or patients are forbidden ([§ 11 ApoG](https://www.gesetze-im-internet.de/apog/__11.html)); gifts for prescribing are restricted by [§ 7 HWG](https://www.gesetze-im-internet.de/heilmwerbg/__7.html) and BOH Art. 16. Hence REQ-RX-18. (high)

### 3.7 Own preparations

- No manufacturing permit is needed for medicines made under the HP's direct responsibility for use on a particular patient, but not with Rx medicines ([§ 13 Abs. 2b AMG](https://www.gesetze-im-internet.de/amg_1976/__13.html)). It must be **notified to the authority before starting** ([§ 67 AMG](https://www.gesetze-im-internet.de/amg_1976/__67.html)); reconstitution as the maker describes it need not. The [Brandenburg authority's leaflet](https://lavg.brandenburg.de/sixcms/media.php/9/Merkblatt%20_erlaubnisfreie%20Herstellung%20von%20Arzneimitteln%20durch%20%C3%84rzte%C3%84rztinnen%20und%20Heilpraktiker-innen_%C3%96A.pdf) (August 2024) says so for HP by name, counts mixing injections and infusions as notifiable, and holds that HP may include only homeopathic non-Rx medicines. (high for the statute; medium for how other states see it) → **Authority**
- Blood taken for autologous blood products is limited to doctors, with an exception for homeopathic ones (§ 7 Abs. 2, [§ 28 TFG](https://www.gesetze-im-internet.de/tfg/__28.html); same leaflet). openPrax offers no template for it.
- openPrax shows a single hint in „Mittel angewendet“ when more than one product is entered as mixed: „Mischungen können anzeigepflichtig sein (§ 67 AMG).“ It is not derived from the products and does not block.

---

## 4. Data model

### 4.1 Tables

One migration, `v016_prescriptions.sql` (Phase 5 has v015).

| Table | Content | Changes |
| --- | --- | --- |
| `product`, `product_version` | The practice's product list, with optional sale price | New version per change, never deleted |
| `prescription_draft` | One draft per patient, as JSON | Freely, not audited |
| `prescription`, `prescription_item` | Everything as printed, the hash of the PDF | Never |
| `prescription_withdrawal` | Reason | One row per sheet, never changed |
| `performed_product` | Which product and batch a performed service was | Never; withdraw the service and record it again |

The sketch below ran on an in-memory SQLite 3.51 on top of v001–v013. It has not run with v014 and v015 yet. Checked there: refusal of another patient's entry or sheet, of a second sheet per entry, of update and delete, of prices for pharmacy-only items, of VAT `healing` and of short PZNs; deletion works under `purge_guard`.

```sql
-- Schema v16 (P6-04): products, prescriptions and recommendations.

CREATE TABLE product (
    id         TEXT PRIMARY KEY,
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;

CREATE TABLE product_version (
    product_id   TEXT NOT NULL REFERENCES product (id),
    version      INTEGER NOT NULL CHECK (version > 0),
    name         TEXT NOT NULL CHECK (name <> ''),
    pzn          TEXT NOT NULL CHECK (pzn = '' OR (length(pzn) = 8 AND pzn NOT GLOB '*[^0-9]*')),
    maker        TEXT NOT NULL,
    form         TEXT NOT NULL,          -- "Tropfen", with the strength
    package      TEXT NOT NULL,          -- "50 ml"
    -- Set by the practice, never derived. 'rx' includes narcotics and cannabis.
    supply       TEXT NOT NULL CHECK (supply IN ('unknown', 'no_medicine', 'free', 'pharmacy', 'rx')),
    instructions TEXT NOT NULL,          -- default intake text, copied unchanged
    price        INTEGER CHECK (price >= 0),   -- cents, gross; NULL = not sold
    vat          TEXT CHECK (vat IN ('standard', 'reduced')),
    active       INTEGER NOT NULL CHECK (active IN (0, 1)),
    valid_from   TEXT NOT NULL,
    author_id    TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (product_id, version),
    CHECK ((price IS NULL) = (vat IS NULL)),
    CHECK (price IS NULL OR supply IN ('no_medicine', 'free'))   -- § 43 AMG
) STRICT;
CREATE INDEX product_version_pzn ON product_version (pzn) WHERE pzn <> '';

CREATE TABLE prescription_draft (
    patient_id TEXT PRIMARY KEY REFERENCES patient (id),
    content    TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;

CREATE TABLE prescription (
    id         TEXT PRIMARY KEY,
    patient_id TEXT NOT NULL REFERENCES patient (id),
    kind       TEXT NOT NULL CHECK (kind IN ('prescription', 'recommendation')),
    issued_on  TEXT NOT NULL,
    paper      TEXT NOT NULL CHECK (paper IN ('a6', 'a5', 'a4')),
    entry_id   TEXT NOT NULL UNIQUE REFERENCES entry (id),
    repeats_id TEXT REFERENCES prescription (id),
    content    TEXT NOT NULL,            -- everything that was printed, as JSON
    pdf_sha256 TEXT NOT NULL REFERENCES blob (sha256),
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)   -- the person who signs
) STRICT;
CREATE INDEX prescription_patient ON prescription (patient_id, issued_on);
CREATE INDEX prescription_pdf ON prescription (pdf_sha256);
CREATE INDEX prescription_repeats ON prescription (repeats_id) WHERE repeats_id IS NOT NULL;

CREATE TABLE prescription_item (
    prescription_id TEXT NOT NULL REFERENCES prescription (id),
    position        INTEGER NOT NULL CHECK (position > 0),
    product_id      TEXT,                -- NULL for free text
    product_version INTEGER,
    name            TEXT NOT NULL CHECK (name <> ''),
    pzn             TEXT NOT NULL,
    maker           TEXT NOT NULL,
    form            TEXT NOT NULL,
    package         TEXT NOT NULL,
    composition     TEXT NOT NULL,       -- Rezeptur only, else ''
    quantity        INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 99),   -- packs
    instructions    TEXT NOT NULL,
    supply          TEXT NOT NULL CHECK (supply IN ('unknown', 'no_medicine', 'free', 'pharmacy', 'rx')),
    PRIMARY KEY (prescription_id, position),
    CHECK ((product_id IS NULL) = (product_version IS NULL)),
    FOREIGN KEY (product_id, product_version) REFERENCES product_version (product_id, version)
) STRICT;
CREATE INDEX prescription_item_product ON prescription_item (product_id) WHERE product_id IS NOT NULL;

CREATE TABLE prescription_withdrawal (
    prescription_id TEXT PRIMARY KEY REFERENCES prescription (id),
    reason          TEXT NOT NULL CHECK (reason <> ''),
    created_at      TEXT NOT NULL,
    author_id       TEXT NOT NULL REFERENCES user (id)
) STRICT;

CREATE TABLE performed_product (
    performed_id    TEXT PRIMARY KEY REFERENCES performed_service (id),
    product_id      TEXT NOT NULL,
    product_version INTEGER NOT NULL,
    batch           TEXT NOT NULL,       -- '' when not noted
    created_at      TEXT NOT NULL,
    author_id       TEXT NOT NULL REFERENCES user (id),
    FOREIGN KEY (product_id, product_version) REFERENCES product_version (product_id, version)
) STRICT;
CREATE INDEX performed_product_product ON performed_product (product_id);
CREATE INDEX performed_product_batch ON performed_product (batch) WHERE batch <> '';

CREATE TRIGGER prescription_same_patient BEFORE INSERT ON prescription
WHEN NOT EXISTS (SELECT 1 FROM entry WHERE id = NEW.entry_id AND patient_id = NEW.patient_id)
  OR (NEW.repeats_id IS NOT NULL AND NOT EXISTS
      (SELECT 1 FROM prescription WHERE id = NEW.repeats_id AND patient_id = NEW.patient_id))
BEGIN SELECT RAISE(ABORT, 'prescription belongs to another patient'); END;

-- <table>_no_update for all seven tables except prescription_draft.
-- product and product_version: <table>_no_delete without exception.
-- The patient-bound ones allow deletes only under purge_guard, for example:
CREATE TRIGGER prescription_item_no_delete BEFORE DELETE ON prescription_item
WHEN NOT EXISTS (SELECT 1 FROM purge_guard g JOIN prescription p ON p.patient_id = g.patient_id
                 WHERE p.id = OLD.prescription_id)
BEGIN SELECT RAISE(ABORT, 'prescription_item is append-only'); END;
-- prescription: by patient_id; prescription_withdrawal: via prescription;
-- performed_product: via performed_service.

DROP TRIGGER blob_no_delete;
DROP VIEW blob_use;
CREATE VIEW blob_use AS
SELECT sha256 FROM attachment
UNION ALL SELECT pdf_sha256 FROM invoice
UNION ALL SELECT pdf_sha256 FROM dunning
UNION ALL SELECT pdf_sha256 FROM prescription;
CREATE TRIGGER blob_no_delete BEFORE DELETE ON blob
WHEN NOT EXISTS (SELECT 1 FROM purge_guard)
  OR EXISTS (SELECT 1 FROM blob_use WHERE sha256 = OLD.sha256)
BEGIN SELECT RAISE(ABORT, 'blob is append-only'); END;
```

Notes:

- **The Rx rule is not a trigger.** It lives in the domain crate and is enforced in `prescriptions::issue`. If the owner or a lawyer decides for "warn only", no migration is needed.
- **No new columns in existing tables.** Audit snapshots of old rows must stay byte-identical, so the link to billing is a table of its own.
- If Phase 5 also adds a file kind, whoever merges second must recreate `blob_use` with **all** members. A test lists every column named `*sha256` that references `blob` and checks that the view contains it.
- Prescriber = the logged-in user (`display_name`) plus the practice's profession setting. Nobody can issue in another person's name.

### 4.2 Audit, retention, deletion

- `audit.rs`: `product`, `product_version` (key `id:version`), `prescription` (snapshot includes its items, as `invoice` does its lines), `prescription_withdrawal`, `performed_product`; all `AppendOnly`. Drafts are not audited.
- Access log: issue, reprint, withdraw, batch search, import get their own actions with German labels in `access.rs::action_label`.
- **Retention** needs no change: `retention::refresh` counts entries, and each sheet has one; a sold product counts once it is on an invoice. A performed service that was never billed does not extend the period today; that stays as it is in Phase 4.
- **Purge order:** draft → collect PDF hashes → withdrawals → items → sheets (repeats before originals, or one statement) → `performed_product` before performed services → then entries and blobs as today. Products stay; they hold no patient data. The field help says „Keine Patientennamen eintragen“.
- Blocked records (Sperrung): sheets are hidden like entries.

### 4.3 Patient export v3

- New `prescriptions` (kind, day, items, texts, who issued, withdrawal, PDF file name) and `product` and `batch` on performed services. PDFs go into the ZIP under `rezepte/`. The draft is exported as for invoices.
- `schema/patient-export-v3.json`, `VERSION = 3`. **One version per release:** if Phase 5 ships in the same release, both extend v3; the second to merge edits the file instead of making v4.
- Record PDF: section „Rezepte und Empfehlungen“, one line per sheet.

### 4.4 CSV import of products

- Reuses `csv_import::read_table` (UTF-8 or Windows-1252; `;`, `,`, tab) and the pattern of `fee_csv.rs`. At most 5,000 rows, 500 characters per name, 2,000 per intake text; control characters are removed.
- Columns, found by heading and correctable by hand: Name (required), PZN, Hersteller, Darreichungsform, Packung, Abgabe, Einnahmetext, Preis, MwSt. Unknown words in „Abgabe“ become *unbekannt* and are counted.
- Match by PZN, else by name + maker + package. Several matches: the row is reported, not guessed.
- Preview: neu / geändert / unverändert / Fehler („Zeile 12: …“). Changed intake texts and changed „Abgabe“ are shown old → new and must be ticked once.
- An import never lowers „verschreibungspflichtig“ to something else without its own tick.
- Export of the list as CSV: yes, with the existing guard against formulas.

---

## 5. Screens and keyboard

### 5.1 „Rezept schreiben“

Opened from the card with **Strg+R** (free today; Phase 5 must not take it), from the palette (Strg+K → „Rezept“) or the button „Rezept“. A page of its own like „Rechnung schreiben“: form on the left, preview on the right; on narrow windows the preview goes below.

```
Rezept für Erika Muster, geb. 01.02.1970        [Warnhinweise der Karte, unverändert]
(•) Privatrezept  ( ) Empfehlung      Datum 24.12.2026     Papier [A6 v]
Wie am …  [12.11.2026  Mittel A, Mittel B                 ]  Enter übernimmt
------------------------------------------------------------------------------
Mittel suchen: [aco…            ]   + Freitext   + Rezeptur
1  Mittel A, Tropfen 50 ml   PZN 01234567   Anzahl [1]   apothekenpflichtig
   Einnahme [3 x täglich …                                                  ]
------------------------------------------------------------------------------
Hinweis der Praxis auf dem Blatt [                                          ]
[Ausstellen und drucken  Strg+Enter]   [Nur ausstellen]   [Verwerfen]
```

- **Order of Tab:** search → results → quantity → intake text → search. Enter in the results adds the item and moves to the intake text; an empty search plus Strg+Enter issues.
- **Fast repeat:** Strg+R, Enter (takes the latest sheet), Strg+Enter. The first Strg+Enter needs a preview that belongs to the current content; otherwise it renders and waits for a second one. The kind of sheet is copied too.
- Changed products are marked: „Seit dem 12.11.2026 geändert: Einnahmetext. Alten Text behalten / neuen übernehmen“. The old text is the default, because the practitioner chose it for this patient.
- **Text snippets:** `#kürzel` works in intake text and note as on the card.
- **Hints** stand below the item, as text, not only as colour: „Verschreibungspflichtig. Heilpraktiker dürfen dieses Arzneimittel nicht verordnen (§ 48 AMG).“ / „Abgabe unbekannt. Bitte auf der Packung prüfen.“
- **Issue** asks once only when a hint is open. After issuing: print through the system viewer as today, message „Ausgestellt und in der Karteikarte vermerkt“.
- The draft is saved every 2 s and offered again after a crash or lock. One draft per patient.

### 5.2 On the card

- Left column, block „Rezepte“: the last three sheets (day, kind, first item), „Alle anzeigen“. Actions per sheet: „Wiederholen“, „Erneut drucken“, „Zurückziehen …“ (reason required; the text says that the paper stays valid until the patient gives it back).
- „Mittel angewendet“ in the entry form for kind `Medikation`: product, amount as free text, „Ch.-B.“. It adds a readable line to the entry: `Mittel A, 2 ml i.m., Ch.-B. 12A34`. It is text, so correction and search work as for every entry.
- With selling switched on: „Mittel verkauft“ next to „Leistung“, with product, quantity and batch. Shows the gross price and the VAT rate.

### 5.3 „Produkte“ (navigation)

List with search, filter „nur aktive“ and „Abgabe unbekannt“; form at the side; buttons „Importieren …“, „Exportieren …“, „Charge suchen …“. The version history is shown as for services. A price can be entered only when selling is on and the status allows it; otherwise the field says why.

### 5.4 The sheet

- One Typst template `rezept.typ` with three page sizes; data comes only as JSON. It does not use `_brief.typ` (that is A4 with an address window). The A4 version keeps the same content in larger type, no window.
- Minimum type size 9 pt on A6, 10 pt on A5 and A4. Long texts flow to page 2. Items are numbered and the space below the last one is struck through, so that nothing can be added by hand.
- **Printing:** many office printers cannot feed A6. The setting „A6/A5 auf A4 mit Schnittmarken“ puts the sheet in the top left corner of an A4 page. The print message says „Im Druckdialog ‚Tatsächliche Größe‘ wählen“. Whether the PDF can tell viewers not to scale was not verified.
- Paper and kind last used are remembered per practice (`practice_detail`).

### 5.5 Slint limits

- Text in nested layouts reports a wrong wrapped height. Rows therefore use an explicit height from `text.preferred-height + n`, single lines use `preferred-width: 0px; overflow: elide`, and multi-line hints stand outside the item rows' nested layouts.
- Item rows have a variable number of hints. Give each row `height` as the sum of its parts, calculated in Slint from the font size, and check with 0, 1 and 2 hints.
- At 200 % the form becomes one column and the preview moves behind a button „Vorschau“. `Screen.narrow` decides.
- Lists of products are virtualised (`ListView`) with a fixed row height; 5,000 rows must not create 5,000 elements.
- Preview: rendering on another thread, 400 ms after the last key, as in billing. An outdated result is thrown away.

---

## 6. Rights

No new permission and no change to `role.rs`.

| Action | Uses | Inhaber | Therapeut | Empfang | Abrechnung |
| --- | --- | --- | --- | --- | --- |
| See, reprint sheets | `ReadClinical` | yes | yes | no | no |
| Issue, repeat, withdraw | `WriteClinical` | yes | yes | no | no |
| Create and edit products, without price | `WriteClinical` | yes | yes | no | no |
| Set price and VAT rate | `Billing` | yes | no | no | yes |
| Search the product list | `ReadClinical` or `RecordServices` | yes | yes | no | yes |
| Record a sale | `RecordServices` | yes | yes | no | yes |
| Batch search (names patients) | `ReadClinical` | yes | yes | no | no |
| Import, export the list; switch selling or the module on or off | `ManagePractice` | yes | no | no | no |

- Prices and clinical fields are separate calls in the store; a call with the price unchanged needs only `WriteClinical`. A user with `Billing` alone cannot change intake text or „Abgabe“.
- Abrechnung sees sold products, because they are on invoices, but not the sheets.
- Therapeut accounts sign with their own name. The practice must give that role only to people who may practise (decision 5).

---

## 7. Performance budgets

**Reference data**, added to the existing set of 20,000 patients: 5,000 products with 10,000 versions, 100,000 sheets with 250,000 items, 50,000 sold products, one patient with 250 sheets. Nothing here has been measured yet.

| Metric | Budget |
| --- | --- |
| Product search while typing | < 50 ms per keystroke |
| Open „Rezept schreiben“ with the latest sheet | < 100 ms |
| Open a Karteikarte, now with the block „Rezepte“ | < 100 ms (unchanged) |
| Preview after the last key, on top of the 400 ms pause | < 300 ms |
| Issue a sheet, with PDF and entry | < 300 ms |
| Save a product | < 30 ms |
| Open „Produkte“ | < 200 ms |
| Import 5,000 products (write, after the preview) | < 2.0 s |
| Who got this product or batch | < 300 ms |

---

## 8. New threats (T50–T62)

| # | Threat | Countermeasure | What remains |
| --- | --- | --- | --- |
| T50 | Someone forges or alters a printed sheet | Items numbered, unused space struck through, no scanned signature; stored PDF shows what was issued | Paper can be forged; non-Rx only, so little gain |
| T51 | A product has the wrong or no supply status | Default *unbekannt* with a hint; status visible on the item; import cannot lower Rx silently | The practice's mistake; the pharmacy checks too |
| T52 | A manipulated list or CSV changes intake texts | Old → new shown and ticked; versions with author; access log | Someone with the Inhaber's login |
| T53 | A product changes between preview and issue | Compared inside the transaction, new preview | – |
| T54 | Sheet for the wrong patient | Name and birth date in the page title and the preview; draft bound to the patient; trigger on entry and repeat | Both open at once by mistake |
| T55 | Repeat without thinking | Preview is mandatory; changes marked; switched-off items are not copied | The text may no longer fit the patient: the practitioner's decision, no check (REQ-RX-5) |
| T56 | Health data in temporary print files | Existing `openprax-druck-*` handling, deleted at lock and exit | Print queue of the system, as for invoices |
| T57 | Abrechnung infers illnesses from sold products | Only sold products visible, not sheets | Accepted; needed for the invoice |
| T58 | The batch list exposes many patients at once | `ReadClinical`, access log, no automatic letters | – |
| T59 | CSV as an attack (size, control characters, formulas on export) | Limits, cleaning, formula guard, fuzz target as for the fee CSV | – |
| T60 | Sale turns into a cash register | No cash anywhere; no field „bar bezahlt“; existing check constraint (REQ-KASSE-1) | – |
| T61 | Slow drift into a medical device | Test for REQ-RX-5, table 3.4 in `CONTRIBUTING`, ADR needed | Feature requests; say no |
| T62 | Patient names in the product list survive a deletion | Field help; hint in the Verfahrensdokumentation | Free text cannot be checked |

---

## 9. Decisions for the owner

Not made yet. Built as recommended; the assumptions A-45 to A-49 hold them until the owner decides.

| # | Question | Recommendation | Build with meanwhile |
| --- | --- | --- | --- |
| 1 | Rx items: refuse or only warn? REQ-CAT-3 says "warns". | Refuse on „Privatrezept“, fixed sentence on „Empfehlung“. A sheet the law does not allow has no use. Change REQ-CAT-3. | As recommended; the rule is one domain function |
| 2 | Heading: „Privatrezept“, „Verordnung“ or „Rezept“? | „Privatrezept“ (UStAE uses it); ask a lawyer | „Privatrezept“, text in one place |
| 3 | Selling products in this phase? | Yes, off by default, last ticket group; can be dropped without touching the rest | Built after the sheets |
| 4 | May Empfang reprint a sheet? | No: health data. The therapist prints. | No |
| 5 | Own permission „Rezepte ausstellen“ for employees without an HP licence? | Not now; explain in the user form that Therapeut may prescribe. Revisit with Phase 8 | `WriteClinical` |
| 6 | Default paper? | A5: readable, common in printers. A6 is the usual prescription size, A4 always works | A5, remembered |
| 7 | Batch of applied products as a table instead of text on the card? | Text. Correction, search and export already work. A table pays off only with stock keeping | Text plus `performed_product.batch` |
| 8 | Ask IFA and BfArM in writing (typing PZNs; reuse of the reference database)? | Yes, two short letters; needs the owner's name | No shipped data |
| 9 | Association logo or stamp on the sheet? | Only empty space. Logos are trademarks | Empty space |
| 10 | Patient's „Warnhinweise“ visible while prescribing? | Yes, unchanged display only (3.4) | Yes |

Assumptions without a decision of the owner: A-40 to A-44 in `assumptions.md`. Questions for the lawyer, the tax adviser, the authority and the DPO: L-31 to L-35 in `legal-review.md`.

---

## 10. Backlog

**Rules for building next to Phase 5**

1. New code goes into new files; shared files are touched only by the tickets named in 10.2.
2. The wiring ticket P6-09 comes early with empty pages and is merged at once, so that later tickets stay in their own files.
3. The migration is v016, after the one of Phase 5. If Phase 6 is ready first, the numbers are swapped before the merge. No release may contain a renumbered migration.
4. Whoever merges second runs the tests for `blob_use`, audit snapshots, purge and export again.

### 10.1 Tickets

„∥“ = can be built in parallel with the other tickets of its group once the dependencies are met.

**Foundations**

- [x] **P6-01** Owner's decisions 1–3 (open, see 9); replace section 8.3; ADR-013 „prescriptions without a medical device“; REQ-CAT-3; new A- and L-entries; glossary (Rezept, Empfehlung, Produkt, Charge). *Files:* specification, `docs/adr/`, `docs/legal-review.md`, `docs/assumptions.md`, `docs/glossary.md`. *Needs:* – .
- [ ] **P6-02** Domain, products: supply status, PZN with check digit (from the IFA specification), validation. *Files:* `openprax-domain/src/product.rs`, one line in `lib.rs`. *Needs:* – . ∥
- [ ] **P6-03** Domain, sheets: kinds, draft, items, hints from products only (REQ-RX-4, -5), missing fields, summary text for the entry. *Files:* `openprax-domain/src/prescription.rs`, one line in `lib.rs`. *Needs:* P6-02.
- [ ] **P6-04** Migration, triggers, audit snapshots, `blob_use` with its completeness test, purge. *Files:* `openprax-store/src/migrations/v016_prescriptions.sql`, `migrate.rs`, `audit.rs`, `purge.rs`, `tests/prescriptions.rs`. *Needs:* P6-02, P6-03.

**Sheets**

- [ ] **P6-05** Store, products: create, change, switch off, search, history, price as a separate call. *Files:* `openprax-store/src/products.rs`, `lib.rs`. *Needs:* P6-04. ∥
- [ ] **P6-06** Store, sheets: draft, issue in one transaction, history, repeat, withdraw; failure tests for each step. *Files:* `openprax-store/src/prescriptions.rs`, `lib.rs`; calls `entries::insert_entry`. *Needs:* P6-04. ∥
- [ ] **P6-07** Template in A6, A5, A4 and „auf A4 mit Schnittmarken“; second page; tests on the PDF text. *Files:* `openprax-docs/src/prescription.rs`, `templates/rezept.typ`, `lib.rs`. *Needs:* P6-03. ∥
- [ ] **P6-08** App layer: products, preview, issue, reprint, labels for the access log. *Files:* `openprax-app/src/products.rs`, `prescriptions.rs`, `lib.rs`, `access.rs`. *Needs:* P6-05 to P6-07.
- [x] **P6-09** Wiring with empty pages: navigation „Produkte“, page „Rezept schreiben“, Strg+R, palette, lock and unlock hooks. *Files:* `openprax-ui/ui/main.slint`, `ui/shell.slint`, `ui/patients.slint`, `src/main.rs`, `src/commands.rs`; stubs `ui/rx.slint`, `ui/products.slint`, `src/rx_ui.rs`, `src/products_ui.rs`. *Needs:* – . Agree on the merge order with Phase 5.
- [ ] **P6-10** Page „Produkte“. *Files:* `ui/products.slint`, `src/products_ui.rs`. *Needs:* P6-08, P6-09. ∥
- [ ] **P6-11** Page „Rezept schreiben“ with preview and printing. *Files:* `ui/rx.slint`, `src/rx_ui.rs`. *Needs:* P6-08, P6-09. ∥
- [ ] **P6-12** Block „Rezepte“ on the card; repeat, reprint, withdraw. *Files:* `ui/rx.slint`, `src/rx_ui.rs`, `ui/patients.slint` (one component). *Needs:* P6-11.
- [ ] **P6-13** CSV import and export of the list, fuzz target. *Files:* `openprax-app/src/product_csv.rs`, `ui/products.slint`, `src/products_ui.rs`, `fuzz/fuzz_targets/`. *Needs:* P6-10. ∥

**Applied and sold products**

- [ ] **P6-14** „Mittel angewendet“ with batch; batch search with access log. *Files:* `openprax-store/src/products.rs`, `openprax-app/src/products.rs`, `ui/patients.slint` (entry form), `ui/products.slint`. *Needs:* P6-10. ∥
- [ ] **P6-15** Selling: setting, „Mittel verkauft“, `performed_product`, tax hint. *Files:* `openprax-store/src/products.rs`, `openprax-app/src/products.rs`, `openprax-ui/ui/services.slint`, `src/services_ui.rs`; calls `services::insert_performed`; no change to invoices. *Needs:* P6-10, decision 3; P4 merged. ∥

**Exports and compliance**

- [ ] **P6-16** Export v3 and record PDF. *Files:* `openprax-store/src/export_prescriptions.rs`, `export.rs`, `schema/patient-export-v3.json`, `openprax-app/src/export.rs`, `templates/karteikarte.typ`. *Needs:* P6-06. ∥
- [ ] **P6-17** Verfahrensdokumentation, patient notice (recipient: pharmacy, through the patient), records of processing, DSFA, TOM. A changed patient notice turns an approved one into a draft: bundle with Phase 5 in one release. *Files:* five templates in `openprax-docs/templates/`, `openprax-app/src/documents.rs`. *Needs:* P6-11. ∥
- [ ] **P6-18** Demo data, end-to-end run, accessibility check, no personal data in logs. *Files:* `openprax-ui/src/demo.rs`, `e2e.rs`, `a11y_check.rs`, `openprax-app/tests/no_personal_data_in_logs.rs`. *Needs:* P6-12.

**Gate**

- [ ] **P6-19** Threat model review; test for REQ-RX-5; table 3.4 in `CONTRIBUTING`. *Files:* `docs/security/threat-model.md`, `CONTRIBUTING.md`. *Needs:* P6-15.
- [ ] **P6-20** Budgets on the reference data. *Files:* `openprax-app/benches/budgets.rs`, `docs/performance.md`, section 4. *Needs:* P6-15. Run when no other agent is building.
- [ ] **P6-21** Review by lawyer (3.1, 3.4, 3.5), tax adviser (3.6) and DPO (3.3, patient notice). *Needs:* P6-17. **External.**
- [ ] **P6-22** Usability test with at least 3 Heilpraktiker: write a sheet, repeat one, add a product. *Needs:* P6-18. **External.**
- [ ] **P6-23** Release. *Files:* `CHANGELOG.md`, `docs/release-notes.md`, `docs/bekannte-probleme.md`, version. *Needs:* all.

**Good split for two agents after P6-04:** A: P6-05, P6-10, P6-13, P6-14, P6-15. B: P6-06, P6-07, P6-11, P6-12, P6-16. P6-08 and P6-09 by one of them alone.

### 10.2 Shared files

**Every** ticket also adds a line to `CHANGELOG.md` and ticks its box in the specification. Give Phase 6 a block of its own in both, so that merges stay trivial.

| Shared file | Tickets | Conflict with Phase 5 |
| --- | --- | --- |
| `openprax-store/src/migrations/`, `migrate.rs` | P6-04 | **Certain**: same number. Renumber at merge |
| `openprax-store/src/audit.rs` (`SNAPSHOTS`) | P6-04 | Likely, append only |
| `openprax-store/src/purge.rs` | P6-04 | Likely; order matters |
| View `blob_use` | P6-04 | Only if Phase 5 stores files; then critical |
| `openprax-store/src/retention.rs`, `invoices.rs` | none | – |
| `openprax-domain/src/role.rs` | none | Phase 5 may change it freely; rerun REQ-RX-16 |
| `lib.rs` of domain, store, docs, app | P6-02, -03, -05 to -08, -13, -16 | Trivial, one line each |
| `openprax-app/src/access.rs` | P6-08 | Trivial |
| `ui/main.slint`, `ui/shell.slint`, `src/main.rs`, `src/commands.rs` | P6-09 | **Likely**: `Action::ALL` has a fixed length, navigation order |
| `ui/services.slint`, `src/services_ui.rs` | P6-15 | Likely: Phase 5 proposes services from an appointment |
| `ui/patients.slint` | P6-09, -12, -14 | Likely if Phase 5 adds appointments to the card |
| `openprax-store/src/export.rs`, `schema/`, `openprax-app/src/export.rs`, `karteikarte.typ` | P6-16 | **Certain** if both ship in one release: share v3 |
| Compliance templates, `documents.rs` | P6-17 | Likely, text |
| `demo.rs`, `e2e.rs`, `a11y_check.rs`, `no_personal_data_in_logs.rs` | P6-18 | Likely, append |
| `budgets.rs`, `docs/performance.md`, `threat-model.md`, `assumptions.md`, `legal-review.md`, specification | P6-01, -19, -20 | Numbers; assign at merge |

---

## 11. Not verified

- Whether HP limited to one field may write a Privatrezept; whether „Privatrezept“ is safe as a heading for HP (sources contradict each other).
- Judgment C-427/24 in the original.
- IFA's position on third parties typing PZNs; licence and fees of the BfArM reference database and AMIce; trademark status of „Grünes Rezept“.
- Whether an „Empfehlung“ that names an Rx medicine for one patient can count as advertising (§ 10 HWG, read; it forbids advertising outside the professions, and § 1 Abs. 5 exempts only answers to a concrete question); PAngV unit prices; duties of a seller under the new product liability law and food law.
- Income tax treatment of a sole practitioner's sales from a primary source.
- Whether the Typst PDF output can ask viewers to print without scaling; how common printers handle A6.
- All budgets in section 7: targets, not measurements.
