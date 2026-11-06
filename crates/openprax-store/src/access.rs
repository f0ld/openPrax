//! Reading the access log (P2-20, REQ-DS-2). Writing is
//! [`Store::log_access`](crate::Store::log_access).

use openprax_domain::UserId;
use rusqlite::params;

use crate::{Store, StoreError};

/// Which access-log rows to read.
#[derive(Debug, Clone, Copy, Default)]
pub struct AccessQuery {
    pub user: Option<UserId>,
    pub patient_no: Option<u32>,
    pub limit: usize,
}

/// One access-log row with names resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessRecord {
    pub at: String,
    pub user_name: String,
    /// `None` for actions without a record (full-text search, review).
    pub patient_no: Option<u32>,
    /// Empty if the record was deleted.
    pub patient_name: String,
    pub action: String,
}

impl Store {
    /// Access-log rows, newest first.
    pub fn access_log(&self, q: AccessQuery) -> Result<Vec<AccessRecord>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT a.at, coalesce(u.display_name, a.user_id), p.patient_no, \
                    coalesce(c.display_name, ''), a.action \
             FROM access_log a \
             LEFT JOIN user u ON u.id = a.user_id \
             LEFT JOIN patient p ON p.id = a.patient_id \
             LEFT JOIN patient_current c ON c.patient_id = a.patient_id \
             WHERE (?1 IS NULL OR a.user_id = ?1) AND (?2 IS NULL OR p.patient_no = ?2) \
             ORDER BY a.at DESC, a.id DESC LIMIT ?3",
        )?;
        let limit = i64::try_from(q.limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map(
            params![q.user.map(|u| u.to_string()), q.patient_no, limit],
            |r| {
                Ok(AccessRecord {
                    at: r.get(0)?,
                    user_name: r.get(1)?,
                    patient_no: r.get(2)?,
                    patient_name: r.get(3)?,
                    action: r.get(4)?,
                })
            },
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
