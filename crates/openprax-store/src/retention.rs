//! Behandlungsende and retention deadlines (P2-18, spec 6.3, REQ-DOC-3).
//!
//! `retain_until` runs from the later of the Behandlungsende and the last
//! change to the record (a note or attachment added after the end extends
//! it), using the `retention_rule` valid on that day. It is recomputed on
//! every such change, so it can never fall behind the record. What was taken
//! over from another program (P3-21) counts from its date there, not from the
//! day of the import; without such a date, from the import.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use openprax_domain::retention::{
    PeriodStart, RecordClass, RetentionRule, RetentionState, applicable_rule,
};
use openprax_domain::{PatientId, UserId};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::audit::{self, Op};
use crate::{Store, StoreError};

/// A record's retention row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionInfo {
    pub treatment_end: Option<Date>,
    pub retain_until: Option<Date>,
    pub blocked: bool,
    pub blocked_reason: String,
    pub deleted_at: Option<String>,
}

impl RetentionInfo {
    #[must_use]
    pub fn state(&self, today: Date) -> RetentionState {
        RetentionState::derive(
            self.treatment_end,
            self.retain_until,
            self.blocked,
            self.deleted_at.is_some(),
            today,
        )
    }
}

/// One line of the retention review list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewItem {
    pub patient_id: PatientId,
    pub patient_no: u32,
    pub display_name: String,
    pub birth_date: Date,
    pub treatment_end: Date,
    pub retain_until: Date,
    pub blocked: bool,
}

/// A blocked record, for the Inhaber's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedItem {
    pub patient_id: PatientId,
    pub patient_no: u32,
    pub display_name: String,
    pub birth_date: Date,
    pub reason: String,
}

/// Today's date in the practice's time zone.
#[must_use]
pub fn today() -> Date {
    Timestamp::now().to_zoned(TimeZone::system()).date()
}

fn local_date(ts: &str) -> Option<Date> {
    ts.parse::<Timestamp>()
        .ok()
        .map(|t| t.to_zoned(TimeZone::system()).date())
}

fn parse_date(s: Option<String>) -> Result<Option<Date>, StoreError> {
    s.map(|s| {
        s.parse::<Date>()
            .map_err(|e| StoreError::Invalid(format!("Ungültiges Datum in der Datenbank: {e}")))
    })
    .transpose()
}

pub(crate) fn rules(conn: &Connection) -> Result<Vec<RetentionRule>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT class, years, start, valid_from, legal_basis FROM retention_rule",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i16>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (class, years, start, valid_from, legal_basis) = row?;
        let class = [
            RecordClass::TreatmentRecord,
            RecordClass::BookingRecord,
            RecordClass::Books,
            RecordClass::BusinessLetter,
        ]
        .into_iter()
        .find(|c| c.as_str() == class);
        let Some(class) = class else { continue }; // a class from a newer version
        out.push(RetentionRule {
            class,
            years,
            start: if start == "from_end_of_year" {
                PeriodStart::FromEndOfYear
            } else {
                PeriodStart::FromDate
            },
            valid_from: valid_from
                .parse()
                .map_err(|e| StoreError::Invalid(format!("Aufbewahrungsregel: {e}")))?,
            legal_basis,
        });
    }
    Ok(out)
}

/// Recomputes `retain_until` for a closed record after a change. Does
/// nothing while the treatment is ongoing.
pub(crate) fn refresh(
    tx: &Transaction<'_>,
    actor: Option<UserId>,
    id: PatientId,
) -> Result<(), StoreError> {
    let row: Option<(Option<String>, Option<String>)> = tx
        .query_row(
            "SELECT treatment_end, retain_until FROM retention WHERE patient_id = ?1 AND deleted_at IS NULL",
            [id.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((end, old_until)) = row else {
        return Ok(());
    };
    let until = match parse_date(end)? {
        None => None,
        Some(end) => {
            let last_change: Option<String> = tx.query_row(
                "SELECT max(at) FROM ( \
                   SELECT iif(v.version = 1 AND o.documented_at <> '', o.documented_at, v.valid_from) AS at \
                   FROM entry e JOIN entry_version v ON v.entry_id = e.id \
                   LEFT JOIN import_origin o ON o.target_id = e.id AND o.target = 'entry' \
                   WHERE e.patient_id = ?1 \
                   UNION ALL SELECT iif(o.documented_at <> '', o.documented_at, a.imported_at) \
                   FROM attachment a \
                   LEFT JOIN import_origin o ON o.target_id = a.id AND o.target = 'attachment' \
                   WHERE a.patient_id = ?1)",
                [id.to_string()],
                |r| r.get(0),
            )?;
            let trigger = last_change
                .as_deref()
                .and_then(local_date)
                .map_or(end, |d| d.max(end));
            let rules = rules(tx)?;
            let rule = applicable_rule(&rules, RecordClass::TreatmentRecord, trigger).ok_or_else(
                || StoreError::Invalid("Keine Aufbewahrungsregel für Behandlungsakten".into()),
            )?;
            Some(rule.retain_until(trigger).to_string())
        }
    };
    if until != old_until {
        tx.execute(
            "UPDATE retention SET retain_until = ?1 WHERE patient_id = ?2",
            params![until, id.to_string()],
        )?;
        audit::record_row(tx, actor, "retention", &id.to_string(), Op::Update)?;
    }
    Ok(())
}

impl Store {
    /// The retention rules currently stored.
    pub fn retention_rules(&self) -> Result<Vec<RetentionRule>, StoreError> {
        rules(self.conn())
    }

    /// A record's retention row.
    pub fn retention(&self, id: PatientId) -> Result<Option<RetentionInfo>, StoreError> {
        let row = self
            .conn()
            .query_row(
                "SELECT treatment_end, retain_until, blocked, blocked_reason, deleted_at \
                 FROM retention WHERE patient_id = ?1",
                [id.to_string()],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, bool>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .optional()?;
        row.map(|(end, until, blocked, blocked_reason, deleted_at)| {
            Ok(RetentionInfo {
                treatment_end: parse_date(end)?,
                retain_until: parse_date(until)?,
                blocked,
                blocked_reason,
                deleted_at,
            })
        })
        .transpose()
    }

    /// Sets the Behandlungsende (`Some`) or reopens the treatment (`None`).
    /// The end may not lie in the future.
    pub fn set_treatment_end(
        &mut self,
        actor: UserId,
        id: PatientId,
        end: Option<Date>,
    ) -> Result<RetentionInfo, StoreError> {
        if end.is_some_and(|d| d > today()) {
            return Err(StoreError::Invalid(
                "Das Behandlungsende kann nicht in der Zukunft liegen.".into(),
            ));
        }
        self.write(Some(actor), |tx| {
            let n = tx.execute(
                "UPDATE retention SET treatment_end = ?1 WHERE patient_id = ?2 AND deleted_at IS NULL",
                params![end.map(|d| d.to_string()), id.to_string()],
            )?;
            if n == 0 {
                return Err(StoreError::Invalid("Patient nicht gefunden".into()));
            }
            audit::record_row(tx, Some(actor), "retention", &id.to_string(), Op::Update)?;
            refresh(tx, Some(actor), id)
        })?;
        Ok(self.retention(id)?.expect("exists"))
    }

    /// Records whose retention ended before `today` and that are not yet
    /// deleted (state *Löschbar*), oldest deadline first.
    pub fn retention_review(&self, today: Date) -> Result<Vec<ReviewItem>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT r.patient_id, c.patient_no, c.display_name, c.birth_date, r.treatment_end, \
                    r.retain_until, r.blocked \
             FROM retention r JOIN patient_current c ON c.patient_id = r.patient_id \
             WHERE r.deleted_at IS NULL AND r.treatment_end IS NOT NULL AND r.retain_until < ?1 \
             ORDER BY r.retain_until, c.patient_no",
        )?;
        let rows = stmt.query_map([today.to_string()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, u32>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, bool>(6)?,
            ))
        })?;
        let bad = |e: &dyn std::fmt::Display| StoreError::Invalid(format!("Aufbewahrung: {e}"));
        rows.map(|row| {
            let (id, patient_no, display_name, birth, end, until, blocked) = row?;
            Ok(ReviewItem {
                patient_id: id.parse().map_err(|e| bad(&e))?,
                patient_no,
                display_name,
                birth_date: birth.parse().map_err(|e| bad(&e))?,
                treatment_end: end.parse().map_err(|e| bad(&e))?,
                retain_until: until.parse().map_err(|e| bad(&e))?,
                blocked,
            })
        })
        .collect()
    }

    /// Blocked records that are not deleted, by patient number.
    pub fn blocked_records(&self) -> Result<Vec<BlockedItem>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT r.patient_id, c.patient_no, c.display_name, c.birth_date, r.blocked_reason \
             FROM retention r JOIN patient_current c ON c.patient_id = r.patient_id \
             WHERE r.blocked = 1 AND r.deleted_at IS NULL ORDER BY c.patient_no",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, u32>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        let bad = |e: &dyn std::fmt::Display| StoreError::Invalid(format!("Sperrung: {e}"));
        rows.map(|row| {
            let (id, patient_no, display_name, birth, reason) = row?;
            Ok(BlockedItem {
                patient_id: id.parse().map_err(|e| bad(&e))?,
                patient_no,
                display_name,
                birth_date: birth.parse().map_err(|e| bad(&e))?,
                reason,
            })
        })
        .collect()
    }
}
