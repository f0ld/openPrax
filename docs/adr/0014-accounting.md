# ADR-014: Accounting for the Einnahmenüberschussrechnung

- Status: Accepted; the owner's decisions named below are still open
- Date: 2026-12-24
- Tickets: P7-01 to P7-08, P7-12, P7-14, P7-16

## Context

Phase 7 collects receipts, expenses and assets and prepares the figures for the
Anlage EÜR. Three things shape it:

- A wrong number in a tax form is worse than no number. The law leaves cases
  open that a program cannot decide (§ 87c Abs. 2 AO asks its maker to name
  them).
- openPrax writes invoices. Any place for cash in it could make the whole
  program a cash register (§ 146a AO, REQ-KASSE-1).
- Books are kept for ten years and may be checked for as long. What was
  entered must not change, and a year that has been handed in must not move
  when a later version computes better.

## Decision

- **No cash payment anywhere.** Neither payments nor bookings have a way „bar“; the
  database refuses it. There is no cash book, also not of daily totals: one cash
  patient on a day makes the total a single payment. *Changed on 27 December
  2026 by decision of the owner (E-29):* the totals of finished months can be
  taken over from the cash book on paper, by kind of VAT and without any text,
  as a yearly item (P7-26). Whether a program that writes invoices may do that
  is not confirmed; the program says so where they are entered.
- **No transmission to ELSTER.** The licence of ERiC does not go with the GPL.
  openPrax prints line, Kennzahl and amount to copy.
- **No figure where the case is not covered.** Every rule returns either an
  amount or the reason why there is none, never an estimate. This covers what
  the law leaves open and what openPrax does not know, such as the flat rates
  of a year whose form is not out yet.
- **Income from invoices is read from `payment`** and never entered again. An
  entry of a bank statement is a payment or a booking, not both; triggers on
  both tables see to it.
- **Bookings are never changed.** A mistake is reversed by a second booking that
  mirrors the first line by line, and entered again. The database compares the
  mirror, so the two add up to zero in every total.
- **A booking has lines.** Category, rate, input VAT and private part belong to
  the line, so one bill or one collective debit can hold several. Gross is the
  sum of the lines. Positive is money that left the practice.
- **Categories are data of the program, not of the practice** (`openprax-catalogs`).
  The database stores only their keys. Each form year has its own table of
  lines, because the lines move every year and the Kennzahlen do not. The key
  into it is form, block and Kennzahl; a Kennzahl alone is not unique.
- **The year a payment counts in is computed, not chosen.** It is the year of the
  payment. A recurring payment due and paid from 22 December to 10 January
  counts in the year it belongs to (§ 11 EStG, X R 2/21); so the booking keeps
  the due date. VAT paid by direct debit counts on the day it was due, even if
  the bank books it later (instructions, line 59).
- **What is written off counts when it was delivered,** not when it was paid (§ 6
  Abs. 2 and § 7 with § 4 Abs. 3 Satz 3 EStG). The payment of an asset has no
  effect on the profit, only its input VAT has. A low-value asset delivered in
  one year and paid in another therefore goes into the asset register instead
  of being an expense of the booking.
- **Depreciation is computed when it is needed** and stored only when a year is
  closed. Amounts come from cumulative sums rounded once, so the years add up
  to the cost exactly.
- **Closing freezes** the figures as JSON, the journal and the PDF as encrypted
  files, and needs the year to be locked. A second closing adds a row.
- **A lock is a day.** Up to it no booking, payment, asset, yearly item or answer
  can be added, not even past the program. Going back needs a reason.
- **Wages and private withdrawals are for the Inhaber.** Others see that such a
  booking exists, without payee, amount or receipt. This is done in the
  session, not in the page.
- **A tax year is deleted as a whole,** by the Inhaber and never automatically. Its
  guard is separate from that of patient records, so neither kind of deletion
  can touch the other.
- **Own reader for e-invoices,** on top of `quick-xml`, which reads bank
  statements already. About 15 fields are needed. It knows no DTD and no
  entities, and has limits for size, depth and number of elements.

## Open decisions of the owner

Work goes on with these assumptions (A-50 to A-54): only monthly totals of cash; no
ELSTER; Abrechnung records expenses but sees no wages and no year page; private
debits are not remembered; no categories of one's own; car by hand; receipts ten
years like the books; tables of lines maintained once a year; the function stays
marked „Vorschau“ until a tax adviser has checked the test cases.

## Alternatives

- Double-entry bookkeeping underneath: exact and familiar to tax advisers, but
  nobody needs it for an EÜR, and it would need an account for cash.
- Store the depreciation per year: a mistake in the asset data would then have to
  be corrected in every year.
- Let the user choose the tax year freely: easier to build, but the law leaves no
  choice („gelten als in diesem Kalenderjahr bezogen“, § 11 Abs. 1 Satz 2 EStG).
- One table for income and expenses including invoices: every payment would exist
  twice and could differ.
- `en16931-formats` or `einvoice-pdf` for e-invoices: many functions for writing
  and validating that are not needed, two more XML or PDF parsers, and the second
  needs a newer Rust.

## Consequences

- The forms change every year. Without a table for a year openPrax shows only
  Kennzahlen and says so. Someone has to add the table each autumn.
- The tables of migration v19 cover the whole phase. What a later ticket needs
  beyond them costs a migration.
- A payment by a patient can no longer be added or reversed with a day in a
  locked period. The message says how to go on.
- openPrax gives no tax advice; the open questions for a tax adviser are in
  `docs/questions-tax-adviser.md`.
