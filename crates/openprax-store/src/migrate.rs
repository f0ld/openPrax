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
    include_str!("migrations/v019_accounting.sql"),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn tables(conn: &Connection) -> Vec<(String, String)> {
        conn.prepare(
            "SELECT name, sql FROM sqlite_schema WHERE type IN ('table', 'index') \
             AND sql IS NOT NULL ORDER BY name",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    /// Accounting came with v19. Invoices and payments from before stay as
    /// they are, and so does what the audit log says about them.
    #[test]
    fn accounting_leaves_earlier_tables_alone() {
        let mut conn = Connection::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..18] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 18).unwrap();
        // Single rows without what they refer to are enough here.
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        conn.execute_batch(
            "INSERT INTO invoice VALUES ('i1', 'p1', 2026, 1, 'invoice', NULL, '2026-01-05', \
             '2026-02-04', 'Max Muster', 5000, 0, 5000, '{}', 'x', 'now', 'u1'); \
             INSERT INTO payment VALUES ('z1', 'i1', '2026-01-20', 5000, 'transfer', 'RE 1', 'k1', \
             NULL, 'now', 'u1');",
        )
        .unwrap();
        let text = |conn: &Connection, table, id| {
            crate::audit::snapshot(conn, table, id).unwrap().unwrap()
        };
        let before = (
            tables(&conn),
            text(&conn, "invoice", "i1"),
            text(&conn, "payment", "z1"),
        );
        assert_eq!(migrate(&mut conn, |_, _| Ok(())).unwrap(), 18);

        let after = tables(&conn);
        for table in &before.0 {
            assert!(after.contains(table), "{} was changed", table.0);
        }
        assert_eq!(text(&conn, "invoice", "i1"), before.1);
        assert_eq!(text(&conn, "payment", "z1"), before.2);
        assert_eq!(
            before.2,
            r#"["z1","i1","2026-01-20",5000,"transfer","RE 1","k1",null,"now","u1"]"#
        );
        // Undoing one still works.
        conn.execute_batch(
            "INSERT INTO payment VALUES ('z2', 'i1', '2026-01-20', -5000, 'transfer', 'RE 1', '', \
             'z1', 'now', 'u1');",
        )
        .unwrap();
    }
}
