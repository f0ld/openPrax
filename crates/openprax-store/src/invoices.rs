//! Invoices, cancellations, payments and reminders (P4-07 to P4-13, spec 8.1,
//! ADR-011).
//!
//! Issuing takes one transaction: next number, PDF, rows, audit events. The
//! PDF is made by a function the caller passes in, because only then the
//! number is known; if anything fails, nothing is written and the number is
//! not used up. From then on nothing about the document changes. Where an
//! invoice stands is derived from the documents that follow it.

use std::fmt::Write as _;
use std::path::Path;

use jiff::Timestamp;
use jiff::civil::Date;
use openprax_crypto::MasterKey;
use openprax_domain::billing::{
    InvoiceNumber, InvoiceState, LineAmount, MAX_AMOUNT, PaymentWay, Totals, VatKind, open_amount,
    totals,
};
use openprax_domain::{Cents, PatientId, UserId};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::attachments::{ContentHash, insert_blob};
use crate::audit::{self, Op};
use crate::books::{booked_elsewhere, refuse_locked_day};
use crate::retention::{refresh, today};
use crate::services::{bad_column, date_at, invalid, performed, vat_at};
use crate::{Store, StoreError, now};

/// A line as printed. The fee is negative on a cancellation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceLine {
    pub performed_id: String,
    pub day: Date,
    pub number: String,
    pub title: String,
    pub by_analogy: bool,
    pub quantity: u32,
    pub fee: Cents,
    pub vat: VatKind,
    pub percent: u8,
}

impl InvoiceLine {
    /// Fee times quantity; `None` if out of range.
    #[must_use]
    pub fn amount(&self) -> Option<Cents> {
        self.fee.checked_mul(self.quantity)
    }
}

/// The totals of some lines; `None` if out of range.
#[must_use]
pub fn line_totals(lines: &[InvoiceLine]) -> Option<Totals> {
    let amounts = lines
        .iter()
        .map(|l| {
            Some(LineAmount {
                kind: l.vat,
                percent: l.percent,
                gross: l.amount()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    totals(&amounts)
}

/// What is needed to issue an invoice. The texts are printed by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewInvoice {
    pub patient: PatientId,
    pub issued_on: Date,
    pub due_on: Date,
    /// Name of the recipient, for lists.
    pub recipient: String,
    pub lines: Vec<InvoiceLine>,
}

/// A finished document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// Everything that was printed, as JSON.
    pub content: String,
    pub pdf: Vec<u8>,
}

/// For [`Store::issue_past_invoices`]. The services of the lines are recorded
/// with it, so their `performed_id` stays empty.
#[cfg(feature = "demo")]
#[derive(Debug, Clone)]
pub struct PastInvoice {
    pub invoice: NewInvoice,
    pub document: Rendered,
    pub payment: Option<NewPayment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvoiceKind {
    Invoice,
    /// Stornorechnung
    Cancellation,
}

/// Why an invoice is not pursued any further.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Closing {
    /// Nothing to wait for any more. Says nothing about amount, day or way of
    /// payment (REQ-KASSE-1).
    Settled,
    /// The practice gives up the claim, with the reason.
    Waived(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invoice {
    pub id: String,
    pub patient_id: PatientId,
    pub patient_name: String,
    pub number: InvoiceNumber,
    pub kind: InvoiceKind,
    /// Only on a cancellation: the invoice it cancels.
    pub cancels: Option<InvoiceNumber>,
    pub cancelled_by: Option<InvoiceNumber>,
    pub issued_on: Date,
    pub due_on: Date,
    pub recipient: String,
    pub net: Cents,
    pub tax: Cents,
    pub gross: Cents,
    /// All payments so far, less what was returned.
    pub paid: Cents,
    pub closing: Option<Closing>,
    /// The last reminder: level and the new date to pay by.
    pub reminder: Option<(u8, Date)>,
    /// Costs and interest claimed in reminders. Not part of the invoice: once
    /// its amount is paid, openPrax does not chase them. A payment that
    /// includes them is not too high, though.
    pub charges: Cents,
    pub pdf: ContentHash,
}

impl Invoice {
    /// The date that counts now: a reminder sets a new one.
    #[must_use]
    pub fn due(&self) -> Date {
        self.reminder
            .map_or(self.due_on, |(_, due)| due.max(self.due_on))
    }

    #[must_use]
    pub fn state(&self, today: Date) -> InvoiceState {
        InvoiceState::derive(
            self.gross,
            self.paid,
            self.due(),
            self.cancelled_by.is_some(),
            self.closing.is_some(),
            today,
        )
    }

    /// Still to be paid; negative if money has to be returned.
    #[must_use]
    pub fn open(&self) -> Cents {
        match self.kind {
            InvoiceKind::Invoice => {
                let cancelled = self.cancelled_by.is_some();
                let open = open_amount(self.gross, self.paid, cancelled);
                if cancelled || open >= Cents::ZERO {
                    open
                } else {
                    (open + self.charges).min(Cents::ZERO)
                }
            }
            InvoiceKind::Cancellation => Cents::ZERO,
        }
    }

    /// Whether the practice still waits for money.
    #[must_use]
    pub fn is_open(&self, today: Date) -> bool {
        self.kind == InvoiceKind::Invoice && self.state(today).is_open()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payment {
    pub id: String,
    pub invoice_id: String,
    pub day: Date,
    /// Negative if money went back to the patient, or on a reversal.
    pub amount: Cents,
    pub way: PaymentWay,
    pub reference: String,
    /// This row undoes another one.
    pub reverses: Option<String>,
    /// Another row has undone this one.
    pub reversed: bool,
}

/// A payment from a bank statement, for one or several invoices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankBooking {
    /// The same entry has the same key in every statement.
    pub key: String,
    /// How much of the entry was booked when it was looked at.
    pub booked: Cents,
    /// Invoices (ids) with what goes to them.
    pub parts: Vec<(String, NewPayment)>,
}

/// A payment that was entered by hand, to be compared with a bank statement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandPayment {
    pub invoice_id: String,
    pub day: Date,
    pub amount: Cents,
}

/// A payment to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPayment {
    pub day: Date,
    pub amount: Cents,
    pub way: PaymentWay,
    pub reference: String,
    /// Entry of a bank statement, or empty.
    pub bank_key: String,
}

/// A reminder to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewReminder {
    pub issued_on: Date,
    pub due_on: Date,
    pub fee: Cents,
    pub interest: Cents,
}

/// A reminder that was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub id: String,
    pub level: u8,
    pub issued_on: Date,
    pub due_on: Date,
    pub fee: Cents,
    pub interest: Cents,
    pub pdf: ContentHash,
}

/// A patient with services that are not on an invoice yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unbilled {
    pub patient_id: PatientId,
    pub patient_name: String,
    pub services: u32,
    pub sum: Cents,
    pub oldest: Date,
}

/// Which invoices to list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvoiceFilter {
    pub patient: Option<PatientId>,
    pub year: Option<i16>,
    /// Only invoices that wait for money, or from which money must go back.
    pub only_open: bool,
    /// 0 for no limit.
    pub limit: usize,
}

pub(crate) const INVOICE: &str = "SELECT i.id, i.patient_id, coalesce(pc.display_name, ''), i.year, i.no, i.kind, \
     o.year, o.no, c.year, c.no AS cancelled_no, i.issued_on, i.due_on, i.recipient, i.net, i.tax, i.gross AS gross, \
     (SELECT coalesce(sum(amount), 0) FROM payment WHERE invoice_id = i.id) AS paid, \
     (SELECT kind FROM invoice_closing WHERE invoice_id = i.id ORDER BY rowid DESC LIMIT 1) AS closing, \
     (SELECT reason FROM invoice_closing WHERE invoice_id = i.id ORDER BY rowid DESC LIMIT 1), \
     (SELECT level FROM dunning WHERE invoice_id = i.id ORDER BY rowid DESC LIMIT 1), \
     (SELECT due_on FROM dunning WHERE invoice_id = i.id ORDER BY rowid DESC LIMIT 1), \
     i.pdf_sha256, \
     (SELECT coalesce(sum(fee), 0) FROM dunning WHERE invoice_id = i.id) \
       + coalesce((SELECT interest FROM dunning WHERE invoice_id = i.id ORDER BY rowid DESC LIMIT 1), 0) \
       AS charges \
     FROM invoice i \
     LEFT JOIN invoice o ON o.id = i.cancels_id \
     LEFT JOIN invoice c ON c.cancels_id = i.id \
     LEFT JOIN patient_current pc ON pc.patient_id = i.patient_id";

/// Invoices whose payments differ from their amount, and cancelled ones: the
/// only ones that can be open. Read from indexes alone.
const NOT_EVEN: &str = "SELECT n.id FROM invoice n WHERE n.kind = 'invoice' \
     AND ((SELECT coalesce(sum(amount), 0) FROM payment WHERE invoice_id = n.id) <> n.gross \
       OR EXISTS (SELECT 1 FROM invoice s WHERE s.cancels_id = n.id))";

/// Services on no invoice, or on one that was cancelled: the only ones that
/// can be left to bill. Read from indexes alone.
const NEVER_OR_CANCELLED: &str = "SELECT f.id FROM performed_service f \
     WHERE NOT EXISTS (SELECT 1 FROM invoice_line l WHERE l.performed_id = f.id) \
     UNION SELECT l.performed_id FROM invoice s JOIN invoice_line l ON l.invoice_id = s.cancels_id \
     WHERE s.cancels_id IS NOT NULL";

fn number_at(r: &Row<'_>, column: usize) -> rusqlite::Result<Option<InvoiceNumber>> {
    Ok(
        match (
            r.get::<_, Option<i16>>(column)?,
            r.get::<_, Option<u32>>(column + 1)?,
        ) {
            (Some(year), Some(no)) => Some(InvoiceNumber { year, no }),
            _ => None,
        },
    )
}

pub(crate) fn hash_at(r: &Row<'_>, column: usize) -> rusqlite::Result<ContentHash> {
    ContentHash::parse(&r.get::<_, String>(column)?).map_err(|e| bad_column(column, e))
}

pub(crate) fn invoice_from_row(r: &Row<'_>) -> rusqlite::Result<Invoice> {
    let patient: String = r.get(1)?;
    let kind: String = r.get(5)?;
    let closing = match r.get::<_, Option<String>>(17)?.as_deref() {
        Some("settled") => Some(Closing::Settled),
        Some("waived") => Some(Closing::Waived(r.get(18)?)),
        _ => None,
    };
    let reminder = match r.get::<_, Option<u8>>(19)? {
        Some(level) => Some((level, date_at(r, 20)?)),
        None => None,
    };
    Ok(Invoice {
        id: r.get(0)?,
        patient_id: patient.parse().map_err(|e| bad_column(1, e))?,
        patient_name: r.get(2)?,
        number: InvoiceNumber {
            year: r.get(3)?,
            no: r.get(4)?,
        },
        kind: if kind == "cancellation" {
            InvoiceKind::Cancellation
        } else {
            InvoiceKind::Invoice
        },
        cancels: number_at(r, 6)?,
        cancelled_by: number_at(r, 8)?,
        issued_on: date_at(r, 10)?,
        due_on: date_at(r, 11)?,
        recipient: r.get(12)?,
        net: Cents(r.get(13)?),
        tax: Cents(r.get(14)?),
        gross: Cents(r.get(15)?),
        paid: Cents(r.get(16)?),
        closing,
        reminder,
        pdf: hash_at(r, 21)?,
        charges: Cents(r.get(22)?),
    })
}

fn invoice(conn: &Connection, id: &str) -> Result<Option<Invoice>, StoreError> {
    Ok(conn
        .prepare_cached(&format!("{INVOICE} WHERE i.id = ?1"))?
        .query_row([id], invoice_from_row)
        .optional()?)
}

/// An invoice that is not itself a cancellation.
fn real_invoice(conn: &Connection, id: &str) -> Result<Invoice, StoreError> {
    invoice(conn, id)?
        .filter(|i| i.kind == InvoiceKind::Invoice)
        .ok_or_else(|| invalid("Rechnung nicht gefunden"))
}

fn lines(conn: &Connection, id: &str) -> Result<Vec<InvoiceLine>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT performed_id, day, number, title, by_analogy, quantity, fee, vat, vat_percent \
         FROM invoice_line WHERE invoice_id = ?1 ORDER BY position",
    )?;
    Ok(stmt
        .query_map([id], line_from_row)?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn line_from_row(r: &Row<'_>) -> rusqlite::Result<InvoiceLine> {
    Ok(InvoiceLine {
        performed_id: r.get(0)?,
        day: date_at(r, 1)?,
        number: r.get(2)?,
        title: r.get(3)?,
        by_analogy: r.get(4)?,
        quantity: r.get(5)?,
        fee: Cents(r.get(6)?),
        vat: vat_at(r, 7)?,
        percent: r.get(8)?,
    })
}

pub(crate) fn way_at(r: &Row<'_>, column: usize) -> rusqlite::Result<PaymentWay> {
    let code: String = r.get(column)?;
    PaymentWay::from_code(&code)
        .ok_or_else(|| bad_column(column, std::io::Error::other(format!("way {code}"))))
}

fn next_number(conn: &Connection, year: i16) -> Result<InvoiceNumber, StoreError> {
    let no = conn.query_row(
        "SELECT max(coalesce((SELECT max(no) + 1 FROM invoice WHERE year = ?1), 1), \
         coalesce((SELECT max(first_no) FROM invoice_series WHERE year = ?1), 1))",
        [year],
        |r| r.get(0),
    )?;
    Ok(InvoiceNumber { year, no })
}

/// The invoice issued last: its id and date.
fn latest(conn: &Connection) -> Result<Option<(String, Date)>, StoreError> {
    Ok(conn
        .prepare_cached("SELECT id, issued_on FROM invoice ORDER BY rowid DESC LIMIT 1")?
        .query_row([], |r| Ok((r.get(0)?, date_at(r, 1)?)))
        .optional()?)
}

/// The number for a document issued on `day`. Numbers and dates rise
/// together, so a clock that was set back is noticed here. If it was the
/// earlier invoice that had the wrong date, the owner can say so
/// ([`Store::set_next_invoice_number`]).
fn number_for(conn: &Connection, day: Date) -> Result<InvoiceNumber, StoreError> {
    if day > today() {
        return Err(invalid("Das Rechnungsdatum liegt in der Zukunft."));
    }
    if let Some((id, last)) = latest(conn)?
        && day < last
    {
        let confirmed: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM invoice_series WHERE after_id = ?1 AND year = ?2)",
            params![id, day.year()],
            |r| r.get(0),
        )?;
        if !confirmed {
            return Err(invalid(format!(
                "Die letzte Rechnung ist vom {}. Eine neue kann kein früheres Datum tragen. \
                 Bitte prüfen, ob das Datum des Rechners stimmt. War es bei der letzten Rechnung \
                 falsch, lässt sich die Nummerierung unter „Rechnungen“, „Angaben“ fortsetzen.",
                last.strftime("%d.%m.%Y")
            )));
        }
    }
    next_number(conn, day.year())
}

struct NewRow<'a> {
    patient: PatientId,
    number: InvoiceNumber,
    cancels: Option<&'a str>,
    issued_on: Date,
    due_on: Date,
    recipient: &'a str,
    lines: &'a [InvoiceLine],
    totals: &'a Totals,
}

/// Checks and stores an invoice; `files` is the key and the folder for the PDF.
fn issue(
    tx: &Transaction<'_>,
    actor: UserId,
    files: (&MasterKey, &Path),
    new: &NewInvoice,
    render: impl FnOnce(InvoiceNumber, &Totals) -> Result<Rendered, StoreError>,
) -> Result<String, StoreError> {
    let recipient = new.recipient.trim();
    if recipient.is_empty() {
        return Err(invalid("Bitte den Empfänger der Rechnung angeben."));
    }
    if new.lines.is_empty() {
        return Err(invalid("Die Rechnung enthält keine Leistung."));
    }
    if new.due_on < new.issued_on {
        return Err(invalid("Das Zahlungsziel liegt vor dem Rechnungsdatum."));
    }
    let totals = line_totals(&new.lines)
        .filter(|t| t.gross <= MAX_AMOUNT)
        .ok_or_else(|| invalid("Der Rechnungsbetrag ist zu groß."))?;
    if let Some(l) = new.lines.iter().find(|l| l.day > new.issued_on) {
        return Err(invalid(format!(
            "Die Leistung vom {} liegt nach dem Rechnungsdatum.",
            l.day.strftime("%d.%m.%Y")
        )));
    }
    for l in &new.lines {
        check_line(tx, new.patient, l)?;
    }
    let number = number_for(tx, new.issued_on)?;
    let doc = render(number, &totals)?;
    let (key, root) = files;
    let pdf = insert_blob(tx, Some(actor), key, root, &doc.pdf)?;
    let row = NewRow {
        patient: new.patient,
        number,
        cancels: None,
        issued_on: new.issued_on,
        due_on: new.due_on,
        recipient,
        lines: &new.lines,
        totals: &totals,
    };
    let id = insert(tx, actor, &row, &doc.content, &pdf)?;
    tx.execute(
        "DELETE FROM invoice_draft WHERE patient_id = ?1",
        [new.patient.to_string()],
    )?;
    refresh(tx, Some(actor), new.patient)?;
    Ok(id)
}

fn insert(
    tx: &Transaction<'_>,
    actor: UserId,
    row: &NewRow<'_>,
    content: &str,
    pdf: &ContentHash,
) -> Result<String, StoreError> {
    let id = uuid::Uuid::now_v7().to_string();
    let kind = if row.cancels.is_some() {
        "cancellation"
    } else {
        "invoice"
    };
    tx.execute(
        "INSERT INTO invoice (id, patient_id, year, no, kind, cancels_id, issued_on, due_on, \
         recipient, net, tax, gross, content, pdf_sha256, created_at, author_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            id,
            row.patient.to_string(),
            row.number.year,
            row.number.no,
            kind,
            row.cancels,
            row.issued_on.to_string(),
            row.due_on.to_string(),
            row.recipient,
            row.totals.net.0,
            row.totals.tax.0,
            row.totals.gross.0,
            content,
            pdf.as_str(),
            now(),
            actor.to_string()
        ],
    )?;
    let mut stmt = tx.prepare_cached(
        "INSERT INTO invoice_line (invoice_id, position, performed_id, day, number, title, \
         by_analogy, quantity, fee, amount, vat, vat_percent) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?;
    for (i, l) in row.lines.iter().enumerate() {
        stmt.execute(params![
            id,
            i64::try_from(i + 1).expect("few lines"),
            l.performed_id,
            l.day.to_string(),
            l.number,
            l.title,
            l.by_analogy,
            l.quantity,
            l.fee.0,
            l.amount().expect("the totals were computed").0,
            l.vat.code(),
            l.percent
        ])?;
    }
    // After the lines: they are part of what is recorded.
    audit::record_row(tx, Some(actor), "invoice", &id, Op::Insert)?;
    Ok(id)
}

/// Compares a line with the service it is about, so that nothing is billed
/// that has changed since the preview.
fn check_line(tx: &Transaction<'_>, patient: PatientId, l: &InvoiceLine) -> Result<(), StoreError> {
    let changed = || {
        invalid(format!(
            "Die Leistung „{}“ hat sich inzwischen geändert. Bitte den Entwurf neu öffnen.",
            l.title
        ))
    };
    let p = performed(tx, &l.performed_id)?.ok_or_else(changed)?;
    if let Some(n) = p.invoice {
        return Err(invalid(format!(
            "Die Leistung „{}“ steht schon auf der Rechnung {n}.",
            l.title
        )));
    }
    let d = &p.data;
    let same = p.patient_id == patient
        && !p.withdrawn
        && d.day == l.day
        && d.number == l.number
        && d.title == l.title
        && d.by_analogy == l.by_analogy
        && d.quantity == l.quantity
        && d.fee == l.fee
        && (d.vat == l.vat || l.vat == VatKind::SmallBusiness && d.vat != VatKind::Healing);
    if same { Ok(()) } else { Err(changed()) }
}

impl Store {
    // --- Numbers -----------------------------------------------------------

    /// The number the next invoice of `year` will get.
    pub fn next_invoice_number(&self, year: i16) -> Result<InvoiceNumber, StoreError> {
        next_number(self.conn(), year)
    }

    /// Lets the numbers of a year go on from `next`, with a reason: another
    /// program was used before, a restored backup lacks invoices that were
    /// sent, or the last invoice has a wrong date. Never back: a number is used
    /// only once.
    pub fn set_next_invoice_number(
        &mut self,
        actor: UserId,
        next: InvoiceNumber,
        reason: &str,
    ) -> Result<(), StoreError> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(invalid(
                "Bitte den Grund angeben. Er steht später in den Daten für die Betriebsprüfung.",
            ));
        }
        self.write(Some(actor), |tx| {
            let free = next_number(tx, next.year)?;
            if next.no < free.no {
                return Err(invalid(format!(
                    "Die nächste freie Nummer ist {free}. Eine kleinere wäre doppelt."
                )));
            }
            let id = uuid::Uuid::now_v7().to_string();
            let after = latest(tx)?.map(|(id, _)| id).unwrap_or_default();
            tx.execute(
                "INSERT INTO invoice_series (id, year, first_no, after_id, reason, created_at, author_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, next.year, next.no, after, reason, now(), actor.to_string()],
            )?;
            audit::record_row(tx, Some(actor), "invoice_series", &id, Op::Insert)?;
            Ok(())
        })
    }

    /// The day the invoice issued last is dated.
    pub fn last_invoice_day(&self) -> Result<Option<Date>, StoreError> {
        Ok(latest(self.conn())?.map(|(_, day)| day))
    }

    /// When this practice was restored from a backup, if no invoice was issued
    /// and no number set since then: invoices sent after that backup are
    /// missing here, and their numbers must not be given out again.
    pub fn numbers_doubtful_since_restore(&self) -> Result<Option<Timestamp>, StoreError> {
        let conn = self.conn();
        let restored: Option<(i64, String)> = conn
            .prepare_cached(
                "SELECT seq, at FROM audit_event WHERE tbl = ?1 AND op = 'system' \
                 ORDER BY seq DESC LIMIT 1",
            )?
            .query_row([audit::RESTORED], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((seq, at)) = restored else {
            return Ok(None);
        };
        let settled: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM audit_event WHERE seq > ?1 \
             AND tbl IN ('invoice', 'invoice_series'))",
            [seq],
            |r| r.get(0),
        )?;
        Ok(at.parse().ok().filter(|_| !settled))
    }

    // --- Drafts ------------------------------------------------------------

    /// Saves the unfinished invoice of a patient, replacing an earlier one.
    pub fn save_invoice_draft(
        &mut self,
        actor: UserId,
        patient: PatientId,
        content: &str,
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            tx.execute(
                "INSERT OR REPLACE INTO invoice_draft (patient_id, content, updated_at, author_id) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![patient.to_string(), content, now(), actor.to_string()],
            )?;
            Ok(())
        })
    }

    pub fn invoice_draft(&self, patient: PatientId) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                "SELECT content FROM invoice_draft WHERE patient_id = ?1",
                [patient.to_string()],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn delete_invoice_draft(
        &mut self,
        actor: UserId,
        patient: PatientId,
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            tx.execute(
                "DELETE FROM invoice_draft WHERE patient_id = ?1",
                [patient.to_string()],
            )?;
            Ok(())
        })
    }

    /// Patients with services that are not on an invoice yet, oldest first.
    /// Blocked and deleted records are left out.
    pub fn unbilled(&self) -> Result<Vec<Unbilled>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT p.patient_id, pc.display_name, count(*), sum(v.quantity * v.fee), min(v.day) \
             FROM performed_service p \
             JOIN performed_service_version v ON v.performed_id = p.id AND v.version = \
               (SELECT max(version) FROM performed_service_version WHERE performed_id = p.id) \
             JOIN patient_current pc ON pc.patient_id = p.patient_id \
             WHERE p.id IN ({NEVER_OR_CANCELLED}) AND NOT v.withdrawn AND NOT pc.hidden \
               AND NOT EXISTS (SELECT 1 FROM billed_service b WHERE b.performed_id = p.id) \
             GROUP BY p.patient_id ORDER BY min(v.day), pc.sort_key",
        ))?;
        Ok(stmt
            .query_map([], |r| {
                let id: String = r.get(0)?;
                Ok(Unbilled {
                    patient_id: id.parse().map_err(|e| bad_column(0, e))?,
                    patient_name: r.get(1)?,
                    services: r.get(2)?,
                    sum: Cents(r.get(3)?),
                    oldest: date_at(r, 4)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    // --- Issuing -----------------------------------------------------------

    /// Issues an invoice: `render` gets the number and returns the document.
    /// The draft of the patient is deleted.
    pub fn issue_invoice(
        &mut self,
        actor: UserId,
        new: &NewInvoice,
        render: impl FnOnce(InvoiceNumber, &Totals) -> Result<Rendered, StoreError>,
    ) -> Result<Invoice, StoreError> {
        let key = self.master_key().clone();
        let root = self.data_dir().attachments();
        let id = self.write(Some(actor), |tx| {
            issue(tx, actor, (&key, &root), new, render)
        })?;
        Ok(self.invoice(&id)?.expect("just issued"))
    }

    /// Issues invoices of the past with their services and payments in one
    /// transaction, in the order of their dates: a large dataset for the
    /// benchmarks. Same checks and rows as in daily use. Not in any release.
    #[cfg(feature = "demo")]
    pub fn issue_past_invoices(
        &mut self,
        actor: UserId,
        list: &[PastInvoice],
    ) -> Result<(), StoreError> {
        let key = self.master_key().clone();
        let root = self.data_dir().attachments();
        self.write(Some(actor), |tx| {
            for past in list {
                let mut new = past.invoice.clone();
                for l in &mut new.lines {
                    let service = crate::services::PerformedData {
                        day: l.day,
                        service_id: None,
                        number: l.number.clone(),
                        title: l.title.clone(),
                        by_analogy: l.by_analogy,
                        quantity: l.quantity,
                        fee: l.fee,
                        vat: l.vat,
                    };
                    l.performed_id =
                        crate::services::insert_performed(tx, actor, new.patient, &service)?;
                }
                let id = issue(tx, actor, (&key, &root), &new, |_, _| {
                    Ok(past.document.clone())
                })?;
                if let Some(p) = &past.payment {
                    add_payment(tx, actor, &id, p)?;
                }
            }
            Ok(())
        })
    }

    /// Cancels an invoice with a document of its own: the same lines with
    /// negative amounts. The services can then go on a new invoice.
    pub fn cancel_invoice(
        &mut self,
        actor: UserId,
        id: &str,
        issued_on: Date,
        render: impl FnOnce(
            InvoiceNumber,
            &Invoice,
            &[InvoiceLine],
            &Totals,
        ) -> Result<Rendered, StoreError>,
    ) -> Result<Invoice, StoreError> {
        let key = self.master_key().clone();
        let root = self.data_dir().attachments();
        let id = self.write(Some(actor), |tx| {
            let original = real_invoice(tx, id)?;
            if let Some(n) = original.cancelled_by {
                return Err(invalid(format!(
                    "Die Rechnung {} ist schon mit {n} storniert.",
                    original.number
                )));
            }
            let lines: Vec<InvoiceLine> = lines(tx, id)?
                .into_iter()
                .map(|l| InvoiceLine {
                    fee: Cents::ZERO - l.fee,
                    ..l
                })
                .collect();
            let totals = line_totals(&lines).expect("mirrors an issued invoice");
            let number = number_for(tx, issued_on)?;
            let doc = render(number, &original, &lines, &totals)?;
            let pdf = insert_blob(tx, Some(actor), &key, &root, &doc.pdf)?;
            let row = NewRow {
                patient: original.patient_id,
                number,
                cancels: Some(id),
                issued_on,
                due_on: issued_on,
                recipient: &original.recipient,
                lines: &lines,
                totals: &totals,
            };
            let id = insert(tx, actor, &row, &doc.content, &pdf)?;
            refresh(tx, Some(actor), original.patient_id)?;
            Ok(id)
        })?;
        Ok(self.invoice(&id)?.expect("just issued"))
    }

    // --- Reading -----------------------------------------------------------

    pub fn invoice(&self, id: &str) -> Result<Option<Invoice>, StoreError> {
        invoice(self.conn(), id)
    }

    pub fn invoice_by_number(&self, n: InvoiceNumber) -> Result<Option<Invoice>, StoreError> {
        Ok(self
            .conn()
            .prepare_cached(&format!("{INVOICE} WHERE i.year = ?1 AND i.no = ?2"))?
            .query_row(params![n.year, n.no], invoice_from_row)
            .optional()?)
    }

    pub fn invoice_lines(&self, id: &str) -> Result<Vec<InvoiceLine>, StoreError> {
        lines(self.conn(), id)
    }

    /// Everything that was printed, as JSON.
    pub fn invoice_content(&self, id: &str) -> Result<String, StoreError> {
        Ok(self
            .conn()
            .query_row("SELECT content FROM invoice WHERE id = ?1", [id], |r| {
                r.get(0)
            })?)
    }

    /// The newest invoice that is not a cancellation: its ID and number.
    pub fn last_invoice(&self) -> Result<Option<(String, InvoiceNumber)>, StoreError> {
        Ok(self
            .conn()
            // `+` keeps SQLite from the index `invoice_sum`, which would mean
            // to read and sort all invoices. The highest number is not always
            // the latest: the clock may have been wrong once.
            .prepare_cached(
                "SELECT id, year, no FROM invoice WHERE +kind = 'invoice' \
                 ORDER BY rowid DESC LIMIT 1",
            )?
            .query_row([], |r| {
                Ok((
                    r.get(0)?,
                    InvoiceNumber {
                        year: r.get(1)?,
                        no: r.get(2)?,
                    },
                ))
            })
            .optional()?)
    }

    /// Invoices and cancellations, newest number first.
    pub fn invoices(&self, filter: &InvoiceFilter) -> Result<Vec<Invoice>, StoreError> {
        // Only the conditions that are asked for, so that each can use its
        // index.
        let mut some = String::from("TRUE");
        if filter.patient.is_some() {
            some.push_str(" AND i.patient_id = ?1");
        }
        if filter.year.is_some() {
            some.push_str(" AND i.year = ?2");
        }
        // Open: neither cancelled nor closed and not fully paid, or money has
        // to go back. The same rule as `Invoice::is_open` and `Invoice::open`.
        let mut open = "TRUE";
        if filter.only_open {
            write!(some, " AND i.id IN ({NOT_EVEN})").expect("a string");
            open = "iif(cancelled_no IS NULL, \
                paid > gross + charges OR (paid < gross AND coalesce(closing, 'reopened') = 'reopened'), \
                paid <> 0)";
        }
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT * FROM ({INVOICE} WHERE {some}) \
             WHERE {open} \
             ORDER BY 4 DESC, 5 DESC LIMIT ?3"
        ))?;
        let limit = if filter.limit == 0 {
            -1
        } else {
            i64::try_from(filter.limit).unwrap_or(i64::MAX)
        };
        Ok(stmt
            .query_map(
                params![filter.patient.map(|p| p.to_string()), filter.year, limit],
                invoice_from_row,
            )?
            .collect::<Result<_, _>>()?)
    }

    /// The years with invoices, newest first.
    pub fn invoice_years(&self) -> Result<Vec<i16>, StoreError> {
        let mut stmt = self
            .conn()
            .prepare_cached("SELECT DISTINCT year FROM invoice ORDER BY year DESC")?;
        Ok(stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?)
    }

    // --- Payments ----------------------------------------------------------

    /// Records money that arrived, or went back (negative). Never cash: the
    /// ways of payment have none.
    pub fn add_payment(
        &mut self,
        actor: UserId,
        invoice_id: &str,
        p: &NewPayment,
    ) -> Result<String, StoreError> {
        self.write(Some(actor), |tx| add_payment(tx, actor, invoice_id, p))
    }

    /// Records the payments of a bank statement: all or none. An entry can be
    /// divided among several invoices, but is not booked again later.
    pub fn add_payments(
        &mut self,
        actor: UserId,
        entries: &[BankBooking],
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            for e in entries {
                if booked_of_bank_entry(tx, &e.key)? != e.booked
                    && let Some((_, p)) = e.parts.first()
                {
                    return Err(invalid(format!(
                        "Die Zahlung über {} vom {} ist schon gebucht.",
                        p.amount,
                        p.day.strftime("%d.%m.%Y")
                    )));
                }
                for (invoice_id, p) in &e.parts {
                    add_payment(tx, actor, invoice_id, p)?;
                }
            }
            Ok(())
        })
    }

    /// Payments entered by hand from `from` to `to` that still count.
    pub fn hand_payments(&self, from: Date, to: Date) -> Result<Vec<HandPayment>, StoreError> {
        // `+`: nearly all rows have no `reverses_id`, so its index is of no use.
        let mut stmt = self.conn().prepare_cached(
            "SELECT invoice_id, day, amount FROM payment p \
             WHERE day BETWEEN ?1 AND ?2 AND bank_key = '' AND +reverses_id IS NULL AND amount > 0 \
             AND NOT EXISTS (SELECT 1 FROM payment r WHERE r.reverses_id = p.id) ORDER BY rowid",
        )?;
        Ok(stmt
            .query_map([from.to_string(), to.to_string()], |r| {
                Ok(HandPayment {
                    invoice_id: r.get(0)?,
                    day: date_at(r, 1)?,
                    amount: Cents(r.get(2)?),
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Undoes a payment recorded by mistake with a second row (REQ-GOBD-1).
    pub fn reverse_payment(&mut self, actor: UserId, payment_id: &str) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| reverse(tx, actor, payment_id).map(drop))
    }

    /// Moves a payment to another invoice of the same patient, for example to
    /// the corrected one after a cancellation: undone here, recorded there.
    pub fn move_payment(
        &mut self,
        actor: UserId,
        payment_id: &str,
        to_invoice: &str,
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            let to = real_invoice(tx, to_invoice)?;
            let locked: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM payment WHERE id = ?1 \
                 AND day <= (SELECT day FROM locked_until))",
                [payment_id],
                |r| r.get(0),
            )?;
            if locked {
                return Err(invalid(
                    "Der Tag dieser Zahlung ist festgeschrieben, deshalb lässt sie sich nicht \
                     übertragen. Bitte stattdessen mit dem heutigen Datum auf der alten Rechnung \
                     eine Rückzahlung und auf der neuen eine Zahlung erfassen.",
                ));
            }
            let (from, old, bank_key) = reverse(tx, actor, payment_id)?;
            if from.patient_id != to.patient_id || from.id == to.id {
                return Err(invalid(
                    "Eine Zahlung lässt sich nur auf eine andere Rechnung derselben Person übertragen.",
                ));
            }
            let again = NewPayment {
                day: old.day,
                amount: old.amount,
                way: old.way,
                reference: old.reference,
                bank_key,
            };
            // A payment that went back needs one that arrived there, too.
            if to.paid + again.amount < Cents::ZERO {
                return Err(invalid(TOO_MUCH_BACK));
            }
            insert_payment(tx, actor, &to, &again, None).map(drop)
        })
    }

    /// The payments of an invoice in the order they were recorded.
    pub fn payments(&self, invoice_id: &str) -> Result<Vec<Payment>, StoreError> {
        payments(self.conn(), invoice_id)
    }

    /// How much of an entry of a bank statement is booked and not undone.
    pub fn booked_of_bank_entry(&self, bank_key: &str) -> Result<Cents, StoreError> {
        booked_of_bank_entry(self.conn(), bank_key)
    }

    /// Stops waiting for the rest of an invoice (`Some`), or takes that back.
    pub fn set_closing(
        &mut self,
        actor: UserId,
        invoice_id: &str,
        closing: Option<&Closing>,
    ) -> Result<(), StoreError> {
        let (kind, reason) = match closing {
            None => ("reopened", ""),
            Some(Closing::Settled) => ("settled", ""),
            Some(Closing::Waived(reason)) => ("waived", reason.trim()),
        };
        if kind == "waived" && reason.is_empty() {
            return Err(invalid("Bitte den Grund für den Erlass angeben."));
        }
        self.write(Some(actor), |tx| {
            let i = real_invoice(tx, invoice_id)?;
            if closing.is_some() == i.closing.is_some() {
                return Err(invalid(if closing.is_some() {
                    "Die Rechnung ist schon erledigt."
                } else {
                    "Die Rechnung ist nicht als erledigt markiert."
                }));
            }
            if closing.is_some() && (i.cancelled_by.is_some() || i.paid >= i.gross) {
                return Err(invalid("Auf dieser Rechnung ist nichts mehr offen."));
            }
            let id = uuid::Uuid::now_v7().to_string();
            tx.execute(
                "INSERT INTO invoice_closing (id, invoice_id, kind, reason, created_at, author_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, invoice_id, kind, reason, now(), actor.to_string()],
            )?;
            audit::record_row(tx, Some(actor), "invoice_closing", &id, Op::Insert)?;
            refresh(tx, Some(actor), i.patient_id)
        })
    }

    // --- Reminders ---------------------------------------------------------

    /// Records the next reminder of an invoice and its letter.
    pub fn add_reminder(
        &mut self,
        actor: UserId,
        invoice_id: &str,
        new: &NewReminder,
        render: impl FnOnce(&Invoice, u8) -> Result<Rendered, StoreError>,
    ) -> Result<u8, StoreError> {
        let NewReminder {
            issued_on,
            due_on,
            fee,
            interest,
        } = *new;
        if due_on < issued_on || issued_on > today() {
            return Err(invalid("Das Datum der Mahnung ist ungültig."));
        }
        if fee < Cents::ZERO || interest < Cents::ZERO {
            return Err(invalid("Gebühr und Zinsen dürfen nicht negativ sein."));
        }
        let key = self.master_key().clone();
        let root = self.data_dir().attachments();
        self.write(Some(actor), |tx| {
            let i = real_invoice(tx, invoice_id)?;
            if !i.is_open(issued_on) {
                return Err(invalid("Auf dieser Rechnung ist nichts mehr offen."));
            }
            let level = i.reminder.map_or(1, |(level, _)| level + 1);
            if level > 3 {
                return Err(invalid("Die letzte Mahnung ist schon verschickt."));
            }
            if level == 1 && fee > Cents::ZERO {
                return Err(invalid("Die erste Erinnerung ist immer kostenlos."));
            }
            let doc = render(&i, level)?;
            let pdf = insert_blob(tx, Some(actor), &key, &root, &doc.pdf)?;
            let id = uuid::Uuid::now_v7().to_string();
            tx.execute(
                "INSERT INTO dunning (id, invoice_id, level, issued_on, due_on, fee, interest, \
                 content, pdf_sha256, created_at, author_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    id,
                    invoice_id,
                    level,
                    issued_on.to_string(),
                    due_on.to_string(),
                    fee.0,
                    interest.0,
                    doc.content,
                    pdf.as_str(),
                    now(),
                    actor.to_string()
                ],
            )?;
            audit::record_row(tx, Some(actor), "dunning", &id, Op::Insert)?;
            refresh(tx, Some(actor), i.patient_id)?;
            Ok(level)
        })
    }

    pub fn reminders(&self, invoice_id: &str) -> Result<Vec<Reminder>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT id, level, issued_on, due_on, fee, interest, pdf_sha256 FROM dunning \
             WHERE invoice_id = ?1 ORDER BY rowid",
        )?;
        Ok(stmt
            .query_map([invoice_id], |r| {
                Ok(Reminder {
                    id: r.get(0)?,
                    level: r.get(1)?,
                    issued_on: date_at(r, 2)?,
                    due_on: date_at(r, 3)?,
                    fee: Cents(r.get(4)?),
                    interest: Cents(r.get(5)?),
                    pdf: hash_at(r, 6)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }
}

/// Money received of an entry that is booked already, as payments of invoices
/// or in the accounting. Negative if the practice paid.
pub(crate) fn booked_of_bank_entry(conn: &Connection, bank_key: &str) -> Result<Cents, StoreError> {
    if let Some(amount) = booked_elsewhere(conn, bank_key)? {
        return Ok(amount);
    }
    // `+` as in `hand_payments`.
    Ok(Cents(
        conn.prepare_cached(
            "SELECT coalesce(sum(amount), 0) FROM payment p \
             WHERE p.bank_key = ?1 AND p.bank_key <> '' AND +p.reverses_id IS NULL \
             AND NOT EXISTS (SELECT 1 FROM payment r WHERE r.reverses_id = p.id)",
        )?
        .query_row([bank_key], |r| r.get(0))?,
    ))
}

const TOO_MUCH_BACK: &str = "Es kann nicht mehr zurückgezahlt werden, als eingegangen ist.";

fn add_payment(
    tx: &Transaction<'_>,
    actor: UserId,
    invoice_id: &str,
    p: &NewPayment,
) -> Result<String, StoreError> {
    if p.amount == Cents::ZERO {
        return Err(invalid("Bitte einen Betrag angeben."));
    }
    if p.amount > MAX_AMOUNT || p.amount < Cents::ZERO - MAX_AMOUNT {
        return Err(invalid("Der Betrag ist zu groß."));
    }
    if p.day > today() {
        return Err(invalid("Das Zahlungsdatum liegt in der Zukunft."));
    }
    let i = real_invoice(tx, invoice_id)?;
    if p.amount < Cents::ZERO && i.paid + p.amount < Cents::ZERO {
        return Err(invalid(TOO_MUCH_BACK));
    }
    insert_payment(tx, actor, &i, p, None)
}

fn insert_payment(
    tx: &Transaction<'_>,
    actor: UserId,
    invoice: &Invoice,
    p: &NewPayment,
    reverses: Option<&str>,
) -> Result<String, StoreError> {
    refuse_locked_day(tx, p.day)?;
    if booked_elsewhere(tx, &p.bank_key)?.is_some() {
        return Err(invalid(format!(
            "Der Eintrag über {} vom {} auf dem Kontoauszug ist schon in der Buchhaltung gebucht.",
            p.amount,
            p.day.strftime("%d.%m.%Y")
        )));
    }
    let id = uuid::Uuid::now_v7().to_string();
    tx.execute(
        "INSERT INTO payment (id, invoice_id, day, amount, way, reference, bank_key, reverses_id, \
         created_at, author_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            id,
            invoice.id,
            p.day.to_string(),
            p.amount.0,
            p.way.code(),
            p.reference.trim(),
            p.bank_key,
            reverses,
            now(),
            actor.to_string()
        ],
    )?;
    audit::record_row(tx, Some(actor), "payment", &id, Op::Insert)?;
    refresh(tx, Some(actor), invoice.patient_id)?;
    Ok(id)
}

/// Writes the row that undoes a payment. Returns its invoice, the payment and
/// the key of its bank entry.
fn reverse(
    tx: &Transaction<'_>,
    actor: UserId,
    payment_id: &str,
) -> Result<(Invoice, Payment, String), StoreError> {
    let (invoice_id, bank_key): (String, String) = tx
        .query_row(
            "SELECT invoice_id, bank_key FROM payment WHERE id = ?1",
            [payment_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| invalid("Zahlung nicht gefunden"))?;
    let old = payments(tx, &invoice_id)?
        .into_iter()
        .find(|p| p.id == payment_id)
        .expect("belongs to this invoice");
    if old.reversed || old.reverses.is_some() {
        return Err(invalid("Diese Zahlung ist schon zurückgenommen."));
    }
    let i = real_invoice(tx, &invoice_id)?;
    if old.amount > Cents::ZERO && i.paid - old.amount < Cents::ZERO {
        return Err(invalid(
            "Von dieser Zahlung ist schon etwas zurückgezahlt. Bitte zuerst die Rückzahlung \
             zurücknehmen.",
        ));
    }
    let undo = NewPayment {
        day: old.day,
        amount: Cents::ZERO - old.amount,
        way: old.way,
        reference: old.reference.clone(),
        bank_key: String::new(),
    };
    insert_payment(tx, actor, &i, &undo, Some(payment_id))?;
    Ok((i, old, bank_key))
}

fn payments(conn: &Connection, invoice_id: &str) -> Result<Vec<Payment>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT p.id, p.day, p.amount, p.way, p.reference, p.reverses_id, \
         EXISTS (SELECT 1 FROM payment r WHERE r.reverses_id = p.id) \
         FROM payment p WHERE p.invoice_id = ?1 ORDER BY p.rowid",
    )?;
    Ok(stmt
        .query_map([invoice_id], |r| {
            Ok(Payment {
                id: r.get(0)?,
                invoice_id: invoice_id.to_owned(),
                day: date_at(r, 1)?,
                amount: Cents(r.get(2)?),
                way: way_at(r, 3)?,
                reference: r.get(4)?,
                reverses: r.get(5)?,
                reversed: r.get(6)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}
