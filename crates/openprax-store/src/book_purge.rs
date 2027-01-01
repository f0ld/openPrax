//! Deleting the books of a tax year after their retention (P7-23, REQ-ACC-20).
//!
//! Everything of a year goes together, after the longest period (§ 147 AO).
//! What remains is a row that names the year, the user and the day until which
//! the books had to be kept. Locks stay, and so does an asset as long as it is
//! in use or a year is left in which it counted.
//!
//! The invoices and payments of patients are not touched: they go with the
//! record. A year that was closed has its figures in the closing.

use jiff::civil::{Date, date};
use openprax_domain::retention::{RecordClass, RetentionRule, applicable_rule};
use openprax_domain::{Cents, UserId};
use rusqlite::{Connection, ToSql, Transaction, params};

use crate::assets::{StoredAsset, all_assets};
use crate::audit::{self, Op};
use crate::books::last_locked_year;
use crate::purge::{purge_rows, remove_files, remove_unused_blobs};
use crate::retention::{local_date, rules};
use crate::services::{bad_column, invalid};
use crate::{Store, StoreError, now};

/// A year with books, for the page of the periods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookYear {
    pub year: i16,
    /// The last day on which the books must be kept. `None`: nobody can say
    /// yet, because an asset is still being written off.
    pub retain_until: Option<Date>,
    /// Assets that keep the year longer than its own books would.
    pub kept_by: Vec<String>,
    /// Only a locked year can be deleted.
    pub locked: bool,
}

impl BookYear {
    #[must_use]
    pub fn may_delete(&self, today: Date) -> bool {
        self.locked && self.retain_until.is_some_and(|until| until < today)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedBookYear {
    pub year: i16,
    pub deleted_at: String,
    pub deleted_by: String,
    pub retain_until: Date,
}

/// How much was deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BookPurgeReport {
    pub bookings: usize,
    pub receipts: usize,
    pub assets: usize,
}

/// Receipts that go with the year `?1`: those of its bookings that no other
/// year needs, and those of that year that were never booked or put aside.
const RECEIPTS: &str = "SELECT r.id FROM receipt r WHERE \
     (r.year = ?1 OR EXISTS (SELECT 1 FROM booking_receipt l JOIN booking b ON b.id = l.booking_id \
      WHERE l.receipt_id = r.id AND b.tax_year = ?1)) \
     AND NOT EXISTS (SELECT 1 FROM booking_receipt l JOIN booking b ON b.id = l.booking_id \
      WHERE l.receipt_id = r.id AND b.tax_year <> ?1)";

fn keys(tx: &Connection, sql: &str, key: impl ToSql) -> Result<Vec<String>, StoreError> {
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt.query_map([key], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn until(rules: &[RetentionRule], last: Date) -> Result<Date, StoreError> {
    let rule = applicable_rule(rules, RecordClass::Books, last)
        .ok_or_else(|| invalid("Keine Aufbewahrungsregel für die Buchhaltung"))?;
    Ok(rule.retain_until(last))
}

/// Times are stored in UTC, but the period begins with the year on the clock of
/// the practice: what was entered in New Year's night belongs to the new one.
fn entered_on(at: &str) -> Result<Date, StoreError> {
    local_date(at).ok_or_else(|| invalid(format!("Ungültiger Zeitpunkt: {at}")))
}

/// The last day on which something of a year was entered, or its end.
fn last_entry(conn: &Connection, year: i16) -> Result<Date, StoreError> {
    let last: Option<String> = conn
        .prepare_cached(&format!(
            "SELECT max(at) FROM ( \
               SELECT created_at AS at FROM booking WHERE tax_year = ?1 \
               UNION ALL SELECT l.created_at FROM booking_receipt l \
               JOIN booking b ON b.id = l.booking_id WHERE b.tax_year = ?1 \
               UNION ALL SELECT valid_from FROM tax_year_version WHERE tax_year = ?1 \
               UNION ALL SELECT created_at FROM year_item WHERE tax_year = ?1 \
               UNION ALL SELECT created_at FROM year_close WHERE tax_year = ?1 \
               UNION ALL SELECT created_at FROM receipt WHERE id IN ({RECEIPTS}) \
               UNION ALL SELECT created_at FROM receipt_closing WHERE receipt_id IN ({RECEIPTS}))"
        ))?
        .query_row([year], |r| r.get(0))?;
    let end = date(year, 12, 31);
    match last {
        Some(at) => Ok(entered_on(&at)?.max(end)),
        None => Ok(end),
    }
}

/// The last year in which an asset changes a figure, `None` while nobody can
/// say.
fn last_year(asset: &StoredAsset) -> Result<Option<i16>, StoreError> {
    let Some(schedule) = asset.schedule()? else {
        // Entered by mistake: it never counted.
        return Ok(Some(asset.data.acquired_on.year()));
    };
    let last = schedule.years().last();
    Ok(last.filter(|y| y.closing == Cents::ZERO).map(|y| y.year))
}

/// Until when the papers about an asset must be kept: ten years after it was
/// written off.
fn asset_until(
    conn: &Connection,
    rules: &[RetentionRule],
    asset: &StoredAsset,
) -> Result<Option<Date>, StoreError> {
    let Some(year) = last_year(asset)? else {
        return Ok(None);
    };
    let entered: String = conn
        .prepare_cached(
            "SELECT max(at) FROM ( \
               SELECT valid_from AS at FROM asset_version WHERE asset_id = ?1 \
               UNION ALL SELECT created_at FROM asset_extra WHERE asset_id = ?1 \
               UNION ALL SELECT created_at FROM asset_disposal WHERE asset_id = ?1)",
        )?
        .query_row([&asset.id], |r| r.get(0))?;
    let entered = entered_on(&entered)?;
    Ok(Some(until(rules, entered.max(date(year, 12, 31)))?))
}

fn years(conn: &Connection) -> Result<Vec<i16>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT tax_year FROM booking UNION SELECT tax_year FROM year_item \
         UNION SELECT tax_year FROM tax_year_version UNION SELECT tax_year FROM year_close \
         UNION SELECT year FROM receipt r \
         WHERE NOT EXISTS (SELECT 1 FROM booking_receipt l WHERE l.receipt_id = r.id) ORDER BY 1",
    )?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn book_year(conn: &Connection, year: i16) -> Result<BookYear, StoreError> {
    let rules = rules(conn)?;
    let own = until(&rules, last_entry(conn, year)?)?;
    let mut latest = Some(own);
    let mut kept_by = Vec::new();
    let bought: Vec<String> = keys(
        conn,
        "SELECT DISTINCT a.asset_id FROM asset_booking a JOIN booking b ON b.id = a.booking_id \
         WHERE b.tax_year = ?1",
        year,
    )?;
    for asset in all_assets(conn)?.iter().filter(|a| bought.contains(&a.id)) {
        let end = asset_until(conn, &rules, asset)?;
        if end.is_none_or(|day| day > own) {
            kept_by.push(asset.data.name.clone());
        }
        latest = latest.zip(end).map(|(a, b)| a.max(b));
    }
    Ok(BookYear {
        year,
        retain_until: latest,
        kept_by,
        locked: last_locked_year(conn)?.is_some_and(|last| year <= last),
    })
}

/// Deletes the rows of a year in the order of what refers to what.
fn remove_year(
    tx: &Transaction<'_>,
    actor: UserId,
    year: i16,
) -> Result<BookPurgeReport, StoreError> {
    let receipts = keys(tx, RECEIPTS, year)?;
    for (table, select, delete) in [
        (
            "asset_booking",
            "SELECT a.booking_id || ':' || a.line FROM asset_booking a \
             JOIN booking b ON b.id = a.booking_id WHERE b.tax_year = ?1",
            "DELETE FROM asset_booking \
             WHERE booking_id = substr(?1, 1, 36) AND line = CAST(substr(?1, 38) AS INTEGER)",
        ),
        (
            "booking_receipt",
            "SELECT l.booking_id || ':' || l.receipt_id FROM booking_receipt l \
             JOIN booking b ON b.id = l.booking_id WHERE b.tax_year = ?1",
            "DELETE FROM booking_receipt \
             WHERE booking_id = substr(?1, 1, 36) AND receipt_id = substr(?1, 38)",
        ),
        (
            "year_item",
            "SELECT id FROM year_item WHERE tax_year = ?1 ORDER BY reverses_id IS NULL",
            "DELETE FROM year_item WHERE id = ?1",
        ),
        (
            "tax_year_version",
            "SELECT tax_year || ':' || version FROM tax_year_version WHERE tax_year = ?1",
            "DELETE FROM tax_year_version WHERE tax_year = CAST(substr(?1, 1, 4) AS INTEGER) \
             AND version = CAST(substr(?1, 6) AS INTEGER)",
        ),
        (
            "year_close",
            "SELECT tax_year || ':' || version FROM year_close WHERE tax_year = ?1",
            "DELETE FROM year_close WHERE tax_year = CAST(substr(?1, 1, 4) AS INTEGER) \
             AND version = CAST(substr(?1, 6) AS INTEGER)",
        ),
    ] {
        purge_rows(tx, actor, table, &keys(tx, select, year)?, delete)?;
    }
    // The lines have no events of their own.
    let bookings = keys(
        tx,
        "SELECT id FROM booking WHERE tax_year = ?1 ORDER BY reverses_id IS NULL",
        year,
    )?;
    tx.execute(
        "DELETE FROM booking_line WHERE booking_id IN (SELECT id FROM booking WHERE tax_year = ?1)",
        [year],
    )?;
    purge_rows(
        tx,
        actor,
        "booking",
        &bookings,
        "DELETE FROM booking WHERE id = ?1",
    )?;
    for receipt in &receipts {
        tx.execute("DELETE FROM booking_draft WHERE receipt_id = ?1", [receipt])?;
        purge_rows(
            tx,
            actor,
            "receipt_closing",
            &keys(
                tx,
                "SELECT id FROM receipt_closing WHERE receipt_id = ?1",
                receipt,
            )?,
            "DELETE FROM receipt_closing WHERE id = ?1",
        )?;
    }
    purge_rows(
        tx,
        actor,
        "receipt",
        &receipts,
        "DELETE FROM receipt WHERE id = ?1",
    )?;
    Ok(BookPurgeReport {
        bookings: bookings.len(),
        receipts: receipts.len(),
        assets: 0,
    })
}

/// Deletes the assets that nothing needs any more. Returns how many.
fn remove_assets(tx: &Transaction<'_>, actor: UserId, today: Date) -> Result<usize, StoreError> {
    let rules = rules(tx)?;
    let left = years(tx)?;
    let mut removed = 0;
    for asset in all_assets(tx)? {
        // One that is in use belongs to the register, also at 0 €.
        if asset.void.is_none() && asset.disposal.is_none() {
            continue;
        }
        let Some(last) = last_year(&asset)? else {
            continue;
        };
        let counted = asset.asset().first_year()..=last;
        let booked: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM asset_booking WHERE asset_id = ?1)",
            [&asset.id],
            |r| r.get(0),
        )?;
        let over = asset_until(tx, &rules, &asset)?.is_some_and(|day| day < today);
        if booked || !over || left.iter().any(|y| counted.contains(y)) {
            continue;
        }
        for (table, select, delete) in [
            (
                "asset_extra",
                "SELECT id FROM asset_extra WHERE asset_id = ?1 ORDER BY reverses_id IS NULL",
                "DELETE FROM asset_extra WHERE id = ?1",
            ),
            (
                "asset_disposal",
                "SELECT id FROM asset_disposal WHERE asset_id = ?1 ORDER BY reverses_id IS NULL",
                "DELETE FROM asset_disposal WHERE id = ?1",
            ),
            (
                "asset_version",
                "SELECT asset_id || ':' || version FROM asset_version WHERE asset_id = ?1",
                "DELETE FROM asset_version WHERE asset_id = substr(?1, 1, 36) \
                 AND version = CAST(substr(?1, 38) AS INTEGER)",
            ),
        ] {
            purge_rows(tx, actor, table, &keys(tx, select, &asset.id)?, delete)?;
        }
        purge_rows(
            tx,
            actor,
            "asset",
            std::slice::from_ref(&asset.id),
            "DELETE FROM asset WHERE id = ?1",
        )?;
        removed += 1;
    }
    Ok(removed)
}

impl Store {
    /// Every year with books and until when they must be kept, the oldest
    /// first.
    pub fn book_years(&self) -> Result<Vec<BookYear>, StoreError> {
        years(self.conn())?
            .into_iter()
            .map(|year| book_year(self.conn(), year))
            .collect()
    }

    /// Deletes the books of a year whose retention ended before `today`.
    pub fn purge_book_year(
        &mut self,
        actor: UserId,
        year: i16,
        today: Date,
    ) -> Result<BookPurgeReport, StoreError> {
        let (report, files) = self.write(Some(actor), |tx| {
            if !years(tx)?.contains(&year) {
                return Err(invalid(format!("Für {year} gibt es keine Buchhaltung.")));
            }
            let state = book_year(tx, year)?;
            if !state.locked {
                return Err(invalid(format!(
                    "Das Jahr {year} ist nicht festgeschrieben. Löschen lässt sich nur ein \
                     festgeschriebenes Jahr."
                )));
            }
            let Some(retain_until) = state.retain_until.filter(|_| state.may_delete(today)) else {
                return Err(invalid(format!(
                    "Die Buchhaltung für {year} kann erst nach Ablauf der Aufbewahrungsfrist \
                     gelöscht werden."
                )));
            };
            let shas = keys(
                tx,
                &format!(
                    "SELECT sha256 FROM receipt WHERE id IN ({RECEIPTS}) \
                     UNION SELECT journal_sha256 FROM year_close WHERE tax_year = ?1 \
                     UNION SELECT pdf_sha256 FROM year_close WHERE tax_year = ?1"
                ),
                year,
            )?;
            tx.execute(
                "INSERT INTO book_purge_guard (tax_year) VALUES (?1)",
                [year],
            )?;
            let mut report = remove_year(tx, actor, year)?;
            report.assets = remove_assets(tx, actor, today)?;
            let files = remove_unused_blobs(tx, actor, &shas)?;
            tx.execute(
                "INSERT INTO book_deletion (tax_year, deleted_at, deleted_by, retain_until) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![year, now(), actor.to_string(), retain_until.to_string()],
            )?;
            let key = year.to_string();
            audit::record_row(tx, Some(actor), "book_deletion", &key, Op::Insert)?;
            tx.execute("DELETE FROM book_purge_guard WHERE tax_year = ?1", [year])?;
            Ok((report, files))
        })?;
        remove_files(self, files)?;
        tracing::info!(year, "Buchhaltung nach Fristablauf gelöscht");
        Ok(report)
    }

    /// Every year whose books were deleted, the newest first.
    pub fn deleted_book_years(&self) -> Result<Vec<DeletedBookYear>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT d.tax_year, d.deleted_at, u.display_name, d.retain_until \
             FROM book_deletion d JOIN user u ON u.id = d.deleted_by ORDER BY d.tax_year DESC",
        )?;
        Ok(stmt
            .query_map([], |r| {
                Ok(DeletedBookYear {
                    year: r.get(0)?,
                    deleted_at: r.get(1)?,
                    deleted_by: r.get(2)?,
                    retain_until: r
                        .get::<_, String>(3)?
                        .parse()
                        .map_err(|e| bad_column(3, e))?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use jiff::tz::TimeZone;

    use super::*;

    /// In Germany it is still the old year in UTC then.
    #[test]
    fn new_years_night_belongs_to_the_new_year() {
        let night = date(2027, 1, 1).at(0, 30, 0, 0);
        let at = night.to_zoned(TimeZone::system()).unwrap().timestamp();
        assert_eq!(entered_on(&at.to_string()).unwrap(), date(2027, 1, 1));
        assert!(entered_on("gestern").is_err());
    }
}
