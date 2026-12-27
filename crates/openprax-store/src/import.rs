//! Taking over records from another practice program (P3-21).
//!
//! Imported entries keep their original date (`created_at`), are marked as
//! imported and have the importing user as author (REQ-DOC-1). The time of the
//! import stays visible as the time of their first version, so nobody can
//! mistake them for entries written here at the time (REQ-DOC-2).

use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use openprax_domain::diagnosis::Diagnosis;
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::{EntryId, PatientId, UserId};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::audit::{self, Op};
use crate::entries::{checked_body, insert_entry};
use crate::patient_files::{Attachment, NewAttachment};
use crate::patients::{checked, create_in_tx};
use crate::{Store, StoreError, now};

/// Where the data comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSource {
    /// Name of the other program, shown at every imported entry. Keys are
    /// unique per name.
    pub name: String,
    /// SHA-256 (hex) of the file read.
    pub file_sha256: String,
}

/// What a patient of the other program becomes here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportTarget {
    New(Box<MasterData>),
    /// Someone the practice has already entered here.
    Existing(PatientId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPatient {
    /// Key in the other program.
    pub key: String,
    pub target: ImportTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportEntry {
    pub key: String,
    /// Key of the patient in the other program.
    pub patient_key: String,
    pub kind: EntryKind,
    /// When it was documented there.
    pub documented_at: Timestamp,
    pub body: String,
    /// Only for [`EntryKind::Diagnose`].
    pub diagnoses: Vec<Diagnosis>,
}

/// What an import did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportCounts {
    pub patients: usize,
    /// Patients of the other program tied to an existing patient.
    pub linked: usize,
    pub entries: usize,
    /// Patients and entries an earlier import already took over.
    pub known: usize,
}

fn known_id(
    conn: &Connection,
    source: &str,
    target: &str,
    key: &str,
) -> Result<Option<String>, StoreError> {
    Ok(conn
        .prepare_cached(
            "SELECT target_id FROM import_origin WHERE source = ?1 AND target = ?2 AND source_key = ?3",
        )?
        .query_row([source, target, key], |r| r.get(0))
        .optional()?)
}

struct Origin<'a> {
    target: &'a str,
    key: &'a str,
    patient: PatientId,
    target_id: &'a str,
    documented_at: &'a str,
}

/// One import run; its row is written with the first thing it takes over.
struct Run<'a> {
    source: &'a ImportSource,
    actor: UserId,
    id: Option<String>,
}

impl Run<'_> {
    fn record(&mut self, tx: &Transaction<'_>, o: &Origin<'_>) -> Result<(), StoreError> {
        let run = if let Some(id) = &self.id {
            id.clone()
        } else {
            let id = uuid::Uuid::now_v7().to_string();
            tx.execute(
                "INSERT INTO import_run (id, source, file_sha256, imported_at, author_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    id,
                    self.source.name,
                    self.source.file_sha256,
                    now(),
                    self.actor.to_string()
                ],
            )?;
            audit::record_row(tx, Some(self.actor), "import_run", &id, Op::Insert)?;
            self.id.insert(id).clone()
        };
        let id = uuid::Uuid::now_v7().to_string();
        tx.prepare_cached(
            "INSERT INTO import_origin \
             (id, run_id, source, target, source_key, patient_id, target_id, documented_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?
        .execute(params![
            id,
            run,
            self.source.name,
            o.target,
            o.key,
            o.patient.to_string(),
            o.target_id,
            o.documented_at
        ])?;
        audit::record_row(tx, Some(self.actor), "import_origin", &id, Op::Insert)?;
        Ok(())
    }
}

fn check_source(s: &ImportSource) -> Result<(), StoreError> {
    if s.name.trim().is_empty() {
        return Err(StoreError::Invalid(
            "Der Name des anderen Programms fehlt.".into(),
        ));
    }
    Ok(())
}

impl Store {
    /// The patients an earlier import from `source` took over, by their key
    /// there.
    pub fn imported_patients(
        &self,
        source: &str,
    ) -> Result<HashMap<String, PatientId>, StoreError> {
        let mut stmt = self.conn().prepare(
            "SELECT source_key, patient_id FROM import_origin WHERE source = ?1 AND target = 'patient'",
        )?;
        let rows = stmt.query_map([source], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        rows.map(|r| {
            let (key, id) = r?;
            Ok((key, parse_patient(&id)?))
        })
        .collect()
    }

    /// The keys of the entries that earlier imports from `source` took over
    /// for a patient.
    pub fn imported_entry_keys(
        &self,
        source: &str,
        patient: PatientId,
    ) -> Result<HashSet<String>, StoreError> {
        let mut stmt = self.conn().prepare(
            "SELECT source_key FROM import_origin \
             WHERE source = ?1 AND target = 'entry' AND patient_id = ?2",
        )?;
        let rows = stmt.query_map([source, &patient.to_string()], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Takes over patients and entries in one transaction: all or nothing.
    /// What an earlier import already took over is left as it is, so the same
    /// (or a newer) file can be imported again.
    pub fn import_records(
        &mut self,
        actor: UserId,
        source: &ImportSource,
        patients: &[ImportPatient],
        entries: &[ImportEntry],
    ) -> Result<ImportCounts, StoreError> {
        check_source(source)?;
        let latest = Timestamp::now();
        self.write(Some(actor), |tx| {
            let mut run = Run {
                source,
                actor,
                id: None,
            };
            let mut counts = ImportCounts::default();
            let mut ids: HashMap<&str, PatientId> = HashMap::new();
            let mut created = Vec::new();
            for p in patients {
                if let Some(id) = known_id(tx, &source.name, "patient", &p.key)? {
                    ids.insert(&p.key, parse_patient(&id)?);
                    counts.known += 1;
                    continue;
                }
                let id = match &p.target {
                    ImportTarget::New(data) => {
                        counts.patients += 1;
                        let id = create_in_tx(tx, actor, &checked(data)?)?.0;
                        created.push(id);
                        id
                    }
                    ImportTarget::Existing(id) => {
                        counts.linked += 1;
                        *id
                    }
                };
                let text = id.to_string();
                run.record(
                    tx,
                    &Origin {
                        target: "patient",
                        key: &p.key,
                        patient: id,
                        target_id: &text,
                        documented_at: "",
                    },
                )?;
                ids.insert(&p.key, id);
            }
            for e in entries {
                if known_id(tx, &source.name, "entry", &e.key)?.is_some() {
                    counts.known += 1;
                    continue;
                }
                let patient = match ids.get(e.patient_key.as_str()) {
                    Some(id) => *id,
                    None => known_id(tx, &source.name, "patient", &e.patient_key)?
                        .map(|id| parse_patient(&id))
                        .transpose()?
                        .ok_or_else(|| {
                            StoreError::Invalid(format!(
                                "Eintrag {}: Patient {} wurde nicht übernommen",
                                e.key, e.patient_key
                            ))
                        })?,
                };
                let id = import_entry(tx, actor, patient, e, latest)?.to_string();
                run.record(
                    tx,
                    &Origin {
                        target: "entry",
                        key: &e.key,
                        patient,
                        target_id: &id,
                        documented_at: &e.documented_at.to_string(),
                    },
                )?;
                // The entry was counted as documented now; count it as
                // documented when it was.
                crate::retention::refresh(tx, Some(actor), patient)?;
                counts.entries += 1;
            }
            // Creating a patient counts as a contact today; an import is none.
            for id in created {
                tx.prepare_cached(
                    "UPDATE patient_current SET last_contact = \
                     coalesce((SELECT max(created_at) FROM entry WHERE patient_id = ?1), last_contact) \
                     WHERE patient_id = ?1",
                )?
                .execute([id.to_string()])?;
            }
            Ok(counts)
        })
    }

    /// Takes over one file. `None` if an earlier import already did.
    pub fn import_attachment(
        &mut self,
        actor: UserId,
        source: &ImportSource,
        key: &str,
        file: &NewAttachment<'_>,
        documented_at: Option<Timestamp>,
    ) -> Result<Option<Attachment>, StoreError> {
        check_source(source)?;
        if known_id(self.conn(), &source.name, "attachment", key)?.is_some() {
            return Ok(None);
        }
        let at = documented_at.map(|t| t.to_string()).unwrap_or_default();
        self.store_attachment(actor, file, |tx, id| {
            Run {
                source,
                actor,
                id: None,
            }
            .record(
                tx,
                &Origin {
                    target: "attachment",
                    key,
                    patient: file.patient,
                    target_id: id,
                    documented_at: &at,
                },
            )
        })
        .map(Some)
    }
}

fn parse_patient(id: &str) -> Result<PatientId, StoreError> {
    id.parse()
        .map_err(|_| StoreError::Invalid("ungültige Patienten-ID".into()))
}

fn import_entry(
    tx: &Transaction<'_>,
    actor: UserId,
    patient: PatientId,
    e: &ImportEntry,
    latest: Timestamp,
) -> Result<EntryId, StoreError> {
    let invalid = |why: &str| Err(StoreError::Invalid(format!("Eintrag {}: {why}", e.key)));
    if e.documented_at > latest {
        return invalid("Das Datum liegt in der Zukunft.");
    }
    if !e.diagnoses.is_empty() && e.kind != EntryKind::Diagnose {
        return invalid("Diagnosen gehören zu einem Eintrag der Art Diagnose.");
    }
    if e.diagnoses.iter().any(|d| d.text.trim().is_empty()) {
        return invalid("Jede Diagnose braucht einen Text.");
    }
    let Ok(body) = checked_body(&e.body) else {
        return invalid("Der Text ist leer.");
    };
    insert_entry(
        tx,
        actor,
        patient,
        e.kind,
        &e.documented_at.to_string(),
        &body,
        &e.diagnoses,
    )
}
