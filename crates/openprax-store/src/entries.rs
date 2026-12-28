//! Karteikarte entries (P2-07, P2-08, P2-10; REQ-DOC-1, REQ-DOC-2).
//!
//! An entry's identity (`entry`) is immutable; its text lives in
//! `entry_version`. A correction writes a new version; earlier versions stay
//! readable forever and no API removes one.

use jiff::Timestamp;
use openprax_domain::diagnosis::{Certainty, Diagnosis, Laterality, render_all};
use openprax_domain::entry::EntryKind;
use openprax_domain::{EntryId, PatientId, UserId};
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::audit::{self, Op};
use crate::{Store, StoreError, now};

/// The current version of an entry, as shown on the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineEntry {
    pub id: EntryId,
    pub kind: EntryKind,
    /// When the documented event happened (defaults to the time of saving).
    pub created_at: String,
    pub author_id: UserId,
    pub author_name: String,
    pub version: u32,
    pub body: String,
    /// Time of the newest version, if the entry was corrected.
    pub changed_at: Option<String>,
    /// When it was written, which can be days after what it is about.
    pub recorded_at: String,
    /// The program the entry was taken over from (P3-21).
    pub imported_from: Option<String>,
}

/// One version of an entry (history view, spec 7.1 screen 7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryVersion {
    pub version: u32,
    pub body: String,
    pub valid_from: String,
    pub author_id: UserId,
    pub author_name: String,
    pub reason: String,
}

/// An entry for bulk import.
#[derive(Debug, Clone)]
pub struct NewEntry {
    pub patient: PatientId,
    pub kind: EntryKind,
    pub created_at: Timestamp,
    pub body: String,
}

fn conv_err(e: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
}

const TIMELINE_SELECT: &str = "SELECT e.id, e.kind, e.created_at, e.author_id, u.display_name, \
    v.version, v.body, v.valid_from, o.source, \
    (SELECT valid_from FROM entry_version WHERE entry_id = e.id AND version = 1) \
    FROM entry e \
    JOIN entry_version v ON v.entry_id = e.id \
     AND v.version = (SELECT max(version) FROM entry_version WHERE entry_id = e.id) \
    JOIN user u ON u.id = e.author_id \
    LEFT JOIN import_origin o ON o.target_id = e.id AND o.target = 'entry'";

fn timeline_from_row(r: &Row<'_>) -> rusqlite::Result<TimelineEntry> {
    let id: String = r.get(0)?;
    let kind: String = r.get(1)?;
    let author: String = r.get(3)?;
    let version: u32 = r.get(5)?;
    Ok(TimelineEntry {
        id: id.parse().map_err(conv_err)?,
        kind: EntryKind::from_code(&kind)
            .ok_or_else(|| conv_err(std::io::Error::other(format!("unknown entry kind {kind}"))))?,
        created_at: r.get(2)?,
        author_id: author.parse().map_err(conv_err)?,
        author_name: r.get(4)?,
        version,
        body: r.get(6)?,
        changed_at: if version > 1 { Some(r.get(7)?) } else { None },
        recorded_at: r.get(9)?,
        imported_from: r.get(8)?,
    })
}

pub(crate) fn checked_body(body: &str) -> Result<String, StoreError> {
    let b = body.trim();
    if b.is_empty() {
        return Err(StoreError::Invalid("Der Eintrag ist leer.".into()));
    }
    Ok(b.to_owned())
}

/// Adds an entry with its first version. Diagnoses belong to a Diagnose entry;
/// `body` is then their text.
pub(crate) fn insert_entry(
    tx: &Transaction<'_>,
    actor: UserId,
    patient: PatientId,
    kind: EntryKind,
    created_at: &str,
    body: &str,
    diagnoses: &[Diagnosis],
) -> Result<EntryId, StoreError> {
    let id = EntryId::new();
    let n = tx.execute(
        "INSERT INTO entry (id, patient_id, case_id, kind, created_at, author_id) \
         SELECT ?1, ?2, NULL, ?3, ?4, ?5 WHERE EXISTS (SELECT 1 FROM patient WHERE id = ?2)",
        params![
            id.to_string(),
            patient.to_string(),
            kind.code(),
            created_at,
            actor.to_string()
        ],
    )?;
    if n == 0 {
        return Err(StoreError::Invalid("Patient nicht gefunden".into()));
    }
    audit::record_row(tx, Some(actor), "entry", &id.to_string(), Op::Insert)?;
    insert_version(tx, actor, id, 1, body, "", diagnoses)?;
    tx.execute(
        "UPDATE patient_current SET last_contact = max(last_contact, ?1) WHERE patient_id = ?2",
        params![created_at, patient.to_string()],
    )?;
    Ok(id)
}

/// Writes another version of an entry; the newest one counts.
pub(crate) fn insert_version(
    tx: &Transaction<'_>,
    actor: UserId,
    id: EntryId,
    version: u32,
    body: &str,
    reason: &str,
    diagnoses: &[Diagnosis],
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO entry_version (entry_id, version, body, structured_json, valid_from, author_id, reason) \
         VALUES (?1, ?2, ?3, '{}', ?4, ?5, ?6)",
        params![id.to_string(), version, body, now(), actor.to_string(), reason],
    )?;
    // Diagnoses first, so the audit snapshot of the version covers them.
    insert_diagnoses(tx, id, version, diagnoses)?;
    audit::record_row(
        tx,
        Some(actor),
        "entry_version",
        &format!("{id}:{version}"),
        Op::Insert,
    )?;
    crate::fulltext::index_entry(tx, id, body)?;
    let patient: PatientId = tx
        .query_row(
            "SELECT patient_id FROM entry WHERE id = ?1",
            [id.to_string()],
            |r| r.get::<_, String>(0),
        )?
        .parse()
        .map_err(|e| StoreError::Invalid(format!("Patient-ID: {e}")))?;
    crate::retention::refresh(tx, Some(actor), patient)
}

impl Store {
    /// Saves a new entry with author and time (REQ-DOC-1). `created_at`
    /// defaults to now.
    pub fn add_entry(
        &mut self,
        actor: UserId,
        patient: PatientId,
        kind: EntryKind,
        body: &str,
        created_at: Option<Timestamp>,
    ) -> Result<TimelineEntry, StoreError> {
        let body = checked_body(body)?;
        let at = created_at.map_or_else(now, |t| t.to_string());
        let id = self.write(Some(actor), |tx| {
            insert_entry(tx, actor, patient, kind, &at, &body, &[])
        })?;
        Ok(self.entry(id)?.expect("just created"))
    }

    /// Imports many entries in one transaction (data migration, benchmarks).
    pub fn import_entries(
        &mut self,
        actor: UserId,
        entries: &[NewEntry],
    ) -> Result<usize, StoreError> {
        let checked: Vec<String> = entries
            .iter()
            .map(|e| checked_body(&e.body))
            .collect::<Result<_, _>>()?;
        self.write(Some(actor), |tx| {
            for (e, body) in entries.iter().zip(&checked) {
                insert_entry(
                    tx,
                    actor,
                    e.patient,
                    e.kind,
                    &e.created_at.to_string(),
                    body,
                    &[],
                )?;
            }
            Ok(entries.len())
        })
    }

    /// Corrects an entry: writes a new version with an optional reason
    /// (REQ-DOC-2). The original stays readable. Unchanged text writes nothing.
    pub fn correct_entry(
        &mut self,
        actor: UserId,
        id: EntryId,
        body: &str,
        reason: &str,
    ) -> Result<TimelineEntry, StoreError> {
        let body = checked_body(body)?;
        let current = self
            .entry(id)?
            .ok_or_else(|| StoreError::Invalid("Eintrag nicht gefunden".into()))?;
        if current.body == body {
            return Ok(current);
        }
        self.write(Some(actor), |tx| {
            insert_version(
                tx,
                actor,
                id,
                current.version + 1,
                &body,
                reason.trim(),
                &[],
            )
        })?;
        Ok(self.entry(id)?.expect("exists"))
    }

    /// The current version of one entry.
    pub fn entry(&self, id: EntryId) -> Result<Option<TimelineEntry>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                &format!("{TIMELINE_SELECT} WHERE e.id = ?1"),
                [id.to_string()],
                timeline_from_row,
            )
            .optional()?)
    }

    /// The patient an entry belongs to.
    pub fn entry_patient(&self, id: EntryId) -> Result<Option<PatientId>, StoreError> {
        let p: Option<String> = self
            .conn()
            .query_row(
                "SELECT patient_id FROM entry WHERE id = ?1",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        p.map(|p| {
            p.parse()
                .map_err(|_| StoreError::Invalid("ungültige Patienten-ID".into()))
        })
        .transpose()
    }

    /// The newest `limit` entries of a patient that are older than `before`
    /// (an entry from a previous page), returned oldest first, so the newest
    /// entry is at the bottom (spec 7.1 screen 5).
    pub fn timeline(
        &self,
        patient: PatientId,
        limit: usize,
        before: Option<&TimelineEntry>,
    ) -> Result<Vec<TimelineEntry>, StoreError> {
        let lim = i64::try_from(limit).unwrap_or(i64::MAX);
        let (at, id) = before.map_or((String::from("\u{10FFFF}"), String::new()), |e| {
            (e.created_at.clone(), e.id.to_string())
        });
        let mut stmt = self.conn().prepare_cached(&format!(
            "{TIMELINE_SELECT} WHERE e.patient_id = ?1 AND (e.created_at < ?2 OR (e.created_at = ?2 AND e.id < ?3)) \
             ORDER BY e.created_at DESC, e.id DESC LIMIT ?4"
        ))?;
        let mut rows: Vec<TimelineEntry> = stmt
            .query_map(params![patient.to_string(), at, id, lim], timeline_from_row)?
            .collect::<Result<_, _>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// The entries from `from` (inclusive) to the newest, oldest first. Used
    /// to open a card at a search hit.
    pub fn timeline_since(
        &self,
        patient: PatientId,
        from: EntryId,
    ) -> Result<Vec<TimelineEntry>, StoreError> {
        let Some(start) = self.entry(from)? else {
            return Ok(Vec::new());
        };
        let mut stmt = self.conn().prepare_cached(&format!(
            "{TIMELINE_SELECT} WHERE e.patient_id = ?1 AND (e.created_at > ?2 OR (e.created_at = ?2 AND e.id >= ?3)) \
             ORDER BY e.created_at, e.id"
        ))?;
        Ok(stmt
            .query_map(
                params![patient.to_string(), start.created_at, from.to_string()],
                timeline_from_row,
            )?
            .collect::<Result<_, _>>()?)
    }

    /// The current Diagnose entries of a patient with their structured
    /// diagnoses, newest first. Entries typed as text have none.
    pub fn diagnosis_entries(
        &self,
        patient: PatientId,
    ) -> Result<Vec<(TimelineEntry, Vec<Diagnosis>)>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "{TIMELINE_SELECT} WHERE e.patient_id = ?1 AND e.kind = ?2 \
             ORDER BY e.created_at DESC, e.id DESC"
        ))?;
        let entries: Vec<TimelineEntry> = stmt
            .query_map(
                params![patient.to_string(), EntryKind::Diagnose.code()],
                timeline_from_row,
            )?
            .collect::<Result<_, _>>()?;
        entries
            .into_iter()
            .map(|e| {
                let items = self.diagnoses(e.id)?;
                Ok((e, items))
            })
            .collect()
    }

    /// Number of entries of a patient.
    pub fn entry_count(&self, patient: PatientId) -> Result<usize, StoreError> {
        let n: i64 = self.conn().query_row(
            "SELECT count(*) FROM entry WHERE patient_id = ?1",
            [patient.to_string()],
            |r| r.get(0),
        )?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    /// Every version of an entry, oldest first.
    pub fn entry_history(&self, id: EntryId) -> Result<Vec<EntryVersion>, StoreError> {
        let mut stmt = self.conn().prepare(
            "SELECT v.version, v.body, v.valid_from, v.author_id, u.display_name, v.reason \
             FROM entry_version v JOIN user u ON u.id = v.author_id WHERE v.entry_id = ?1 ORDER BY v.version",
        )?;
        let rows = stmt.query_map([id.to_string()], |r| {
            let author: String = r.get(3)?;
            Ok(EntryVersion {
                version: r.get(0)?,
                body: r.get(1)?,
                valid_from: r.get(2)?,
                author_id: author.parse().map_err(conv_err)?,
                author_name: r.get(4)?,
                reason: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

impl Store {
    /// Saves (or with empty text removes) the draft of `user` for `patient` (P2-09).
    pub fn save_draft(
        &mut self,
        user: UserId,
        patient: PatientId,
        text: &str,
    ) -> Result<(), StoreError> {
        if text.trim().is_empty() {
            self.conn().execute(
                "DELETE FROM draft WHERE user_id = ?1 AND patient_id = ?2",
                params![user.to_string(), patient.to_string()],
            )?;
        } else {
            self.conn().execute(
                "INSERT INTO draft (user_id, patient_id, text, updated_at) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT (user_id, patient_id) DO UPDATE SET text = excluded.text, updated_at = excluded.updated_at",
                params![user.to_string(), patient.to_string(), text, now()],
            )?;
        }
        Ok(())
    }

    /// The saved draft of `user` for `patient`, if any.
    pub fn draft(&self, user: UserId, patient: PatientId) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                "SELECT text FROM draft WHERE user_id = ?1 AND patient_id = ?2",
                params![user.to_string(), patient.to_string()],
                |r| r.get(0),
            )
            .optional()?)
    }
}

fn insert_diagnoses(
    tx: &Transaction<'_>,
    id: EntryId,
    version: u32,
    items: &[Diagnosis],
) -> Result<(), StoreError> {
    let mut stmt = tx.prepare_cached(
        "INSERT INTO diagnosis (entry_id, version, position, icd_code, icd_version, text, certainty, laterality) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for (pos, d) in items.iter().enumerate() {
        stmt.execute(params![
            id.to_string(),
            version,
            i64::try_from(pos).unwrap_or(i64::MAX),
            d.icd_code.as_deref().unwrap_or(""),
            d.icd_version.as_deref().unwrap_or(""),
            d.text.trim(),
            d.certainty.code(),
            d.laterality.code()
        ])?;
    }
    Ok(())
}

impl Store {
    /// Saves a Diagnose entry with structured diagnoses (P2-13). The body is
    /// the rendered list, so the timeline and exports show it as text too.
    pub fn add_diagnoses(
        &mut self,
        actor: UserId,
        patient: PatientId,
        items: &[Diagnosis],
        created_at: Option<Timestamp>,
    ) -> Result<TimelineEntry, StoreError> {
        if items.is_empty() || items.iter().any(|d| d.text.trim().is_empty()) {
            return Err(StoreError::Invalid(
                "Jede Diagnose braucht einen Text.".into(),
            ));
        }
        let body = render_all(items);
        let at = created_at.map_or_else(now, |t| t.to_string());
        let id = self.write(Some(actor), |tx| {
            insert_entry(tx, actor, patient, EntryKind::Diagnose, &at, &body, items)
        })?;
        Ok(self.entry(id)?.expect("just created"))
    }

    /// The structured diagnoses of an entry's current version.
    pub fn diagnoses(&self, id: EntryId) -> Result<Vec<Diagnosis>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT icd_code, icd_version, text, certainty, laterality FROM diagnosis \
             WHERE entry_id = ?1 AND version = (SELECT max(version) FROM entry_version WHERE entry_id = ?1) \
             ORDER BY position",
        )?;
        let rows = stmt.query_map([id.to_string()], |r| {
            let code: String = r.get(0)?;
            let version: String = r.get(1)?;
            let certainty: String = r.get(3)?;
            let laterality: String = r.get(4)?;
            Ok(Diagnosis {
                icd_code: (!code.is_empty()).then_some(code),
                icd_version: (!version.is_empty()).then_some(version),
                text: r.get(2)?,
                certainty: Certainty::from_code(&certainty).unwrap_or_default(),
                laterality: Laterality::from_code(&laterality).unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
