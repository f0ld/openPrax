# ADR-011: Billing without a cash register, with frozen invoices

- Status: Accepted
- Date: 2026-12-23
- Tickets: P4-01 to P4-19

## Context

Phase 4 adds invoices, payments and dunning. Three sets of rules pull in
different directions: tax law wants documents that never change (GoBD), the
treatment contract wants a record that is deleted one day (§ 630f BGB, DSGVO),
and the rules for cash registers turn any program that *can* record cash into
one (section 3.6 of the specification).

## Decision

- **No cash, anywhere.** The way of payment is an enum with transfer, card and
  direct debit, and a `CHECK` in the database repeats it. No setting can add
  cash. Paid some other way, an invoice is closed as „Erledigt“, without
  amount, day or way of payment, and the text next to it points to the cash
  book.
- **Drafts and invoices are different tables.** A draft is a working note: it
  changes freely and is not audited. Issuing copies it into `invoice` and
  `invoice_line`, which only ever get new rows. The same pattern keeps entries
  apart from their drafts.
- **An invoice is frozen three times:** its lines as rows (for lists and
  exports), everything printed as JSON, and the PDF as an encrypted file whose
  hash is in the row. Printing again opens that file; nothing is rendered a
  second time. Later changes to patient, practice, price list or template
  cannot reach it.
- **One transaction issues an invoice:** next number, PDF, rows, audit events.
  If any step fails, everything is undone and no number is used up.
- **Numbers** are `year-00001`, one series for invoices and cancellations. The
  next number is the highest one plus one, read inside the transaction; the
  exclusive lock on the data folder allows only one writer. The Inhaber can let
  the numbers go on from a higher one, never a lower, and has to give a reason
  (`invoice_series`): after a change of program, after a restored backup that
  lacks invoices already sent, or after an invoice with a wrong date.
- **Dates rise with the numbers.** An invoice cannot be older than the one
  before it, which catches a clock that was set back. If the clock was ahead
  once, that invoice would block all others until its date; a new entry in
  `invoice_series` made after it lifts this.
- **States are derived** from lines, payments, cancellation and closing, never
  stored. A stored state could contradict the documents.
- **Cancellation instead of change.** A Stornorechnung has its own number,
  names the original and repeats its lines with negative amounts. The services
  become free for a new invoice. Payments stay with the old invoice and show up
  as an amount to return.
- **VAT per line, computed per rate on the total.** Fees include tax, as
  prices for consumers must. Rates are data with a start date. An exempt line
  cannot carry a rate.
- **§ 19 UStG applies by the day of the service** (A-60), like the rates.
- **A reversal mirrors its payment** exactly, also in how it is divided among
  the rates of VAT, and keeps its day. Corrections of a period that was already
  exported are named on the export page.
- **Performed services** are versioned like entries, and locked while they are
  on an invoice that has not been cancelled.
- **Retention.** The deadline of a record is the later of its own and that of
  its last invoice or payment. Deleting a record deletes its invoices with it.
- The store renders nothing: it calls a function it is given, so
  `openprax-store` stays free of Typst.

## Consequences

- A practice that takes much cash keeps its cash book elsewhere. That is the
  price for not needing a TSE.
- Two copies of the same facts (rows and JSON) must agree. A test compares
  them, and `verify` covers both through the audit chain.
- An invoice with a mistake costs a second number. That is wanted: the mistake
  stays visible.
- Restoring an older backup frees numbers that are already on paper somewhere.
  The program cannot know them. It logs the restore and asks, on every new
  invoice, until a number was set or an invoice issued.
- Deleting a record after its retention leaves gaps in the numbers of years
  long past. The deletion log explains them.
