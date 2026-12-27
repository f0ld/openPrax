//! Flat rates and private use of a year (P7-18). An entry is never changed: it
//! is undone by a second row and entered again.

use openprax_domain::accounting::YearItemKind;
use openprax_domain::tax_year::FIRST_YEAR;
use openprax_domain::year_items::{Basis, YearItemData, home_office_fits};
use openprax_domain::{Cents, UserId};
use rusqlite::{Connection, Row, Transaction, params};

use crate::audit::{self, Op};
use crate::books::refuse_locked_year;
use crate::retention::today;
use crate::services::{bad_column, invalid};
use crate::{Store, StoreError, now};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredYearItem {
    pub id: String,
    pub year: i16,
    pub data: YearItemData,
    /// Computed when it was entered. Always positive; the line of the form
    /// says how it counts.
    pub amount: Cents,
    pub created_at: String,
    pub author_name: String,
}

impl StoredYearItem {
    #[must_use]
    pub fn kind(&self) -> YearItemKind {
        self.data.basis.kind()
    }
}

/// What counts in a year, without what was undone, in the order of entry.
fn from_row(r: &Row<'_>) -> rusqlite::Result<StoredYearItem> {
    Ok(StoredYearItem {
        id: r.get(0)?,
        year: r.get(1)?,
        data: serde_json::from_str(&r.get::<_, String>(2)?).map_err(|e| bad_column(2, e))?,
        amount: Cents(r.get(3)?),
        created_at: r.get(4)?,
        author_name: r.get(5)?,
    })
}

pub(crate) fn year_items(conn: &Connection, year: i16) -> Result<Vec<StoredYearItem>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT i.id, i.tax_year, i.basis, i.amount, i.created_at, u.display_name \
         FROM year_item i JOIN user u ON u.id = i.author_id \
         WHERE i.tax_year = ?1 AND +i.reverses_id IS NULL \
         AND NOT EXISTS (SELECT 1 FROM year_item r WHERE r.reverses_id = i.id) ORDER BY i.rowid",
    )?;
    Ok(stmt
        .query_map([year], from_row)?
        .collect::<Result<_, _>>()?)
}

fn insert(
    tx: &Transaction<'_>,
    actor: UserId,
    (year, data, amount): (i16, &YearItemData, Cents),
    reverses: Option<&str>,
) -> Result<String, StoreError> {
    let id = uuid::Uuid::now_v7().to_string();
    let basis = serde_json::to_string(data).map_err(|e| StoreError::Invalid(e.to_string()))?;
    tx.execute(
        "INSERT INTO year_item (id, tax_year, kind, amount, basis, reverses_id, created_at, \
         author_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            year,
            data.basis.kind().code(),
            amount.0,
            basis,
            reverses,
            now(),
            actor.to_string()
        ],
    )?;
    audit::record_row(tx, Some(actor), "year_item", &id, Op::Insert)?;
    Ok(id)
}

/// Refuses what cannot stand next to the entries of the year.
fn refuse_overlap(
    others: &[StoredYearItem],
    year: i16,
    data: &YearItemData,
) -> Result<(), StoreError> {
    let kind = data.basis.kind();
    if kind.once_a_year() && others.iter().any(|o| o.kind() == kind) {
        return Err(invalid(format!(
            "„{}“ ist für {year} schon eingetragen. Bitte den Eintrag zuerst zurücknehmen.",
            kind.label()
        )));
    }
    let cash = |b: &Basis| match b {
        Basis::Cash(c) => Some(c.month),
        _ => None,
    };
    if let Some(month) = cash(&data.basis)
        && others.iter().any(|o| cash(&o.data.basis) == Some(month))
    {
        return Err(invalid(
            "Für diesen Monat ist schon eine Summe eingetragen. Bitte den Eintrag zuerst \
             zurücknehmen.",
        ));
    }
    let months = |b: &Basis| match b {
        Basis::HomeOfficeYear { months } => Some(months.clone()),
        _ => None,
    };
    let days = |b: &Basis| match b {
        Basis::HomeOfficeDays { days } => Some(*days),
        _ => None,
    };
    let mut all = others.iter().map(|o| &o.data.basis).chain([&data.basis]);
    let found = (all.clone().find_map(months), all.find_map(days));
    if let (Some(months), Some(days)) = found
        && !home_office_fits(year, &months, days)
    {
        return Err(invalid(
            "So viele Tage bleiben neben den Monaten mit der Jahrespauschale nicht übrig. Ein \
             Tag zählt nur einmal.",
        ));
    }
    Ok(())
}

impl Store {
    /// Also what was undone, with the time of that, for a tax audit.
    pub fn year_item_history(
        &self,
        year: i16,
    ) -> Result<Vec<(StoredYearItem, Option<String>)>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT i.id, i.tax_year, i.basis, i.amount, i.created_at, u.display_name, r.created_at \
             FROM year_item i JOIN user u ON u.id = i.author_id \
             LEFT JOIN year_item r ON r.reverses_id = i.id \
             WHERE i.tax_year = ?1 AND +i.reverses_id IS NULL ORDER BY i.rowid",
        )?;
        Ok(stmt
            .query_map([year], |r| Ok((from_row(r)?, r.get(6)?)))?
            .collect::<Result<_, _>>()?)
    }

    pub fn year_items(&self, year: i16) -> Result<Vec<StoredYearItem>, StoreError> {
        year_items(self.conn(), year)
    }

    pub fn add_year_item(
        &mut self,
        actor: UserId,
        year: i16,
        data: &YearItemData,
    ) -> Result<StoredYearItem, StoreError> {
        if !(FIRST_YEAR..=today().year()).contains(&year) {
            return Err(invalid(format!(
                "openPrax führt Bücher ab {FIRST_YEAR} und nicht für kommende Jahre."
            )));
        }
        let data = YearItemData {
            note: data.note.trim().to_owned(),
            ..data.clone()
        };
        let amount = data.amount(year).map_err(|e| invalid(e.to_string()))?;
        // A total of a month that still runs would grow with every payment.
        let now = today();
        if let Basis::Cash(c) = &data.basis
            && (year, c.month) >= (now.year(), now.month())
        {
            return Err(invalid(
                "Die Summe eines Monats lässt sich erst eintragen, wenn der Monat vorbei ist.",
            ));
        }
        self.write(Some(actor), |tx| {
            refuse_locked_year(tx, year)?;
            refuse_overlap(&year_items(tx, year)?, year, &data)?;
            let id = insert(tx, actor, (year, &data, amount), None)?;
            year_items(tx, year)?
                .into_iter()
                .find(|i| i.id == id)
                .ok_or_else(|| invalid("Eintrag nicht gefunden"))
        })
    }

    pub fn undo_year_item(&mut self, actor: UserId, year: i16, id: &str) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            let found = year_items(tx, year)?.into_iter().find(|i| i.id == id);
            let Some(old) = found else {
                return Err(invalid("Diesen Eintrag gibt es nicht mehr."));
            };
            refuse_locked_year(tx, year)?;
            let undo = (year, &old.data, Cents::ZERO - old.amount);
            insert(tx, actor, undo, Some(id)).map(drop)
        })
    }
}
