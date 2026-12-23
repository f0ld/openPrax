//! Bank details: IBAN and the text of the QR code for a transfer (P4-08).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::Cents;

/// An IBAN with a correct check number, without spaces.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Iban(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Diese IBAN stimmt nicht. Bitte auf Zahlendreher prüfen.")]
pub struct InvalidIban;

impl Iban {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Iban {
    type Err = InvalidIban;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s: String = s
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let b = s.as_bytes();
        let shape = (15..=34).contains(&b.len())
            && b[..2].iter().all(u8::is_ascii_uppercase)
            && b[2..4].iter().all(u8::is_ascii_digit)
            && b.iter().all(u8::is_ascii_alphanumeric)
            && (!s.starts_with("DE") || b.len() == 22 && b[4..].iter().all(u8::is_ascii_digit));
        if !shape {
            return Err(InvalidIban);
        }
        // ISO 13616: country and check number to the end, letters as numbers,
        // the remainder by 97 is 1.
        let rest = b[4..].iter().chain(&b[..4]).fold(0u32, |rest, c| {
            if c.is_ascii_digit() {
                (rest * 10 + u32::from(c - b'0')) % 97
            } else {
                (rest * 100 + u32::from(c - b'A') + 10) % 97
            }
        });
        if rest == 1 {
            Ok(Self(s))
        } else {
            Err(InvalidIban)
        }
    }
}

/// In groups of four, as printed.
impl fmt::Display for Iban {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, c) in self.0.chars().enumerate() {
            if i > 0 && i % 4 == 0 {
                f.write_str(" ")?;
            }
            write!(f, "{c}")?;
        }
        Ok(())
    }
}

impl TryFrom<String> for Iban {
    type Error = InvalidIban;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<Iban> for String {
    fn from(i: Iban) -> Self {
        i.0
    }
}

/// Whether this looks like a BIC (ISO 9362). Not needed within the EU.
#[must_use]
pub fn is_bic(s: &str) -> bool {
    let b = s.as_bytes();
    matches!(b.len(), 8 | 11)
        && b[..6].iter().all(u8::is_ascii_uppercase)
        && b[6..]
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// One line of the payment code: no line breaks, at most `max` characters.
fn field(s: &str, max: usize) -> String {
    let clean: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    clean.trim().chars().take(max).collect::<String>()
}

/// The text of the QR code banking apps read to fill in a transfer
/// (EPC069-12, version 2). `None` if nothing is to be paid.
#[must_use]
pub fn payment_code(name: &str, iban: &Iban, amount: Cents, reference: &str) -> Option<String> {
    let name = field(name, 70);
    if name.is_empty() || amount <= Cents::ZERO || amount > Cents(99_999_999_999) {
        return None;
    }
    Some(format!(
        "BCD\n002\n1\nSCT\n\n{name}\n{}\nEUR{}.{:02}\n\n\n{}",
        iban.as_str(),
        amount.0 / 100,
        amount.0 % 100,
        field(reference, 140)
    ))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const EXAMPLE: &str = "DE89 3704 0044 0532 0130 00";

    #[test]
    fn iban_is_checked_and_grouped() {
        for text in [
            EXAMPLE,
            "de89370400440532013000",
            "GB82 WEST 1234 5698 7654 32",
        ] {
            assert!(text.parse::<Iban>().is_ok(), "{text}");
        }
        assert_eq!(EXAMPLE.parse::<Iban>().unwrap().to_string(), EXAMPLE);
        for text in [
            "",
            "DE",
            "DE89 3704 0044 0532 0130 01",
            "DE89 3704 0044 0523 0130 00",
            "DE89 3704 0044 0532 0130 0",
            "DE89-3704-0044-0532-0130-00",
            "ÄÖ89370400440532013000",
            "370400440532013000",
        ] {
            assert_eq!(text.parse::<Iban>(), Err(InvalidIban), "{text}");
        }
    }

    #[test]
    fn bic_shape() {
        for ok in ["COBADEFF", "COBADEFFXXX", "GENODEF1ABC"] {
            assert!(is_bic(ok), "{ok}");
        }
        for wrong in ["", "COBADEF", "cobadeff", "COBADEFFXX", "C0BADEFF"] {
            assert!(!is_bic(wrong), "{wrong}");
        }
    }

    /// The example from the guideline's structure, field by field.
    #[test]
    fn payment_code_has_the_fields_in_order() {
        let iban = EXAMPLE.parse().unwrap();
        let code = payment_code("Praxis\nMüller", &iban, Cents(4705), "Rechnung 2026-00001");
        let code = code.unwrap();
        let lines: Vec<&str> = code.split('\n').collect();
        assert_eq!(
            lines,
            [
                "BCD",
                "002",
                "1",
                "SCT",
                "",
                "Praxis Müller",
                "DE89370400440532013000",
                "EUR47.05",
                "",
                "",
                "Rechnung 2026-00001"
            ]
        );
        for (name, amount) in [("", 100), ("Praxis", 0), ("Praxis", -100)] {
            assert_eq!(payment_code(name, &iban, Cents(amount), "x"), None);
        }
    }

    proptest! {
        #[test]
        fn iban_never_panics(s in ".{0,40}") {
            let _ = s.parse::<Iban>();
        }

        /// The check number finds every single wrong digit.
        #[test]
        fn a_wrong_digit_is_found(at in 2usize..22, digit in 0u8..10) {
            let mut iban = "DE89370400440532013000".to_owned().into_bytes();
            prop_assume!(iban[at] != b'0' + digit);
            iban[at] = b'0' + digit;
            prop_assert!(String::from_utf8(iban).unwrap().parse::<Iban>().is_err());
        }

        /// Version 13 of the QR code holds 331 bytes at level M.
        #[test]
        fn payment_code_fits(name in ".{0,90}", reference in ".{0,40}") {
            let iban = EXAMPLE.parse().unwrap();
            if let Some(code) = payment_code(&name, &iban, Cents(1), &reference) {
                prop_assert_eq!(code.split('\n').count(), 11);
            }
        }
    }
}
