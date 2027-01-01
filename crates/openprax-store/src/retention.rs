//! Behandlungsende and retention deadlines (P2-18, spec 6.3, REQ-DOC-3).
//!
//! `retain_until` runs from the later of the Behandlungsende and the last
//! change to the record (a note or attachment added after the end extends
//! it), using the `retention_rule` valid on that day. It is recomputed on
//! every such change, so it can never fall behind the record. What was taken
//! over from another program (P3-21) counts from its date there, not from the
//! day of the import; without such a date, from the import.
//!
//! A single record may be kept longer with a reason (P3-30, legal review
//! L-03). `retain_until` is then the later of both dates: an extension never
//! shortens what the law requires.
//!
//! Invoices, payments and reminders have a period of their own (REQ-GOBD-3).
//! A record is kept until that of the last one has ended too. Appointments are
//! not part of the record and move nothing (`appointments.rs`).

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use openprax_domain::retention::{
    PeriodStart, RecordClass, RetentionRule, RetentionState, applicable_rule, default_rules,
};
use openprax_domain::{PatientId, UserId};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::audit::{self, Op};
use crate::patients::parse_birth_date;
use crate::{Store, StoreError, now};

/// The longest extension, counted from the day it is decided. Claims for
/// injury end at the latest 30 years after the act (§ 199 Abs. 2 BGB), so
/// there is no reason to keep a record longer than that.
pub const MAX_EXTENSION_YEARS: i16 = 30;

/// Why and until when one record is kept longer than the law requires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionExtension {
    pub until: Date,
    pub reason: String,
    pub author: String,
    pub created_at: String,
}

/// A record's retention row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionInfo {
    pub treatment_end: Option<Date>,
    /// The deadline that counts, including the extension.
    pub retain_until: Option<Date>,
    /// The extension in force, also while the treatment is still ongoing.
    pub extension: Option<RetentionExtension>,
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

    /// Whether the extension, not the law, sets the deadline.
    #[must_use]
    pub fn is_extended(&self) -> bool {
        self.retain_until.is_some() && self.extension.as_ref().map(|e| e.until) == self.retain_until
    }
}

/// One line of the retention review list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewItem {
    pub patient_id: PatientId,
    pub patient_no: u32,
    pub display_name: String,
    pub birth_date: Option<Date>,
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
    pub birth_date: Option<Date>,
    pub reason: String,
}

/// Today's date in the practice's time zone.
#[must_use]
pub fn today() -> Date {
    Timestamp::now().to_zoned(TimeZone::system()).date()
}

pub(crate) fn local_date(ts: &str) -> Option<Date> {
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

/// The extension in force: the newest decision, unless it took one back.
fn extension(conn: &Connection, id: PatientId) -> Result<Option<RetentionExtension>, StoreError> {
    let row: Option<(String, String, String, String)> = conn
        .prepare_cached(
            "SELECT e.until, e.reason, u.display_name, e.created_at \
             FROM retention_extension e JOIN user u ON u.id = e.author_id \
             WHERE e.patient_id = ?1 ORDER BY e.rowid DESC LIMIT 1",
        )?
        .query_row([id.to_string()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?;
    let Some((until, reason, author, created_at)) = row else {
        return Ok(None);
    };
    Ok(
        parse_date(Some(until).filter(|u| !u.is_empty()))?.map(|until| RetentionExtension {
            until,
            reason,
            author,
            created_at,
        }),
    )
}

/// Until when the invoices, payments, reminders and decisions about them must be
/// kept.
fn billing_until(
    conn: &Connection,
    rules: &[RetentionRule],
    id: PatientId,
) -> Result<Option<Date>, StoreError> {
    let (last, decided): (Option<String>, Option<String>) = conn.query_row(
        "SELECT (SELECT max(day) FROM ( \
           SELECT issued_on AS day FROM invoice WHERE patient_id = ?1 \
           UNION ALL SELECT p.day FROM payment p JOIN invoice i ON i.id = p.invoice_id \
           WHERE i.patient_id = ?1 \
           UNION ALL SELECT d.issued_on FROM dunning d JOIN invoice i ON i.id = d.invoice_id \
           WHERE i.patient_id = ?1)), \
         (SELECT max(c.created_at) FROM invoice_closing c \
           JOIN invoice i ON i.id = c.invoice_id WHERE i.patient_id = ?1)",
        [id.to_string()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    // Saved times are UTC, the day is the one in the practice.
    let decided = decided.as_deref().and_then(local_date);
    let Some(last) = parse_date(last)?.max(decided) else {
        return Ok(None);
    };
    let rule = applicable_rule(rules, RecordClass::BookingRecord, last)
        .ok_or_else(|| StoreError::Invalid("Keine Aufbewahrungsregel für Rechnungen".into()))?;
    Ok(Some(rule.retain_until(last)))
}

/// Adds the rules of this program version that the database does not have yet:
/// at setup all of them, after an update the new ones.
pub(crate) fn add_missing_rules(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let known = rules(tx)?;
    for rule in default_rules() {
        if known
            .iter()
            .any(|k| k.class == rule.class && k.valid_from == rule.valid_from)
        {
            continue;
        }
        let id = uuid::Uuid::now_v7().to_string();
        let start = match rule.start {
            PeriodStart::FromDate => "from_date",
            PeriodStart::FromEndOfYear => "from_end_of_year",
        };
        tx.execute(
            "INSERT INTO retention_rule (id, class, years, start, valid_from, legal_basis, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, rule.class.as_str(), rule.years, start, rule.valid_from.to_string(), rule.legal_basis, now()],
        )?;
        audit::record_row(tx, None, "retention_rule", &id, Op::Insert)?;
    }
    Ok(())
}

/// Everything that follows from the content of a record, after a change of it:
/// `retain_until` for a closed one, and the last contact in the list.
pub(crate) fn refresh(
    tx: &Transaction<'_>,
    actor: Option<UserId>,
    id: PatientId,
) -> Result<(), StoreError> {
    crate::patients::refresh_last_contact(tx, id)?;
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
                   WHERE a.patient_id = ?1 \
                   UNION ALL SELECT v.valid_from FROM performed_service s \
                   JOIN performed_service_version v ON v.performed_id = s.id \
                   WHERE s.patient_id = ?1)",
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
            let mut required = rule.retain_until(trigger);
            if let Some(billing) = billing_until(tx, &rules, id)? {
                required = required.max(billing);
            }
            let until = extension(tx, id)?.map_or(required, |e| e.until.max(required));
            Some(until.to_string())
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
                extension: extension(self.conn(), id)?,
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

    /// Keeps one record until `until`, longer than the law requires, or takes
    /// the extension back (`None`). Both need a reason (legal review L-03).
    pub fn extend_retention(
        &mut self,
        actor: UserId,
        id: PatientId,
        until: Option<Date>,
        reason: &str,
    ) -> Result<RetentionInfo, StoreError> {
        let reason = reason.trim();
        let invalid = |m: &str| Err(StoreError::Invalid(m.into()));
        if reason.is_empty() {
            return invalid("Bitte einen Grund angeben.");
        }
        let info = self
            .retention(id)?
            .filter(|i| i.deleted_at.is_none())
            .ok_or_else(|| StoreError::Invalid("Patient nicht gefunden".into()))?;
        let today = today();
        match until {
            None if info.extension.is_none() => {
                return invalid("Die Aufbewahrung ist nicht verlängert.");
            }
            Some(d) if d <= today => {
                return invalid("Das neue Fristende muss in der Zukunft liegen.");
            }
            Some(d)
                if d > today
                    .checked_add(jiff::Span::new().years(MAX_EXTENSION_YEARS))
                    .expect("date in range") =>
            {
                return invalid(
                    "Länger als 30 Jahre ab heute ist nicht möglich: Ansprüche wegen \
                     Gesundheitsschäden verjähren spätestens dann (§ 199 Abs. 2 BGB).",
                );
            }
            _ => {}
        }
        self.write(Some(actor), |tx| {
            let row = uuid::Uuid::now_v7().to_string();
            tx.execute(
                "INSERT INTO retention_extension (id, patient_id, until, reason, created_at, author_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    row,
                    id.to_string(),
                    until.map(|d| d.to_string()).unwrap_or_default(),
                    reason,
                    crate::now(),
                    actor.to_string()
                ],
            )?;
            audit::record_row(tx, Some(actor), "retention_extension", &row, Op::Insert)?;
            refresh(tx, Some(actor), id)?;
            let now: Option<String> = tx.query_row(
                "SELECT retain_until FROM retention WHERE patient_id = ?1",
                [id.to_string()],
                |r| r.get(0),
            )?;
            // Not an extension at all: the law already requires as long.
            if let (Some(new), Some(now)) = (until, parse_date(now)?)
                && new < now
            {
                return Err(StoreError::Invalid(format!(
                    "Die Akte ist ohnehin bis {} aufzubewahren.",
                    now.strftime("%d.%m.%Y")
                )));
            }
            Ok(())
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
                birth_date: parse_birth_date(&birth)?,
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
                birth_date: parse_birth_date(&birth)?,
                reason,
            })
        })
        .collect()
    }
}
