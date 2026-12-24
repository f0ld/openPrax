//! The parts of the patient export that came with prescriptions (P6-16):
//! sheets with their items and withdrawal, and what was sold.
//!
//! Which product of the practice's own list an item was taken from is left
//! out: the list says nothing about the patient, and what a sheet took from it
//! stands on the sheet.

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::StoreError;
use crate::attachments::ContentHash;
use crate::export::rows;
use crate::export_billing::ExportDraft;
use crate::invoices::hash_at;

/// A „Privatrezept“ or „Empfehlung“.
#[derive(Debug, Clone, Serialize)]
pub struct ExportSheet {
    pub id: String,
    pub kind: String,
    pub issued_on: String,
    pub paper: String,
    pub note: String,
    /// The entry on the card that was written with it.
    pub entry_id: String,
    /// The earlier sheet it was taken from.
    pub repeats: Option<String>,
    pub created_at: String,
    pub author: String,
    pub items: Vec<ExportSheetItem>,
    pub withdrawn: Option<ExportWithdrawal>,
    /// Path of the PDF inside the export archive; set by the writer.
    pub file: String,
    #[serde(skip)]
    pub pdf: ContentHash,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportSheetItem {
    pub name: String,
    pub pzn: String,
    pub maker: String,
    pub form: String,
    pub package: String,
    pub composition: String,
    pub quantity: Option<u32>,
    pub instructions: String,
    pub supply: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportWithdrawal {
    pub created_at: String,
    pub author: String,
    pub reason: String,
}

/// The product behind a performed service that was a sale.
#[derive(Debug, Clone, Serialize)]
pub struct ExportSoldProduct {
    pub name: String,
    pub pzn: String,
    pub maker: String,
    pub form: String,
    pub package: String,
    pub batch: String,
}

/// Oldest first.
pub(crate) fn sheets(conn: &Connection, id: &str) -> Result<Vec<ExportSheet>, StoreError> {
    let mut out = rows(
        conn,
        "SELECT p.id, p.kind, p.issued_on, p.paper, p.note, p.entry_id, p.repeats_id, \
                p.created_at, u.display_name, p.pdf_sha256, w.created_at, wu.display_name, w.reason \
         FROM prescription p JOIN user u ON u.id = p.author_id \
         LEFT JOIN prescription_withdrawal w ON w.prescription_id = p.id \
         LEFT JOIN user wu ON wu.id = w.author_id \
         WHERE p.patient_id = ?1 ORDER BY p.issued_on, p.rowid",
        [id],
        |r| {
            let withdrawn_at: Option<String> = r.get(10)?;
            Ok(ExportSheet {
                id: r.get(0)?,
                kind: r.get(1)?,
                issued_on: r.get(2)?,
                paper: r.get(3)?,
                note: r.get(4)?,
                entry_id: r.get(5)?,
                repeats: r.get(6)?,
                created_at: r.get(7)?,
                author: r.get(8)?,
                items: Vec::new(),
                withdrawn: match withdrawn_at {
                    Some(created_at) => Some(ExportWithdrawal {
                        created_at,
                        author: r.get(11)?,
                        reason: r.get(12)?,
                    }),
                    None => None,
                },
                file: String::new(),
                pdf: hash_at(r, 9)?,
            })
        },
    )?;
    for s in &mut out {
        s.items = rows(
            conn,
            "SELECT name, pzn, maker, form, package, composition, quantity, instructions, supply \
             FROM prescription_item WHERE prescription_id = ?1 ORDER BY position",
            [&s.id],
            |r| {
                Ok(ExportSheetItem {
                    name: r.get(0)?,
                    pzn: r.get(1)?,
                    maker: r.get(2)?,
                    form: r.get(3)?,
                    package: r.get(4)?,
                    composition: r.get(5)?,
                    quantity: r.get(6)?,
                    instructions: r.get(7)?,
                    supply: r.get(8)?,
                })
            },
        )?;
    }
    Ok(out)
}

/// What was sold with a performed service; `None` for treatment.
pub(crate) fn sold_product(
    conn: &Connection,
    performed: &str,
) -> Result<Option<ExportSoldProduct>, StoreError> {
    Ok(conn
        .prepare_cached(
            "SELECT v.name, v.pzn, v.maker, v.form, v.package, s.batch \
             FROM performed_product s JOIN product_version v \
             ON v.product_id = s.product_id AND v.version = s.product_version \
             WHERE s.performed_id = ?1",
        )?
        .query_row([performed], |r| {
            Ok(ExportSoldProduct {
                name: r.get(0)?,
                pzn: r.get(1)?,
                maker: r.get(2)?,
                form: r.get(3)?,
                package: r.get(4)?,
                batch: r.get(5)?,
            })
        })
        .optional()?)
}

pub(crate) fn drafts(conn: &Connection, id: &str) -> Result<Vec<ExportDraft>, StoreError> {
    rows(
        conn,
        "SELECT d.updated_at, u.display_name, d.content FROM prescription_draft d \
         JOIN user u ON u.id = d.author_id WHERE d.patient_id = ?1",
        [id],
        |r| {
            let content: String = r.get(2)?;
            Ok(ExportDraft {
                kind: "prescription",
                updated_at: r.get(0)?,
                author: r.get(1)?,
                content: serde_json::from_str(&content)
                    .unwrap_or(serde_json::Value::String(content)),
            })
        },
    )
}
