//! Retention rules and states (spec 6.3, REQ-DOC-3, REQ-GOBD-3).
//!
//! Retention periods are data, not code: a [`RetentionRule`] is loaded from
//! the versioned `retention_rule` table so a law change is a data update.

use jiff::Span;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

/// What kind of record a retention rule covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordClass {
    /// Behandlungsakte, § 630f Abs. 3 BGB.
    TreatmentRecord,
    /// Invoices and receipts (Buchungsbelege), § 147 AO.
    BookingRecord,
    /// Books and annual statements, § 147 AO.
    Books,
    /// Business letters, § 147 AO.
    BusinessLetter,
}

impl RecordClass {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            RecordClass::TreatmentRecord => "treatment_record",
            RecordClass::BookingRecord => "booking_record",
            RecordClass::Books => "books",
            RecordClass::BusinessLetter => "business_letter",
        }
    }
}

/// How the retention period is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeriodStart {
    /// Runs from the triggering date itself (e.g. Behandlungsende).
    FromDate,
    /// Runs from the end of the calendar year of the triggering date (§ 147 Abs. 4 AO).
    FromEndOfYear,
}

/// A retention period valid for triggering dates on or after `valid_from`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionRule {
    pub class: RecordClass,
    pub years: i16,
    pub start: PeriodStart,
    pub valid_from: Date,
    pub legal_basis: String,
}

impl RetentionRule {
    /// Returns the last day the record must be kept.
    #[must_use]
    pub fn retain_until(&self, trigger: Date) -> Date {
        let base = match self.start {
            PeriodStart::FromDate => trigger,
            PeriodStart::FromEndOfYear => trigger.last_of_year(),
        };
        base.checked_add(Span::new().years(self.years))
            .expect("retention date in range")
    }
}

/// The default rules shipped with schema v1. Periods as of 2026 (spec 3.1, 3.4).
#[must_use]
pub fn default_rules() -> Vec<RetentionRule> {
    let rule = |class, years, start, valid_from, legal_basis: &str| RetentionRule {
        class,
        years,
        start,
        valid_from,
        legal_basis: legal_basis.to_owned(),
    };
    vec![
        rule(
            RecordClass::TreatmentRecord,
            10,
            PeriodStart::FromDate,
            jiff::civil::date(1900, 1, 1),
            "§ 630f Abs. 3 BGB",
        ),
        rule(
            RecordClass::BookingRecord,
            10,
            PeriodStart::FromEndOfYear,
            jiff::civil::date(1900, 1, 1),
            "§ 147 Abs. 3 AO a.F.",
        ),
        rule(
            RecordClass::BookingRecord,
            8,
            PeriodStart::FromEndOfYear,
            // Also for older documents whose period had not ended on
            // 31 Dec 2024 (Art. 97 § 19a Abs. 2 EGAO).
            jiff::civil::date(2015, 1, 1),
            "§ 147 Abs. 3 AO i.d.F. BEG IV",
        ),
        rule(
            RecordClass::Books,
            10,
            PeriodStart::FromEndOfYear,
            jiff::civil::date(1900, 1, 1),
            "§ 147 Abs. 3 AO",
        ),
        rule(
            RecordClass::BusinessLetter,
            6,
            PeriodStart::FromEndOfYear,
            jiff::civil::date(1900, 1, 1),
            "§ 147 Abs. 3 AO",
        ),
    ]
}

/// Picks the rule that applies to `class` for a record triggered on `trigger`:
/// the rule with the latest `valid_from` on or before `trigger`.
#[must_use]
pub fn applicable_rule(
    rules: &[RetentionRule],
    class: RecordClass,
    trigger: Date,
) -> Option<&RetentionRule> {
    rules
        .iter()
        .filter(|r| r.class == class && r.valid_from <= trigger)
        .max_by_key(|r| r.valid_from)
}

/// Lifecycle of a patient's record (spec 6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RetentionState {
    Aktiv,
    Abgeschlossen,
    Gesperrt,
    Loeschbar,
    Geloescht,
}

impl RetentionState {
    /// Derives the time-dependent state. `blocked` is the *Sperrung* flag;
    /// `deleted` means the content has been purged.
    #[must_use]
    pub fn derive(
        treatment_end: Option<Date>,
        retain_until: Option<Date>,
        blocked: bool,
        deleted: bool,
        today: Date,
    ) -> Self {
        if deleted {
            return Self::Geloescht;
        }
        match (treatment_end, retain_until) {
            (Some(_), Some(until)) if today > until => Self::Loeschbar,
            _ if blocked => Self::Gesperrt,
            (Some(_), _) => Self::Abgeschlossen,
            (None, _) => Self::Aktiv,
        }
    }

    /// Whether the record may be purged now (REQ-DOC-3: never before retention ends).
    #[must_use]
    pub fn may_delete(self) -> bool {
        self == Self::Loeschbar
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn treatment_record_kept_ten_years_from_end() {
        let rules = default_rules();
        let rule =
            applicable_rule(&rules, RecordClass::TreatmentRecord, date(2026, 3, 15)).unwrap();
        assert_eq!(rule.retain_until(date(2026, 3, 15)), date(2036, 3, 15));
    }

    /// 8 years, also for older documents whose 10 years had not ended on
    /// 31 Dec 2024 (§ 147 Abs. 3 AO, Art. 97 § 19a Abs. 2 EGAO).
    #[test]
    fn req_gobd_3_booking_records_kept_eight_years_after_year_end() {
        let rules = default_rules();
        let until = |day| {
            applicable_rule(&rules, RecordClass::BookingRecord, day)
                .unwrap()
                .retain_until(day)
        };
        assert_eq!(until(date(2024, 6, 1)), date(2032, 12, 31));
        assert_eq!(until(date(2025, 6, 1)), date(2033, 12, 31));
        // The 10 years for documents from 2014 ended on 31 Dec 2024.
        assert_eq!(until(date(2014, 12, 31)), date(2024, 12, 31));
        assert_eq!(until(date(2015, 1, 1)), date(2023, 12, 31));
    }

    #[test]
    fn req_doc_3_no_deletion_before_retention_ends() {
        let end = date(2020, 1, 10);
        let until = date(2030, 1, 10);
        let state = |today| RetentionState::derive(Some(end), Some(until), true, false, today);
        assert_eq!(state(date(2030, 1, 10)), RetentionState::Gesperrt);
        assert!(!state(date(2030, 1, 10)).may_delete());
        assert!(state(date(2030, 1, 11)).may_delete());
    }

    proptest! {
        #[test]
        fn active_records_are_never_deletable(
            y in 1950i16..2100, m in 1i8..=12, d in 1i8..=28, blocked: bool,
        ) {
            let s = RetentionState::derive(None, None, blocked, false, date(y, m, d));
            prop_assert!(!s.may_delete());
        }

        #[test]
        fn retain_until_is_after_trigger(y in 1950i16..2100, m in 1i8..=12, d in 1i8..=28) {
            for rule in default_rules() {
                prop_assert!(rule.retain_until(date(y, m, d)) > date(y, m, d));
            }
        }
    }
}
