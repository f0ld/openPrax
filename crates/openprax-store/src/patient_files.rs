//! Attachments on the Karteikarte (P2-14). File contents live in the
//! encrypted blob store (P1-08); `attachment` links them to a patient and
//! optionally to an entry. Rows are append-only.

use openprax_domain::{EntryId, PatientId, UserId};
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::attachments::ContentHash;
use crate::audit::{self, Op};
use crate::{Store, StoreError, now};

/// Largest accepted attachment (scans of multi-page documents fit easily).
pub const MAX_ATTACHMENT_BYTES: usize = 100 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub id: String,
    pub patient_id: PatientId,
    pub entry_id: Option<EntryId>,
    pub filename: String,
    pub mime: String,
    pub sha256: ContentHash,
    pub size: u64,
    pub imported_at: String,
}

/// A file to attach.
#[derive(Debug, Clone, Copy)]
pub struct NewAttachment<'a> {
    pub patient: PatientId,
    pub entry: Option<EntryId>,
    pub filename: &'a str,
    pub data: &'a [u8],
}

/// Content type from the file's first bytes, falling back to the extension.
#[must_use]
pub fn detect_mime(filename: &str, data: &[u8]) -> &'static str {
    if data.starts_with(b"%PDF-") {
        "application/pdf"
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if data.starts_with(b"GIF8") {
        "image/gif"
    } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        "image/webp"
    } else {
        match filename
            .rsplit('.')
            .next()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("txt") => "text/plain",
            Some("tif" | "tiff") => "image/tiff",
            _ => "application/octet-stream",
        }
    }
}

/// Keeps only the last path component and removes control characters.
pub(crate) fn clean_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base.chars().filter(|c| !c.is_control()).collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "Anhang".to_owned()
    } else {
        cleaned.chars().take(200).collect()
    }
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<Attachment> {
    let conv = |e: Box<dyn std::error::Error + Send + Sync>| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e)
    };
    let patient: String = r.get(1)?;
    let entry: Option<String> = r.get(2)?;
    let sha: String = r.get(5)?;
    Ok(Attachment {
        id: r.get(0)?,
        patient_id: patient.parse().map_err(|e| conv(Box::new(e)))?,
        entry_id: entry
            .map(|e| e.parse().map_err(|e| conv(Box::new(e))))
            .transpose()?,
        filename: r.get(3)?,
        mime: r.get(4)?,
        sha256: ContentHash::parse(&sha).map_err(|e| conv(Box::new(e)))?,
        size: r.get::<_, i64>(6)?.unsigned_abs(),
        imported_at: r.get(7)?,
    })
}

const COLUMNS: &str = "id, patient_id, entry_id, filename, mime, sha256, size, imported_at";

impl Store {
    /// Stores a file encrypted and attaches it to a patient (and entry).
    pub fn add_attachment(
        &mut self,
        actor: UserId,
        patient: PatientId,
        entry: Option<EntryId>,
        filename: &str,
        data: &[u8],
    ) -> Result<Attachment, StoreError> {
        let file = NewAttachment {
            patient,
            entry,
            filename,
            data,
        };
        self.store_attachment(actor, &file, |_, _| Ok(()))
    }

    /// Stores a file; `also` runs in the same transaction with the new ID.
    pub(crate) fn store_attachment(
        &mut self,
        actor: UserId,
        file: &NewAttachment<'_>,
        also: impl FnOnce(&Transaction<'_>, &str) -> Result<(), StoreError>,
    ) -> Result<Attachment, StoreError> {
        let NewAttachment {
            patient,
            entry,
            filename,
            data,
        } = *file;
        if data.is_empty() {
            return Err(StoreError::Invalid("Die Datei ist leer.".into()));
        }
        if data.len() > MAX_ATTACHMENT_BYTES {
            return Err(StoreError::Invalid(
                "Die Datei ist größer als 100 MB.".into(),
            ));
        }
        if self.patient(patient)?.is_none() {
            return Err(StoreError::Invalid("Patient nicht gefunden".into()));
        }
        let sha = self.put_blob(Some(actor), data)?;
        let id = uuid::Uuid::now_v7().to_string();
        let filename = clean_filename(filename);
        let mime = detect_mime(&filename, data);
        let size = i64::try_from(data.len()).expect("checked above");
        self.write(Some(actor), |tx| {
            tx.execute(
                "INSERT INTO attachment (id, patient_id, entry_id, filename, mime, sha256, size, imported_at, author_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    id, patient.to_string(), entry.map(|e| e.to_string()), filename, mime, sha.as_str(), size, now(),
                    actor.to_string()
                ],
            )?;
            audit::record_row(tx, Some(actor), "attachment", &id, Op::Insert)?;
            also(tx, &id)?;
            crate::retention::refresh(tx, Some(actor), patient)
        })?;
        Ok(self.attachment(&id)?.expect("just inserted"))
    }

    pub fn attachment(&self, id: &str) -> Result<Option<Attachment>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLUMNS} FROM attachment WHERE id = ?1"),
                [id],
                from_row,
            )
            .optional()?)
    }

    /// A patient's attachments, newest first.
    pub fn attachments(&self, patient: PatientId) -> Result<Vec<Attachment>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT {COLUMNS} FROM attachment WHERE patient_id = ?1 ORDER BY imported_at DESC, id DESC"
        ))?;
        Ok(stmt
            .query_map([patient.to_string()], from_row)?
            .collect::<Result<_, _>>()?)
    }

    /// The decrypted content; its SHA-256 is checked on the way out.
    pub fn attachment_data(&self, id: &str) -> Result<(Attachment, Vec<u8>), StoreError> {
        let a = self
            .attachment(id)?
            .ok_or_else(|| StoreError::Invalid("Anhang nicht gefunden".into()))?;
        let data = self.get_blob(&a.sha256)?;
        Ok((a, data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime_and_filename() {
        assert_eq!(detect_mime("x.bin", b"%PDF-1.7 ..."), "application/pdf");
        assert_eq!(detect_mime("x", b"\x89PNG\r\n\x1a\n...."), "image/png");
        assert_eq!(
            detect_mime("a.JPG", &[0xFF, 0xD8, 0xFF, 0xE0]),
            "image/jpeg"
        );
        assert_eq!(detect_mime("notiz.txt", b"hallo"), "text/plain");
        assert_eq!(
            clean_filename("/home/x/Befund Labor.pdf"),
            "Befund Labor.pdf"
        );
        assert_eq!(clean_filename("C:\\Scans\\scan\u{7}01.png"), "scan01.png");
        assert_eq!(clean_filename("  "), "Anhang");
    }
}
