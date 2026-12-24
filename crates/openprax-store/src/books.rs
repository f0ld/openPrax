//! What all parts of the accounting share (spec 8.4, ADR-014): locked periods
//! and the answers of a year.
//!
//! The database refuses entries in a locked period by itself (v17). Here is
//! the same check with a message for people.

use jiff::civil::Date;
use openprax_domain::Cents;
use rusqlite::{Connection, OptionalExtension};

use crate::services::{bad_column, invalid};
use crate::{Store, StoreError};

/// The day until which nothing changes any more, if a period is locked.
pub(crate) fn locked_until(conn: &Connection) -> Result<Option<Date>, StoreError> {
    let day = conn
        .prepare_cached("SELECT day FROM locked_until WHERE day <> ''")?
        .query_row([], |r| {
            r.get::<_, String>(0)?.parse().map_err(|e| bad_column(0, e))
        })
        .optional()?;
    Ok(day)
}

/// Refuses an entry on `day` in a locked period.
pub(crate) fn refuse_locked_day(conn: &Connection, day: Date) -> Result<(), StoreError> {
    match locked_until(conn)? {
        Some(until) if day <= until => Err(invalid(format!(
            "Die Buchhaltung ist bis zum {} festgeschrieben. Mit einem früheren Datum lässt sich \
             nichts mehr eintragen oder zurücknehmen.",
            until.strftime("%d.%m.%Y")
        ))),
        _ => Ok(()),
    }
}

/// The amount of the booking that used an entry of a bank statement, as money
/// received: negative if the practice paid. `None` if there is no such booking
/// or it was undone.
pub(crate) fn booked_elsewhere(
    conn: &Connection,
    bank_key: &str,
) -> Result<Option<Cents>, StoreError> {
    if bank_key.is_empty() {
        return Ok(None);
    }
    Ok(conn
        .prepare_cached(
            "SELECT -gross FROM booking b WHERE b.bank_key = ?1 AND b.bank_key <> '' \
             AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id)",
        )?
        .query_row([bank_key], |r| r.get(0).map(Cents))
        .optional()?)
}

impl Store {
    /// The day until which nothing changes any more (REQ-ACC-18).
    pub fn locked_until(&self) -> Result<Option<Date>, StoreError> {
        locked_until(self.conn())
    }
}
