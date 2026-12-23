//! Maximum amounts of the federal Beihilfe for Heilpraktiker services:
//! Anlage 2 to § 6 Abs. 5 Satz 4 BBhV (P4-03, REQ-CAT-2).
//!
//! As part of a regulation the list is free of copyright (§ 5 Abs. 1 UrhG).
//! It is **not** the GebüH: numbers, texts and amounts differ in places, and
//! nothing may present it as such.

use openprax_domain::Cents;
use openprax_domain::billing::FeeItem;

pub const NAME: &str = "Beihilfe Bund – Höchstbeträge (Anlage 2 BBhV)";
/// The last amendment contained in the data.
pub const AS_OF: &str = "14.10.2025";
pub const SOURCE: &str = "https://www.gesetze-im-internet.de/bbhv/anlage_2.html";

const DATA: &str = include_str!("../data/beihilfe.tsv");

/// The whole list, in the order of the regulation. A few numbers occur more
/// than once, with different texts and amounts (11.2, 12.11, 20.6).
#[must_use]
pub fn list() -> Vec<FeeItem> {
    DATA.lines()
        .map(|line| {
            let mut f = line.split('\t').map(str::to_owned);
            let mut next = || f.next().expect("checked by the tests");
            FeeItem {
                number: next(),
                heading: next(),
                text: next(),
                note: next(),
                min: None,
                max: Some(Cents(next().parse().expect("checked by the tests"))),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_regulation() {
        let list = list();
        assert_eq!(list.len(), 125, "amounts in the official XML");
        let max = |number: &str| -> Vec<i64> {
            list.iter()
                .filter(|i| i.number == number)
                .map(|i| i.max.unwrap().0)
                .collect()
        };
        for (number, cents) in [
            ("1", vec![1250]),
            ("2a", vec![8000]),
            ("4", vec![1850]),
            ("5", vec![900]),
            ("9.1", vec![2400]),
            ("10.7", vec![20]),
            ("11.2", vec![1500, 1600]),
            ("12.11", vec![300, 100]),
            ("20.6", vec![800, 600, 600]),
            ("21.1", vec![2300]),
            ("34.2", vec![1700]),
            ("39.13", vec![400]),
            // Psychotherapy by Heilpraktiker is not covered.
            ("19.1", vec![]),
        ] {
            assert_eq!(max(number), cents, "{number}");
        }
        for i in &list {
            assert!(!i.text.is_empty() && !i.heading.is_empty(), "{i:?}");
            assert!(i.max.unwrap() > Cents::ZERO);
        }
    }

    /// Some texts only make sense together with their heading.
    #[test]
    fn titles_stand_on_their_own() {
        let title = |number: &str| {
            let i = list().into_iter().find(|i| i.number == number).unwrap();
            i.title()
        };
        assert_eq!(title("21.1"), "Akupunktur einschließlich Pulsdiagnose");
        assert_eq!(title("9.1"), "Hausbesuch einschließlich Beratung: bei Tag");
        assert_eq!(title("35.1"), "Osteopathische Behandlung: des Unterkiefers");
        for i in list() {
            assert!(i.title().starts_with(char::is_uppercase), "{}", i.title());
        }
    }

    #[test]
    fn never_called_gebueh() {
        assert!(!NAME.to_lowercase().contains("gebüh"));
    }
}
