//! What the statistics count (P7-24, REQ-STAT-1 and -2): billing, services
//! and the kind of insurance. Nothing here reads diagnoses, entries, files or
//! who did something.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::civil::Date;
use openprax_domain::Cents;
use openprax_domain::patient::InsuranceKind;
use openprax_domain::statistics::Group;
use rusqlite::params;

use crate::services::{bad_column, date_at};
use crate::{Store, StoreError};

/// An invoice that was not cancelled, and its payments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaidInvoice {
    /// The number of the patient, only to count them.
    pub patient: i64,
    pub issued_on: Date,
    pub gross: Cents,
    pub payments: Vec<(Date, Cents)>,
}

/// Patients treated in a month, by their number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Treated {
    /// Never treated before, as far as openPrax knows.
    pub new: HashSet<i64>,
    pub returning: HashSet<i64>,
}

fn whole_year(year: i16) -> [String; 2] {
    [format!("{year:04}-01-01"), format!("{year:04}-12-31")]
}

impl Store {
    /// Services by title on the invoices of a year, less those cancelled.
    pub fn billed_services(&self, year: i16) -> Result<Vec<Group>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT l.title, p.patient_no, \
             sum(CASE i.kind WHEN 'invoice' THEN l.quantity ELSE -l.quantity END), sum(l.amount) \
             FROM invoice i JOIN invoice_line l ON l.invoice_id = i.id \
             JOIN patient p ON p.id = i.patient_id \
             WHERE i.year = ?1 GROUP BY l.title, p.patient_no",
        )?;
        let mut groups: BTreeMap<String, Group> = BTreeMap::new();
        let mut rows = stmt.query([year])?;
        while let Some(r) = rows.next()? {
            let (title, patient): (String, i64) = (r.get(0)?, r.get(1)?);
            let (count, amount): (i64, i64) = (r.get(2)?, r.get(3)?);
            // Cancelled, and nothing left of it.
            if (count, amount) == (0, 0) {
                continue;
            }
            let g = groups.entry(title.clone()).or_default();
            g.label = title;
            g.count += count;
            g.amount = g.amount + Cents(amount);
            g.patients.insert(patient);
        }
        Ok(groups.into_values().collect())
    }

    /// Payments of a year by the kind of insurance that the patient has today.
    /// Every kind is there, in the usual order.
    pub fn income_by_insurance(&self, year: i16) -> Result<Vec<Group>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT v.insurance_kind, p.patient_no, \
             sum(CASE WHEN m.reverses_id IS NULL THEN 1 ELSE -1 END), sum(m.amount) \
             FROM payment m JOIN invoice i ON i.id = m.invoice_id \
             JOIN patient p ON p.id = i.patient_id \
             JOIN patient_version v ON v.patient_id = p.id AND v.version = \
                (SELECT max(version) FROM patient_version WHERE patient_id = p.id) \
             WHERE m.day BETWEEN ?1 AND ?2 GROUP BY p.id",
        )?;
        let mut groups = InsuranceKind::ALL.map(|kind| Group {
            label: kind.label().to_owned(),
            ..Group::default()
        });
        let mut rows = stmt.query(whole_year(year))?;
        while let Some(r) = rows.next()? {
            let code: String = r.get(0)?;
            let (count, amount): (i64, i64) = (r.get(2)?, r.get(3)?);
            let n = InsuranceKind::ALL
                .iter()
                .position(|k| k.code() == code)
                .ok_or_else(|| bad_column(0, std::io::Error::other(code)))?;
            if (count, amount) == (0, 0) {
                continue;
            }
            groups[n].count += count;
            groups[n].amount = groups[n].amount + Cents(amount);
            groups[n].patients.insert(r.get(1)?);
        }
        Ok(groups.into())
    }

    /// The invoices with a payment in a year.
    pub fn paid_invoices(&self, year: i16) -> Result<Vec<PaidInvoice>, StoreError> {
        let [from, to] = whole_year(year);
        let mut stmt = self.conn().prepare_cached(
            "SELECT i.id, i.issued_on, i.gross, p.day, p.amount, t.patient_no \
             FROM invoice i JOIN payment p ON p.invoice_id = i.id \
             JOIN patient t ON t.id = i.patient_id \
             WHERE i.id IN (SELECT invoice_id FROM payment WHERE day BETWEEN ?1 AND ?2) \
             AND NOT EXISTS (SELECT 1 FROM invoice c WHERE c.cancels_id = i.id)",
        )?;
        let mut found: HashMap<String, PaidInvoice> = HashMap::new();
        let mut rows = stmt.query(params![from, to])?;
        while let Some(r) = rows.next()? {
            let (issued_on, gross) = (date_at(r, 1)?, Cents(r.get(2)?));
            let patient = r.get(5)?;
            found
                .entry(r.get(0)?)
                .or_insert_with(|| PaidInvoice {
                    patient,
                    issued_on,
                    gross,
                    payments: Vec::new(),
                })
                .payments
                .push((date_at(r, 3)?, Cents(r.get(4)?)));
        }
        Ok(found.into_values().collect())
    }

    /// Who was treated in each month of a year. New is who had the first
    /// service ever in that month.
    pub fn treated_patients(&self, year: i16) -> Result<[Treated; 12], StoreError> {
        // A row that counts: the newest version, not taken back, no product.
        const COUNTS: &str = "v.withdrawn = 0 AND v.version = \
             (SELECT max(version) FROM performed_service_version WHERE performed_id = s.id) \
             AND NOT EXISTS (SELECT 1 FROM performed_product x WHERE x.performed_id = s.id)";
        // First the few months of a year, then one look back for each of them:
        // most patients have an earlier service, and the first one found is
        // enough.
        let mut stmt = self.conn().prepare_cached(&format!(
            "WITH seen AS MATERIALIZED (SELECT DISTINCT s.patient_id, substr(v.day, 1, 7) AS month \
                FROM performed_service_version v JOIN performed_service s ON s.id = v.performed_id \
                WHERE v.day BETWEEN ?1 AND ?2 AND {COUNTS}) \
             SELECT CAST(substr(m.month, 6) AS INTEGER), p.patient_no, NOT EXISTS \
                (SELECT 1 FROM performed_service s \
                 JOIN performed_service_version v ON v.performed_id = s.id \
                 WHERE s.patient_id = m.patient_id AND v.day < m.month AND {COUNTS}) \
             FROM seen m JOIN patient p ON p.id = m.patient_id"
        ))?;
        let mut months: [Treated; 12] = Default::default();
        let mut rows = stmt.query(whole_year(year))?;
        while let Some(r) = rows.next()? {
            let month = &mut months[usize::from(r.get::<_, u8>(0)?) - 1];
            let list = if r.get(2)? {
                &mut month.new
            } else {
                &mut month.returning
            };
            list.insert(r.get(1)?);
        }
        Ok(months)
    }

    /// Years with invoices, payments or services, the newest first.
    pub fn years_of_statistics(&self) -> Result<Vec<i16>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT year FROM invoice UNION SELECT CAST(substr(day, 1, 4) AS INTEGER) FROM payment \
             UNION SELECT CAST(substr(v.day, 1, 4) AS INTEGER) FROM performed_service_version v \
             UNION SELECT tax_year FROM booking ORDER BY 1 DESC",
        )?;
        Ok(stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?)
    }
}
