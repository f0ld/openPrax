//! Parsing of the patient search field (P2-04, spec 7.1 screen 4).
//!
//! Accepted input, combinable with spaces:
//! - names or name prefixes: `müll an` (umlaut-tolerant),
//! - a full birth date `12.03.1980`, a day and month `12.03.`, or a year `1980`,
//! - a patient number `#42` or a bare number with up to 6 digits (four digits
//!   between 1890 and 2100 are read as a birth year; write `#1980` for the number),
//! - a phone number (7 or more digits, separators allowed when written as one token).

use jiff::civil::Date;

use crate::patient::search_key;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PatientQuery {
    /// Folded name prefixes; every one must match the surname or a given name.
    pub names: Vec<String>,
    pub birth_date: Option<Date>,
    pub birth_year: Option<i16>,
    pub birth_day_month: Option<(i8, i8)>,
    pub patient_no: Option<u32>,
    /// Digits that must occur in the patient's phone number.
    pub phone: Option<String>,
}

impl PatientQuery {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Parses free text. Never fails: unrecognised tokens are treated as names.
    #[must_use]
    pub fn parse(input: &str) -> Self {
        let mut q = Self::default();
        for token in input.split_whitespace() {
            if let Some(no) = token.strip_prefix('#').and_then(|n| n.parse().ok()) {
                q.patient_no = Some(no);
            } else if let Some(d) = parse_full_date(token) {
                q.birth_date = Some(d);
            } else if let Some(dm) = parse_day_month(token) {
                q.birth_day_month = Some(dm);
            } else if token.len() == 4
                && token.bytes().all(|b| b.is_ascii_digit())
                && let Ok(y @ 1890..=2100) = token.parse::<i16>()
            {
                q.birth_year = Some(y);
            } else if is_phone_like(token) {
                let digits: String = token.chars().filter(char::is_ascii_digit).collect();
                if digits.len() <= 6 && token.bytes().all(|b| b.is_ascii_digit()) {
                    q.patient_no = digits.parse().ok();
                } else {
                    q.phone = Some(crate::patient::phone_digits(token));
                }
            } else {
                q.names.extend(
                    search_key(token)
                        .split(' ')
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                );
            }
        }
        q
    }

    /// Checks a candidate. `surname_key` and `given_key` are folded with
    /// [`search_key`]; `phone_digits` with [`crate::patient::phone_digits`].
    #[must_use]
    pub fn matches(
        &self,
        patient_no: u32,
        surname_key: &str,
        given_key: &str,
        birth_date: Option<Date>,
        phone_digits: &str,
    ) -> bool {
        let words = || surname_key.split(' ').chain(given_key.split(' '));
        self.names
            .iter()
            .all(|n| words().any(|w| w.starts_with(n.as_str())))
            && self.birth_date.is_none_or(|d| birth_date == Some(d))
            && self
                .birth_year
                .is_none_or(|y| birth_date.is_some_and(|b| b.year() == y))
            && self
                .birth_day_month
                .is_none_or(|(d, m)| birth_date.is_some_and(|b| b.day() == d && b.month() == m))
            && self.patient_no.is_none_or(|n| n == patient_no)
            && self
                .phone
                .as_ref()
                .is_none_or(|p| phone_digits.contains(p.as_str()))
    }
}

/// Parses a German date `TT.MM.JJJJ` (also `T.M.JJJJ`).
#[must_use]
pub fn parse_german_date(t: &str) -> Option<Date> {
    parse_full_date(t.trim())
}

fn parse_full_date(t: &str) -> Option<Date> {
    let mut parts = t.split('.');
    let (d, m, y) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 {
        return None;
    }
    Date::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?).ok()
}

fn parse_day_month(t: &str) -> Option<(i8, i8)> {
    let t = t.strip_suffix('.')?;
    let (d, m) = t.split_once('.')?;
    let (d, m): (i8, i8) = (d.parse().ok()?, m.parse().ok()?);
    // Validate against a leap year so 29.02. is accepted.
    Date::new(2000, m, d).ok().map(|_| (d, m))
}

fn is_phone_like(t: &str) -> bool {
    let digits = t.chars().filter(char::is_ascii_digit).count();
    digits > 0 && t.chars().all(|c| c.is_ascii_digit() || "+-/()".contains(c))
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn parses_examples_from_spec() {
        assert_eq!(
            PatientQuery::parse("12.03.1980").birth_date,
            Some(date(1980, 3, 12))
        );
        assert_eq!(PatientQuery::parse("1980").birth_year, Some(1980));
        assert_eq!(PatientQuery::parse("12.03.").birth_day_month, Some((12, 3)));
        assert_eq!(PatientQuery::parse("#42").patient_no, Some(42));
        // Four digits in 1890..=2100 are a year; `#1980` forces the patient number.
        assert_eq!(PatientQuery::parse("4711").patient_no, Some(4711));
        assert_eq!(PatientQuery::parse("1980").patient_no, None);
        assert_eq!(PatientQuery::parse("#1980").patient_no, Some(1980));
        assert_eq!(PatientQuery::parse("123").patient_no, Some(123));
        assert_eq!(
            PatientQuery::parse("0761-123456").phone.as_deref(),
            Some("0761123456")
        );
        assert_eq!(
            PatientQuery::parse("Müller anna").names,
            vec!["muller", "anna"]
        );
    }

    #[test]
    fn combined_query_matches() {
        let q = PatientQuery::parse("müll an 1980");
        assert!(q.matches(1, "muller", "anna maria", Some(date(1980, 3, 12)), ""));
        assert!(q.matches(1, "muller", "maria anna", Some(date(1980, 3, 12)), ""));
        assert!(!q.matches(1, "muller", "maria", Some(date(1980, 3, 12)), ""));
        assert!(!q.matches(1, "muller", "anna", Some(date(1981, 3, 12)), ""));
        assert!(PatientQuery::parse("").matches(1, "x", "y", Some(date(1980, 1, 1)), ""));
        // Someone without a birth date is found by name, not by any date.
        assert!(PatientQuery::parse("müller").matches(1, "muller", "anna", None, ""));
        for by_date in ["müller 12.03.1980", "müller 1980", "12.03."] {
            assert!(!PatientQuery::parse(by_date).matches(1, "muller", "anna", None, ""));
        }
    }

    #[test]
    fn invalid_dates_are_names() {
        let q = PatientQuery::parse("31.02.1980");
        assert_eq!(q.birth_date, None);
        assert!(
            q.names.is_empty()
                || q.names
                    .iter()
                    .all(|n| n.chars().all(|c| c.is_ascii_digit()))
        );
    }

    proptest! {
        #[test]
        fn parse_never_panics(s in ".{0,40}") {
            let _ = PatientQuery::parse(&s);
        }
    }
}
