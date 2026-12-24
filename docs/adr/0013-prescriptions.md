# ADR-013: Prescriptions without a medical device

- Status: Accepted; the owner's decisions named below are still open
- Date: 2026-12-24
- Tickets: P6-01 to P6-08, P6-16

## Context

Phase 6 prints prescriptions and recommendations from the practice's own list
of products. Three lines must not be crossed:

- A Heilpraktiker cannot prescribe prescription-only medicines (§ 48 Abs. 1
  AMG). A sheet that tries to has no use for anybody.
- Software that compares data of a patient with the medicines to be prescribed
  is a medical device for that function (CJEU C-329/16, para. 25 and 34; MDCG
  2019-11 rev. 1). openPrax must not become one (REQ-MDR-2).
- Databases of medicines are licensed. The project owns none and may not pass
  one on.

## Decision

- **The practice keeps the list; openPrax ships none.** Every change is a new
  version, nothing is deleted. Whether something is prescription-only
  („Abgabe“) is set by the practice and never derived from name or PZN:
  strength and use decide too (§ 5 and Anlage 1 AMVV). The default is
  *unbekannt*.
- **One rule, about the product only.** An item flagged *verschreibungspflichtig*
  is refused on a „Privatrezept“ and gets a fixed printed sentence on an
  „Empfehlung“. The rule is one function of the domain crate whose signature
  knows items and the kind of sheet, no patient, entry or diagnosis. It is
  enforced when a sheet is issued, not by a trigger: if a lawyer or the owner
  prefers a warning, no migration is needed.
- **Nothing else is checked, computed or proposed:** no doses, durations,
  interactions, allergies or duplicates, no product for a diagnosis, no order
  of a list by anything but its name. The intake text is the practitioner's own
  and is printed character for character. The step beyond this needs an ADR and
  a legal review of its own.
- **Drafts and sheets are different tables,** as for invoices (ADR-011). An
  issued sheet is frozen three times: its items as rows, everything printed as
  JSON, and the PDF as an encrypted file. Printing again opens that file.
- **The preview is the later PDF.** Unlike an invoice, a sheet has no number, so
  nothing in it depends on issuing. Issuing takes the preview, builds the sheet
  again from the present data and refuses if the two differ. What the user saw
  is what is kept, byte for byte.
- **A sheet is dated on the day it is issued.** The day cannot be chosen: a
  prescription dated back would be a wrong document towards pharmacy and
  insurer (A-49).
- **One transaction issues a sheet:** products compared with the list, PDF,
  entry on the card, rows, audit events, draft removed.
- **Each sheet writes one entry of kind `Medikation`.** So the record is
  complete without the module, full-text search and retention work as for every
  entry, and withdrawing a sheet adds a version to that entry instead of
  changing one.
- **Taking over an earlier sheet** copies quantity and intake text. What the
  product is comes from the present list, and every difference is named.
  Products that were switched off are left out and named too.
- **The signer is whoever is signed in.** Nobody can issue in another name, and
  there is no scanned signature.
- **No field for a pharmacy,** no sponsored product, no ranking (§ 11 ApoG, § 7
  HWG).

## Alternatives

- Only warn about prescription-only items (the old wording of REQ-CAT-3): the
  sheet would still be useless, and the pharmacy would have to say so.
- Derive the supply status from Anlage 1 AMVV: looks like a check and is wrong
  whenever strength or use decides.
- Store the applied batch of every product in a table: text on the card can
  already be corrected, searched and exported. Only a *sold* product gets a row
  (`performed_product`), because its service has no other place for the batch.
- A trigger for the prescription-only rule: safer against bugs, but the rule may
  still change with the legal review.

## Consequences

- Without the practice's name, profession, address and phone, and the patient's
  name and birth date, nothing can be issued. The benchmark is § 2 AMVV
  (assumption A-40).
- A wrong or missing supply status stays the practice's mistake; the hint
  „Abgabe unbekannt“ stays visible until it is set.
- `product` and `product_version` hold no patient data and survive the deletion
  of a record.
