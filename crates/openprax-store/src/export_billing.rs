//! The parts of the patient export that came with billing (P4-19): services,
//! invoices with everything that belongs to them, accesses and drafts.
//!
//! The hash that keeps a bank entry from being booked twice is left out: it
//! says nothing about the patient that the payment itself does not say.

use rusqlite::Connection;
use serde::Serialize;

use crate::StoreError;
use crate::attachments::ContentHash;
use crate::export::rows;
use crate::export_prescriptions::{self as prescriptions, ExportSoldProduct};
use crate::invoices::hash_at;

#[derive(Debug, Clone, Serialize)]
pub struct ExportService {
    pub id: String,
    pub created_at: String,
    pub author: String,
    /// Set if it was no treatment but a sale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product: Option<ExportSoldProduct>,
    pub versions: Vec<ExportServiceVersion>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportServiceVersion {
    pub version: u32,
    pub valid_from: String,
    pub author: String,
    pub day: String,
    pub number: String,
    pub title: String,
    pub by_analogy: bool,
    pub quantity: u32,
    pub fee_cents: i64,
    pub vat: String,
    pub withdrawn: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportInvoice {
    #[serde(skip)]
    id: String,
    pub number: String,
    pub kind: String,
    pub cancels: Option<String>,
    pub issued_on: String,
    pub due_on: String,
    pub recipient: Vec<String>,
    pub diagnoses: Vec<String>,
    pub net_cents: i64,
    pub tax_cents: i64,
    pub gross_cents: i64,
    pub created_at: String,
    pub author: String,
    pub lines: Vec<ExportLine>,
    pub payments: Vec<ExportPayment>,
    pub notes: Vec<ExportNote>,
    pub reminders: Vec<ExportReminder>,
    /// Path of the PDF inside the export archive; set by the writer.
    pub file: String,
    #[serde(skip)]
    pub pdf: ContentHash,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportLine {
    pub service_id: String,
    pub day: String,
    pub number: String,
    pub title: String,
    pub by_analogy: bool,
    pub quantity: u32,
    pub fee_cents: i64,
    pub amount_cents: i64,
    pub vat: String,
    pub vat_percent: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportPayment {
    pub id: String,
    pub day: String,
    pub amount_cents: i64,
    pub way: String,
    pub reference: String,
    pub reverses: Option<String>,
    pub created_at: String,
    pub author: String,
}

/// Whether an invoice is still pursued.
#[derive(Debug, Clone, Serialize)]
pub struct ExportNote {
    pub kind: String,
    pub reason: String,
    pub created_at: String,
    pub author: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportReminder {
    pub level: u8,
    pub issued_on: String,
    pub due_on: String,
    pub fee_cents: i64,
    pub interest_cents: i64,
    pub created_at: String,
    pub author: String,
    /// Path of the PDF inside the export archive; set by the writer.
    pub file: String,
    #[serde(skip)]
    pub pdf: ContentHash,
}

/// When the record was opened or exported. Without the name: a patient may
/// ask for the time and the purpose, but as a rule not for the employee (CJEU
/// C-579/21).
#[derive(Debug, Clone, Serialize)]
pub struct ExportAccess {
    pub at: String,
    /// The stored code; the writer turns it into a readable label.
    pub action: String,
}

/// Unfinished work, not part of the record.
#[derive(Debug, Clone, Serialize)]
pub struct ExportDraft {
    pub kind: &'static str,
    pub updated_at: String,
    pub author: String,
    pub content: serde_json::Value,
}

pub(crate) fn services(conn: &Connection, id: &str) -> Result<Vec<ExportService>, StoreError> {
    let mut out = rows(
        conn,
        "SELECT p.id, p.created_at, u.display_name FROM performed_service p \
         JOIN user u ON u.id = p.author_id WHERE p.patient_id = ?1 ORDER BY p.rowid",
        [id],
        |r| {
            Ok(ExportService {
                id: r.get(0)?,
                created_at: r.get(1)?,
                author: r.get(2)?,
                product: None,
                versions: Vec::new(),
            })
        },
    )?;
    for s in &mut out {
        s.product = prescriptions::sold_product(conn, &s.id)?;
        s.versions = rows(
            conn,
            "SELECT v.version, v.valid_from, u.display_name, v.day, v.number, v.title, \
                    v.by_analogy, v.quantity, v.fee, v.vat, v.withdrawn \
             FROM performed_service_version v JOIN user u ON u.id = v.author_id \
             WHERE v.performed_id = ?1 ORDER BY v.version",
            [&s.id],
            |r| {
                Ok(ExportServiceVersion {
                    version: r.get(0)?,
                    valid_from: r.get(1)?,
                    author: r.get(2)?,
                    day: r.get(3)?,
                    number: r.get(4)?,
                    title: r.get(5)?,
                    by_analogy: r.get(6)?,
                    quantity: r.get(7)?,
                    fee_cents: r.get(8)?,
                    vat: r.get(9)?,
                    withdrawn: r.get(10)?,
                })
            },
        )?;
    }
    Ok(out)
}

/// A list of texts from what was printed; empty if it is not there.
fn printed(content: &serde_json::Value, field: &str) -> Vec<String> {
    content[field]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn invoices(conn: &Connection, id: &str) -> Result<Vec<ExportInvoice>, StoreError> {
    let number = |alias: &str| format!("printf('%d-%05d', {alias}.year, {alias}.no)");
    let mut out = rows(
        conn,
        &format!(
            "SELECT i.id, {}, i.kind, iif(o.id IS NULL, NULL, {}), i.issued_on, i.due_on, \
                    i.recipient, i.content, i.net, i.tax, i.gross, i.created_at, u.display_name, \
                    i.pdf_sha256 \
             FROM invoice i JOIN user u ON u.id = i.author_id \
             LEFT JOIN invoice o ON o.id = i.cancels_id \
             WHERE i.patient_id = ?1 ORDER BY i.year, i.no",
            number("i"),
            number("o"),
        ),
        [id],
        |r| {
            let content: serde_json::Value =
                serde_json::from_str(&r.get::<_, String>(7)?).unwrap_or_default();
            let mut recipient = printed(&content, "recipient");
            if recipient.is_empty() {
                recipient.push(r.get(6)?);
            }
            Ok(ExportInvoice {
                id: r.get(0)?,
                number: r.get(1)?,
                kind: r.get(2)?,
                cancels: r.get(3)?,
                issued_on: r.get(4)?,
                due_on: r.get(5)?,
                recipient,
                diagnoses: printed(&content, "diagnoses"),
                net_cents: r.get(8)?,
                tax_cents: r.get(9)?,
                gross_cents: r.get(10)?,
                created_at: r.get(11)?,
                author: r.get(12)?,
                lines: Vec::new(),
                payments: Vec::new(),
                notes: Vec::new(),
                reminders: Vec::new(),
                file: String::new(),
                pdf: hash_at(r, 13)?,
            })
        },
    )?;
    for i in &mut out {
        i.lines = lines(conn, &i.id)?;
        i.payments = payments(conn, &i.id)?;
        i.notes = notes(conn, &i.id)?;
        i.reminders = reminders(conn, &i.id)?;
    }
    Ok(out)
}

fn lines(conn: &Connection, invoice: &str) -> Result<Vec<ExportLine>, StoreError> {
    rows(
        conn,
        "SELECT performed_id, day, number, title, by_analogy, quantity, fee, amount, vat, \
                vat_percent \
         FROM invoice_line WHERE invoice_id = ?1 ORDER BY position",
        [invoice],
        |r| {
            Ok(ExportLine {
                service_id: r.get(0)?,
                day: r.get(1)?,
                number: r.get(2)?,
                title: r.get(3)?,
                by_analogy: r.get(4)?,
                quantity: r.get(5)?,
                fee_cents: r.get(6)?,
                amount_cents: r.get(7)?,
                vat: r.get(8)?,
                vat_percent: r.get(9)?,
            })
        },
    )
}

fn payments(conn: &Connection, invoice: &str) -> Result<Vec<ExportPayment>, StoreError> {
    rows(
        conn,
        "SELECT p.id, p.day, p.amount, p.way, p.reference, p.reverses_id, p.created_at, \
                u.display_name \
         FROM payment p JOIN user u ON u.id = p.author_id \
         WHERE p.invoice_id = ?1 ORDER BY p.rowid",
        [invoice],
        |r| {
            Ok(ExportPayment {
                id: r.get(0)?,
                day: r.get(1)?,
                amount_cents: r.get(2)?,
                way: r.get(3)?,
                reference: r.get(4)?,
                reverses: r.get(5)?,
                created_at: r.get(6)?,
                author: r.get(7)?,
            })
        },
    )
}

fn notes(conn: &Connection, invoice: &str) -> Result<Vec<ExportNote>, StoreError> {
    rows(
        conn,
        "SELECT c.kind, c.reason, c.created_at, u.display_name \
         FROM invoice_closing c JOIN user u ON u.id = c.author_id \
         WHERE c.invoice_id = ?1 ORDER BY c.rowid",
        [invoice],
        |r| {
            Ok(ExportNote {
                kind: r.get(0)?,
                reason: r.get(1)?,
                created_at: r.get(2)?,
                author: r.get(3)?,
            })
        },
    )
}

fn reminders(conn: &Connection, invoice: &str) -> Result<Vec<ExportReminder>, StoreError> {
    rows(
        conn,
        "SELECT d.level, d.issued_on, d.due_on, d.fee, d.interest, d.created_at, \
                u.display_name, d.pdf_sha256 \
         FROM dunning d JOIN user u ON u.id = d.author_id \
         WHERE d.invoice_id = ?1 ORDER BY d.rowid",
        [invoice],
        |r| {
            Ok(ExportReminder {
                level: r.get(0)?,
                issued_on: r.get(1)?,
                due_on: r.get(2)?,
                fee_cents: r.get(3)?,
                interest_cents: r.get(4)?,
                created_at: r.get(5)?,
                author: r.get(6)?,
                file: String::new(),
                pdf: hash_at(r, 7)?,
            })
        },
    )
}

pub(crate) fn access(conn: &Connection, id: &str) -> Result<Vec<ExportAccess>, StoreError> {
    rows(
        conn,
        "SELECT at, action FROM access_log WHERE patient_id = ?1 ORDER BY at, rowid",
        [id],
        |r| {
            Ok(ExportAccess {
                at: r.get(0)?,
                action: r.get(1)?,
            })
        },
    )
}

pub(crate) fn drafts(conn: &Connection, id: &str) -> Result<Vec<ExportDraft>, StoreError> {
    let mut out = rows(
        conn,
        "SELECT d.updated_at, u.display_name, d.text FROM draft d JOIN user u ON u.id = d.user_id \
         WHERE d.patient_id = ?1 AND d.text <> '' ORDER BY d.updated_at",
        [id],
        |r| {
            Ok(ExportDraft {
                kind: "entry",
                updated_at: r.get(0)?,
                author: r.get(1)?,
                content: serde_json::Value::String(r.get(2)?),
            })
        },
    )?;
    out.extend(rows(
        conn,
        "SELECT d.updated_at, u.display_name, d.content FROM invoice_draft d \
         JOIN user u ON u.id = d.author_id WHERE d.patient_id = ?1",
        [id],
        |r| {
            let content: String = r.get(2)?;
            Ok(ExportDraft {
                kind: "invoice",
                updated_at: r.get(0)?,
                author: r.get(1)?,
                content: serde_json::from_str(&content)
                    .unwrap_or(serde_json::Value::String(content)),
            })
        },
    )?);
    out.extend(prescriptions::drafts(conn, id)?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use openprax_crypto::MasterKey;

    use crate::{DataDir, PracticeInfo, Store};

    /// Tables whose rows about a patient are in the export.
    const EXPORTED: &[&str] = &[
        "access_log",
        "appointment_version",
        "attachment",
        "blob", // the files themselves
        "consent",
        "diagnosis",
        "draft",
        "dunning",
        "entry",
        "entry_version",
        "import_origin",
        "import_run",
        "invoice",
        "invoice_closing",
        "invoice_draft",
        "invoice_line",
        "patient",
        "patient_deceased",
        "patient_fee_list",
        "patient_version",
        "payment",
        "performed_product",
        "performed_service",
        "performed_service_version",
        "prescription",
        "prescription_draft",
        "prescription_item",
        "prescription_withdrawal",
        "retention",
        "retention_extension",
    ];

    /// Tables that say nothing about a patient, or only repeat what is
    /// exported anyway.
    const NOT_EXPORTED: &[&str] = &[
        "absence",             // of employees, without a reason
        "appointment_contact", // nobody with a record; has a sheet of its own
        "appointment_type",    // its name is in each appointment
        "appointment_type_service",
        "asset", // accounting (v19): what the practice spends, nothing about patients
        "asset_booking",
        "asset_disposal",
        "asset_extra",
        "asset_version",
        "audit_event", // hashes and IDs of the rows above
        "book_deletion",
        "book_purge_guard",
        "booking", // names who was paid
        "booking_draft",
        "booking_line",
        "booking_receipt",
        "calendar_link",     // where the practitioner's busy times go
        "calendar_resource", // names are in each appointment
        "deletion_log",      // only records that are gone
        "entry_fts",         // search index of the entries
        "fee_list",
        "fee_list_item",
        "icd_code",
        "invoice_series",
        "patient_current",    // the newest patient_version
        "patient_name_token", // search index of the names
        "period_lock",
        "practice",
        "practice_detail",
        "product", // the practice's own list; what a sheet took from it is on the sheet
        "product_version",
        "purge_guard", // only while deleting
        "receipt",     // bills to the practice; one that names a patient is found by hand
        "receipt_closing",
        "retention_rule",
        "service",
        "service_version",
        "snippet",
        "tax_year_version",
        "treatment_case", // not used by any version so far
        "user",
        "work_schedule",
        "work_slot",
        "year_close",
        "year_item",
    ];

    /// The answer to a request under Art. 15 is complete: a new table must be
    /// put into the export, or named above with the reason.
    #[test]
    fn every_table_is_exported_or_left_out_for_a_reason() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = DataDir::new(tmp.path().join("p"));
        let practice = PracticeInfo {
            name: "P".into(),
            owner: "O".into(),
            address: String::new(),
            tax_number: String::new(),
            permit_authority: String::new(),
        };
        let store = Store::create(&dir, &MasterKey::generate(), &practice).unwrap();
        let tables = super::rows(
            store.conn(),
            "SELECT name FROM sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'entry_fts_%'",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap();
        for table in &tables {
            let known = [EXPORTED, NOT_EXPORTED]
                .iter()
                .filter(|list| list.contains(&table.as_str()))
                .count();
            assert_eq!(known, 1, "{table}");
        }
        assert_eq!(tables.len(), EXPORTED.len() + NOT_EXPORTED.len());
    }
}
