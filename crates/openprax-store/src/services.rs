//! The practice's price list and the services given to patients (P4-04 to
//! P4-06, spec 8.1).
//!
//! Both are versioned like entries: a change writes a new version. What was
//! done for a patient carries its own copy of number, text and fee, so a new
//! price never reaches back. While a service is on an invoice that has not
//! been cancelled, it cannot be changed.

use jiff::civil::Date;
use openprax_domain::billing::{
    FeeItem, InvoiceNumber, MAX_FEE, MAX_QUANTITY, VatKind, number_key,
};
use openprax_domain::{Cents, PatientId, UserId};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use sha2::{Digest, Sha256};

use crate::audit::{self, Op};
use crate::retention::{refresh, today};
use crate::{Store, StoreError, now};

const MAX_NUMBER_LEN: usize = 12;
pub(crate) const MAX_TITLE_LEN: usize = 500;

/// One item of the price list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceData {
    /// Number in the fee list the practice bills by; may be empty.
    pub number: String,
    pub title: String,
    /// Gross, for one unit.
    pub fee: Cents,
    pub vat: VatKind,
    /// Offered when services are recorded.
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub id: String,
    pub data: ServiceData,
}

/// What was done for a patient on one day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerformedData {
    pub day: Date,
    /// The item of the price list it was taken from, if any.
    pub service_id: Option<String>,
    pub number: String,
    pub title: String,
    /// Charged like the service with this number („analog“).
    pub by_analogy: bool,
    pub quantity: u32,
    pub fee: Cents,
    pub vat: VatKind,
}

impl PerformedData {
    /// Fee times quantity.
    #[must_use]
    pub fn amount(&self) -> Cents {
        self.fee
            .checked_mul(self.quantity)
            .expect("limited by MAX_FEE and MAX_QUANTITY")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerformedService {
    pub id: String,
    pub patient_id: PatientId,
    pub data: PerformedData,
    /// Recorded by mistake and taken back.
    pub withdrawn: bool,
    /// The invoice it is on, unless that was cancelled.
    pub invoice: Option<InvoiceNumber>,
    /// The batch of a sold product, or empty; `None` if this is no sale.
    pub sold_batch: Option<String>,
}

pub(crate) fn invalid(message: impl Into<String>) -> StoreError {
    StoreError::Invalid(message.into())
}

/// Turns a parse error of a stored value into a database error.
pub(crate) fn bad_column(
    column: usize,
    e: impl std::error::Error + Send + Sync + 'static,
) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
}

pub(crate) fn date_at(r: &Row<'_>, column: usize) -> rusqlite::Result<Date> {
    r.get::<_, String>(column)?
        .parse()
        .map_err(|e| bad_column(column, e))
}

pub(crate) fn vat_at(r: &Row<'_>, column: usize) -> rusqlite::Result<VatKind> {
    let code: String = r.get(column)?;
    VatKind::from_code(&code)
        .ok_or_else(|| bad_column(column, std::io::Error::other(format!("VAT kind {code}"))))
}

fn check_text(number: &str, title: &str, fee: Cents, vat: VatKind) -> Result<(), StoreError> {
    if title.is_empty() {
        return Err(invalid("Bitte die Leistung benennen."));
    }
    if title.chars().count() > MAX_TITLE_LEN {
        return Err(invalid(format!(
            "Der Text der Leistung ist zu lang (höchstens {MAX_TITLE_LEN} Zeichen)."
        )));
    }
    if number.chars().count() > MAX_NUMBER_LEN {
        return Err(invalid(format!(
            "Die Nummer ist zu lang (höchstens {MAX_NUMBER_LEN} Zeichen)."
        )));
    }
    if fee < Cents::ZERO || fee > MAX_FEE {
        return Err(invalid(format!(
            "Der Betrag muss zwischen 0 € und {MAX_FEE} liegen."
        )));
    }
    if !VatKind::FOR_SERVICES.contains(&vat) {
        return Err(invalid("Bitte die Steuerart der Leistung wählen."));
    }
    Ok(())
}

impl ServiceData {
    fn checked(&self) -> Result<Self, StoreError> {
        let data = Self {
            number: self.number.trim().to_owned(),
            title: self.title.trim().to_owned(),
            ..self.clone()
        };
        check_text(&data.number, &data.title, data.fee, data.vat)?;
        Ok(data)
    }
}

impl PerformedData {
    /// Trimmed and within the limits.
    pub fn checked(&self) -> Result<Self, StoreError> {
        let data = Self {
            number: self.number.trim().to_owned(),
            title: self.title.trim().to_owned(),
            ..self.clone()
        };
        check_text(&data.number, &data.title, data.fee, data.vat)?;
        if data.quantity == 0 || data.quantity > MAX_QUANTITY {
            return Err(invalid(format!(
                "Die Anzahl muss zwischen 1 und {MAX_QUANTITY} liegen."
            )));
        }
        if data.day > today() {
            return Err(invalid("Das Datum der Leistung liegt in der Zukunft."));
        }
        if data.by_analogy && data.number.is_empty() {
            return Err(invalid(
                "Für eine analoge Berechnung bitte die Nummer der vergleichbaren Leistung angeben.",
            ));
        }
        Ok(data)
    }
}

const SERVICE_COLUMNS: &str = "v.service_id, v.number, v.title, v.fee, v.vat, v.active";

fn service_from_row(r: &Row<'_>) -> rusqlite::Result<Service> {
    Ok(Service {
        id: r.get(0)?,
        data: ServiceData {
            number: r.get(1)?,
            title: r.get(2)?,
            fee: Cents(r.get(3)?),
            vat: vat_at(r, 4)?,
            active: r.get(5)?,
        },
    })
}

const PERFORMED: &str = "SELECT p.id, p.patient_id, v.day, v.service_id, v.number, v.title, \
     v.by_analogy, v.quantity, v.fee, v.vat, v.withdrawn, \
     (SELECT b.year FROM billed_service b WHERE b.performed_id = p.id), \
     (SELECT b.no FROM billed_service b WHERE b.performed_id = p.id), \
     (SELECT batch FROM performed_product WHERE performed_id = p.id) \
     FROM performed_service p JOIN performed_service_version v ON v.performed_id = p.id \
     AND v.version = (SELECT max(version) FROM performed_service_version WHERE performed_id = p.id)";

fn performed_from_row(r: &Row<'_>) -> rusqlite::Result<PerformedService> {
    let patient: String = r.get(1)?;
    let invoice = match (r.get::<_, Option<i16>>(11)?, r.get::<_, Option<u32>>(12)?) {
        (Some(year), Some(no)) => Some(InvoiceNumber { year, no }),
        _ => None,
    };
    Ok(PerformedService {
        id: r.get(0)?,
        patient_id: patient.parse().map_err(|e| bad_column(1, e))?,
        data: PerformedData {
            day: date_at(r, 2)?,
            service_id: r.get(3)?,
            number: r.get(4)?,
            title: r.get(5)?,
            by_analogy: r.get(6)?,
            quantity: r.get(7)?,
            fee: Cents(r.get(8)?),
            vat: vat_at(r, 9)?,
        },
        withdrawn: r.get(10)?,
        invoice,
        sold_batch: r.get(13)?,
    })
}

pub(crate) fn performed(
    conn: &Connection,
    id: &str,
) -> Result<Option<PerformedService>, StoreError> {
    Ok(conn
        .prepare_cached(&format!("{PERFORMED} WHERE p.id = ?1"))?
        .query_row([id], performed_from_row)
        .optional()?)
}

/// Day, quantity and price of a sale can be corrected. What was sold cannot:
/// product and batch are recorded once, and a sale is never a treatment
/// (REQ-RX-15).
fn same_sale(old: &PerformedData, new: &PerformedData) -> bool {
    let what = |d: &PerformedData| {
        (
            d.title.clone(),
            d.number.clone(),
            d.service_id.clone(),
            d.by_analogy,
            d.vat,
        )
    };
    what(old) == what(new)
}

/// Records a service that was performed; `d` is checked already.
pub(crate) fn insert_performed(
    tx: &Transaction<'_>,
    actor: UserId,
    patient: PatientId,
    d: &PerformedData,
) -> Result<String, StoreError> {
    let id = uuid::Uuid::now_v7().to_string();
    tx.execute(
        "INSERT INTO performed_service (id, patient_id, created_at, author_id) \
         VALUES (?1, ?2, ?3, ?4)",
        params![id, patient.to_string(), now(), actor.to_string()],
    )?;
    audit::record_row(tx, Some(actor), "performed_service", &id, Op::Insert)?;
    write_performed(tx, actor, &id, 1, d, false)?;
    Ok(id)
}

fn write_performed(
    tx: &Transaction<'_>,
    actor: UserId,
    id: &str,
    version: i64,
    d: &PerformedData,
    withdrawn: bool,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO performed_service_version (performed_id, version, day, service_id, number, \
         title, by_analogy, quantity, fee, vat, withdrawn, valid_from, author_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            id,
            version,
            d.day.to_string(),
            d.service_id,
            d.number,
            d.title,
            d.by_analogy,
            d.quantity,
            d.fee.0,
            d.vat.code(),
            withdrawn,
            now(),
            actor.to_string()
        ],
    )?;
    audit::record_row(
        tx,
        Some(actor),
        "performed_service_version",
        &format!("{id}:{version}"),
        Op::Insert,
    )?;
    Ok(())
}

impl Store {
    // --- Price list --------------------------------------------------------

    /// The price list in the order of its numbers; services without a number
    /// come last.
    pub fn services(&self, with_inactive: bool) -> Result<Vec<Service>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT {SERVICE_COLUMNS} FROM service_version v \
             WHERE v.version = (SELECT max(version) FROM service_version WHERE service_id = v.service_id) \
             AND (?1 OR v.active)"
        ))?;
        let mut list = stmt
            .query_map([with_inactive], service_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        list.sort_by_cached_key(|s| (number_key(&s.data.number), s.data.title.clone()));
        Ok(list)
    }

    pub fn service(&self, id: &str) -> Result<Option<Service>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                &format!(
                    "SELECT {SERVICE_COLUMNS} FROM service_version v WHERE v.service_id = ?1 \
                     ORDER BY v.version DESC LIMIT 1"
                ),
                [id],
                service_from_row,
            )
            .optional()?)
    }

    /// Adds a service (`id` is `None`) or saves a new version of it. Services
    /// are never deleted, only taken out of the list (`active`).
    pub fn save_service(
        &mut self,
        actor: UserId,
        id: Option<&str>,
        data: &ServiceData,
    ) -> Result<Service, StoreError> {
        let data = data.checked()?;
        let old = match id {
            Some(id) => Some(
                self.service(id)?
                    .ok_or_else(|| invalid("Leistung nicht gefunden"))?,
            ),
            None => None,
        };
        if let Some(old) = &old
            && old.data == data
        {
            return Ok(old.clone());
        }
        let duplicate = self.services(false)?.into_iter().any(|s| {
            Some(s.id.as_str()) != id && s.data.number == data.number && s.data.title == data.title
        });
        if data.active && duplicate {
            return Err(invalid(
                "Diese Leistung steht mit gleicher Nummer und gleichem Text schon in der Liste.",
            ));
        }
        let id = old.map_or_else(|| uuid::Uuid::now_v7().to_string(), |s| s.id);
        self.write(Some(actor), |tx| {
            let version: i64 = tx.query_row(
                "SELECT coalesce(max(version), 0) + 1 FROM service_version WHERE service_id = ?1",
                [&id],
                |r| r.get(0),
            )?;
            if version == 1 {
                tx.execute(
                    "INSERT INTO service (id, created_at) VALUES (?1, ?2)",
                    params![id, now()],
                )?;
                audit::record_row(tx, Some(actor), "service", &id, Op::Insert)?;
            }
            tx.execute(
                "INSERT INTO service_version (service_id, version, number, title, fee, vat, \
                 active, valid_from, author_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    id,
                    version,
                    data.number,
                    data.title,
                    data.fee.0,
                    data.vat.code(),
                    data.active,
                    now(),
                    actor.to_string()
                ],
            )?;
            audit::record_row(
                tx,
                Some(actor),
                "service_version",
                &format!("{id}:{version}"),
                Op::Insert,
            )?;
            Ok(())
        })?;
        Ok(self.service(&id)?.expect("just saved"))
    }

    // --- Imported fee list -------------------------------------------------

    /// Replaces the imported fee list (REQ-CAT-2).
    pub fn import_fee_list(&mut self, actor: UserId, items: &[FeeItem]) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            tx.execute("DELETE FROM fee_item", [])?;
            let mut hash = Sha256::new();
            let mut stmt = tx.prepare(
                "INSERT INTO fee_item (position, number, heading, text, note, min_fee, max_fee) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (i, item) in items.iter().enumerate() {
                stmt.execute(params![
                    i64::try_from(i).expect("short list"),
                    item.number,
                    item.heading,
                    item.text,
                    item.note,
                    item.min.map(|c| c.0),
                    item.max.map(|c| c.0)
                ])?;
                hash.update(format!("{item:?}\n"));
            }
            audit::record_system(tx, Some(actor), "fee_list_import", "", &hash.finalize())?;
            Ok(())
        })
    }

    pub fn fee_list(&self) -> Result<Vec<FeeItem>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT number, heading, text, note, min_fee, max_fee FROM fee_item ORDER BY position",
        )?;
        Ok(stmt
            .query_map([], |r| {
                Ok(FeeItem {
                    number: r.get(0)?,
                    heading: r.get(1)?,
                    text: r.get(2)?,
                    note: r.get(3)?,
                    min: r.get::<_, Option<i64>>(4)?.map(Cents),
                    max: r.get::<_, Option<i64>>(5)?.map(Cents),
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    // --- Performed services ------------------------------------------------

    /// Everything recorded for a patient, newest day first. Withdrawn
    /// services are included; callers decide whether to show them.
    pub fn performed_services(
        &self,
        patient: PatientId,
    ) -> Result<Vec<PerformedService>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "{PERFORMED} WHERE p.patient_id = ?1 ORDER BY v.day DESC, p.rowid"
        ))?;
        Ok(stmt
            .query_map([patient.to_string()], performed_from_row)?
            .collect::<Result<_, _>>()?)
    }

    pub fn performed_service(&self, id: &str) -> Result<Option<PerformedService>, StoreError> {
        performed(self.conn(), id)
    }

    /// Records services for a patient, all or none.
    pub fn record_services(
        &mut self,
        actor: UserId,
        patient: PatientId,
        services: &[PerformedData],
    ) -> Result<Vec<String>, StoreError> {
        if self.patient(patient)?.is_none() {
            return Err(invalid("Patient nicht gefunden"));
        }
        let services = services
            .iter()
            .map(PerformedData::checked)
            .collect::<Result<Vec<_>, _>>()?;
        self.write(Some(actor), |tx| {
            let ids = services
                .iter()
                .map(|d| insert_performed(tx, actor, patient, d))
                .collect::<Result<_, _>>()?;
            // They document the treatment like an entry (§ 630f Abs. 3 BGB).
            refresh(tx, Some(actor), patient)?;
            Ok(ids)
        })
    }

    /// Changes a recorded service, or takes it back (`withdrawn`). Refused
    /// while it is on an invoice.
    pub fn change_performed_service(
        &mut self,
        actor: UserId,
        id: &str,
        data: &PerformedData,
        withdrawn: bool,
    ) -> Result<(), StoreError> {
        let data = data.checked()?;
        self.write(Some(actor), |tx| {
            let old = performed(tx, id)?.ok_or_else(|| invalid("Leistung nicht gefunden"))?;
            if let Some(n) = old.invoice {
                return Err(invalid(format!(
                    "Die Leistung steht auf der Rechnung {n}. Bitte zuerst die Rechnung stornieren."
                )));
            }
            if old.data == data && old.withdrawn == withdrawn {
                return Ok(());
            }
            if old.sold_batch.is_some() && !same_sale(&old.data, &data) {
                return Err(invalid(
                    "Ein Verkauf bleibt ein Verkauf. Bitte löschen und neu erfassen.",
                ));
            }
            let version: i64 = tx.query_row(
                "SELECT max(version) + 1 FROM performed_service_version WHERE performed_id = ?1",
                [id],
                |r| r.get(0),
            )?;
            write_performed(tx, actor, id, version, &data, withdrawn)?;
            refresh(tx, Some(actor), old.patient_id)
        })
    }
}
