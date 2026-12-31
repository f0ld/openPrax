//! Deleting a record after its retention ended (P2-19, spec 6.3, REQ-DS-4).
//!
//! The purge removes every row with personal or clinical content and the
//! attachment files only this patient used. What remains is a tombstone: the
//! `patient` row (ID, patient number, creation time), the `retention` row with
//! the deletion time and a `deletion_log` row naming the user. Every removed
//! audited row gets a purge event, so the audit chain stays verifiable.
//!
//! Copies in existing backups stay until those are rotated out.

use std::fs;

use jiff::civil::Date;
use openprax_domain::retention::RetentionState;
use openprax_domain::{PatientId, UserId};
use rusqlite::{Transaction, params};

use crate::attachments::blob_path;
use crate::audit::{self, Op};
use crate::{Store, StoreError, now};

/// What a purge removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurgeReport {
    pub patient_no: u32,
    pub entries: usize,
    pub attachments: usize,
}

/// One row of the deletion log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletionLogEntry {
    pub patient_no: u32,
    pub deleted_at: String,
    pub deleted_by: String,
    pub retain_until: Date,
}

fn ids(tx: &Transaction<'_>, sql: &str, id: PatientId) -> Result<Vec<String>, StoreError> {
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt.query_map([id.to_string()], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Deletes the rows `sql` selects (one text key each) from `table`, with a
/// purge event per row.
pub(crate) fn purge_rows(
    tx: &Transaction<'_>,
    actor: UserId,
    table: &str,
    keys: &[String],
    delete: &str,
) -> Result<(), StoreError> {
    let mut stmt = tx.prepare(delete)?;
    for key in keys {
        stmt.execute([key])?;
        audit::record_purge(tx, Some(actor), table, key)?;
    }
    Ok(())
}

/// Removes invoices with everything that belongs to them, and the services.
/// Rows that refer to another one of the same table go first.
fn remove_billing(tx: &Transaction<'_>, actor: UserId, id: PatientId) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM invoice_draft WHERE patient_id = ?1",
        [id.to_string()],
    )?;
    for (table, select) in [
        (
            "dunning",
            "SELECT t.id FROM dunning t JOIN invoice i ON i.id = t.invoice_id \
             WHERE i.patient_id = ?1",
        ),
        (
            "invoice_closing",
            "SELECT t.id FROM invoice_closing t JOIN invoice i ON i.id = t.invoice_id \
             WHERE i.patient_id = ?1",
        ),
        (
            "payment",
            "SELECT t.id FROM payment t JOIN invoice i ON i.id = t.invoice_id \
             WHERE i.patient_id = ?1 ORDER BY t.reverses_id IS NULL",
        ),
    ] {
        let rows = ids(tx, select, id)?;
        let delete = format!("DELETE FROM {table} WHERE id = ?1");
        purge_rows(tx, actor, table, &rows, &delete)?;
    }
    tx.execute(
        "DELETE FROM invoice_line WHERE invoice_id IN (SELECT id FROM invoice WHERE patient_id = ?1)",
        [id.to_string()],
    )?;
    let invoices = ids(
        tx,
        "SELECT id FROM invoice WHERE patient_id = ?1 ORDER BY cancels_id IS NULL",
        id,
    )?;
    purge_rows(
        tx,
        actor,
        "invoice",
        &invoices,
        "DELETE FROM invoice WHERE id = ?1",
    )?;
    let versions = ids(
        tx,
        "SELECT v.performed_id || ':' || v.version FROM performed_service_version v \
         JOIN performed_service p ON p.id = v.performed_id WHERE p.patient_id = ?1",
        id,
    )?;
    purge_rows(
        tx,
        actor,
        "performed_service_version",
        &versions,
        "DELETE FROM performed_service_version \
         WHERE performed_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    )?;
    let services = ids(
        tx,
        "SELECT id FROM performed_service WHERE patient_id = ?1",
        id,
    )?;
    purge_rows(
        tx,
        actor,
        "performed_service",
        &services,
        "DELETE FROM performed_service WHERE id = ?1",
    )
}

/// Removes prescriptions and recommendations. The products stay: the list
/// belongs to the practice.
fn remove_prescriptions(
    tx: &Transaction<'_>,
    actor: UserId,
    id: PatientId,
) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM prescription_draft WHERE patient_id = ?1",
        [id.to_string()],
    )?;
    let withdrawals = ids(
        tx,
        "SELECT w.prescription_id FROM prescription_withdrawal w \
         JOIN prescription p ON p.id = w.prescription_id WHERE p.patient_id = ?1",
        id,
    )?;
    purge_rows(
        tx,
        actor,
        "prescription_withdrawal",
        &withdrawals,
        "DELETE FROM prescription_withdrawal WHERE prescription_id = ?1",
    )?;
    tx.execute(
        "DELETE FROM prescription_item WHERE prescription_id IN \
         (SELECT id FROM prescription WHERE patient_id = ?1)",
        [id.to_string()],
    )?;
    // A sheet refers to the earlier one it repeats, so the newest goes first.
    let sheets = ids(
        tx,
        "SELECT id FROM prescription WHERE patient_id = ?1 ORDER BY rowid DESC",
        id,
    )?;
    purge_rows(
        tx,
        actor,
        "prescription",
        &sheets,
        "DELETE FROM prescription WHERE id = ?1",
    )?;
    let sold = ids(
        tx,
        "SELECT t.performed_id FROM performed_product t \
         JOIN performed_service p ON p.id = t.performed_id WHERE p.patient_id = ?1",
        id,
    )?;
    purge_rows(
        tx,
        actor,
        "performed_product",
        &sold,
        "DELETE FROM performed_product WHERE performed_id = ?1",
    )
}

/// Removes attachments, prescriptions, invoices and the files nobody else uses; returns
/// the number of attachments and the blob files to delete after commit.
fn remove_attachments(
    tx: &Transaction<'_>,
    actor: UserId,
    id: PatientId,
) -> Result<(usize, Vec<String>), StoreError> {
    let shas = ids(
        tx,
        "SELECT sha256 FROM attachment WHERE patient_id = ?1 \
         UNION SELECT pdf_sha256 FROM invoice WHERE patient_id = ?1 \
         UNION SELECT d.pdf_sha256 FROM dunning d JOIN invoice i ON i.id = d.invoice_id \
         WHERE i.patient_id = ?1 \
         UNION SELECT pdf_sha256 FROM prescription WHERE patient_id = ?1",
        id,
    )?;
    remove_prescriptions(tx, actor, id)?;
    remove_billing(tx, actor, id)?;
    let attachments = ids(tx, "SELECT id FROM attachment WHERE patient_id = ?1", id)?;
    purge_rows(
        tx,
        actor,
        "attachment",
        &attachments,
        "DELETE FROM attachment WHERE id = ?1",
    )?;
    let files = remove_unused_blobs(tx, actor, &shas)?;
    Ok((attachments.len(), files))
}

/// Removes those of `shas` that nothing uses any more, with their keys. Returns
/// the names of their files, for [`remove_files`] after the transaction.
pub(crate) fn remove_unused_blobs(
    tx: &Transaction<'_>,
    actor: UserId,
    shas: &[String],
) -> Result<Vec<String>, StoreError> {
    let mut files = Vec::new();
    for sha in shas {
        let still_used: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM blob_use WHERE sha256 = ?1)",
            [sha],
            |r| r.get(0),
        )?;
        if !still_used {
            let name: String =
                tx.query_row("SELECT file_name FROM blob WHERE sha256 = ?1", [sha], |r| {
                    r.get(0)
                })?;
            tx.execute("DELETE FROM blob WHERE sha256 = ?1", [sha])?;
            audit::record_purge(tx, Some(actor), "blob", sha)?;
            files.push(name);
        }
    }
    Ok(files)
}

/// The rows (and the blob keys) are gone; now the encrypted files.
pub(crate) fn remove_files(store: &Store, files: Vec<String>) -> Result<(), StoreError> {
    let dir = store.data_dir().attachments();
    for name in files {
        if let Err(e) = fs::remove_file(blob_path(&dir, &name)) {
            tracing::warn!(error = %e, "Anhangsdatei nach Löschung nicht entfernt");
        }
    }
    // Move the freed (zeroed) pages out of the WAL into the database.
    store
        .conn()
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    Ok(())
}

/// The versions of the master data, and of whether the patient has died.
fn remove_versions(tx: &Transaction<'_>, actor: UserId, id: PatientId) -> Result<(), StoreError> {
    let deceased = ids(
        tx,
        "SELECT patient_id || ':' || version FROM patient_deceased WHERE patient_id = ?1",
        id,
    )?;
    purge_rows(
        tx,
        actor,
        "patient_deceased",
        &deceased,
        "DELETE FROM patient_deceased \
             WHERE patient_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    )?;
    let pversions = ids(
        tx,
        "SELECT patient_id || ':' || version FROM patient_version WHERE patient_id = ?1",
        id,
    )?;
    purge_rows(
        tx,
        actor,
        "patient_version",
        &pversions,
        "DELETE FROM patient_version \
             WHERE patient_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    )
}

/// Removes every row with content about the patient, in foreign-key order.
/// Returns the number of entries and attachments and the blob files that no
/// other attachment uses.
fn remove_content(
    tx: &Transaction<'_>,
    actor: UserId,
    id: PatientId,
) -> Result<(usize, usize, Vec<String>), StoreError> {
    crate::appointments::purge_of_patient(tx, actor, id)?;
    tx.execute("DELETE FROM draft WHERE patient_id = ?1", [id.to_string()])?;
    tx.execute(
        "DELETE FROM patient_fee_list WHERE patient_id = ?1",
        [id.to_string()],
    )?;
    let consents = ids(tx, "SELECT id FROM consent WHERE patient_id = ?1", id)?;
    purge_rows(
        tx,
        actor,
        "consent",
        &consents,
        "DELETE FROM consent WHERE id = ?1",
    )?;

    let extensions = ids(
        tx,
        "SELECT id FROM retention_extension WHERE patient_id = ?1",
        id,
    )?;
    purge_rows(
        tx,
        actor,
        "retention_extension",
        &extensions,
        "DELETE FROM retention_extension WHERE id = ?1",
    )?;

    let origins = ids(tx, "SELECT id FROM import_origin WHERE patient_id = ?1", id)?;
    purge_rows(
        tx,
        actor,
        "import_origin",
        &origins,
        "DELETE FROM import_origin WHERE id = ?1",
    )?;

    tx.execute(
        "DELETE FROM entry_fts WHERE rowid IN (SELECT rowid FROM entry WHERE patient_id = ?1)",
        [id.to_string()],
    )?;
    tx.execute(
        "DELETE FROM diagnosis WHERE entry_id IN (SELECT id FROM entry WHERE patient_id = ?1)",
        [id.to_string()],
    )?;
    let versions = ids(
        tx,
        "SELECT v.entry_id || ':' || v.version FROM entry_version v \
             JOIN entry e ON e.id = v.entry_id WHERE e.patient_id = ?1",
        id,
    )?;
    purge_rows(
        tx,
        actor,
        "entry_version",
        &versions,
        "DELETE FROM entry_version \
             WHERE entry_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    )?;

    let (attachments, files) = remove_attachments(tx, actor, id)?;

    let entries = ids(tx, "SELECT id FROM entry WHERE patient_id = ?1", id)?;
    purge_rows(
        tx,
        actor,
        "entry",
        &entries,
        "DELETE FROM entry WHERE id = ?1",
    )?;
    let cases = ids(
        tx,
        "SELECT id FROM treatment_case WHERE patient_id = ?1",
        id,
    )?;
    purge_rows(
        tx,
        actor,
        "treatment_case",
        &cases,
        "DELETE FROM treatment_case WHERE id = ?1",
    )?;
    remove_versions(tx, actor, id)?;
    tx.execute(
        "DELETE FROM patient_name_token WHERE patient_id = ?1",
        [id.to_string()],
    )?;
    tx.execute(
        "DELETE FROM patient_current WHERE patient_id = ?1",
        [id.to_string()],
    )?;

    Ok((entries.len(), attachments, files))
}

impl Store {
    /// Deletes a record whose retention ended before `today` (state
    /// *Löschbar*). Refuses every other record (REQ-DOC-3), and one with
    /// appointments that are still ahead or kept for a claim.
    pub fn purge_patient(
        &mut self,
        actor: UserId,
        id: PatientId,
        today: Date,
    ) -> Result<PurgeReport, StoreError> {
        // Deleting is final: decide on the record as it is now, not on a
        // deadline computed earlier.
        self.write(Some(actor), |tx| {
            crate::retention::refresh(tx, Some(actor), id)
        })?;
        let info = self
            .retention(id)?
            .ok_or_else(|| StoreError::Invalid("Patient nicht gefunden".into()))?;
        if info.state(today) != RetentionState::Loeschbar {
            return Err(StoreError::Invalid(
                "Die Akte kann erst nach Ablauf der Aufbewahrungsfrist gelöscht werden.".into(),
            ));
        }
        if let Some(why) = crate::appointments::keeps_record(self.conn(), id, today)? {
            return Err(StoreError::Invalid(why.into()));
        }
        let retain_until = info.retain_until.expect("Löschbar has a deadline");
        let (report, files) = self.write(Some(actor), |tx| {
            let patient_no: u32 = tx.query_row(
                "SELECT patient_no FROM patient WHERE id = ?1",
                [id.to_string()],
                |r| r.get(0),
            )?;
            tx.execute("INSERT INTO purge_guard (patient_id) VALUES (?1)", [id.to_string()])?;

            let (entries, attachments, files) = remove_content(tx, actor, id)?;

            let at = now();
            tx.execute(
                "UPDATE retention SET blocked_reason = '', deleted_at = ?1 WHERE patient_id = ?2",
                params![at, id.to_string()],
            )?;
            audit::record_row(tx, Some(actor), "retention", &id.to_string(), Op::Update)?;
            tx.execute(
                "INSERT INTO deletion_log (patient_id, patient_no, deleted_at, deleted_by, retain_until) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id.to_string(), patient_no, at, actor.to_string(), retain_until.to_string()],
            )?;
            audit::record_row(tx, Some(actor), "deletion_log", &id.to_string(), Op::Insert)?;

            tx.execute("DELETE FROM purge_guard WHERE patient_id = ?1", [id.to_string()])?;
            Ok((
                PurgeReport {
                    patient_no,
                    entries,
                    attachments,
                },
                files,
            ))
        })?;
        remove_files(self, files)?;
        tracing::info!(
            patient_no = report.patient_no,
            "Akte nach Fristablauf gelöscht"
        );
        Ok(report)
    }

    /// Every deleted record, newest first.
    pub fn deletion_log(&self) -> Result<Vec<DeletionLogEntry>, StoreError> {
        let mut stmt = self.conn().prepare(
            "SELECT d.patient_no, d.deleted_at, coalesce(u.display_name, d.deleted_by), d.retain_until \
             FROM deletion_log d LEFT JOIN user u ON u.id = d.deleted_by \
             ORDER BY d.deleted_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, u32>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        rows.map(|row| {
            let (patient_no, deleted_at, deleted_by, until) = row?;
            Ok(DeletionLogEntry {
                patient_no,
                deleted_at,
                deleted_by,
                retain_until: until
                    .parse()
                    .map_err(|e| StoreError::Invalid(format!("Löschprotokoll: {e}")))?,
            })
        })
        .collect()
    }
}
