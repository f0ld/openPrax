//! Prescriptions and recommendations, together „sheets“ (P6-06, spec 8.3,
//! ADR-013).
//!
//! Issuing takes one transaction: the products are compared with the list, the
//! PDF is made by a function the caller passes in, and PDF, entry on the card
//! and rows are stored together. If anything fails, nothing is written. From
//! then on nothing about the sheet changes; withdrawing it adds a row, and a
//! new version of its entry.

use openprax_domain::entry::EntryKind;
use openprax_domain::prescription::{
    Paper, ProductRef, SheetDraft, SheetItem, SheetKind, entry_text, withdrawn_text,
};
use openprax_domain::{EntryId, PatientId, UserId};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use jiff::civil::Date;

use crate::attachments::{ContentHash, insert_blob};
use crate::audit::{self, Op};
use crate::entries::{insert_entry, insert_version};
use crate::invoices::{Rendered, hash_at};
use crate::products::{current, supply_at};
use crate::retention::today;
use crate::services::{bad_column, date_at, invalid};
use crate::{Store, StoreError, now};

/// The longest reason for a withdrawal.
const MAX_REASON: usize = 500;

/// A sheet to issue, as its preview showed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSheet {
    pub patient: PatientId,
    /// The day on the sheet: today, or nothing is issued.
    pub issued_on: Date,
    pub draft: SheetDraft,
}

/// Why and when a sheet was withdrawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withdrawal {
    pub at: String,
    pub author_name: String,
    pub reason: String,
}

/// An issued sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    pub id: String,
    pub patient_id: PatientId,
    pub kind: SheetKind,
    pub issued_on: Date,
    pub paper: Paper,
    /// „Hinweis der Praxis auf dem Blatt“
    pub note: String,
    pub items: Vec<SheetItem>,
    /// The earlier sheet it was taken from.
    pub repeats: Option<String>,
    /// Its entry on the card.
    pub entry_id: EntryId,
    pub pdf: ContentHash,
    pub created_at: String,
    /// Who signs it.
    pub author_name: String,
    pub withdrawn: Option<Withdrawal>,
}

const SHEET: &str = "SELECT p.id, p.patient_id, p.kind, p.issued_on, p.paper, p.note, \
     p.repeats_id, p.entry_id, p.pdf_sha256, p.created_at, u.display_name, \
     w.created_at, wu.display_name, w.reason \
     FROM prescription p JOIN user u ON u.id = p.author_id \
     LEFT JOIN prescription_withdrawal w ON w.prescription_id = p.id \
     LEFT JOIN user wu ON wu.id = w.author_id";

fn sheet_from_row(r: &Row<'_>) -> rusqlite::Result<Sheet> {
    let unknown = |column, what: &str, code: &str| {
        bad_column(column, std::io::Error::other(format!("{what} {code}")))
    };
    let patient: String = r.get(1)?;
    let kind: String = r.get(2)?;
    let paper: String = r.get(4)?;
    let entry: String = r.get(7)?;
    let withdrawn = match r.get::<_, Option<String>>(11)? {
        Some(at) => Some(Withdrawal {
            at,
            author_name: r.get(12)?,
            reason: r.get(13)?,
        }),
        None => None,
    };
    Ok(Sheet {
        id: r.get(0)?,
        patient_id: patient.parse().map_err(|e| bad_column(1, e))?,
        kind: SheetKind::from_code(&kind).ok_or_else(|| unknown(2, "sheet", &kind))?,
        issued_on: date_at(r, 3)?,
        paper: Paper::from_code(&paper).ok_or_else(|| unknown(4, "paper", &paper))?,
        note: r.get(5)?,
        items: Vec::new(),
        repeats: r.get(6)?,
        entry_id: entry.parse().map_err(|e| bad_column(7, e))?,
        pdf: hash_at(r, 8)?,
        created_at: r.get(9)?,
        author_name: r.get(10)?,
        withdrawn,
    })
}

fn items(conn: &Connection, sheet: &str) -> Result<Vec<SheetItem>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT product_id, product_version, name, pzn, maker, form, package, composition, \
         quantity, instructions, supply \
         FROM prescription_item WHERE prescription_id = ?1 ORDER BY position",
    )?;
    Ok(stmt
        .query_map([sheet], |r| {
            let product = match (r.get(0)?, r.get(1)?) {
                (Some(id), Some(version)) => Some(ProductRef { id, version }),
                _ => None,
            };
            Ok(SheetItem {
                product,
                name: r.get(2)?,
                pzn: r.get(3)?,
                maker: r.get(4)?,
                form: r.get(5)?,
                package: r.get(6)?,
                composition: r.get(7)?,
                quantity: r.get(8)?,
                instructions: r.get(9)?,
                supply: supply_at(r, 10)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

fn sheet(conn: &Connection, id: &str) -> Result<Option<Sheet>, StoreError> {
    let found = conn
        .prepare_cached(&format!("{SHEET} WHERE p.id = ?1"))?
        .query_row([id], sheet_from_row)
        .optional()?;
    found
        .map(|s| {
            Ok(Sheet {
                items: items(conn, &s.id)?,
                ..s
            })
        })
        .transpose()
}

/// Whether the list still says what the preview showed (REQ-RX-7).
fn check_products(conn: &Connection, items: &[SheetItem]) -> Result<(), StoreError> {
    for item in items {
        let Some(shown) = &item.product else { continue };
        let same = current(conn, &shown.id)?
            .is_some_and(|p| p.version == shown.version && p.data.active && item.matches(&p.data));
        if !same {
            return Err(StoreError::PreviewOutdated);
        }
    }
    Ok(())
}

fn insert_sheet(
    tx: &Transaction<'_>,
    actor: UserId,
    new: &NewSheet,
    entry: EntryId,
    content: &str,
    pdf: &ContentHash,
) -> Result<String, StoreError> {
    let id = uuid::Uuid::now_v7().to_string();
    let d = &new.draft;
    tx.execute(
        "INSERT INTO prescription (id, patient_id, kind, issued_on, paper, note, entry_id, \
         repeats_id, content, pdf_sha256, created_at, author_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            id,
            new.patient.to_string(),
            d.kind.code(),
            new.issued_on.to_string(),
            d.paper.code(),
            d.note,
            entry.to_string(),
            d.repeats,
            content,
            pdf.as_str(),
            now(),
            actor.to_string()
        ],
    )?;
    let mut stmt = tx.prepare_cached(
        "INSERT INTO prescription_item (prescription_id, position, product_id, product_version, \
         name, pzn, maker, form, package, composition, quantity, instructions, supply) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
    )?;
    for (position, i) in (1i64..).zip(&d.items) {
        stmt.execute(params![
            id,
            position,
            i.product.as_ref().map(|p| &p.id),
            i.product.as_ref().map(|p| p.version),
            i.name,
            i.pzn,
            i.maker,
            i.form,
            i.package,
            i.composition,
            i.quantity,
            i.instructions,
            i.supply.code()
        ])?;
    }
    // After the items: they are part of what is recorded.
    audit::record_row(tx, Some(actor), "prescription", &id, Op::Insert)?;
    Ok(id)
}

impl Store {
    // --- Drafts ------------------------------------------------------------

    /// Saves the unfinished sheet of a patient, replacing an earlier one. An
    /// empty one is not kept.
    pub fn save_sheet_draft(
        &mut self,
        actor: UserId,
        patient: PatientId,
        draft: &SheetDraft,
    ) -> Result<(), StoreError> {
        if draft.is_empty() {
            return self.delete_sheet_draft(actor, patient);
        }
        let content = serde_json::to_string(draft).expect("plain data");
        self.write(Some(actor), |tx| {
            tx.execute(
                "INSERT OR REPLACE INTO prescription_draft (patient_id, content, updated_at, author_id) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![patient.to_string(), content, now(), actor.to_string()],
            )?;
            Ok(())
        })
    }

    /// The unfinished sheet of a patient. One that cannot be read any more is
    /// as good as none.
    pub fn sheet_draft(&self, patient: PatientId) -> Result<Option<SheetDraft>, StoreError> {
        let content: Option<String> = self
            .conn()
            .query_row(
                "SELECT content FROM prescription_draft WHERE patient_id = ?1",
                [patient.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(content.and_then(|c| serde_json::from_str(&c).ok()))
    }

    pub fn delete_sheet_draft(
        &mut self,
        actor: UserId,
        patient: PatientId,
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            tx.execute(
                "DELETE FROM prescription_draft WHERE patient_id = ?1",
                [patient.to_string()],
            )?;
            Ok(())
        })
    }

    // --- Issued sheets -----------------------------------------------------

    /// Issues a sheet in the name of `actor`. `render` gets the draft as it is
    /// stored and returns the page and its content.
    ///
    /// Refuses with [`StoreError::PreviewOutdated`] if the day or a product is
    /// not what `new` says.
    pub fn issue_sheet(
        &mut self,
        actor: UserId,
        new: &NewSheet,
        render: impl FnOnce(&SheetDraft) -> Result<Rendered, StoreError>,
    ) -> Result<Sheet, StoreError> {
        let new = NewSheet {
            draft: new.draft.checked().map_err(invalid)?,
            ..new.clone()
        };
        let key = self.master_key().clone();
        let root = self.data_dir().attachments();
        let id = self.write(Some(actor), |tx| {
            if new.issued_on != today() {
                return Err(StoreError::PreviewOutdated);
            }
            check_products(tx, &new.draft.items)?;
            let doc = render(&new.draft)?;
            let pdf = insert_blob(tx, Some(actor), &key, &root, &doc.pdf)?;
            let d = &new.draft;
            let text = entry_text(d.kind, new.issued_on, &d.items, &d.note);
            let entry = insert_entry(
                tx,
                actor,
                new.patient,
                EntryKind::Medikation,
                &now(),
                &text,
                &[],
            )?;
            let id = insert_sheet(tx, actor, &new, entry, &doc.content, &pdf)?;
            tx.execute(
                "DELETE FROM prescription_draft WHERE patient_id = ?1",
                [new.patient.to_string()],
            )?;
            Ok(id)
        })?;
        Ok(self.sheet(&id)?.expect("just issued"))
    }

    pub fn sheet(&self, id: &str) -> Result<Option<Sheet>, StoreError> {
        sheet(self.conn(), id)
    }

    /// The sheets of a patient, newest first, withdrawn ones included.
    pub fn sheets(
        &self,
        patient: PatientId,
        limit: Option<usize>,
    ) -> Result<Vec<Sheet>, StoreError> {
        let limit = limit.map_or(-1, |n| i64::try_from(n).unwrap_or(i64::MAX));
        let mut stmt = self.conn().prepare_cached(&format!(
            "{SHEET} WHERE p.patient_id = ?1 ORDER BY p.issued_on DESC, p.rowid DESC LIMIT ?2"
        ))?;
        let mut list = stmt
            .query_map(params![patient.to_string(), limit], sheet_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        for s in &mut list {
            s.items = items(self.conn(), &s.id)?;
        }
        Ok(list)
    }

    /// Kind, paper and „on A4“ of the sheet issued last, whoever it was for:
    /// what the next one starts with.
    pub fn last_sheet_format(&self) -> Result<Option<(SheetKind, Paper, bool)>, StoreError> {
        let found: Option<(String, String, bool)> = self
            .conn()
            .query_row(
                "SELECT kind, paper, coalesce(json_extract(content, '$.on_a4'), 0) \
                 FROM prescription ORDER BY rowid DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(found.and_then(|(kind, paper, on_a4)| {
            Some((
                SheetKind::from_code(&kind)?,
                Paper::from_code(&paper)?,
                on_a4,
            ))
        }))
    }

    /// Everything that was printed, as JSON.
    pub fn sheet_content(&self, id: &str) -> Result<String, StoreError> {
        Ok(self.conn().query_row(
            "SELECT content FROM prescription WHERE id = ?1",
            [id],
            |r| r.get(0),
        )?)
    }

    /// Marks a sheet as withdrawn. It stays readable; its entry on the card
    /// gets a new version that says so (REQ-RX-11).
    pub fn withdraw_sheet(
        &mut self,
        actor: UserId,
        id: &str,
        reason: &str,
    ) -> Result<Sheet, StoreError> {
        let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
        if reason.is_empty() {
            return Err(invalid("Bitte den Grund angeben."));
        }
        if reason.chars().count() > MAX_REASON {
            return Err(invalid(format!(
                "Der Grund ist zu lang (höchstens {MAX_REASON} Zeichen)."
            )));
        }
        self.write(Some(actor), |tx| {
            let s = sheet(tx, id)?.ok_or_else(|| invalid("Rezept nicht gefunden"))?;
            if s.withdrawn.is_some() {
                return Err(invalid("Dieses Blatt ist schon zurückgezogen."));
            }
            tx.execute(
                "INSERT INTO prescription_withdrawal (prescription_id, reason, created_at, author_id) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, reason, now(), actor.to_string()],
            )?;
            audit::record_row(tx, Some(actor), "prescription_withdrawal", id, Op::Insert)?;
            // The entry may have been corrected since.
            let (version, body): (u32, String) = tx.query_row(
                "SELECT version, body FROM entry_version WHERE entry_id = ?1 \
                 ORDER BY version DESC LIMIT 1",
                [s.entry_id.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let body = withdrawn_text(today(), &reason, &body);
            insert_version(tx, actor, s.entry_id, version + 1, &body, &reason, &[])
        })?;
        Ok(self.sheet(id)?.expect("just withdrawn"))
    }
}
