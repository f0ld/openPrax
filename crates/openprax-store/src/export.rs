//! Complete export of one patient's record (P2-22, Art. 15/20 DSGVO).
//!
//! The structure is `schema/patient-export-v1.json`. It holds every stored
//! version, not only the current one: all master-data versions, every entry
//! version with its diagnoses, consents, attachment metadata and the
//! retention state. Codes are the stored codes (e.g. `insurance_kind:
//! "privat"`), names of authors are resolved.

use openprax_domain::PatientId;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{Store, StoreError};

/// Identifies the format in the exported JSON.
pub const FORMAT: &str = "openprax-patient-export";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize)]
pub struct PatientExport {
    pub format: &'static str,
    pub version: u32,
    pub exported_at: String,
    pub exported_by: String,
    pub practice: ExportPractice,
    pub patient: ExportPatient,
    pub master_data: Vec<ExportMasterData>,
    pub retention: ExportRetention,
    pub consents: Vec<ExportConsent>,
    pub entries: Vec<ExportEntry>,
    pub attachments: Vec<ExportAttachment>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportPractice {
    pub name: String,
    pub owner: String,
    pub address: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportPatient {
    pub id: String,
    pub patient_no: u32,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportMasterData {
    pub version: u32,
    pub valid_from: String,
    pub author: String,
    pub reason: String,
    pub surname: String,
    pub given_names: String,
    pub birth_date: String,
    pub sex: String,
    pub street: String,
    pub postcode: String,
    pub city: String,
    pub country: String,
    pub phone: String,
    pub email: String,
    pub insurance_kind: String,
    pub insurer: String,
    pub warnings: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportRetention {
    pub treatment_end: Option<String>,
    pub retain_until: Option<String>,
    pub blocked: bool,
    pub blocked_reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportConsent {
    pub id: String,
    pub kind: String,
    pub granted_at: String,
    pub revoked_at: Option<String>,
    pub document_attachment_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportEntry {
    pub id: String,
    pub kind: String,
    pub created_at: String,
    pub author: String,
    pub versions: Vec<ExportEntryVersion>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportEntryVersion {
    pub version: u32,
    pub valid_from: String,
    pub author: String,
    pub reason: String,
    pub body: String,
    pub diagnoses: Vec<ExportDiagnosis>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportDiagnosis {
    pub icd_code: String,
    pub icd_version: String,
    pub text: String,
    pub certainty: String,
    pub laterality: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportAttachment {
    pub id: String,
    pub entry_id: Option<String>,
    pub filename: String,
    pub mime: String,
    pub sha256: String,
    pub size: u64,
    pub imported_at: String,
    /// Path of the file inside the export archive; set by the writer.
    pub file: String,
}

fn rows<T>(
    conn: &Connection,
    sql: &str,
    p: impl rusqlite::Params,
    f: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>, StoreError> {
    let mut stmt = conn.prepare(sql)?;
    let out = stmt.query_map(p, f)?.collect::<Result<_, _>>()?;
    Ok(out)
}

fn master_data(conn: &Connection, id: &str) -> Result<Vec<ExportMasterData>, StoreError> {
    rows(
        conn,
        "SELECT v.version, v.valid_from, coalesce(u.display_name, v.author_id), v.reason, \
                v.surname, v.given_names, v.birth_date, v.sex, v.street, v.postcode, v.city, \
                v.country, v.phone, v.email, v.insurance_kind, v.insurer, v.warnings, v.notes \
         FROM patient_version v LEFT JOIN user u ON u.id = v.author_id \
         WHERE v.patient_id = ?1 ORDER BY v.version",
        [id],
        |r| {
            Ok(ExportMasterData {
                version: r.get(0)?,
                valid_from: r.get(1)?,
                author: r.get(2)?,
                reason: r.get(3)?,
                surname: r.get(4)?,
                given_names: r.get(5)?,
                birth_date: r.get(6)?,
                sex: r.get(7)?,
                street: r.get(8)?,
                postcode: r.get(9)?,
                city: r.get(10)?,
                country: r.get(11)?,
                phone: r.get(12)?,
                email: r.get(13)?,
                insurance_kind: r.get(14)?,
                insurer: r.get(15)?,
                warnings: r.get(16)?,
                notes: r.get(17)?,
            })
        },
    )
}

fn entries(conn: &Connection, id: &str) -> Result<Vec<ExportEntry>, StoreError> {
    let mut out = rows(
        conn,
        "SELECT e.id, e.kind, e.created_at, coalesce(u.display_name, e.author_id) \
         FROM entry e LEFT JOIN user u ON u.id = e.author_id \
         WHERE e.patient_id = ?1 ORDER BY e.created_at, e.rowid",
        [id],
        |r| {
            Ok(ExportEntry {
                id: r.get(0)?,
                kind: r.get(1)?,
                created_at: r.get(2)?,
                author: r.get(3)?,
                versions: Vec::new(),
            })
        },
    )?;
    for e in &mut out {
        e.versions = rows(
            conn,
            "SELECT v.version, v.valid_from, coalesce(u.display_name, v.author_id), v.reason, v.body \
             FROM entry_version v LEFT JOIN user u ON u.id = v.author_id \
             WHERE v.entry_id = ?1 ORDER BY v.version",
            [&e.id],
            |r| {
                Ok(ExportEntryVersion {
                    version: r.get(0)?,
                    valid_from: r.get(1)?,
                    author: r.get(2)?,
                    reason: r.get(3)?,
                    body: r.get(4)?,
                    diagnoses: Vec::new(),
                })
            },
        )?;
        for v in &mut e.versions {
            v.diagnoses = rows(
                conn,
                "SELECT icd_code, icd_version, text, certainty, laterality FROM diagnosis \
                 WHERE entry_id = ?1 AND version = ?2 ORDER BY position",
                params![e.id, v.version],
                |r| {
                    Ok(ExportDiagnosis {
                        icd_code: r.get(0)?,
                        icd_version: r.get(1)?,
                        text: r.get(2)?,
                        certainty: r.get(3)?,
                        laterality: r.get(4)?,
                    })
                },
            )?;
        }
    }
    Ok(out)
}

impl Store {
    /// Everything stored about a patient. `None` if there is no such
    /// patient (or the record was deleted).
    pub fn patient_export(
        &self,
        id: PatientId,
        exported_by: &str,
    ) -> Result<Option<PatientExport>, StoreError> {
        let conn = self.conn();
        let id = id.to_string();
        let master_data = master_data(conn, &id)?;
        if master_data.is_empty() {
            return Ok(None);
        }
        let patient = conn.query_row(
            "SELECT id, patient_no, created_at FROM patient WHERE id = ?1",
            [&id],
            |r| {
                Ok(ExportPatient {
                    id: r.get(0)?,
                    patient_no: r.get(1)?,
                    created_at: r.get(2)?,
                })
            },
        )?;
        let retention = conn
            .query_row(
                "SELECT treatment_end, retain_until, blocked, blocked_reason \
                 FROM retention WHERE patient_id = ?1",
                [&id],
                |r| {
                    Ok(ExportRetention {
                        treatment_end: r.get(0)?,
                        retain_until: r.get(1)?,
                        blocked: r.get(2)?,
                        blocked_reason: r.get(3)?,
                    })
                },
            )
            .optional()?
            .unwrap_or(ExportRetention {
                treatment_end: None,
                retain_until: None,
                blocked: false,
                blocked_reason: String::new(),
            });
        let consents = rows(
            conn,
            "SELECT id, kind, granted_at, revoked_at, document_id FROM consent \
             WHERE patient_id = ?1 ORDER BY granted_at, id",
            [&id],
            |r| {
                Ok(ExportConsent {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    granted_at: r.get(2)?,
                    revoked_at: r.get(3)?,
                    document_attachment_id: r.get(4)?,
                })
            },
        )?;
        let attachments = rows(
            conn,
            "SELECT id, entry_id, filename, mime, sha256, size, imported_at FROM attachment \
             WHERE patient_id = ?1 ORDER BY imported_at, id",
            [&id],
            |r| {
                Ok(ExportAttachment {
                    id: r.get(0)?,
                    entry_id: r.get(1)?,
                    filename: r.get(2)?,
                    mime: r.get(3)?,
                    sha256: r.get(4)?,
                    size: r.get::<_, i64>(5)?.unsigned_abs(),
                    imported_at: r.get(6)?,
                    file: String::new(),
                })
            },
        )?;
        let practice = self.practice()?;
        Ok(Some(PatientExport {
            format: FORMAT,
            version: VERSION,
            exported_at: crate::now(),
            exported_by: exported_by.to_owned(),
            practice: ExportPractice {
                name: practice.name,
                owner: practice.owner,
                address: practice.address,
            },
            patient,
            master_data,
            retention,
            consents,
            entries: entries(conn, &id)?,
            attachments,
        }))
    }
}
