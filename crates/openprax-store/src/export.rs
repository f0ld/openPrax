//! Complete export of one patient's record (P2-22, P4-19, Art. 15/20 DSGVO).
//!
//! The structure is `schema/patient-export-v5.json`. It holds every stored
//! version, not only the current one: all master-data versions, every entry
//! version with its diagnoses, consents, attachment metadata, the retention
//! state, services, invoices, prescriptions, accesses, appointments and drafts.
//! Codes are the stored codes (e.g. `insurance_kind: "privat"`), names of
//! authors are resolved.

use std::collections::HashMap;

use openprax_domain::PatientId;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::export_billing::{
    self as billing, ExportAccess, ExportDraft, ExportInvoice, ExportService,
};
use crate::export_calendar::{self as calendar, ExportAppointment};
use crate::export_prescriptions::{self as prescriptions, ExportSheet};
use crate::{Store, StoreError};

/// Identifies the format in the exported JSON.
pub const FORMAT: &str = "openprax-patient-export";
pub const VERSION: u32 = 5;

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
    pub services: Vec<ExportService>,
    pub invoices: Vec<ExportInvoice>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prescriptions: Vec<ExportSheet>,
    pub attachments: Vec<ExportAttachment>,
    pub access: Vec<ExportAccess>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub appointments: Vec<ExportAppointment>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub drafts: Vec<ExportDraft>,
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
    /// The list of fees that is proposed; missing if it is the price list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fee_list: Option<String>,
    /// Notes that the patient has died or that this was a mistake, oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub deceased: Vec<ExportDeceased>,
    /// The patient's records in other programs that were taken over.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub imported: Vec<ExportOrigin>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportDeceased {
    pub deceased: bool,
    pub valid_from: String,
    pub author: String,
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
    /// Decisions to keep the record longer (P3-30), oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<ExportExtension>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportExtension {
    /// `None`: an earlier extension was taken back.
    pub until: Option<String>,
    pub reason: String,
    pub created_at: String,
    pub author: String,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imported: Option<ExportOrigin>,
    pub versions: Vec<ExportEntryVersion>,
}

/// Where imported data comes from (P3-21).
#[derive(Debug, Clone, Serialize)]
pub struct ExportOrigin {
    pub source: String,
    pub source_key: String,
    pub imported_at: String,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imported: Option<ExportOrigin>,
    /// Path of the file inside the export archive; set by the writer.
    pub file: String,
}

pub(crate) fn rows<T>(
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

/// Origins of a patient's imported rows of one kind, by the row's ID.
fn origins(
    conn: &Connection,
    patient: &str,
    target: &str,
) -> Result<Vec<(String, ExportOrigin)>, StoreError> {
    rows(
        conn,
        "SELECT o.target_id, o.source, o.source_key, r.imported_at \
         FROM import_origin o JOIN import_run r ON r.id = o.run_id \
         WHERE o.patient_id = ?1 AND o.target = ?2 ORDER BY r.imported_at, o.source_key",
        [patient, target],
        |r| {
            Ok((
                r.get(0)?,
                ExportOrigin {
                    source: r.get(1)?,
                    source_key: r.get(2)?,
                    imported_at: r.get(3)?,
                },
            ))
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
                imported: None,
                versions: Vec::new(),
            })
        },
    )?;
    let mut imported: HashMap<_, _> = origins(conn, id, "entry")?.into_iter().collect();
    for e in &mut out {
        e.imported = imported.remove(&e.id);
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

fn retention(conn: &Connection, id: &str) -> Result<ExportRetention, StoreError> {
    let mut retention = conn
        .query_row(
            "SELECT treatment_end, retain_until, blocked, blocked_reason \
             FROM retention WHERE patient_id = ?1",
            [id],
            |r| {
                Ok(ExportRetention {
                    treatment_end: r.get(0)?,
                    retain_until: r.get(1)?,
                    blocked: r.get(2)?,
                    blocked_reason: r.get(3)?,
                    extensions: Vec::new(),
                })
            },
        )
        .optional()?
        .unwrap_or(ExportRetention {
            treatment_end: None,
            retain_until: None,
            blocked: false,
            blocked_reason: String::new(),
            extensions: Vec::new(),
        });
    retention.extensions = rows(
        conn,
        "SELECT e.until, e.reason, e.created_at, u.display_name \
         FROM retention_extension e JOIN user u ON u.id = e.author_id \
         WHERE e.patient_id = ?1 ORDER BY e.rowid",
        [id],
        |r| {
            Ok(ExportExtension {
                until: r.get::<_, Option<String>>(0)?.filter(|u| !u.is_empty()),
                reason: r.get(1)?,
                created_at: r.get(2)?,
                author: r.get(3)?,
            })
        },
    )?;
    Ok(retention)
}

/// The patient without the master data: number, marks and where the record
/// came from.
fn patient_head(conn: &Connection, id: &str) -> Result<ExportPatient, StoreError> {
    let mut patient = conn.query_row(
        "SELECT id, patient_no, created_at FROM patient WHERE id = ?1",
        [id],
        |r| {
            Ok(ExportPatient {
                id: r.get(0)?,
                patient_no: r.get(1)?,
                created_at: r.get(2)?,
                fee_list: None,
                deceased: Vec::new(),
                imported: Vec::new(),
            })
        },
    )?;
    patient.fee_list = crate::fee_lists::proposed_name(conn, id)?;
    patient.deceased = rows(
        conn,
        "SELECT d.deceased, d.valid_from, coalesce(u.display_name, d.author_id) \
         FROM patient_deceased d LEFT JOIN user u ON u.id = d.author_id \
         WHERE d.patient_id = ?1 ORDER BY d.version",
        [id],
        |r| {
            Ok(ExportDeceased {
                deceased: r.get(0)?,
                valid_from: r.get(1)?,
                author: r.get(2)?,
            })
        },
    )?;
    patient.imported = origins(conn, id, "patient")?
        .into_iter()
        .map(|(_, o)| o)
        .collect();
    Ok(patient)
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
        let patient = patient_head(conn, &id)?;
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
        let mut attachments = rows(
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
                    imported: None,
                    file: String::new(),
                })
            },
        )?;
        let mut imported: HashMap<_, _> = origins(conn, &id, "attachment")?.into_iter().collect();
        for a in &mut attachments {
            a.imported = imported.remove(&a.id);
        }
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
            retention: retention(conn, &id)?,
            consents,
            entries: entries(conn, &id)?,
            services: billing::services(conn, &id)?,
            invoices: billing::invoices(conn, &id)?,
            prescriptions: prescriptions::sheets(conn, &id)?,
            attachments,
            access: billing::access(conn, &id)?,
            appointments: calendar::appointments(conn, &id)?,
            drafts: billing::drafts(conn, &id)?,
        }))
    }
}
