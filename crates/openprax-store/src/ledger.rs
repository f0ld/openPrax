//! Everything that was booked in a period, for the tax adviser and for tax
//! audits (P4-14 to P4-16). Leaves out diagnoses, the texts of bank transfers and
//! the reasons for closing an invoice: they can reveal something about health.

use std::collections::HashMap;

use jiff::Timestamp;
use jiff::civil::Date;
use openprax_domain::Cents;
use openprax_domain::billing::{InvoiceNumber, PaymentWay, Totals};
use rusqlite::{Connection, Row, params};

use crate::invoices::{
    INVOICE, Invoice, InvoiceLine, invoice_from_row, line_from_row, line_totals, way_at,
};
use crate::services::date_at;
use crate::{Store, StoreError};

/// Who saved something, and when (UTC).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub created_at: String,
    pub author: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerInvoice {
    pub invoice: Invoice,
    pub patient_no: i64,
    pub lines: Vec<InvoiceLine>,
    /// By kind and rate of VAT.
    pub totals: Totals,
    pub origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerPayment {
    pub id: String,
    pub invoice_id: String,
    pub day: Date,
    pub amount: Cents,
    pub way: PaymentWay,
    /// This row undoes another one.
    pub reverses: Option<String>,
    /// What had been paid on the invoice before this row, without what was
    /// undone. A row that undoes another one has the value of that one: it takes
    /// back exactly what the other one booked.
    pub paid_before: Cents,
    pub origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerReminder {
    pub invoice_id: String,
    pub level: u8,
    pub issued_on: Date,
    pub due_on: Date,
    pub fee: Cents,
    pub interest: Cents,
    pub origin: Origin,
}

/// An invoice was taken off the list of open ones, or put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerClosing {
    pub invoice_id: String,
    /// `settled`, `waived` or `reopened`
    pub kind: String,
    pub origin: Origin,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ledger {
    /// Issued in the period, or with something booked on them in it. By number.
    pub invoices: Vec<LedgerInvoice>,
    pub payments: Vec<LedgerPayment>,
    pub reminders: Vec<LedgerReminder>,
    pub closings: Vec<LedgerClosing>,
}

/// A payment or its reversal that was entered after its period had been
/// exported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatePayment {
    pub number: InvoiceNumber,
    pub day: Date,
    pub amount: Cents,
}

/// The numbers of a year went on from another one than the next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesChange {
    pub next: InvoiceNumber,
    pub reason: String,
    pub origin: Origin,
}

/// Invoices the period is about.
const USED: &str = "(SELECT id FROM invoice WHERE issued_on BETWEEN ?1 AND ?2 \
     UNION SELECT cancels_id FROM invoice WHERE issued_on BETWEEN ?1 AND ?2 AND cancels_id IS NOT NULL \
     UNION SELECT invoice_id FROM payment WHERE day BETWEEN ?1 AND ?2 \
     UNION SELECT invoice_id FROM dunning WHERE issued_on BETWEEN ?1 AND ?2 \
     UNION SELECT invoice_id FROM invoice_closing WHERE substr(created_at, 1, 10) BETWEEN ?1 AND ?2)";

fn origin_at(r: &Row<'_>, column: usize) -> rusqlite::Result<Origin> {
    Ok(Origin {
        created_at: r.get(column)?,
        author: r.get(column + 1)?,
    })
}

fn invoices(conn: &Connection, from: Date, to: Date) -> Result<Vec<LedgerInvoice>, StoreError> {
    let period = params![from.to_string(), to.to_string()];
    let mut lines: HashMap<String, Vec<InvoiceLine>> = HashMap::new();
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT performed_id, day, number, title, by_analogy, quantity, fee, vat, vat_percent, \
         invoice_id FROM invoice_line WHERE invoice_id IN {USED} ORDER BY invoice_id, position"
    ))?;
    for row in stmt.query_map(period, |r| Ok((r.get(9)?, line_from_row(r)?)))? {
        let (invoice, line): (String, InvoiceLine) = row?;
        lines.entry(invoice).or_default().push(line);
    }

    let mut origins: HashMap<String, (i64, Origin)> = conn
        .prepare_cached(&format!(
            "SELECT i.id, p.patient_no, i.created_at, u.display_name FROM invoice i \
             JOIN patient p ON p.id = i.patient_id JOIN user u ON u.id = i.author_id \
             WHERE i.id IN {USED}"
        ))?
        .query_map(period, |r| Ok((r.get(0)?, (r.get(1)?, origin_at(r, 2)?))))?
        .collect::<Result<_, _>>()?;

    let mut invoices = Vec::new();
    let mut stmt = conn.prepare_cached(&format!(
        "{INVOICE} WHERE i.id IN {USED} ORDER BY i.year, i.no"
    ))?;
    for invoice in stmt.query_map(period, invoice_from_row)? {
        let invoice = invoice?;
        let lines = lines.remove(&invoice.id).unwrap_or_default();
        let totals = line_totals(&lines)
            .filter(|t| (t.net, t.tax, t.gross) == (invoice.net, invoice.tax, invoice.gross))
            .ok_or_else(|| {
                StoreError::Invalid(format!(
                    "Die Beträge der Rechnung {} passen nicht zu ihren Positionen. Bitte die \
                     Daten prüfen.",
                    invoice.number
                ))
            })?;
        let (patient_no, origin) = origins
            .remove(&invoice.id)
            .expect("every invoice has a patient and an author");
        invoices.push(LedgerInvoice {
            invoice,
            patient_no,
            lines,
            totals,
            origin,
        });
    }
    Ok(invoices)
}

impl Store {
    /// Payments of a period that were entered after `since`: a file saved then
    /// lacks them. A reversal has the day of the payment it undoes.
    pub fn payments_entered_after(
        &self,
        from: Date,
        to: Date,
        since: Timestamp,
    ) -> Result<Vec<LatePayment>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT i.year, i.no, p.day, p.amount, p.created_at FROM payment p \
             JOIN invoice i ON i.id = p.invoice_id \
             WHERE p.day BETWEEN ?1 AND ?2 ORDER BY p.day, p.rowid",
        )?;
        let rows = stmt.query_map([from.to_string(), to.to_string()], |r| {
            let late = LatePayment {
                number: InvoiceNumber {
                    year: r.get(0)?,
                    no: r.get(1)?,
                },
                day: date_at(r, 2)?,
                amount: Cents(r.get(3)?),
            };
            Ok((late, r.get::<_, String>(4)?))
        })?;
        let mut late = Vec::new();
        for row in rows {
            let (payment, created) = row?;
            if created.parse::<Timestamp>().is_ok_and(|at| at > since) {
                late.push(payment);
            }
        }
        Ok(late)
    }

    /// Where the invoice numbers of these years have a gap, and why.
    pub fn series_changes(&self, from: i16, to: i16) -> Result<Vec<SeriesChange>, StoreError> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT s.year, s.first_no, s.reason, s.created_at, u.display_name \
                 FROM invoice_series s JOIN user u ON u.id = s.author_id \
                 WHERE s.year BETWEEN ?1 AND ?2 ORDER BY s.rowid",
            )?
            .query_map([from, to], |r| {
                Ok(SeriesChange {
                    next: InvoiceNumber {
                        year: r.get(0)?,
                        no: r.get(1)?,
                    },
                    reason: r.get(2)?,
                    origin: origin_at(r, 3)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// What was booked from `from` to `to`, both included.
    pub fn ledger(&self, from: Date, to: Date) -> Result<Ledger, StoreError> {
        let conn = self.conn();
        let period = params![from.to_string(), to.to_string()];
        let invoices = invoices(conn, from, to)?;

        // `+`: nearly all rows have no `reverses_id`, so its index is of no use.
        let payments = conn
            .prepare_cached(
                "SELECT p.id, p.invoice_id, p.day, p.amount, p.way, p.reverses_id, \
                 (SELECT coalesce(sum(b.amount), 0) FROM payment b \
                  WHERE b.invoice_id = p.invoice_id AND +b.reverses_id IS NULL \
                  AND b.rowid < coalesce((SELECT o.rowid FROM payment o WHERE o.id = p.reverses_id), p.rowid) \
                  AND NOT EXISTS (SELECT 1 FROM payment u WHERE u.reverses_id = b.id)), \
                 p.created_at, u.display_name \
                 FROM payment p JOIN user u ON u.id = p.author_id \
                 WHERE p.day BETWEEN ?1 AND ?2 ORDER BY p.day, p.rowid",
            )?
            .query_map(period, |r| {
                Ok(LedgerPayment {
                    id: r.get(0)?,
                    invoice_id: r.get(1)?,
                    day: date_at(r, 2)?,
                    amount: Cents(r.get(3)?),
                    way: way_at(r, 4)?,
                    reverses: r.get(5)?,
                    paid_before: Cents(r.get(6)?),
                    origin: origin_at(r, 7)?,
                })
            })?
            .collect::<Result<_, _>>()?;

        let reminders = conn
            .prepare_cached(
                "SELECT d.invoice_id, d.level, d.issued_on, d.due_on, d.fee, d.interest, \
                 d.created_at, u.display_name FROM dunning d JOIN user u ON u.id = d.author_id \
                 WHERE d.issued_on BETWEEN ?1 AND ?2 ORDER BY d.rowid",
            )?
            .query_map(period, |r| {
                Ok(LedgerReminder {
                    invoice_id: r.get(0)?,
                    level: r.get(1)?,
                    issued_on: date_at(r, 2)?,
                    due_on: date_at(r, 3)?,
                    fee: Cents(r.get(4)?),
                    interest: Cents(r.get(5)?),
                    origin: origin_at(r, 6)?,
                })
            })?
            .collect::<Result<_, _>>()?;

        let closings = conn
            .prepare_cached(
                "SELECT c.invoice_id, c.kind, c.created_at, u.display_name \
                 FROM invoice_closing c JOIN user u ON u.id = c.author_id \
                 WHERE substr(c.created_at, 1, 10) BETWEEN ?1 AND ?2 ORDER BY c.rowid",
            )?
            .query_map(period, |r| {
                Ok(LedgerClosing {
                    invoice_id: r.get(0)?,
                    kind: r.get(1)?,
                    origin: origin_at(r, 2)?,
                })
            })?
            .collect::<Result<_, _>>()?;

        Ok(Ledger {
            invoices,
            payments,
            reminders,
            closings,
        })
    }
}
