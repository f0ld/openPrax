//! Money as integer cents. Never use floating point for currency (spec 5.2).

use std::fmt;
use std::ops::{Add, Sub};

use serde::{Deserialize, Serialize};

/// An amount of euros in cents.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Cents(pub i64);

impl Cents {
    pub const ZERO: Self = Self(0);

    #[must_use]
    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    #[must_use]
    pub fn checked_mul(self, factor: u32) -> Option<Self> {
        self.0.checked_mul(i64::from(factor)).map(Self)
    }

    /// Reads an amount as typed in Germany: `12`, `12,5`, `1.234,50 €`, and
    /// `12.50` from a number pad. A point followed by three digits separates
    /// thousands. Anything ambiguous or with fractions of a cent is refused
    /// instead of guessed.
    #[must_use]
    pub fn parse_german(input: &str) -> Option<Self> {
        let s = input.trim();
        let s = s.strip_suffix('€').unwrap_or(s).trim_end();
        let (negative, s) = match s.strip_prefix(['-', '−']) {
            Some(rest) => (true, rest.trim_start()),
            None => (false, s),
        };
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let (euros, cents) = match (s.split_once(','), s.split_once('.')) {
            (Some((euros, cents)), _) => (euros, cents),
            (None, Some((euros, cents))) if digits(euros) && (1..=2).contains(&cents.len()) => {
                (euros, cents)
            }
            (None, _) => (s, "0"),
        };
        if !digits(cents) || cents.len() > 2 {
            return None;
        }
        let mut groups = euros.split('.');
        let first = groups.next()?;
        let grouped = euros.contains('.');
        if !digits(first) || (grouped && first.len() > 3) {
            return None;
        }
        let mut number = first.to_owned();
        for g in groups {
            if g.len() != 3 || !digits(g) {
                return None;
            }
            number.push_str(g);
        }
        let mut value: i64 = cents.parse().ok()?;
        if cents.len() == 1 {
            value *= 10;
        }
        let value = number
            .parse::<i64>()
            .ok()?
            .checked_mul(100)?
            .checked_add(value)?;
        Some(Self(if negative { -value } else { value }))
    }

    /// Without the currency sign, for input fields: `1234,50`.
    #[must_use]
    pub fn plain(self) -> String {
        let sign = if self.0 < 0 { "-" } else { "" };
        let abs = self.0.unsigned_abs();
        format!("{sign}{},{:02}", abs / 100, abs % 100)
    }
}

impl Add for Cents {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        self.checked_add(rhs).expect("money overflow")
    }
}

impl Sub for Cents {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self(self.0.checked_sub(rhs.0).expect("money overflow"))
    }
}

/// Formats in German notation, e.g. `1.234,50 €`.
impl fmt::Display for Cents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let abs = self.0.unsigned_abs();
        let euros = (abs / 100).to_string();
        let mut grouped = String::with_capacity(euros.len() + euros.len() / 3);
        for (i, ch) in euros.chars().enumerate() {
            if i > 0 && (euros.len() - i).is_multiple_of(3) {
                grouped.push('.');
            }
            grouped.push(ch);
        }
        write!(f, "{sign}{grouped},{:02} €", abs % 100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_german() {
        assert_eq!(Cents(0).to_string(), "0,00 €");
        assert_eq!(Cents(5).to_string(), "0,05 €");
        assert_eq!(Cents(123_450).to_string(), "1.234,50 €");
        assert_eq!(Cents(-100_000_000).to_string(), "-1.000.000,00 €");
    }

    #[test]
    fn reads_german() {
        for (text, cents) in [
            ("12", 1200),
            ("12,5", 1250),
            ("12,50", 1250),
            (" 12,50 € ", 1250),
            ("12.50", 1250),
            ("12.5", 1250),
            ("0,05", 5),
            ("1.234", 123_400),
            ("1.234,50 €", 123_450),
            ("1234,50", 123_450),
            ("1.000.000", 100_000_000),
            ("-3,20", -320),
        ] {
            assert_eq!(Cents::parse_german(text), Some(Cents(cents)), "{text}");
        }
        for text in [
            "",
            "€",
            ",",
            ",50",
            "12,",
            "12,345",
            "12.3456",
            "1.23.456",
            "1234.567",
            "1,234.50",
            "12 50",
            "zwölf",
            "1e3",
            "+5",
            "--5",
            "99999999999999999999",
            "٣",
        ] {
            assert_eq!(Cents::parse_german(text), None, "{text}");
        }
    }

    #[test]
    fn what_is_shown_can_be_read_again() {
        for cents in [0, 1, 99, 100, 123_456, 100_000_000, -5, -123_456] {
            let c = Cents(cents);
            assert_eq!(Cents::parse_german(&c.plain()), Some(c));
            assert_eq!(Cents::parse_german(&c.to_string()), Some(c));
        }
    }
}
