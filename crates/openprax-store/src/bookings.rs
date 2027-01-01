//! Bookings of the practice (P7-08, REQ-ACC-5 to REQ-ACC-11).
//!
//! A booking is never changed. A mistake is undone by a second booking with
//! the opposite amounts, on the same day and in the same year, and entered
//! again. Income from invoices is not here: it comes from the payments.

use std::collections::HashMap;

use jiff::civil::Date;
use openprax_domain::accounting::{AssetKind, Category, ReceiptNumber, Rule};
use openprax_domain::assets::{AssetData, compare_paid};
use openprax_domain::booking::{
    BankEntryRef, BookingData, BookingNumber, BookingWay, CheckedBooking, LineData, Recurrence,
};
use openprax_domain::{Cents, UserId};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::assets::{AssetLink, insert_asset, payments, valid_asset, void};
use crate::audit::{self, Op};
use crate::books::{answers, refuse_locked_day, refuse_locked_year};
use crate::invoices::booked_of_bank_entry;
use crate::receipts::{ReceiptState, known_receipt};
use crate::retention::today;
use crate::services::{bad_column, date_at, invalid};
use crate::{Store, StoreError, now};

/// The asset a line is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookedAsset {
    New(AssetData),
    /// Paid in parts, sold, or booked again after a mistake.
    Known(String),
}

/// What is written together.
#[derive(Debug, Clone, Copy)]
pub struct NewBooking<'a> {
    pub data: &'a BookingData,
    pub receipts: &'a [String],
    /// By the line, counted from 0. A purchase must name its asset.
    pub assets: &'a [(usize, BookedAsset)],
    /// The draft it was typed in, which is no longer needed.
    pub draft: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBooking {
    pub id: String,
    /// Its year is the one the booking counts in.
    pub number: BookingNumber,
    /// As entered. `belongs_to` is the year it counts in.
    pub data: BookingData,
    pub gross: Cents,
    pub receipts: Vec<(String, ReceiptNumber)>,
    /// By the line, counted from 0.
    pub assets: Vec<(usize, String)>,
    /// The booking this one undoes; its text is then the reason.
    pub reverses: Option<BookingNumber>,
    pub reversed_by: Option<BookingNumber>,
    pub created_at: String,
    pub author_name: String,
}

/// What somebody is typing. Only they see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookingDraft {
    pub id: String,
    pub receipt_id: Option<String>,
    /// Belongs to the interface.
    pub content: String,
    pub updated_at: String,
}

fn number_at(r: &Row<'_>, column: usize, year: i16) -> rusqlite::Result<Option<BookingNumber>> {
    let no: Option<u32> = r.get(column)?;
    Ok(no.map(|no| BookingNumber { year, no }))
}

fn head(r: &Row<'_>) -> rusqlite::Result<StoredBooking> {
    let way: String = r.get(8)?;
    let year: i16 = r.get(1)?;
    let gross = Cents(r.get(7)?);
    let key: String = r.get(9)?;
    let recurrence = match r.get::<_, Option<String>>(4)? {
        Some(_) => Some(Recurrence {
            due_on: date_at(r, 4)?,
            belongs_to: year,
        }),
        None => None,
    };
    let bank = if key.is_empty() {
        None
    } else {
        Some(BankEntryRef {
            key,
            amount: gross,
            name: r.get(10)?,
            reference: r.get(11)?,
        })
    };
    Ok(StoredBooking {
        id: r.get(0)?,
        number: BookingNumber {
            year,
            no: r.get(2)?,
        },
        data: BookingData {
            day: date_at(r, 3)?,
            recurrence,
            party: r.get(5)?,
            text: r.get(6)?,
            way: BookingWay::from_code(&way)
                .ok_or_else(|| bad_column(8, std::io::Error::other(format!("way {way}"))))?,
            bank,
            lines: Vec::new(),
        },
        gross,
        receipts: Vec::new(),
        assets: Vec::new(),
        reverses: number_at(r, 12, year)?,
        reversed_by: number_at(r, 13, year)?,
        created_at: r.get(14)?,
        author_name: r.get(15)?,
    })
}

fn line(r: &Row<'_>) -> rusqlite::Result<LineData> {
    Ok(LineData {
        category: r.get(1)?,
        text: r.get(2)?,
        pieces: r.get(3)?,
        gross: Cents(r.get(4)?),
        vat_percent: r.get(5)?,
        vat: Cents(r.get(6)?),
        vat_apart: Cents(r.get(7)?),
        private: Cents(r.get(8)?),
        details: serde_json::from_str(&r.get::<_, String>(9)?).map_err(|e| bad_column(9, e))?,
    })
}

/// Which bookings are read.
#[derive(Clone, Copy)]
enum Which<'a> {
    Year(i16),
    One(&'a str),
}

fn load(conn: &Connection, which: Which<'_>) -> Result<Vec<StoredBooking>, StoreError> {
    let (condition, value): (_, &dyn rusqlite::ToSql) = match &which {
        Which::Year(year) => ("b.tax_year = ?1", year),
        Which::One(id) => ("b.id = ?1", id),
    };
    let mut list = conn
        .prepare_cached(&format!(
            "SELECT b.id, b.tax_year, b.no, b.day, b.due_on, b.party, b.text, b.gross, b.way, \
             b.bank_key, b.bank_name, b.reference, o.no, r.no, b.created_at, u.display_name \
             FROM booking b JOIN user u ON u.id = b.author_id \
             LEFT JOIN booking o ON o.id = b.reverses_id \
             LEFT JOIN booking r ON r.reverses_id = b.id \
             WHERE {condition} ORDER BY b.day, b.no"
        ))?
        .query_map([value], head)?
        .collect::<Result<Vec<_>, _>>()?;
    let mut place: HashMap<String, usize> = HashMap::with_capacity(list.len());
    for (i, b) in list.iter().enumerate() {
        place.insert(b.id.clone(), i);
    }
    // The three parts of all bookings at once, not one by one.
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT l.booking_id, l.category, l.text, l.pieces, l.gross, l.vat_percent, l.vat, \
         l.vat_apart, l.private, l.details FROM booking b \
         JOIN booking_line l ON l.booking_id = b.id WHERE {condition} ORDER BY b.id, l.line"
    ))?;
    let mut rows = stmt.query([value])?;
    while let Some(r) = rows.next()? {
        let i = place[&r.get::<_, String>(0)?];
        list[i].data.lines.push(line(r)?);
    }
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT l.booking_id, l.receipt_id, r.year, r.no FROM booking b \
         JOIN booking_receipt l ON l.booking_id = b.id JOIN receipt r ON r.id = l.receipt_id \
         WHERE {condition} ORDER BY r.year, r.no"
    ))?;
    let mut rows = stmt.query([value])?;
    while let Some(r) = rows.next()? {
        let number = ReceiptNumber {
            year: r.get(2)?,
            no: r.get(3)?,
        };
        let i = place[&r.get::<_, String>(0)?];
        list[i].receipts.push((r.get(1)?, number));
    }
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT a.booking_id, a.line, a.asset_id FROM booking b \
         JOIN asset_booking a ON a.booking_id = b.id WHERE {condition} ORDER BY a.line"
    ))?;
    let mut rows = stmt.query([value])?;
    while let Some(r) = rows.next()? {
        let i = place[&r.get::<_, String>(0)?];
        let line: u32 = r.get(1)?;
        list[i].assets.push((line as usize - 1, r.get(2)?));
    }
    Ok(list)
}

fn known_booking(conn: &Connection, id: &str) -> Result<StoredBooking, StoreError> {
    load(conn, Which::One(id))?
        .pop()
        .ok_or_else(|| invalid("Buchung nicht gefunden"))
}

/// Refuses what the database would refuse, too, but with a message for people.
fn check_place(tx: &Transaction<'_>, b: &CheckedBooking) -> Result<(), StoreError> {
    refuse_locked_day(tx, b.data().day)?;
    refuse_locked_year(tx, b.tax_year())?;
    if let Some(bank) = &b.data().bank
        && booked_of_bank_entry(tx, &bank.key)? != Cents::ZERO
    {
        return Err(invalid(
            "Dieser Eintrag auf dem Kontoauszug ist schon gebucht.",
        ));
    }
    Ok(())
}

/// The row of a booking and its lines. They enter the audit log together, and
/// the database takes no line after that.
fn insert(
    tx: &Transaction<'_>,
    actor: UserId,
    data: &BookingData,
    (tax_year, due_on, gross): (i16, Option<Date>, Cents),
    reverses: Option<&str>,
) -> Result<String, StoreError> {
    let id = uuid::Uuid::now_v7().to_string();
    let no: u32 = tx
        .prepare_cached("SELECT coalesce(max(no), 0) + 1 FROM booking WHERE tax_year = ?1")?
        .query_row([tax_year], |r| r.get(0))?;
    let bank = data.bank.as_ref();
    tx.execute(
        "INSERT INTO booking (id, tax_year, no, day, due_on, party, text, gross, way, bank_key, \
         bank_name, reference, reverses_id, created_at, author_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            id,
            tax_year,
            no,
            data.day.to_string(),
            due_on.map(|d| d.to_string()),
            data.party,
            data.text,
            gross.0,
            data.way.code(),
            bank.map_or("", |b| &b.key),
            bank.map_or("", |b| b.name.trim()),
            bank.map_or("", |b| b.reference.trim()),
            reverses,
            now(),
            actor.to_string()
        ],
    )?;
    for (l, line) in data.lines.iter().zip(1_u32..) {
        let details =
            serde_json::to_string(&l.details).map_err(|e| StoreError::Invalid(e.to_string()))?;
        tx.execute(
            "INSERT INTO booking_line (booking_id, line, category, text, pieces, gross, \
             vat_percent, vat, vat_apart, private, details) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                id,
                line,
                l.category,
                l.text,
                l.pieces,
                l.gross.0,
                l.vat_percent,
                l.vat.0,
                l.vat_apart.0,
                l.private.0,
                details
            ],
        )?;
    }
    audit::record_row(tx, Some(actor), "booking", &id, Op::Insert)?;
    Ok(id)
}

fn link_receipts(
    tx: &Transaction<'_>,
    actor: UserId,
    booking: &str,
    receipts: &[String],
) -> Result<(), StoreError> {
    for (i, receipt) in receipts.iter().enumerate() {
        if receipts[..i].contains(receipt) {
            continue;
        }
        let r = known_receipt(tx, receipt)?;
        if matches!(r.state, ReceiptState::Discarded { .. }) {
            return Err(invalid(format!(
                "Der Beleg {} ist aussortiert. Bitte ihn zuerst zurückholen.",
                r.number
            )));
        }
        tx.execute(
            "INSERT INTO booking_receipt (booking_id, receipt_id, created_at, author_id) \
             VALUES (?1, ?2, ?3, ?4)",
            params![booking, receipt, now(), actor.to_string()],
        )?;
        let key = format!("{booking}:{receipt}");
        audit::record_row(tx, Some(actor), "booking_receipt", &key, Op::Insert)?;
    }
    Ok(())
}

/// Links the lines to their assets, and makes the new ones.
fn link_assets(
    tx: &Transaction<'_>,
    actor: UserId,
    booking: &str,
    b: &CheckedBooking,
    assets: &[(usize, BookedAsset)],
) -> Result<(), StoreError> {
    let in_line = |i: usize, message: &str| invalid(format!("Zeile {}: {message}", i + 1));
    let of_line = |i: usize| assets.iter().filter(move |(line, _)| *line == i);
    if assets.iter().any(|(i, _)| *i >= b.rules().len()) {
        return Err(invalid("Die Anlage gehört zu keiner Zeile."));
    }
    let lines = b.rules().iter().zip(&b.data().lines);
    for ((i, (rule, l)), no) in lines.enumerate().zip(1_u32..) {
        let link = match rule {
            Rule::Asset | Rule::Pool => AssetLink::Purchase,
            Rule::AssetSale => AssetLink::Sale,
            _ if of_line(i).next().is_none() => continue,
            _ => return Err(in_line(i, "Hier gibt es keine Anlage.")),
        };
        let mut named = of_line(i);
        let (Some((_, asset)), None) = (named.next(), named.next()) else {
            // What was written off at once is sold without an asset.
            if link == AssetLink::Sale && of_line(i).next().is_none() {
                continue;
            }
            return Err(in_line(
                i,
                "Bitte die Anlage angeben, die hier bezahlt wird.",
            ));
        };
        let asset = match asset {
            BookedAsset::New(_) if link == AssetLink::Sale || l.gross < Cents::ZERO => {
                return Err(in_line(i, "Bitte eine Anlage wählen, die es schon gibt."));
            }
            BookedAsset::New(data) => {
                let paid = l.gross - l.vat_apart;
                if data.cost < paid {
                    return Err(in_line(
                        i,
                        &format!(
                            "Bezahlt werden {paid}, die Anschaffungskosten der Anlage sind mit {} \
                             niedriger.",
                            data.cost
                        ),
                    ));
                }
                insert_asset(tx, actor, data)?
            }
            BookedAsset::Known(id) => {
                let asset = valid_asset(tx, id)?;
                let paid = asset.paid + (l.gross - l.vat_apart);
                // What is above the cost would never be written off.
                if link == AssetLink::Purchase
                    && l.gross > Cents::ZERO
                    && compare_paid(paid, asset.data.cost).is_gt()
                {
                    return Err(in_line(
                        i,
                        &format!(
                            "Für „{}“ wären damit {paid} bezahlt, im Anlagenverzeichnis stehen \
                             {} als Kosten. Bitte zuerst dort die Kosten ändern.",
                            asset.data.name, asset.data.cost
                        ),
                    ));
                }
                asset
            }
        };
        if link == AssetLink::Purchase
            && (asset.data.kind == AssetKind::Pool) != (*rule == Rule::Pool)
        {
            return Err(in_line(
                i,
                "„Sammelposten“ passt nur zu einer Anlage im Sammelposten.",
            ));
        }
        tx.execute(
            "INSERT INTO asset_booking (booking_id, line, asset_id, kind, created_at, author_id) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![booking, no, asset.id, link.code(), now(), actor.to_string()],
        )?;
        let key = format!("{booking}:{no}");
        audit::record_row(tx, Some(actor), "asset_booking", &key, Op::Insert)?;
    }
    Ok(())
}

/// The assets a booking paid for, each once.
fn bought_with(conn: &Connection, booking: &str) -> Result<Vec<String>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT DISTINCT asset_id FROM asset_booking WHERE booking_id = ?1 AND kind = 'purchase'",
    )?;
    Ok(stmt
        .query_map([booking], |r| r.get(0))?
        .collect::<Result<_, _>>()?)
}

impl Store {
    /// Books a payment with its receipts and assets, or nothing of it.
    ///
    /// `category` looks up the shipped categories, which this crate does not
    /// know.
    pub fn add_booking<'c>(
        &mut self,
        actor: UserId,
        new: &NewBooking<'_>,
        category: impl Fn(&str) -> Option<&'c Category>,
    ) -> Result<StoredBooking, StoreError> {
        self.write(Some(actor), |tx| {
            let b = new.data.check(
                category,
                |year| answers(tx, year),
                !new.receipts.is_empty(),
                today(),
            )?;
            check_place(tx, &b)?;
            let place = (b.tax_year(), b.due_on(), b.gross());
            let id = insert(tx, actor, b.data(), place, None)?;
            link_receipts(tx, actor, &id, new.receipts)?;
            link_assets(tx, actor, &id, &b, new.assets)?;
            if let Some(draft) = new.draft {
                delete_draft(tx, actor, draft)?;
            }
            known_booking(tx, &id)
        })
    }

    /// Undoes a booking by a second one. The receipts can then be booked
    /// again.
    ///
    /// `void_assets` also takes out the assets that were bought with it, if
    /// nothing else was paid for them. Without it they stay for the corrected
    /// booking. What was sold with it always stays.
    pub fn reverse_booking(
        &mut self,
        actor: UserId,
        id: &str,
        reason: &str,
        void_assets: bool,
    ) -> Result<StoredBooking, StoreError> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(invalid("Bitte den Grund angeben."));
        }
        self.write(Some(actor), |tx| {
            let old = known_booking(tx, id)?;
            if old.reverses.is_some() || old.reversed_by.is_some() {
                return Err(invalid("Diese Buchung ist schon zurückgenommen."));
            }
            refuse_locked_day(tx, old.data.day)?;
            refuse_locked_year(tx, old.number.year)?;
            let minus = |c: Cents| Cents::ZERO - c;
            let undo = BookingData {
                text: reason.to_owned(),
                bank: None,
                lines: old
                    .data
                    .lines
                    .iter()
                    .map(|l| LineData {
                        gross: minus(l.gross),
                        vat: minus(l.vat),
                        vat_apart: minus(l.vat_apart),
                        private: minus(l.private),
                        ..l.clone()
                    })
                    .collect(),
                ..old.data.clone()
            };
            let place = (
                old.number.year,
                old.data.recurrence.map(|r| r.due_on),
                minus(old.gross),
            );
            let undone = insert(tx, actor, &undo, place, Some(id))?;
            if void_assets {
                for asset in bought_with(tx, id)? {
                    if payments(tx, &asset)?.is_empty() {
                        void(tx, actor, &asset, reason)?;
                    }
                }
            }
            known_booking(tx, &undone)
        })
    }

    /// The bookings of a tax year by day, also those undone.
    pub fn year_bookings(&self, tax_year: i16) -> Result<Vec<StoredBooking>, StoreError> {
        load(self.conn(), Which::Year(tax_year))
    }

    pub fn booking(&self, id: &str) -> Result<StoredBooking, StoreError> {
        known_booking(self.conn(), id)
    }

    /// Years with bookings, newest first.
    pub fn booking_years(&self) -> Result<Vec<i16>, StoreError> {
        let mut stmt = self
            .conn()
            .prepare_cached("SELECT DISTINCT tax_year FROM booking ORDER BY tax_year DESC")?;
        Ok(stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// A booking of this amount in these days that knows nothing of a bank
    /// statement: the payment on the statement may be the same one.
    pub fn booking_without_statement(
        &self,
        gross: Cents,
        from: Date,
        to: Date,
    ) -> Result<Option<BookingNumber>, StoreError> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT b.tax_year, b.no FROM booking b \
                 WHERE b.tax_year BETWEEN ?1 AND ?2 AND b.day BETWEEN ?3 AND ?4 AND b.gross = ?5 \
                 AND b.bank_key = '' AND b.way <> 'private' AND +b.reverses_id IS NULL \
                 AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id) \
                 ORDER BY b.day, b.no LIMIT 1",
            )?
            .query_row(
                params![
                    from.year() - 1,
                    to.year() + 1,
                    from.to_string(),
                    to.to_string(),
                    gross.0
                ],
                |r| {
                    Ok(BookingNumber {
                        year: r.get(0)?,
                        no: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// The last booking for the same name, as a proposal: first by the name on
    /// the bank statement, then by the name that was entered.
    pub fn last_booking_with(&self, name: &str) -> Result<Option<StoredBooking>, StoreError> {
        let name = name.trim();
        for column in [
            "bank_name = ?1 AND b.bank_name <> ''",
            "party = ?1 COLLATE NOCASE",
        ] {
            let id: Option<String> = self
                .conn()
                .prepare_cached(&format!(
                    "SELECT b.id FROM booking b WHERE b.{column} AND +b.reverses_id IS NULL \
                     AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id) \
                     ORDER BY b.rowid DESC LIMIT 1"
                ))?
                .query_row([name], |r| r.get(0))
                .optional()?;
            if let Some(id) = id {
                return Ok(Some(known_booking(self.conn(), &id)?));
            }
        }
        Ok(None)
    }

    // --- Drafts -------------------------------------------------------------

    /// Saves what is being typed. Returns its id, a new one without `id`.
    pub fn save_booking_draft(
        &mut self,
        actor: UserId,
        id: Option<&str>,
        receipt: Option<&str>,
        content: &str,
    ) -> Result<String, StoreError> {
        self.write(None, |tx| {
            if let Some(receipt) = receipt {
                known_receipt(tx, receipt)?;
            }
            if let Some(id) = id {
                let changed = tx.execute(
                    "UPDATE booking_draft SET receipt_id = ?3, content = ?4, updated_at = ?5 \
                     WHERE id = ?1 AND author_id = ?2",
                    params![id, actor.to_string(), receipt, content, now()],
                )?;
                if changed == 1 {
                    return Ok(id.to_owned());
                }
            }
            let id = uuid::Uuid::now_v7().to_string();
            tx.execute(
                "INSERT INTO booking_draft (id, receipt_id, content, updated_at, author_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, receipt, content, now(), actor.to_string()],
            )?;
            Ok(id)
        })
    }

    /// The drafts of one person, oldest first.
    pub fn booking_drafts(&self, author: UserId) -> Result<Vec<BookingDraft>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT id, receipt_id, content, updated_at FROM booking_draft \
             WHERE author_id = ?1 ORDER BY id",
        )?;
        Ok(stmt
            .query_map([author.to_string()], |r| {
                Ok(BookingDraft {
                    id: r.get(0)?,
                    receipt_id: r.get(1)?,
                    content: r.get(2)?,
                    updated_at: r.get(3)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    pub fn delete_booking_draft(&mut self, actor: UserId, id: &str) -> Result<(), StoreError> {
        self.write(None, |tx| delete_draft(tx, actor, id))
    }
}

fn delete_draft(tx: &Transaction<'_>, author: UserId, id: &str) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM booking_draft WHERE id = ?1 AND author_id = ?2",
        [id, &author.to_string()],
    )?;
    Ok(())
}
