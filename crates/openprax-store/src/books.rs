//! What all parts of the accounting share (spec 8.4, ADR-014): locked periods
//! and the answers about a year.
//!
//! The database refuses entries in a locked period by itself (v17). Here is
//! the same check with a message for people.

use jiff::civil::{Date, date};
use openprax_domain::accounting::VatRegime;
use openprax_domain::tax_year::{FIRST_YEAR, SmallAssets, YearAnswers};
use openprax_domain::{Cents, UserId};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::audit::{self, Op};
use crate::retention::today;
use crate::services::{bad_column, invalid};
use crate::{Store, StoreError, now};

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

/// The last year that is locked as a whole.
pub(crate) fn last_locked_year(conn: &Connection) -> Result<Option<i16>, StoreError> {
    Ok(locked_until(conn)?.map(|day| {
        if day == date(day.year(), 12, 31) {
            day.year()
        } else {
            day.year() - 1
        }
    }))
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

/// Refuses a change that counts in a locked year.
pub(crate) fn refuse_locked_year(conn: &Connection, year: i16) -> Result<(), StoreError> {
    if last_locked_year(conn)?.is_some_and(|locked| year <= locked) {
        return Err(invalid(format!(
            "Das Jahr {year} ist festgeschrieben. Daran lässt sich nichts mehr ändern."
        )));
    }
    Ok(())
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

fn answers_from_row(r: &Row<'_>) -> rusqlite::Result<(u32, YearAnswers)> {
    let code = |column: usize| r.get::<_, Option<String>>(column);
    let unknown = |column, code: &str| bad_column(column, std::io::Error::other(code.to_owned()));
    Ok((
        r.get(0)?,
        YearAnswers {
            vat_regime: code(1)?
                .map(|c| VatRegime::from_code(&c).ok_or_else(|| unknown(1, &c)))
                .transpose()?,
            input_tax: r.get(2)?,
            small_assets: code(3)?
                .map(|c| SmallAssets::from_code(&c).ok_or_else(|| unknown(3, &c)))
                .transpose()?,
            other: serde_json::from_str(&r.get::<_, String>(4)?).map_err(|e| bad_column(4, e))?,
        },
    ))
}

/// The newest version, 0 and no answers if there is none.
fn versioned_answers(conn: &Connection, year: i16) -> Result<(u32, YearAnswers), StoreError> {
    Ok(conn
        .prepare_cached(
            "SELECT version, vat_regime, input_tax, small_assets, answers FROM tax_year_version \
             WHERE tax_year = ?1 ORDER BY version DESC LIMIT 1",
        )?
        .query_row([year], answers_from_row)
        .optional()?
        .unwrap_or_default())
}

pub(crate) fn answers(conn: &Connection, year: i16) -> Result<YearAnswers, StoreError> {
    Ok(versioned_answers(conn, year)?.1)
}

/// An answer must fit what is booked already, or the figures of the year would
/// be wrong without anybody noticing.
fn refuse_contradiction(conn: &Connection, year: i16, new: &YearAnswers) -> Result<(), StoreError> {
    let exists = |sql: &str| -> Result<bool, StoreError> {
        Ok(conn
            .prepare_cached(&format!("SELECT EXISTS ({sql})"))?
            .query_row([year], |r| r.get(0))?)
    };
    if new.small_assets != Some(SmallAssets::Pool)
        && exists(&format!(
            "SELECT 1 FROM asset_version v WHERE {} AND v.kind = 'pool' AND v.void = 0 \
             AND CAST(substr(v.acquired_on, 1, 4) AS INTEGER) = ?1",
            crate::assets::NEWEST
        ))?
    {
        return Err(invalid(format!(
            "Für {year} gibt es schon Anlagen im Sammelposten. Bitte diese zuerst ändern."
        )));
    }
    if new.small_assets == Some(SmallAssets::Pool)
        && exists(&format!(
            "SELECT 1 FROM asset_version v WHERE {} AND v.void = 0 \
             AND v.kind IN ('low_value', 'car', 'office', 'other') \
             AND v.net > 25000 * v.pieces AND v.net <= 100000 * v.pieces \
             AND CAST(substr(v.acquired_on, 1, 4) AS INTEGER) = ?1",
            crate::assets::NEWEST
        ))?
    {
        return Err(invalid(format!(
            "Für {year} gibt es schon Anlagen über 250 € bis 1.000 € außerhalb des \
             Sammelpostens. Der Sammelposten gilt für alle oder für keine."
        )));
    }
    // The key of the shipped category never changes.
    if new.small_assets == Some(SmallAssets::Pool)
        && exists(
            "SELECT 1 FROM booking b JOIN booking_line l ON l.booking_id = b.id \
             WHERE b.tax_year = ?1 AND l.category = 'low_value' \
             AND l.gross - l.vat > 25000 * l.pieces AND +b.reverses_id IS NULL \
             AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id)",
        )?
    {
        return Err(invalid(format!(
            "Für {year} sind schon geringwertige Wirtschaftsgüter über 250 € gebucht. Neben einem \
             Sammelposten geht das nicht. Bitte diese Buchungen zuerst zurücknehmen."
        )));
    }
    Ok(())
}

impl Store {
    /// The day until which nothing changes any more (REQ-ACC-18).
    pub fn locked_until(&self) -> Result<Option<Date>, StoreError> {
        locked_until(self.conn())
    }

    /// What the practice has answered about a year.
    pub fn year_answers(&self, year: i16) -> Result<YearAnswers, StoreError> {
        answers(self.conn(), year)
    }

    /// Saves the answers about a year as a new version. Unchanged ones write
    /// nothing.
    pub fn save_year_answers(
        &mut self,
        actor: UserId,
        year: i16,
        new: &YearAnswers,
    ) -> Result<(), StoreError> {
        if !(FIRST_YEAR..=today().year() + 1).contains(&year) {
            return Err(invalid(format!(
                "openPrax führt Bücher ab {FIRST_YEAR}. Für {year} gibt es keine Angaben."
            )));
        }
        let mut new = new.clone();
        if new.vat_regime == Some(VatRegime::SmallBusiness) {
            new.input_tax = Some(false);
        }
        self.write(Some(actor), |tx| {
            let (version, old) = versioned_answers(tx, year)?;
            if new == old {
                return Ok(());
            }
            refuse_locked_year(tx, year)?;
            refuse_contradiction(tx, year, &new)?;
            let version = version + 1;
            let other = serde_json::to_string(&new.other)
                .map_err(|e| StoreError::Invalid(e.to_string()))?;
            tx.execute(
                "INSERT INTO tax_year_version (tax_year, version, vat_regime, input_tax, \
                 small_assets, answers, valid_from, author_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    year,
                    version,
                    new.vat_regime.map(VatRegime::code),
                    new.input_tax,
                    new.small_assets.map(SmallAssets::code),
                    other,
                    now(),
                    actor.to_string()
                ],
            )?;
            audit::record_row(
                tx,
                Some(actor),
                "tax_year_version",
                &format!("{year}:{version}"),
                Op::Insert,
            )?;
            Ok(())
        })
    }
}
