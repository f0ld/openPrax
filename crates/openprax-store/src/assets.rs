//! Assets and what happens to them (P7-16, REQ-ACC-12).
//!
//! Only data is stored, never a depreciation. Every write computes the whole
//! schedule: an asset for which there is no figure cannot be saved, and a
//! change must leave the years alone that are locked.

use jiff::civil::Date;
use openprax_domain::accounting::AssetKind;
use openprax_domain::assets::{AssetData, DisposalKind};
use openprax_domain::booking::BookingNumber;
use openprax_domain::depreciation::{Asset, Method, Opening, Schedule};
use openprax_domain::{Cents, UserId};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::audit::{self, Op};
use crate::books::{answers, last_locked_year, refuse_locked_year};
use crate::retention::today;
use crate::services::{bad_column, date_at, invalid};
use crate::{Store, StoreError, now};

/// Special depreciation of a year (§ 7g Abs. 5 EStG).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Special {
    pub id: String,
    pub year: i16,
    pub amount: Cents,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disposal {
    pub id: String,
    pub day: Date,
    pub kind: DisposalKind,
    pub note: String,
}

/// An asset as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredAsset {
    pub id: String,
    pub version: u32,
    pub data: AssetData,
    /// Entered by mistake: why. It does not count.
    pub void: Option<String>,
    pub specials: Vec<Special>,
    pub disposal: Option<Disposal>,
    /// By bookings that were not undone, without input tax that is deducted.
    pub paid: Cents,
}

/// What a booked line has to do with an asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetLink {
    Purchase,
    Sale,
}

impl AssetLink {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Purchase => "purchase",
            Self::Sale => "sale",
        }
    }
}

/// A booking for an asset that was not undone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetPayment {
    pub booking_id: String,
    pub number: BookingNumber,
    pub day: Date,
    pub link: AssetLink,
    /// Positive if the practice paid; without VAT that has its own line.
    pub amount: Cents,
}

impl StoredAsset {
    #[must_use]
    pub fn asset(&self) -> Asset {
        let specials: Vec<_> = self.specials.iter().map(|s| (s.year, s.amount)).collect();
        self.data
            .asset(&specials, self.disposal.as_ref().map(|d| d.day))
    }

    /// The depreciation of every year; `None` if the asset does not count.
    ///
    /// Only a mistake in the program or a changed rule can make this fail,
    /// because what is stored was computed once before.
    pub fn schedule(&self) -> Result<Option<Schedule>, StoreError> {
        if self.void.is_some() {
            return Ok(None);
        }
        let computed = self.asset().schedule();
        computed
            .map(Some)
            .map_err(|e| invalid(format!("{}: {e}", self.data.name)))
    }
}

/// One version of an asset, for the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetVersion {
    pub version: u32,
    pub data: AssetData,
    pub void: Option<String>,
    pub valid_from: String,
    pub author_name: String,
}

/// The newest version of each asset.
pub(crate) const NEWEST: &str = "v.version = (SELECT max(version) FROM asset_version \
     WHERE asset_id = v.asset_id)";

const COLUMNS: &str = "v.asset_id, v.version, v.name, v.note, v.kind, v.electric, v.acquired_on, \
     v.cost, v.net, v.pieces, v.method, v.months, v.rate, v.linear_from, v.opening_year, \
     v.opening_value, v.opening_special, v.void, v.reason";

fn method_at(r: &Row<'_>) -> rusqlite::Result<Method> {
    let code: String = r.get(10)?;
    Ok(match code.as_str() {
        "linear" => Method::Linear { months: r.get(11)? },
        "declining" => Method::Declining {
            months: r.get(11)?,
            rate: r.get(12)?,
            linear_from: r.get(13)?,
        },
        "at_once" => Method::AtOnce,
        "electric_car" => Method::ElectricCar,
        "pool" => Method::Pool,
        "never" => Method::Never,
        _ => {
            let e = std::io::Error::other(format!("method {code}"));
            return Err(bad_column(10, e));
        }
    })
}

/// Version, data and why it does not count.
fn version_from_row(r: &Row<'_>) -> rusqlite::Result<(u32, AssetData, Option<String>)> {
    let kind: String = r.get(4)?;
    let opening = match r.get(14)? {
        Some(year) => Some(Opening {
            year,
            value: Cents(r.get(15)?),
            special: Cents(r.get(16)?),
        }),
        None => None,
    };
    let data = AssetData {
        name: r.get(2)?,
        note: r.get(3)?,
        kind: AssetKind::from_code(&kind)
            .ok_or_else(|| bad_column(4, std::io::Error::other(format!("asset kind {kind}"))))?,
        electric: r.get(5)?,
        acquired_on: date_at(r, 6)?,
        cost: Cents(r.get(7)?),
        net: Cents(r.get(8)?),
        pieces: r.get(9)?,
        method: method_at(r)?,
        opening,
    };
    let void: bool = r.get(17)?;
    let reason: String = r.get(18)?;
    Ok((r.get(1)?, data, void.then_some(reason)))
}

fn specials(conn: &Connection, asset: &str) -> Result<Vec<Special>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, tax_year, amount FROM asset_extra e WHERE e.asset_id = ?1 \
         AND e.kind = 'special' AND +e.reverses_id IS NULL \
         AND NOT EXISTS (SELECT 1 FROM asset_extra r WHERE r.reverses_id = e.id) \
         ORDER BY tax_year, rowid",
    )?;
    Ok(stmt
        .query_map([asset], |r| {
            Ok(Special {
                id: r.get(0)?,
                year: r.get(1)?,
                amount: Cents(r.get(2)?),
            })
        })?
        .collect::<Result<_, _>>()?)
}

fn disposal(conn: &Connection, asset: &str) -> Result<Option<Disposal>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, day, kind, value, note FROM asset_disposal d WHERE d.asset_id = ?1 \
         AND +d.reverses_id IS NULL \
         AND NOT EXISTS (SELECT 1 FROM asset_disposal r WHERE r.reverses_id = d.id)",
    )?;
    let found = stmt.query_row([asset], |r| {
        let kind: String = r.get(2)?;
        Ok(Disposal {
            id: r.get(0)?,
            day: date_at(r, 1)?,
            kind: match (kind.as_str(), r.get::<_, Option<i64>>(3)?) {
                ("withdrawn", Some(value)) => DisposalKind::Withdrawn {
                    value: Cents(value),
                },
                ("sold", _) => DisposalKind::Sold,
                _ => DisposalKind::Scrapped,
            },
            note: r.get(4)?,
        })
    });
    Ok(found.optional()?)
}

pub(crate) fn payments(conn: &Connection, asset: &str) -> Result<Vec<AssetPayment>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT b.id, b.tax_year, b.no, b.day, a.kind = 'sale', l.gross - l.vat_apart \
         FROM asset_booking a JOIN booking b ON b.id = a.booking_id \
         JOIN booking_line l ON l.booking_id = a.booking_id AND l.line = a.line \
         WHERE a.asset_id = ?1 \
         AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id) \
         ORDER BY b.day, b.rowid, l.line",
    )?;
    Ok(stmt
        .query_map([asset], |r| {
            Ok(AssetPayment {
                booking_id: r.get(0)?,
                number: BookingNumber {
                    year: r.get(1)?,
                    no: r.get(2)?,
                },
                day: date_at(r, 3)?,
                link: if r.get(4)? {
                    AssetLink::Sale
                } else {
                    AssetLink::Purchase
                },
                amount: Cents(r.get(5)?),
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// Adds what happened to an asset.
fn complete(
    conn: &Connection,
    id: String,
    (version, data, void): (u32, AssetData, Option<String>),
) -> Result<StoredAsset, StoreError> {
    let purchases = payments(conn, &id)?
        .into_iter()
        .filter(|p| p.link == AssetLink::Purchase);
    Ok(StoredAsset {
        paid: purchases.fold(Cents::ZERO, |sum, p| sum + p.amount),
        specials: specials(conn, &id)?,
        disposal: disposal(conn, &id)?,
        id,
        version,
        data,
        void,
    })
}

pub(crate) fn known_asset(conn: &Connection, id: &str) -> Result<StoredAsset, StoreError> {
    let row = conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM asset_version v WHERE v.asset_id = ?1 \
             ORDER BY v.version DESC LIMIT 1"
        ))?
        .query_row([id], version_from_row)
        .optional()?
        .ok_or_else(|| invalid("Anlage nicht gefunden"))?;
    complete(conn, id.to_owned(), row)
}

/// An asset that counts.
pub(crate) fn valid_asset(conn: &Connection, id: &str) -> Result<StoredAsset, StoreError> {
    let asset = known_asset(conn, id)?;
    if asset.void.is_some() {
        return Err(invalid(
            "Diese Anlage ist als Irrtum gekennzeichnet und lässt sich nicht mehr ändern.",
        ));
    }
    Ok(asset)
}

/// Refuses a change that would move a figure of a locked year. `None` is an
/// asset that is not there or does not count.
fn keep_locked_years(
    conn: &Connection,
    old: Option<&StoredAsset>,
    new: Option<&StoredAsset>,
) -> Result<(), StoreError> {
    let schedule = |a: Option<&StoredAsset>| a.map_or(Ok(None), StoredAsset::schedule);
    let (before, after) = (schedule(old)?, schedule(new)?);
    let Some(locked) = last_locked_year(conn)? else {
        return Ok(());
    };
    let first = [old, new]
        .into_iter()
        .flatten()
        .map(|a| a.asset().first_year())
        .min()
        .unwrap_or(i16::MAX);
    for year in first..=locked {
        let of = |s: &Option<Schedule>| s.as_ref().and_then(|s| s.year(year));
        if of(&before) != of(&after) {
            return refuse_locked_year(conn, year);
        }
    }
    // The same amounts, but in another line of the form.
    if let (Some(old), Some(new)) = (old, new)
        && first <= locked
        && !old.data.same_figures(&new.data)
    {
        return refuse_locked_year(conn, first);
    }
    Ok(())
}

fn write_version(tx: &Transaction<'_>, actor: UserId, a: &StoredAsset) -> Result<(), StoreError> {
    let d = &a.data;
    let (months, rate, linear_from) = match d.method {
        Method::Linear { months } => (Some(months), None, None),
        Method::Declining {
            months,
            rate,
            linear_from,
        } => (Some(months), Some(rate), linear_from),
        _ => (None, None, None),
    };
    tx.execute(
        "INSERT INTO asset_version (asset_id, version, name, note, kind, electric, acquired_on, \
         cost, net, pieces, method, months, rate, linear_from, opening_year, opening_value, \
         opening_special, void, reason, valid_from, author_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, \
         ?19, ?20, ?21)",
        params![
            a.id,
            a.version,
            d.name,
            d.note,
            d.kind.code(),
            d.electric,
            d.acquired_on.to_string(),
            d.cost.0,
            d.net.0,
            d.pieces,
            d.method.code(),
            months,
            rate,
            linear_from,
            d.opening.map(|o| o.year),
            d.opening.map(|o| o.value.0),
            d.opening.map(|o| o.special.0),
            a.void.is_some(),
            a.void.as_deref().unwrap_or(""),
            now(),
            actor.to_string()
        ],
    )?;
    let key = format!("{}:{}", a.id, a.version);
    audit::record_row(tx, Some(actor), "asset_version", &key, Op::Insert)?;
    Ok(())
}

/// Checks and writes a new asset.
pub(crate) fn insert_asset(
    tx: &Transaction<'_>,
    actor: UserId,
    data: &AssetData,
) -> Result<StoredAsset, StoreError> {
    let choice = answers(tx, data.acquired_on.year())?.small_assets;
    let data = data
        .checked(choice, today())
        .map_err(|e| invalid(e.to_string()))?;
    let asset = StoredAsset {
        id: uuid::Uuid::now_v7().to_string(),
        version: 1,
        data,
        void: None,
        specials: Vec::new(),
        disposal: None,
        paid: Cents::ZERO,
    };
    keep_locked_years(tx, None, Some(&asset))?;
    tx.execute(
        "INSERT INTO asset (id, created_at, author_id) VALUES (?1, ?2, ?3)",
        params![asset.id, now(), actor.to_string()],
    )?;
    audit::record_row(tx, Some(actor), "asset", &asset.id, Op::Insert)?;
    write_version(tx, actor, &asset)?;
    Ok(asset)
}

fn insert_special(
    tx: &Transaction<'_>,
    actor: UserId,
    asset: &str,
    (year, amount): (i16, Cents),
    reverses: Option<&str>,
) -> Result<(), StoreError> {
    let id = uuid::Uuid::now_v7().to_string();
    tx.execute(
        "INSERT INTO asset_extra (id, asset_id, tax_year, kind, amount, reverses_id, created_at, \
         author_id) VALUES (?1, ?2, ?3, 'special', ?4, ?5, ?6, ?7)",
        params![
            id,
            asset,
            year,
            amount.0,
            reverses,
            now(),
            actor.to_string()
        ],
    )?;
    audit::record_row(tx, Some(actor), "asset_extra", &id, Op::Insert)?;
    Ok(())
}

fn insert_disposal(
    tx: &Transaction<'_>,
    actor: UserId,
    asset: &str,
    (day, kind, note): (Date, DisposalKind, &str),
    reverses: Option<&str>,
) -> Result<(), StoreError> {
    let id = uuid::Uuid::now_v7().to_string();
    tx.execute(
        "INSERT INTO asset_disposal (id, asset_id, day, kind, value, note, reverses_id, \
         created_at, author_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            id,
            asset,
            day.to_string(),
            kind.code(),
            kind.value().map(|v| v.0),
            note,
            reverses,
            now(),
            actor.to_string()
        ],
    )?;
    audit::record_row(tx, Some(actor), "asset_disposal", &id, Op::Insert)?;
    Ok(())
}

/// Marks an asset as entered by mistake.
pub(crate) fn void(
    tx: &Transaction<'_>,
    actor: UserId,
    id: &str,
    reason: &str,
) -> Result<(), StoreError> {
    let old = valid_asset(tx, id)?;
    // Otherwise the money would count nowhere.
    if let Some(p) = payments(tx, id)?.first() {
        return Err(invalid(format!(
            "Zu dieser Anlage gehört die Buchung {}. Bitte zuerst die Buchung zurücknehmen.",
            p.number
        )));
    }
    let new = StoredAsset {
        version: old.version + 1,
        void: Some(reason.to_owned()),
        ..old.clone()
    };
    keep_locked_years(tx, Some(&old), Some(&new))?;
    write_version(tx, actor, &new)
}

fn list(conn: &Connection, with_void: bool) -> Result<Vec<StoredAsset>, StoreError> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM asset_version v WHERE {NEWEST} AND (?1 OR v.void = 0) \
         ORDER BY v.acquired_on, v.asset_id"
    ))?;
    let rows = stmt
        .query_map([with_void], |r| Ok((r.get(0)?, version_from_row(r)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, row)| complete(conn, id, row))
        .collect()
}

/// Also those that were entered by mistake.
pub(crate) fn all_assets(conn: &Connection) -> Result<Vec<StoredAsset>, StoreError> {
    list(conn, true)
}

impl Store {
    /// All assets in the order of purchase, also those that are gone. `true`
    /// adds those entered by mistake.
    pub fn assets(&self, with_void: bool) -> Result<Vec<StoredAsset>, StoreError> {
        list(self.conn(), with_void)
    }

    pub fn asset(&self, id: &str) -> Result<StoredAsset, StoreError> {
        known_asset(self.conn(), id)
    }

    /// The bookings that paid for an asset or its sale.
    pub fn asset_payments(&self, id: &str) -> Result<Vec<AssetPayment>, StoreError> {
        payments(self.conn(), id)
    }

    /// Whether every booking of an asset was undone, so that it waits for the
    /// corrected one.
    pub fn asset_awaits_booking(&self, id: &str) -> Result<bool, StoreError> {
        let booked: bool = self
            .conn()
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM asset_booking WHERE asset_id = ?1)")?
            .query_row([id], |r| r.get(0))?;
        Ok(booked && payments(self.conn(), id)?.is_empty())
    }

    /// Whether a person entered an asset and nobody has touched it since.
    pub fn asset_is_as_entered_by(&self, author: UserId, id: &str) -> Result<bool, StoreError> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM asset WHERE id = ?1 AND author_id = ?2) \
                 AND NOT EXISTS (SELECT 1 FROM asset_version WHERE asset_id = ?1 AND version > 1) \
                 AND NOT EXISTS (SELECT 1 FROM asset_extra WHERE asset_id = ?1) \
                 AND NOT EXISTS (SELECT 1 FROM asset_disposal WHERE asset_id = ?1)",
            )?
            .query_row([id, &author.to_string()], |r| r.get(0))?)
    }

    /// Every version of an asset, newest first.
    pub fn asset_history(&self, id: &str) -> Result<Vec<AssetVersion>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT {COLUMNS}, v.valid_from, u.display_name FROM asset_version v \
             JOIN user u ON u.id = v.author_id WHERE v.asset_id = ?1 ORDER BY v.version DESC"
        ))?;
        Ok(stmt
            .query_map([id], |r| {
                let (version, data, void) = version_from_row(r)?;
                Ok(AssetVersion {
                    version,
                    data,
                    void,
                    valid_from: r.get(19)?,
                    author_name: r.get(20)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Adds an asset that is not paid by a booking in these books, or not yet.
    pub fn add_asset(
        &mut self,
        actor: UserId,
        data: &AssetData,
    ) -> Result<StoredAsset, StoreError> {
        self.write(Some(actor), |tx| insert_asset(tx, actor, data))
    }

    /// Corrects an asset with a new version. In a locked year only the name,
    /// the note and a later change to equal parts can still differ. Unchanged
    /// data writes nothing.
    pub fn change_asset(
        &mut self,
        actor: UserId,
        id: &str,
        data: &AssetData,
    ) -> Result<StoredAsset, StoreError> {
        self.write(Some(actor), |tx| {
            let old = valid_asset(tx, id)?;
            let choice = answers(tx, data.acquired_on.year())?.small_assets;
            let data = data
                .checked(choice, today())
                .map_err(|e| invalid(e.to_string()))?;
            if data == old.data {
                return Ok(old);
            }
            let new = StoredAsset {
                version: old.version + 1,
                data,
                ..old.clone()
            };
            keep_locked_years(tx, Some(&old), Some(&new))?;
            write_version(tx, actor, &new)?;
            Ok(new)
        })
    }

    /// Marks an asset as entered by mistake. What was sold or lost is
    /// [`Self::dispose_asset`].
    pub fn void_asset(&mut self, actor: UserId, id: &str, reason: &str) -> Result<(), StoreError> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(invalid("Bitte den Grund angeben."));
        }
        self.write(Some(actor), |tx| void(tx, actor, id, reason))
    }

    /// Records a special depreciation. Whether the practice may use it (profit
    /// of the year before up to 200,000 €, § 7g Abs. 1 and 6 EStG) is not
    /// known here; the interface asks.
    pub fn add_special_depreciation(
        &mut self,
        actor: UserId,
        id: &str,
        year: i16,
        amount: Cents,
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            let old = valid_asset(tx, id)?;
            refuse_locked_year(tx, year)?;
            if year > today().year() {
                return Err(invalid(format!("Das Jahr {year} hat noch nicht begonnen.")));
            }
            let mut new = old.clone();
            new.specials.push(Special {
                id: String::new(),
                year,
                amount,
            });
            keep_locked_years(tx, Some(&old), Some(&new))?;
            insert_special(tx, actor, id, (year, amount), None)
        })
    }

    pub fn undo_special_depreciation(
        &mut self,
        actor: UserId,
        id: &str,
        special: &str,
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            let old = valid_asset(tx, id)?;
            let mut new = old.clone();
            new.specials.retain(|s| s.id != special);
            let Some(gone) = old.specials.iter().find(|s| s.id == special) else {
                return Err(invalid("Diese Sonderabschreibung gibt es nicht mehr."));
            };
            refuse_locked_year(tx, gone.year)?;
            keep_locked_years(tx, Some(&old), Some(&new))?;
            let undo = (gone.year, Cents::ZERO - gone.amount);
            insert_special(tx, actor, id, undo, Some(special))
        })
    }

    /// Records that an asset left the practice. The money for it is a booking
    /// of its own, because it may come in another year.
    pub fn dispose_asset(
        &mut self,
        actor: UserId,
        id: &str,
        day: Date,
        kind: DisposalKind,
        note: &str,
    ) -> Result<(), StoreError> {
        if day > today() {
            return Err(invalid("Der Tag des Abgangs liegt in der Zukunft."));
        }
        if kind.value().is_some_and(|v| v < Cents::ZERO) {
            return Err(invalid("Der Wert darf nicht negativ sein."));
        }
        let note = note.trim();
        self.write(Some(actor), |tx| {
            let old = valid_asset(tx, id)?;
            if old.disposal.is_some() {
                return Err(invalid("Diese Anlage ist schon abgegangen."));
            }
            refuse_locked_year(tx, day.year())?;
            let new = StoredAsset {
                disposal: Some(Disposal {
                    id: String::new(),
                    day,
                    kind,
                    note: note.to_owned(),
                }),
                ..old.clone()
            };
            keep_locked_years(tx, Some(&old), Some(&new))?;
            insert_disposal(tx, actor, id, (day, kind, note), None)
        })
    }

    pub fn undo_disposal(&mut self, actor: UserId, id: &str) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            let old = valid_asset(tx, id)?;
            let Some(gone) = &old.disposal else {
                return Err(invalid("Diese Anlage ist noch in der Praxis."));
            };
            refuse_locked_year(tx, gone.day.year())?;
            let new = StoredAsset {
                disposal: None,
                ..old.clone()
            };
            keep_locked_years(tx, Some(&old), Some(&new))?;
            let undo = (gone.day, gone.kind, "");
            insert_disposal(tx, actor, id, undo, Some(&gone.id))
        })
    }
}
