//! Receipts (Belege, P7-07, REQ-ACC-1 to REQ-ACC-4).
//!
//! A receipt is the file as it came in, encrypted like an attachment, with a
//! running number. Adding it is a record of its own, before anything is
//! booked. It is never deleted before the tax year goes as a whole; what is
//! not needed is put aside with a reason.

use jiff::civil::Date;
use openprax_domain::UserId;
use openprax_domain::accounting::{ReceiptKind, ReceiptNumber};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params, params_from_iter};

use crate::attachments::{ContentHash, insert_blob};
use crate::audit::{self, Op};
use crate::invoices::hash_at;
use crate::patient_files::{MAX_ATTACHMENT_BYTES, clean_filename, detect_mime};
use crate::retention::today;
use crate::services::{bad_column, date_at, invalid};
use crate::{Store, StoreError, now};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiptState {
    New,
    /// Belongs to a booking that was not undone.
    Booked,
    /// Put aside, still there.
    Discarded {
        reason: String,
        at: String,
        by: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub id: String,
    pub number: ReceiptNumber,
    pub kind: ReceiptKind,
    pub received_on: Date,
    /// Name of the file as it came in.
    pub name: String,
    pub mime: String,
    pub sha256: ContentHash,
    pub size: u64,
    pub added_at: String,
    pub added_by: String,
    pub state: ReceiptState,
    /// Categories of all its bookings, also of those undone. They decide who
    /// may see it.
    pub categories: Vec<String>,
}

/// A file to keep.
#[derive(Debug, Clone, Copy)]
pub struct NewReceipt<'a> {
    pub kind: ReceiptKind,
    pub received_on: Date,
    pub name: &'a str,
    pub data: &'a [u8],
}

/// What became of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Added {
    New(Receipt),
    /// The same file is there already; nothing was stored (REQ-ACC-1).
    Known(Receipt),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReceiptFilter {
    /// Neither booked nor put aside.
    Open,
    /// By the year of the number.
    Year(i16),
}

/// The file type if it can be shown in ten years, too.
fn mime_of(name: &str, data: &[u8]) -> Result<&'static str, StoreError> {
    match detect_mime(name, data) {
        "application/octet-stream" | "text/plain" if looks_like_xml(data) => Ok("text/xml"),
        "application/octet-stream" => Err(invalid(
            "Diese Art von Datei lässt sich nicht als Beleg aufbewahren. Möglich sind PDF, Bilder \
             (JPEG, PNG, WebP, GIF, TIFF), E-Rechnungen (XML) und einfache Texte.",
        )),
        mime => Ok(mime),
    }
}

fn looks_like_xml(data: &[u8]) -> bool {
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    data.trim_ascii_start().starts_with(b"<?xml")
}

const SELECT: &str = "SELECT r.id, r.year, r.no, r.kind, r.received_on, r.name, r.mime, r.sha256, \
     f.size, r.created_at, u.display_name, \
     EXISTS (SELECT 1 FROM booking_receipt l WHERE l.receipt_id = r.id \
        AND NOT EXISTS (SELECT 1 FROM booking x WHERE x.reverses_id = l.booking_id)), \
     c.kind = 'discarded', c.reason, c.created_at, \
     (SELECT display_name FROM user WHERE id = c.author_id), \
     (SELECT json_group_array(DISTINCT n.category) FROM booking_receipt l \
        JOIN booking_line n ON n.booking_id = l.booking_id WHERE l.receipt_id = r.id) \
     FROM receipt r JOIN blob f ON f.sha256 = r.sha256 JOIN user u ON u.id = r.author_id \
     LEFT JOIN receipt_closing c ON c.rowid = \
        (SELECT max(rowid) FROM receipt_closing WHERE receipt_id = r.id)";

fn from_row(r: &Row<'_>) -> rusqlite::Result<Receipt> {
    let code: String = r.get(3)?;
    let state = if r.get(11)? {
        ReceiptState::Booked
    } else if r.get::<_, Option<bool>>(12)? == Some(true) {
        ReceiptState::Discarded {
            reason: r.get(13)?,
            at: r.get(14)?,
            by: r.get(15)?,
        }
    } else {
        ReceiptState::New
    };
    let categories: String = r.get(16)?;
    Ok(Receipt {
        id: r.get(0)?,
        number: ReceiptNumber {
            year: r.get(1)?,
            no: r.get(2)?,
        },
        kind: ReceiptKind::from_code(&code)
            .ok_or_else(|| bad_column(3, std::io::Error::other(format!("receipt kind {code}"))))?,
        received_on: date_at(r, 4)?,
        name: r.get(5)?,
        mime: r.get(6)?,
        sha256: hash_at(r, 7)?,
        size: r.get::<_, i64>(8)?.unsigned_abs(),
        added_at: r.get(9)?,
        added_by: r.get(10)?,
        state,
        categories: serde_json::from_str(&categories).map_err(|e| bad_column(16, e))?,
    })
}

pub(crate) fn receipt(conn: &Connection, id: &str) -> Result<Option<Receipt>, StoreError> {
    Ok(conn
        .prepare_cached(&format!("{SELECT} WHERE r.id = ?1"))?
        .query_row([id], from_row)
        .optional()?)
}

pub(crate) fn known_receipt(conn: &Connection, id: &str) -> Result<Receipt, StoreError> {
    receipt(conn, id)?.ok_or_else(|| invalid("Beleg nicht gefunden"))
}

fn check(received_on: Date, data: &[u8]) -> Result<(), StoreError> {
    if data.is_empty() {
        return Err(invalid("Die Datei ist leer."));
    }
    if data.len() > MAX_ATTACHMENT_BYTES {
        return Err(invalid("Die Datei ist größer als 100 MB."));
    }
    if received_on > today() {
        return Err(invalid("Das Eingangsdatum liegt in der Zukunft."));
    }
    Ok(())
}

fn next_number(conn: &Connection) -> Result<ReceiptNumber, StoreError> {
    let year = today().year();
    let no = conn
        .prepare_cached("SELECT coalesce(max(no), 0) + 1 FROM receipt WHERE year = ?1")?
        .query_row([year], |r| r.get(0))?;
    Ok(ReceiptNumber { year, no })
}

/// Writes the row. The file was checked and stored.
fn insert(
    tx: &Transaction<'_>,
    actor: UserId,
    number: ReceiptNumber,
    file: &NewReceipt<'_>,
    sha: &ContentHash,
) -> Result<Receipt, StoreError> {
    let name = clean_filename(file.name);
    let mime = mime_of(&name, file.data)?;
    let id = uuid::Uuid::now_v7().to_string();
    tx.execute(
        "INSERT INTO receipt (id, year, no, kind, received_on, name, mime, sha256, created_at, \
         author_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            id,
            number.year,
            number.no,
            file.kind.code(),
            file.received_on.to_string(),
            name,
            mime,
            sha.as_str(),
            now(),
            actor.to_string()
        ],
    )?;
    audit::record_row(tx, Some(actor), "receipt", &id, Op::Insert)?;
    known_receipt(tx, &id)
}

fn insert_closing(
    tx: &Transaction<'_>,
    actor: UserId,
    receipt: &str,
    kind: &str,
    reason: &str,
) -> Result<(), StoreError> {
    let id = uuid::Uuid::now_v7().to_string();
    tx.execute(
        "INSERT INTO receipt_closing (id, receipt_id, kind, reason, created_at, author_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, receipt, kind, reason, now(), actor.to_string()],
    )?;
    audit::record_row(tx, Some(actor), "receipt_closing", &id, Op::Insert)?;
    Ok(())
}

impl Store {
    /// Keeps a file as a receipt, unchanged. A file that is there already is
    /// only pointed out, also one that was put aside.
    pub fn add_receipt(
        &mut self,
        actor: UserId,
        file: &NewReceipt<'_>,
    ) -> Result<Added, StoreError> {
        check(file.received_on, file.data)?;
        let key = self.master_key().clone();
        let root = self.data_dir().attachments();
        self.write(Some(actor), |tx| {
            let sha = ContentHash::of(file.data);
            let known: Option<String> = tx
                .prepare_cached("SELECT id FROM receipt WHERE sha256 = ?1")?
                .query_row([sha.as_str()], |r| r.get(0))
                .optional()?;
            if let Some(id) = known {
                return Ok(Added::Known(known_receipt(tx, &id)?));
            }
            mime_of(file.name, file.data)?;
            let sha = insert_blob(tx, Some(actor), &key, &root, file.data)?;
            let number = next_number(tx)?;
            insert(tx, actor, number, file, &sha).map(Added::New)
        })
    }

    /// Makes an Eigenbeleg. `render` gets the number, which is printed on it.
    pub fn create_receipt(
        &mut self,
        actor: UserId,
        name: &str,
        render: impl FnOnce(ReceiptNumber) -> Result<Vec<u8>, StoreError>,
    ) -> Result<Receipt, StoreError> {
        let key = self.master_key().clone();
        let root = self.data_dir().attachments();
        self.write(Some(actor), |tx| {
            let number = next_number(tx)?;
            let pdf = render(number)?;
            let file = NewReceipt {
                kind: ReceiptKind::Own,
                received_on: today(),
                name,
                data: &pdf,
            };
            let sha = insert_blob(tx, Some(actor), &key, &root, &pdf)?;
            insert(tx, actor, number, &file, &sha)
        })
    }

    /// Oldest first, so that nothing waits unnoticed at the end.
    pub fn receipts(&self, filter: ReceiptFilter) -> Result<Vec<Receipt>, StoreError> {
        let (condition, year): (_, Vec<i16>) = match filter {
            ReceiptFilter::Open => (
                "coalesce(c.kind, '') <> 'discarded' AND NOT EXISTS \
                 (SELECT 1 FROM booking_receipt l WHERE l.receipt_id = r.id \
                  AND NOT EXISTS (SELECT 1 FROM booking x WHERE x.reverses_id = l.booking_id))",
                vec![],
            ),
            ReceiptFilter::Year(year) => ("r.year = ?1", vec![year]),
        };
        let mut stmt = self
            .conn()
            .prepare_cached(&format!("{SELECT} WHERE {condition} ORDER BY r.year, r.no"))?;
        Ok(stmt
            .query_map(params_from_iter(year), from_row)?
            .collect::<Result<_, _>>()?)
    }

    pub fn receipt(&self, id: &str) -> Result<Option<Receipt>, StoreError> {
        receipt(self.conn(), id)
    }

    /// The file as it came in.
    pub fn receipt_data(&self, id: &str) -> Result<(Receipt, Vec<u8>), StoreError> {
        let r = known_receipt(self.conn(), id)?;
        let data = self.get_blob(&r.sha256)?;
        Ok((r, data))
    }

    /// Years in which receipts were added, newest first.
    pub fn receipt_years(&self) -> Result<Vec<i16>, StoreError> {
        let mut stmt = self
            .conn()
            .prepare_cached("SELECT DISTINCT year FROM receipt ORDER BY year DESC")?;
        Ok(stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// Puts a receipt aside that is not booked, for example a second copy or a
    /// private bill (REQ-ACC-2).
    pub fn discard_receipt(
        &mut self,
        actor: UserId,
        id: &str,
        reason: &str,
    ) -> Result<(), StoreError> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(invalid(
                "Bitte angeben, warum der Beleg nicht gebraucht wird.",
            ));
        }
        self.write(Some(actor), |tx| match known_receipt(tx, id)?.state {
            ReceiptState::New => insert_closing(tx, actor, id, "discarded", reason),
            ReceiptState::Booked => Err(invalid(
                "Dieser Beleg gehört zu einer Buchung. Bitte zuerst die Buchung zurücknehmen.",
            )),
            ReceiptState::Discarded { .. } => Err(invalid("Dieser Beleg ist schon aussortiert.")),
        })
    }

    pub fn restore_receipt(&mut self, actor: UserId, id: &str) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| match known_receipt(tx, id)?.state {
            ReceiptState::Discarded { .. } => insert_closing(tx, actor, id, "restored", ""),
            _ => Err(invalid("Dieser Beleg ist nicht aussortiert.")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_that_can_be_shown() {
        let mime = |name, data: &[u8]| mime_of(name, data).ok();
        assert_eq!(mime("a.pdf", b"%PDF-1.7"), Some("application/pdf"));
        assert_eq!(
            mime("a.xml", b"<?xml version='1.0'?><a/>"),
            Some("text/xml")
        );
        assert_eq!(mime("a.txt", b"\xEF\xBB\xBF \n<?xml ?>"), Some("text/xml"));
        assert_eq!(mime("a.txt", b"Quittung"), Some("text/plain"));
        assert_eq!(mime("a.exe", b"MZ"), None);
        assert_eq!(mime("a.docx", b"PK\x03\x04"), None);
        assert_eq!(mime("a.pdf", b"MZ"), None, "the content counts");
    }
}
