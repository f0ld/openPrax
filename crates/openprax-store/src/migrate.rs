//! Forward-only, embedded schema migrations (P1-03).
//!
//! The schema version is SQLite's `user_version`. Each migration runs in its
//! own transaction. Before an existing database is migrated, a hook runs so
//! the caller can take a backup first (spec 9.5).

use rusqlite::Connection;

use crate::StoreError;

const MIGRATIONS: &[&str] = &[
    include_str!("migrations/v001_core.sql"),
    include_str!("migrations/v002_blob.sql"),
    include_str!("migrations/v003_patient.sql"),
    include_str!("migrations/v004_draft.sql"),
    include_str!("migrations/v005_icd.sql"),
    include_str!("migrations/v006_fulltext.sql"),
    include_str!("migrations/v007_purge.sql"),
    include_str!("migrations/v008_access_index.sql"),
    include_str!("migrations/v009_import.sql"),
    include_str!("migrations/v010_retention_extension.sql"),
    include_str!("migrations/v011_practice_detail.sql"),
    include_str!("migrations/v012_billing.sql"),
    include_str!("migrations/v013_billing_indexes.sql"),
    include_str!("migrations/v014_audit_salt.sql"),
    include_str!("migrations/v015_calendar.sql"),
    include_str!("migrations/v016_prescriptions.sql"),
    include_str!("migrations/v017_feedback.sql"),
    include_str!("migrations/v018_patient_fee_list.sql"),
];

/// The schema version this build creates and understands.
#[allow(clippy::cast_possible_truncation)]
pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

pub(crate) fn current_version(conn: &Connection) -> Result<u32, StoreError> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

/// Brings the database to [`SCHEMA_VERSION`]. `before_upgrade` is called with
/// the current version when an existing (non-empty) database needs migrating.
pub(crate) fn migrate(
    conn: &mut Connection,
    before_upgrade: impl FnOnce(&Connection, u32) -> Result<(), StoreError>,
) -> Result<u32, StoreError> {
    let from = current_version(conn)?;
    if from > SCHEMA_VERSION {
        return Err(StoreError::TooNew {
            found: from,
            supported: SCHEMA_VERSION,
        });
    }
    if from == SCHEMA_VERSION {
        return Ok(from);
    }
    if from > 0 {
        before_upgrade(conn, from)?;
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(from as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(
            None,
            "user_version",
            i64::try_from(i + 1).expect("few migrations"),
        )?;
        tx.commit()?;
        tracing::info!(version = i + 1, "Schema-Migration ausgeführt");
    }
    Ok(from)
}

/// Lists pending migrations without applying them (`migrate --dry-run`).
pub(crate) fn pending(conn: &Connection) -> Result<Vec<u32>, StoreError> {
    let from = current_version(conn)?;
    Ok((from + 1..=SCHEMA_VERSION).collect())
}
