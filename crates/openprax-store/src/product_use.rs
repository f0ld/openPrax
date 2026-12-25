//! Products that were sold or applied (P6-14, P6-15, REQ-RX-14, REQ-RX-15).
//!
//! A sale is a performed service with one more row, which names the product and
//! the batch. So invoices, payments and exports need to know nothing about
//! products. What was applied is text on the card.

use std::collections::BTreeSet;

use jiff::civil::Date;
use openprax_domain::batch::{Named, batch_key, checked_batch, find_batch};
use openprax_domain::patient::search_key;
use openprax_domain::prescription::SheetItem;
use openprax_domain::{EntryId, PatientId, UserId};
use rusqlite::{Transaction, params, params_from_iter};

use crate::audit::{self, Op};
use crate::fulltext::MIN_WORD;
use crate::retention::{refresh, today};
use crate::services::{
    MAX_TITLE_LEN, PerformedData, bad_column, date_at, insert_performed, invalid,
};
use crate::{Store, StoreError, now, products};

/// A product that was sold to a patient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sale {
    pub day: Date,
    pub product_id: String,
    pub quantity: u32,
    /// Empty if it was not noted.
    pub batch: String,
}

/// How a patient got something of a batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BatchUse {
    Sold,
    /// The card says so after „Ch.-B.“.
    Applied,
    /// The characters stand on the card, but not as a batch.
    Mentioned,
}

/// One find of a batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchHit {
    pub patient_id: PatientId,
    pub patient_name: String,
    pub how: BatchUse,
    /// The sold product, or the line of the card.
    pub text: String,
    /// The day of the sale, or when the entry was written (UTC).
    pub when: String,
    /// `None` for a sale.
    pub entry_id: Option<EntryId>,
}

/// Who got something of a batch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatchHits {
    /// By name, for each patient the surest first.
    pub hits: Vec<BatchHit>,
    /// Number of blocked records that name the batch as well. They are not
    /// shown, but whoever recalls a batch has to know.
    pub blocked: usize,
}

/// „Mittel A, Kapseln, 60 Stück“, as on a sheet, short enough for an invoice.
fn sale_title(p: &products::Product) -> String {
    let title = SheetItem::from_product(&p.id, p.version, &p.data).title();
    if title.chars().count() <= MAX_TITLE_LEN {
        return title;
    }
    let mut cut: String = title.chars().take(MAX_TITLE_LEN - 1).collect();
    cut.push('…');
    cut
}

fn insert_sale(
    tx: &Transaction<'_>,
    actor: UserId,
    patient: PatientId,
    sale: &Sale,
    batch: &str,
) -> Result<String, StoreError> {
    let p = products::current(tx, &sale.product_id)?
        .filter(|p| p.data.active)
        .ok_or_else(|| invalid("Dieses Produkt steht nicht mehr in der Liste."))?;
    let price = p.price.ok_or_else(|| {
        invalid(format!(
            "Für „{}“ ist kein Verkaufspreis hinterlegt.",
            p.data.name
        ))
    })?;
    // The table refuses it as well; here it is said in words.
    price.check(p.data.supply).map_err(invalid)?;
    let data = PerformedData {
        day: sale.day,
        service_id: None,
        number: String::new(),
        title: sale_title(&p),
        by_analogy: false,
        quantity: sale.quantity,
        fee: price.amount,
        vat: price.vat,
    }
    .checked()?;
    let id = insert_performed(tx, actor, patient, &data)?;
    tx.execute(
        "INSERT INTO performed_product \
         (performed_id, product_id, product_version, batch, created_at, author_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, p.id, p.version, batch, now(), actor.to_string()],
    )?;
    audit::record_row(tx, Some(actor), "performed_product", &id, Op::Insert)?;
    Ok(id)
}

impl Store {
    /// Records a sale as a performed service with the price of today. Whether
    /// the practice sells at all is checked by the caller.
    pub fn record_sale(
        &mut self,
        actor: UserId,
        patient: PatientId,
        sale: &Sale,
    ) -> Result<String, StoreError> {
        if self.patient(patient)?.is_none() {
            return Err(invalid("Patient nicht gefunden"));
        }
        if sale.day > today() {
            return Err(invalid("Der Tag des Verkaufs liegt in der Zukunft."));
        }
        let batch = checked_batch(&sale.batch).map_err(invalid)?;
        self.write(Some(actor), |tx| {
            let id = insert_sale(tx, actor, patient, sale, &batch)?;
            refresh(tx, Some(actor), patient)?;
            Ok(id)
        })
    }

    /// Everybody who got something of a batch: sold, or noted on the card.
    pub fn batch_search(&self, batch: &str) -> Result<BatchHits, StoreError> {
        if batch_key(batch).is_empty() {
            return Err(invalid("Bitte die Chargennummer eingeben."));
        }
        let mut found = self.sold_of_batch(batch)?;
        found.extend(self.entries_with_batch(batch)?);
        let blocked: BTreeSet<PatientId> = found
            .iter()
            .filter(|(_, hidden)| *hidden)
            .map(|(hit, _)| hit.patient_id)
            .collect();
        let mut hits: Vec<BatchHit> = found
            .into_iter()
            .filter_map(|(hit, hidden)| (!hidden).then_some(hit))
            .collect();
        hits.sort_by_cached_key(|h| {
            (
                search_key(&h.patient_name),
                h.patient_id,
                h.how,
                std::cmp::Reverse(h.when.clone()),
            )
        });
        Ok(BatchHits {
            hits,
            blocked: blocked.len(),
        })
    }

    /// Sales that were not taken back. Few batches are ever sold, so they are
    /// compared here and not in SQL.
    fn sold_of_batch(&self, batch: &str) -> Result<Vec<(BatchHit, bool)>, StoreError> {
        let key = batch_key(batch);
        let same: Vec<String> = self
            .conn()
            .prepare_cached("SELECT DISTINCT batch FROM performed_product WHERE batch <> ''")?
            .query_map([], |r| r.get::<_, String>(0))?
            .filter(|b| b.as_ref().map_or(true, |b| batch_key(b) == key))
            .collect::<Result<_, _>>()?;
        if same.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; same.len()].join(", ");
        // „<> ''“ again: only so SQLite sees that the index on batches fits, and
        // does not read every service ever performed.
        let mut stmt = self.conn().prepare(&format!(
            "SELECT s.patient_id, pc.display_name, v.title, v.day, pc.hidden \
             FROM performed_product t JOIN performed_service s ON s.id = t.performed_id \
             JOIN performed_service_version v ON v.performed_id = s.id AND v.version = \
              (SELECT max(version) FROM performed_service_version WHERE performed_id = s.id) \
             JOIN patient_current pc ON pc.patient_id = s.patient_id \
             WHERE t.batch IN ({marks}) AND t.batch <> '' AND NOT v.withdrawn"
        ))?;
        let rows = stmt.query_map(params_from_iter(&same), |r| {
            let patient: String = r.get(0)?;
            let hit = BatchHit {
                patient_id: patient.parse().map_err(|e| bad_column(0, e))?,
                patient_name: r.get(1)?,
                how: BatchUse::Sold,
                text: r.get(2)?,
                when: date_at(r, 3)?.to_string(),
                entry_id: None,
            };
            Ok((hit, r.get(4)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Entries that name the batch now; what was corrected away does not count.
    fn entries_with_batch(&self, batch: &str) -> Result<Vec<(BatchHit, bool)>, StoreError> {
        // Every entry with „Ch.-B.“, because the batch may be typed with other
        // spaces and hyphens there. Elsewhere only as it was typed here.
        let mut query = "\" ch b \"".to_owned();
        let folded = search_key(batch);
        let words: Vec<String> = folded
            .split(' ')
            .filter(|w| w.chars().count() >= MIN_WORD)
            .map(|w| format!("\"{w}\""))
            .collect();
        if !words.is_empty() {
            query = format!("({}) OR {query}", words.join(" AND "));
        }
        let mut stmt = self.conn().prepare_cached(
            "SELECT e.id, e.patient_id, pc.display_name, e.created_at, v.body, pc.hidden \
             FROM entry_fts f JOIN entry e ON e.rowid = f.rowid \
             JOIN patient_current pc ON pc.patient_id = e.patient_id \
             JOIN entry_version v ON v.entry_id = e.id \
              AND v.version = (SELECT max(version) FROM entry_version WHERE entry_id = e.id) \
             WHERE entry_fts MATCH ?1",
        )?;
        let mut rows = stmt.query([query])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let body: String = r.get(4)?;
            let Some((named, line)) = find_batch(&body, batch) else {
                continue;
            };
            let (entry, patient): (String, String) = (r.get(0)?, r.get(1)?);
            let hit = BatchHit {
                patient_id: patient.parse().map_err(|e| bad_column(1, e))?,
                patient_name: r.get(2)?,
                how: match named {
                    Named::AsBatch => BatchUse::Applied,
                    Named::Somewhere => BatchUse::Mentioned,
                },
                text: line.to_owned(),
                when: r.get(3)?,
                entry_id: Some(entry.parse().map_err(|e| bad_column(0, e))?),
            };
            out.push((hit, r.get(5)?));
        }
        Ok(out)
    }
}
