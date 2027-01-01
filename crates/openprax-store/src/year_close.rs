//! Locking the books and closing a year (P7-21, REQ-ACC-18, REQ-ACC-19).
//!
//! A lock says until which day nothing changes any more. The database refuses
//! entries before it by itself (v19). A closing freezes what openPrax has
//! computed for a year, so that a later version, or the deletion of a record,
//! changes nothing about it.

use jiff::civil::{Date, date};
use openprax_domain::UserId;
use openprax_domain::tax_year::FIRST_YEAR;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::attachments::{ContentHash, insert_blob};
use crate::audit::{self, Op};
use crate::books::locked_until;
use crate::retention::today;
use crate::services::{bad_column, invalid};
use crate::{Store, StoreError, now};

const MAX_REASON: usize = 500;

/// A decision about the lock. The newest one counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeriodLock {
    /// `None`: nothing is locked.
    pub until: Option<Date>,
    pub reason: String,
    pub created_at: String,
    pub author_name: String,
}

/// What a closing freezes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frozen {
    /// JSON; the store does not look into it.
    pub content: String,
    pub journal: Vec<u8>,
    pub pdf: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closing {
    pub year: i16,
    /// Counted from 1. A year that was opened again is closed again.
    pub version: u32,
    pub content: String,
    pub journal: ContentHash,
    pub pdf: ContentHash,
    pub created_at: String,
    pub author_name: String,
}

const CLOSING: &str = "SELECT c.tax_year, c.version, c.content, c.journal_sha256, c.pdf_sha256, \
     c.created_at, u.display_name FROM year_close c JOIN user u ON u.id = c.author_id";

fn closing_from_row(r: &Row<'_>) -> rusqlite::Result<Closing> {
    let hash = |column: usize| -> rusqlite::Result<ContentHash> {
        ContentHash::parse(&r.get::<_, String>(column)?).map_err(|e| bad_column(column, e))
    };
    Ok(Closing {
        year: r.get(0)?,
        version: r.get(1)?,
        content: r.get(2)?,
        journal: hash(3)?,
        pdf: hash(4)?,
        created_at: r.get(5)?,
        author_name: r.get(6)?,
    })
}

fn last_closing(conn: &Connection, year: i16) -> Result<Option<Closing>, StoreError> {
    Ok(conn
        .prepare_cached(&format!(
            "{CLOSING} WHERE c.tax_year = ?1 ORDER BY c.version DESC LIMIT 1"
        ))?
        .query_row([year], closing_from_row)
        .optional()?)
}

fn insert_lock(
    tx: &Transaction<'_>,
    actor: UserId,
    until: Option<Date>,
    reason: &str,
) -> Result<(), StoreError> {
    let no: i64 = tx.query_row(
        "SELECT coalesce(max(no), 0) + 1 FROM period_lock",
        [],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO period_lock (no, locked_until, reason, created_at, author_id) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            no,
            until.map(|d| d.to_string()).unwrap_or_default(),
            reason,
            now(),
            actor.to_string()
        ],
    )?;
    audit::record_row(tx, Some(actor), "period_lock", &no.to_string(), Op::Insert)?;
    Ok(())
}

impl Store {
    /// Every decision about the lock, the newest first.
    pub fn period_locks(&self) -> Result<Vec<PeriodLock>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT l.locked_until, l.reason, l.created_at, u.display_name FROM period_lock l \
             JOIN user u ON u.id = l.author_id ORDER BY l.no DESC",
        )?;
        Ok(stmt
            .query_map([], |r| {
                let until: String = r.get(0)?;
                Ok(PeriodLock {
                    until: (!until.is_empty())
                        .then(|| until.parse().map_err(|e| bad_column(0, e)))
                        .transpose()?,
                    reason: r.get(1)?,
                    created_at: r.get(2)?,
                    author_name: r.get(3)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Locks the books up to and including `until`.
    pub fn lock_books(&mut self, actor: UserId, until: Date) -> Result<(), StoreError> {
        // Today something may still be paid.
        if until >= today() {
            return Err(invalid(
                "Festschreiben geht nur bis zu einem Tag, der vorbei ist.",
            ));
        }
        self.write(Some(actor), |tx| {
            if let Some(old) = locked_until(tx)?
                && until <= old
            {
                return Err(invalid(format!(
                    "Die Buchhaltung ist schon bis zum {} festgeschrieben.",
                    old.strftime("%d.%m.%Y")
                )));
            }
            insert_lock(tx, actor, Some(until), "")
        })
    }

    /// Opens the books again after `until`, or all of them.
    pub fn reopen_books(
        &mut self,
        actor: UserId,
        until: Option<Date>,
        reason: &str,
    ) -> Result<(), StoreError> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(invalid("Bitte den Grund angeben."));
        }
        if reason.chars().count() > MAX_REASON {
            return Err(invalid(format!(
                "Der Grund ist zu lang (höchstens {MAX_REASON} Zeichen)."
            )));
        }
        self.write(Some(actor), |tx| {
            let Some(old) = locked_until(tx)? else {
                return Err(invalid("Es ist nichts festgeschrieben."));
            };
            if until.is_some_and(|day| day >= old) {
                return Err(invalid(format!(
                    "Wieder öffnen geht nur ab einem Tag vor dem {}.",
                    old.strftime("%d.%m.%Y")
                )));
            }
            // What is left of a deleted year must not be added to.
            let deleted: Option<i16> =
                tx.query_row("SELECT max(tax_year) FROM book_deletion", [], |r| r.get(0))?;
            if let Some(year) = deleted
                && until.is_none_or(|day| day < date(year, 12, 31))
            {
                return Err(invalid(format!(
                    "Die Buchhaltung für {year} ist gelöscht und bleibt festgeschrieben."
                )));
            }
            insert_lock(tx, actor, until, reason)
        })
    }

    /// Freezes the figures of a year and locks it, both or neither. `freeze`
    /// gets the number of the closing, which is printed on the sheet.
    pub fn close_year(
        &mut self,
        actor: UserId,
        year: i16,
        freeze: impl FnOnce(u32) -> Result<Frozen, StoreError>,
    ) -> Result<Closing, StoreError> {
        if !(FIRST_YEAR..today().year()).contains(&year) {
            return Err(invalid(format!(
                "Abschließen lässt sich nur ein Jahr ab {FIRST_YEAR}, das vorbei ist."
            )));
        }
        let key = self.master_key().clone();
        let root = self.data_dir().attachments();
        self.write(Some(actor), |tx| {
            let end = date(year, 12, 31);
            if locked_until(tx)?.is_none_or(|day| day < end) {
                insert_lock(tx, actor, Some(end), "")?;
            }
            let version = last_closing(tx, year)?.map_or(1, |c| c.version + 1);
            let frozen = freeze(version)?;
            let journal = insert_blob(tx, Some(actor), &key, &root, &frozen.journal)?;
            let pdf = insert_blob(tx, Some(actor), &key, &root, &frozen.pdf)?;
            tx.execute(
                "INSERT INTO year_close (tax_year, version, content, journal_sha256, pdf_sha256, \
                 created_at, author_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    year,
                    version,
                    frozen.content,
                    journal.as_str(),
                    pdf.as_str(),
                    now(),
                    actor.to_string()
                ],
            )?;
            audit::record_row(
                tx,
                Some(actor),
                "year_close",
                &format!("{year}:{version}"),
                Op::Insert,
            )?;
            last_closing(tx, year)?.ok_or_else(|| invalid("Der Abschluss fehlt."))
        })
    }

    /// All closings of a year, the newest first.
    pub fn closings(&self, year: i16) -> Result<Vec<Closing>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "{CLOSING} WHERE c.tax_year = ?1 ORDER BY c.version DESC"
        ))?;
        Ok(stmt
            .query_map([year], closing_from_row)?
            .collect::<Result<_, _>>()?)
    }
}
