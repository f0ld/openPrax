//! Hash-chained audit log (spec 6.2, P1-05).
//!
//! `hash = SHA-256(prev_hash ‖ seq ‖ at ‖ user_id ‖ table ‖ row_id ‖ op ‖ payload_hash)`
//! where `seq` is 8 bytes big-endian, each text field is prefixed with its
//! length as 4 bytes big-endian, and a missing `user_id` is the empty string.
//! The first event links to 32 zero bytes.
//!
//! Every audited table has a canonical snapshot query ([`SNAPSHOTS`]); the
//! payload hash of an event is the SHA-256 of a random salt followed by the
//! row's snapshot after the change. [`verify`] recomputes these from the live
//! rows, so editing a row or inserting one behind the application's back is
//! detected, as is any break in the chain. The salt goes when the row is
//! deleted: then the hash no longer confirms a guess of the content. It is not
//! part of the event's hash, so the chain stays whole. Events before schema v14
//! have no salt. Someone holding the key can still rewrite everything, which is
//! why the chain head should also be kept outside the database.

use std::collections::{HashMap, HashSet};
use std::fmt;

use openprax_domain::UserId;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::{StoreError, now};

pub type Hash = [u8; 32];

/// The `prev_hash` of the first event.
pub const GENESIS: Hash = [0; 32];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Insert,
    Update,
    /// Content removed at the end of retention (spec 6.3).
    Purge,
    /// An event that does not correspond to a table row (e.g. password change).
    System,
}

impl Op {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Op::Insert => "insert",
            Op::Update => "update",
            Op::Purge => "purge",
            Op::System => "system",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        [Op::Insert, Op::Update, Op::Purge, Op::System]
            .into_iter()
            .find(|o| o.as_str() == s)
    }
}

/// Whether rows of a table may change after insertion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mutability {
    /// Insert-only: every event's payload must match the row.
    AppendOnly,
    /// Updatable: the latest event's payload must match the row.
    Mutable,
}

/// Canonical row snapshots: `(table, primary key column, mutability, query)`.
/// The query takes the row id as `?1` and returns one JSON text value.
///
/// The text must stay the same byte for byte, or `verify` reports untouched
/// rows as changed. JSON from a subquery goes through `json()`: without it,
/// `SQLite` before 3.54 nests it as an array and later versions as a string.
/// `tests/alpha_data.rs` checks this against data of the first release.
const SNAPSHOTS: &[(&str, &str, Mutability, &str)] = &[
    (
        "practice",
        "id",
        Mutability::Mutable,
        "SELECT json_array(id, name, owner, address, tax_number, permit_authority, \
         hex(logo), updated_at) FROM practice WHERE id = ?1",
    ),
    (
        "user",
        "id",
        Mutability::Mutable,
        "SELECT json_array(id, login, display_name, role, active, created_at) \
         FROM user WHERE id = ?1",
    ),
    (
        "access_log",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, user_id, patient_id, action, at) FROM access_log WHERE id = ?1",
    ),
    (
        "retention_rule",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, class, years, start, valid_from, legal_basis, created_at) \
         FROM retention_rule WHERE id = ?1",
    ),
    (
        "blob",
        "sha256",
        Mutability::AppendOnly,
        "SELECT json_array(sha256, file_name, size, hex(wrapped_key), created_at) \
         FROM blob WHERE sha256 = ?1",
    ),
    // Composite keys "<uuid>:<version>"; UUIDs are 36 characters.
    (
        "patient",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, patient_no, created_at) FROM patient WHERE id = ?1",
    ),
    (
        "patient_version",
        "patient_id || ':' || version",
        Mutability::AppendOnly,
        "SELECT json_array(patient_id, version, surname, given_names, birth_date, sex, street, \
         postcode, city, country, phone, email, insurance_kind, insurer, billing_recipient_id, \
         warnings, notes, valid_from, author_id, reason) FROM patient_version \
         WHERE patient_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    ),
    (
        "treatment_case",
        "id",
        Mutability::Mutable,
        "SELECT json_array(id, patient_id, title, opened_at, closed_at) FROM treatment_case WHERE id = ?1",
    ),
    (
        "entry",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, patient_id, case_id, kind, created_at, author_id) FROM entry WHERE id = ?1",
    ),
    (
        "entry_version",
        "entry_id || ':' || version",
        Mutability::AppendOnly,
        "SELECT json_array(entry_id, version, body, structured_json, valid_from, author_id, reason, \
         json((SELECT json_group_array(json_array(position, icd_code, icd_version, text, certainty, laterality)) \
          FROM (SELECT * FROM diagnosis d WHERE d.entry_id = v.entry_id AND d.version = v.version ORDER BY position)))) \
         FROM entry_version v \
         WHERE entry_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    ),
    (
        "attachment",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, patient_id, entry_id, filename, mime, sha256, size, imported_at, author_id) \
         FROM attachment WHERE id = ?1",
    ),
    (
        "consent",
        "id",
        Mutability::Mutable,
        "SELECT json_array(id, patient_id, kind, granted_at, revoked_at, document_id, author_id) \
         FROM consent WHERE id = ?1",
    ),
    (
        "snippet",
        "id",
        Mutability::Mutable,
        "SELECT json_array(id, shortcut, text, owner_id, updated_at) FROM snippet WHERE id = ?1",
    ),
    (
        "deletion_log",
        "patient_id",
        Mutability::AppendOnly,
        "SELECT json_array(patient_id, patient_no, deleted_at, deleted_by, retain_until) \
         FROM deletion_log WHERE patient_id = ?1",
    ),
    (
        "retention",
        "patient_id",
        Mutability::Mutable,
        "SELECT json_array(patient_id, treatment_end, retain_until, blocked, blocked_reason, deleted_at) \
         FROM retention WHERE patient_id = ?1",
    ),
    (
        "import_run",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, source, file_sha256, imported_at, author_id) FROM import_run WHERE id = ?1",
    ),
    (
        "import_origin",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, run_id, source, target, source_key, patient_id, target_id, documented_at) \
         FROM import_origin WHERE id = ?1",
    ),
    (
        "retention_extension",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, patient_id, until, reason, created_at, author_id) \
         FROM retention_extension WHERE id = ?1",
    ),
    (
        "practice_detail",
        "key",
        Mutability::Mutable,
        "SELECT json_array(key, value, updated_at, author_id) FROM practice_detail WHERE key = ?1",
    ),
    // --- Calendar (P5-04) ---
    (
        "calendar_resource",
        "id",
        Mutability::Mutable,
        "SELECT json_array(id, kind, user_id, name, colour, position, active, updated_at, author_id) \
         FROM calendar_resource WHERE id = ?1",
    ),
    (
        "appointment_type",
        "id",
        Mutability::Mutable,
        "SELECT json_array(id, title, duration_min, colour, active, updated_at, author_id, \
         json((SELECT json_group_array(json_array(position, service_id, quantity)) \
          FROM (SELECT * FROM appointment_type_service s WHERE s.type_id = t.id ORDER BY position)))) \
         FROM appointment_type t WHERE id = ?1",
    ),
    (
        "work_schedule",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, resource_id, valid_from, created_at, author_id, \
         json((SELECT json_group_array(json_array(weekday, start_min, end_min)) \
          FROM (SELECT * FROM work_slot s WHERE s.schedule_id = w.id ORDER BY weekday, start_min)))) \
         FROM work_schedule w WHERE id = ?1",
    ),
    (
        "absence",
        "id",
        Mutability::Mutable,
        "SELECT json_array(id, resource_id, from_day, to_day, start_min, end_min, updated_at, author_id) \
         FROM absence WHERE id = ?1",
    ),
    (
        "appointment_contact",
        "id",
        Mutability::Mutable,
        "SELECT json_array(id, name, phone, updated_at, author_id) \
         FROM appointment_contact WHERE id = ?1",
    ),
    (
        "appointment_version",
        "appointment_id || ':' || version",
        Mutability::AppendOnly,
        "SELECT json_array(appointment_id, version, series_id, patient_id, contact_id, person_id, \
         room_id, day, start_min, duration_min, type_id, title, note, status, notice_at, hold, \
         valid_from, author_id) FROM appointment_version \
         WHERE appointment_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    ),
    (
        "service",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, created_at) FROM service WHERE id = ?1",
    ),
    (
        "service_version",
        "service_id || ':' || version",
        Mutability::AppendOnly,
        "SELECT json_array(service_id, version, number, title, fee, vat, active, valid_from, author_id) \
         FROM service_version \
         WHERE service_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    ),
    (
        "performed_service",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, patient_id, created_at, author_id) FROM performed_service WHERE id = ?1",
    ),
    (
        "performed_service_version",
        "performed_id || ':' || version",
        Mutability::AppendOnly,
        "SELECT json_array(performed_id, version, day, service_id, number, title, by_analogy, \
         quantity, fee, vat, withdrawn, valid_from, author_id) FROM performed_service_version \
         WHERE performed_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    ),
    (
        "invoice_series",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, year, first_no, after_id, reason, created_at, author_id) \
         FROM invoice_series WHERE id = ?1",
    ),
    // The lines belong to the invoice: one more or less changes its snapshot.
    (
        "invoice",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, patient_id, year, no, kind, cancels_id, issued_on, due_on, recipient, \
         net, tax, gross, content, pdf_sha256, created_at, author_id, \
         json((SELECT json_group_array(json_array(position, performed_id, day, number, title, \
          by_analogy, quantity, fee, amount, vat, vat_percent)) \
          FROM (SELECT * FROM invoice_line l WHERE l.invoice_id = i.id ORDER BY position)))) \
         FROM invoice i WHERE id = ?1",
    ),
    (
        "payment",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, invoice_id, day, amount, way, reference, bank_key, reverses_id, \
         created_at, author_id) FROM payment WHERE id = ?1",
    ),
    (
        "invoice_closing",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, invoice_id, kind, reason, created_at, author_id) \
         FROM invoice_closing WHERE id = ?1",
    ),
    (
        "dunning",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, invoice_id, level, issued_on, due_on, fee, interest, content, \
         pdf_sha256, created_at, author_id) FROM dunning WHERE id = ?1",
    ),
    (
        "product",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, created_at, author_id) FROM product WHERE id = ?1",
    ),
    (
        "product_version",
        "product_id || ':' || version",
        Mutability::AppendOnly,
        "SELECT json_array(product_id, version, name, pzn, maker, form, package, supply, \
         instructions, price, vat, active, valid_from, author_id) FROM product_version \
         WHERE product_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    ),
    // The items belong to the sheet, like the lines to an invoice.
    (
        "prescription",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, patient_id, kind, issued_on, paper, note, entry_id, repeats_id, \
         content, pdf_sha256, created_at, author_id, \
         json((SELECT json_group_array(json_array(position, product_id, product_version, name, pzn, \
          maker, form, package, composition, quantity, instructions, supply)) \
          FROM (SELECT * FROM prescription_item i WHERE i.prescription_id = p.id ORDER BY position)))) \
         FROM prescription p WHERE id = ?1",
    ),
    (
        "prescription_withdrawal",
        "prescription_id",
        Mutability::AppendOnly,
        "SELECT json_array(prescription_id, reason, created_at, author_id) \
         FROM prescription_withdrawal WHERE prescription_id = ?1",
    ),
    (
        "performed_product",
        "performed_id",
        Mutability::AppendOnly,
        "SELECT json_array(performed_id, product_id, product_version, batch, created_at, author_id) \
         FROM performed_product WHERE performed_id = ?1",
    ),
    (
        "patient_deceased",
        "patient_id || ':' || version",
        Mutability::AppendOnly,
        "SELECT json_array(patient_id, version, deceased, valid_from, author_id) \
         FROM patient_deceased \
         WHERE patient_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    ),
    // Without the password: nobody should have to hash it to check the log.
    (
        "calendar_link",
        "resource_id",
        Mutability::Mutable,
        "SELECT json_array(resource_id, url, title, username, with_names, updated_at, author_id) \
         FROM calendar_link WHERE resource_id = ?1",
    ),
    // --- Accounting (P7-06) ---
    (
        "receipt",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, year, no, kind, received_on, name, mime, sha256, created_at, author_id) \
         FROM receipt WHERE id = ?1",
    ),
    (
        "receipt_closing",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, receipt_id, kind, reason, created_at, author_id) \
         FROM receipt_closing WHERE id = ?1",
    ),
    // The lines belong to the booking, like those of an invoice.
    (
        "booking",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, tax_year, no, day, due_on, party, text, gross, way, bank_key, \
         bank_name, reference, reverses_id, created_at, author_id, \
         json((SELECT json_group_array(json_array(line, category, text, pieces, gross, \
          vat_percent, vat, vat_apart, private, details)) \
          FROM (SELECT * FROM booking_line l WHERE l.booking_id = b.id ORDER BY line)))) \
         FROM booking b WHERE id = ?1",
    ),
    // Two UUIDs.
    (
        "booking_receipt",
        "booking_id || ':' || receipt_id",
        Mutability::AppendOnly,
        "SELECT json_array(booking_id, receipt_id, created_at, author_id) FROM booking_receipt \
         WHERE booking_id = substr(?1, 1, 36) AND receipt_id = substr(?1, 38)",
    ),
    (
        "asset",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, created_at, author_id) FROM asset WHERE id = ?1",
    ),
    (
        "asset_version",
        "asset_id || ':' || version",
        Mutability::AppendOnly,
        "SELECT json_array(asset_id, version, name, note, kind, electric, acquired_on, cost, net, \
         pieces, method, months, rate, linear_from, opening_year, opening_value, opening_special, void, \
         reason, valid_from, author_id) FROM asset_version \
         WHERE asset_id = substr(?1, 1, 36) AND version = CAST(substr(?1, 38) AS INTEGER)",
    ),
    (
        "asset_booking",
        "booking_id || ':' || line",
        Mutability::AppendOnly,
        "SELECT json_array(booking_id, line, asset_id, kind, created_at, author_id) FROM asset_booking \
         WHERE booking_id = substr(?1, 1, 36) AND line = CAST(substr(?1, 38) AS INTEGER)",
    ),
    (
        "asset_extra",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, asset_id, tax_year, kind, amount, reverses_id, created_at, author_id) \
         FROM asset_extra WHERE id = ?1",
    ),
    (
        "asset_disposal",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, asset_id, day, kind, value, note, reverses_id, created_at, author_id) \
         FROM asset_disposal WHERE id = ?1",
    ),
    // Years have four digits: "2026:1".
    (
        "tax_year_version",
        "tax_year || ':' || version",
        Mutability::AppendOnly,
        "SELECT json_array(tax_year, version, vat_regime, input_tax, small_assets, answers, \
         valid_from, author_id) FROM tax_year_version \
         WHERE tax_year = CAST(substr(?1, 1, 4) AS INTEGER) AND version = CAST(substr(?1, 6) AS INTEGER)",
    ),
    (
        "year_item",
        "id",
        Mutability::AppendOnly,
        "SELECT json_array(id, tax_year, kind, amount, basis, reverses_id, created_at, author_id) \
         FROM year_item WHERE id = ?1",
    ),
    (
        "period_lock",
        "no",
        Mutability::AppendOnly,
        "SELECT json_array(no, locked_until, reason, created_at, author_id) \
         FROM period_lock WHERE no = CAST(?1 AS INTEGER)",
    ),
    (
        "year_close",
        "tax_year || ':' || version",
        Mutability::AppendOnly,
        "SELECT json_array(tax_year, version, content, journal_sha256, pdf_sha256, created_at, \
         author_id) FROM year_close \
         WHERE tax_year = CAST(substr(?1, 1, 4) AS INTEGER) AND version = CAST(substr(?1, 6) AS INTEGER)",
    ),
    (
        "book_deletion",
        "tax_year",
        Mutability::AppendOnly,
        "SELECT json_array(tax_year, deleted_at, deleted_by, retain_until) \
         FROM book_deletion WHERE tax_year = CAST(?1 AS INTEGER)",
    ),
];

fn snapshot_spec(
    table: &str,
) -> Option<&'static (&'static str, &'static str, Mutability, &'static str)> {
    SNAPSHOTS.iter().find(|(t, ..)| *t == table)
}

/// Backups of earlier versions are checked as they are, without the tables
/// added since.
fn table_exists(conn: &Connection, table: &str) -> Result<bool, StoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
        [table],
        |r| r.get(0),
    )?)
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool, StoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        [table, column],
        |r| r.get(0),
    )?)
}

/// The canonical snapshot of a row, or `None` if the row does not exist. A
/// table that is not there has no rows, so events about them stand out.
pub(crate) fn snapshot(
    conn: &Connection,
    table: &str,
    row_id: &str,
) -> Result<Option<String>, StoreError> {
    let (_, _, _, query) = snapshot_spec(table)
        .ok_or_else(|| StoreError::Invalid(format!("Tabelle {table} wird nicht protokolliert")))?;
    match conn.query_row(query, [row_id], |r| r.get(0)).optional() {
        Err(_) if !table_exists(conn, table)? => Ok(None),
        found => Ok(found?),
    }
}

fn sha256(data: &[u8]) -> Hash {
    Sha256::digest(data).into()
}

type Salt = [u8; 32];

fn row_hash(salt: Option<&Salt>, snapshot: &str) -> Hash {
    let mut h = Sha256::new();
    if let Some(salt) = salt {
        h.update(salt);
    }
    h.update(snapshot.as_bytes());
    h.finalize().into()
}

/// One link of the chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    pub seq: i64,
    pub at: String,
    pub user_id: Option<String>,
    pub table: String,
    pub row_id: String,
    pub op: Op,
    pub payload_hash: Hash,
    pub prev_hash: Hash,
    pub hash: Hash,
}

impl AuditEvent {
    #[must_use]
    pub fn compute_hash(&self) -> Hash {
        fn field(h: &mut Sha256, s: &str) {
            let len = u32::try_from(s.len()).expect("field shorter than 4 GiB");
            h.update(len.to_be_bytes());
            h.update(s.as_bytes());
        }
        let mut h = Sha256::new();
        h.update(self.prev_hash);
        h.update(self.seq.to_be_bytes());
        field(&mut h, &self.at);
        field(&mut h, self.user_id.as_deref().unwrap_or(""));
        field(&mut h, &self.table);
        field(&mut h, &self.row_id);
        field(&mut h, self.op.as_str());
        h.update(self.payload_hash);
        h.finalize().into()
    }
}

/// The newest event's sequence number and hash.
pub fn head(conn: &Connection) -> Result<Option<(i64, Hash)>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT seq, hash FROM audit_event ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// Which of `wanted` are hashes of events in the chain. Says nothing about
/// the chain itself; [`verify`] does.
pub(crate) fn known_hashes(
    conn: &Connection,
    wanted: &HashSet<Hash>,
) -> Result<HashSet<Hash>, StoreError> {
    let mut found = HashSet::new();
    if wanted.is_empty() {
        return Ok(found);
    }
    let mut stmt = conn.prepare("SELECT hash FROM audit_event ORDER BY seq DESC")?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let hash: Hash = r.get(0)?;
        if wanted.contains(&hash) {
            found.insert(hash);
            if found.len() == wanted.len() {
                break;
            }
        }
    }
    Ok(found)
}

fn append_raw(
    conn: &Connection,
    user: Option<UserId>,
    table: &str,
    row_id: &str,
    op: Op,
    payload_hash: Hash,
    salt: Option<Salt>,
) -> Result<AuditEvent, StoreError> {
    let (seq, prev_hash) = head(conn)?.map_or((1, GENESIS), |(s, h)| (s + 1, h));
    let mut ev = AuditEvent {
        seq,
        at: now(),
        user_id: user.map(|u| u.to_string()),
        table: table.to_owned(),
        row_id: row_id.to_owned(),
        op,
        payload_hash,
        prev_hash,
        hash: [0; 32],
    };
    ev.hash = ev.compute_hash();
    conn.execute(
        "INSERT INTO audit_event (seq, at, user_id, tbl, row_id, op, payload_hash, prev_hash, hash, \
         salt) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            ev.seq, ev.at, ev.user_id, ev.table, ev.row_id, ev.op.as_str(),
            ev.payload_hash, ev.prev_hash, ev.hash, salt
        ],
    )?;
    Ok(ev)
}

/// Records that a row of an audited table was inserted or updated. Call it in
/// the same transaction as the write, after the write.
pub fn record_row(
    conn: &Connection,
    user: Option<UserId>,
    table: &str,
    row_id: &str,
    op: Op,
) -> Result<AuditEvent, StoreError> {
    debug_assert!(matches!(op, Op::Insert | Op::Update));
    let snap = snapshot(conn, table, row_id)?
        .ok_or_else(|| StoreError::Invalid(format!("Zeile {table}/{row_id} fehlt")))?;
    let salt: Salt = openprax_crypto::random();
    let hash = row_hash(Some(&salt), &snap);
    append_raw(conn, user, table, row_id, op, hash, Some(salt))
}

/// Records that a row was removed (retention purge, deleted snippet). The
/// payload is the hash of an empty snapshot; [`verify`] then expects the row
/// to be absent. The salts of the row's earlier events go with it.
pub fn record_purge(
    conn: &Connection,
    user: Option<UserId>,
    table: &str,
    row_id: &str,
) -> Result<AuditEvent, StoreError> {
    let ev = append_raw(conn, user, table, row_id, Op::Purge, sha256(b""), None)?;
    conn.execute(
        "UPDATE audit_event SET salt = NULL WHERE tbl = ?1 AND row_id = ?2 AND salt IS NOT NULL",
        [table, row_id],
    )?;
    Ok(ev)
}

/// Subjects of [`record_system`] that do not change the practice's data.
pub(crate) const BACKUP: &str = "backup";
pub(crate) const RESTORE_TEST: &str = "restore_test";
pub(crate) const START_CHECK: &str = "start_check";
/// The daily deletion of old appointments, with its day as the row. What it
/// deletes has events of its own, and those do count as a change.
pub(crate) const CALENDAR_CLEAN_UP: &str = "calendar_clean_up";
/// The practice was restored from a backup. Changes no data either, but the
/// practice goes on from here, so [`changed_since`] counts it.
pub(crate) const RESTORED: &str = "restored";

/// Whether anything but backups and checks was logged after the event with
/// this hash. `None` if there is no such event.
pub(crate) fn changed_since(conn: &Connection, hash: Hash) -> Result<Option<bool>, StoreError> {
    let seq: Option<i64> = conn
        .query_row("SELECT seq FROM audit_event WHERE hash = ?1", [hash], |r| {
            r.get(0)
        })
        .optional()?;
    let Some(seq) = seq else { return Ok(None) };
    Ok(Some(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM audit_event WHERE seq > ?1 AND NOT (op = 'system' AND tbl IN (?2, ?3, ?4, ?5)))",
        rusqlite::params![seq, BACKUP, RESTORE_TEST, START_CHECK, CALENDAR_CLEAN_UP],
        |r| r.get(0),
    )?))
}

/// Records an event that is not a row change, e.g. a password change. The
/// payload is hashed; only the hash is stored.
pub fn record_system(
    conn: &Connection,
    user: Option<UserId>,
    subject: &str,
    row_id: &str,
    payload: &[u8],
) -> Result<AuditEvent, StoreError> {
    append_raw(
        conn,
        user,
        subject,
        row_id,
        Op::System,
        sha256(payload),
        None,
    )
}

/// A finding of [`verify`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    SeqGap {
        expected: i64,
        found: i64,
    },
    BrokenLink {
        seq: i64,
    },
    BadHash {
        seq: i64,
    },
    UnknownOp {
        seq: i64,
    },
    /// The row differs from what the audit log recorded.
    RowChanged {
        seq: i64,
        table: String,
        row_id: String,
    },
    /// The audit log references a row that no longer exists.
    RowMissing {
        seq: i64,
        table: String,
        row_id: String,
    },
    /// A row exists without any audit event.
    RowNotAudited {
        table: String,
        row_id: String,
    },
    /// The expected (externally stored) chain head is not part of the chain.
    HeadNotFound {
        expected: Hash,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::SeqGap { expected, found } => {
                write!(
                    f,
                    "Lücke im Protokoll: erwartet Nr. {expected}, gefunden Nr. {found}"
                )
            }
            Problem::BrokenLink { seq } => write!(f, "Kette unterbrochen bei Nr. {seq}"),
            Problem::BadHash { seq } => write!(f, "Prüfsumme falsch bei Nr. {seq}"),
            Problem::UnknownOp { seq } => write!(f, "Unbekannte Operation bei Nr. {seq}"),
            Problem::RowChanged { seq, table, row_id } => {
                write!(
                    f,
                    "Datensatz {table}/{row_id} wurde außerhalb von openPrax verändert (Nr. {seq})"
                )
            }
            Problem::RowMissing { seq, table, row_id } => {
                write!(f, "Datensatz {table}/{row_id} fehlt (Nr. {seq})")
            }
            Problem::RowNotAudited { table, row_id } => {
                write!(f, "Datensatz {table}/{row_id} ist nicht im Protokoll")
            }
            Problem::HeadNotFound { expected } => {
                write!(
                    f,
                    "Erwarteter Kettenkopf {} ist nicht in der Kette",
                    hex::encode(expected)
                )
            }
        }
    }
}

/// Result of a full chain verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub events: u64,
    pub head: Option<Hash>,
    pub problems: Vec<Problem>,
}

impl VerifyReport {
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Walks the whole chain and checks it against the live rows.
/// `expected_head` is a chain head recorded earlier outside the database; it
/// must appear somewhere in the chain.
pub fn verify(conn: &Connection, expected_head: Option<Hash>) -> Result<VerifyReport, StoreError> {
    let mut problems = Vec::new();
    let mut expected_seq = 1;
    let mut running = GENESIS;
    let mut events = 0u64;
    let mut seen_expected = expected_head.is_none();
    // Only rows that can change are kept here. The others and deleted ones are
    // checked on the way: there are hundreds of thousands, and this runs next
    // to the user.
    let mut latest = Latest::new();

    // Backups of earlier versions are checked as they are.
    let salt = if column_exists(conn, "audit_event", "salt")? {
        "salt"
    } else {
        "NULL"
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT seq, at, user_id, tbl, row_id, op, payload_hash, prev_hash, hash, {salt} \
         FROM audit_event ORDER BY seq"
    ))?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        events += 1;
        let op_str: String = r.get(5)?;
        let seq: i64 = r.get(0)?;
        let Some(op) = Op::parse(&op_str) else {
            problems.push(Problem::UnknownOp { seq });
            continue;
        };
        let ev = AuditEvent {
            seq,
            at: r.get(1)?,
            user_id: r.get(2)?,
            table: r.get(3)?,
            row_id: r.get(4)?,
            op,
            payload_hash: r.get(6)?,
            prev_hash: r.get(7)?,
            hash: r.get(8)?,
        };
        if ev.seq != expected_seq {
            problems.push(Problem::SeqGap {
                expected: expected_seq,
                found: ev.seq,
            });
        }
        if ev.prev_hash != running {
            problems.push(Problem::BrokenLink { seq: ev.seq });
        }
        if ev.compute_hash() != ev.hash {
            problems.push(Problem::BadHash { seq: ev.seq });
        }
        if expected_head == Some(ev.hash) {
            seen_expected = true;
        }
        expected_seq = ev.seq + 1;
        running = ev.hash;

        let Some((_, _, mutability, _)) = snapshot_spec(&ev.table) else {
            continue;
        };
        let recorded = Recorded {
            seq: ev.seq,
            hash: ev.payload_hash,
            salt: r.get(9)?,
        };
        let key = (ev.table, ev.row_id);
        match (op, mutability) {
            (Op::Purge, _) => {
                latest.remove(&key);
                // The same file may come back with another patient.
                if snapshot(conn, &key.0, &key.1)?.is_some()
                    && !happened_later(conn, &key, seq, Op::Insert)?
                {
                    let (table, row_id) = key;
                    problems.push(Problem::RowChanged { seq, table, row_id });
                }
            }
            (_, Mutability::Mutable) => {
                latest.insert(key, recorded);
            }
            (Op::Insert, Mutability::AppendOnly) => {
                if let Some(p) = check_row(conn, &key, &recorded)?
                    && !happened_later(conn, &key, seq, Op::Purge)?
                {
                    problems.push(p);
                }
            }
            _ => {}
        }
    }
    for (key, recorded) in &latest {
        problems.extend(check_row(conn, key, recorded)?);
    }
    check_unaudited_rows(conn, &mut problems)?;

    if let (Some(expected), false) = (expected_head, seen_expected) {
        problems.push(Problem::HeadNotFound { expected });
    }
    problems.sort_by_key(ToString::to_string);
    problems.dedup();
    Ok(VerifyReport {
        events,
        head: (events > 0).then_some(running),
        problems,
    })
}

/// `(table, row_id)`.
type Key = (String, String);

/// What an event says about its row.
struct Recorded {
    seq: i64,
    hash: Hash,
    salt: Option<Salt>,
}

/// The latest event of each row that can change.
type Latest = HashMap<Key, Recorded>;

/// Whether the log has an `op` for this row after event `seq`.
fn happened_later(conn: &Connection, key: &Key, seq: i64, op: Op) -> Result<bool, StoreError> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM audit_event \
             WHERE tbl = ?1 AND row_id = ?2 AND seq > ?3 AND op = ?4)",
        )?
        .query_row(params![key.0, key.1, seq, op.as_str()], |r| r.get(0))?)
}

/// Reports rows of audited tables that have no audit event at all, i.e. rows
/// inserted behind the application's back.
fn check_unaudited_rows(conn: &Connection, problems: &mut Vec<Problem>) -> Result<(), StoreError> {
    for (table, pk, ..) in SNAPSHOTS {
        if !table_exists(conn, table)? {
            continue;
        }
        let mut stmt = conn.prepare(&format!(
            "SELECT id FROM (SELECT CAST({pk} AS TEXT) AS id FROM {table}) AS r \
             WHERE NOT EXISTS (SELECT 1 FROM audit_event e WHERE e.tbl = ?1 AND e.row_id = r.id)"
        ))?;
        for id in stmt.query_map([table], |r| r.get::<_, String>(0))? {
            problems.push(Problem::RowNotAudited {
                table: (*table).to_owned(),
                row_id: id?,
            });
        }
    }
    Ok(())
}

/// Compares the live row with what an event recorded.
fn check_row(
    conn: &Connection,
    key: &Key,
    recorded: &Recorded,
) -> Result<Option<Problem>, StoreError> {
    let (table, row_id) = key.clone();
    let seq = recorded.seq;
    Ok(match snapshot(conn, &table, &row_id)? {
        None => Some(Problem::RowMissing { seq, table, row_id }),
        Some(s) if row_hash(recorded.salt.as_ref(), &s) != recorded.hash => {
            Some(Problem::RowChanged { seq, table, row_id })
        }
        Some(_) => None,
    })
}
