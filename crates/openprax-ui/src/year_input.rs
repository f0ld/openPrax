//! What is typed on the tab „Jahr“ (P7-19) and what it means. Amounts are
//! computed by the app layer.

use std::collections::BTreeSet;

use openprax_domain::Cents;
use openprax_domain::accounting::YearItemKind;
use openprax_domain::tax_year::{Away, MealDay};
use openprax_domain::year_items::{Basis, CashMonth, Way, YearItemData};

/// The kinds in the order of the list, after „bitte wählen“. Totals of months
/// have a form of their own.
pub fn kinds() -> impl Iterator<Item = YearItemKind> {
    YearItemKind::ALL
        .into_iter()
        .filter(|k| *k != YearItemKind::CashIncome)
}

/// Which fields a kind asks for, as the page names them.
pub fn asks(kind: Option<YearItemKind>) -> &'static str {
    use YearItemKind as K;
    match kind {
        None => "",
        Some(K::HomeOfficeYear) => "months",
        Some(K::HomeOfficeDays) => "days",
        Some(K::Meals) => "meals",
        Some(K::PrivateCar) => "car",
        Some(K::Commuting) => "ways",
        Some(_) => "amount",
    }
}

pub fn hint(kind: Option<YearItemKind>) -> &'static str {
    use YearItemKind as K;
    match kind {
        Some(K::HomeOfficeYear) => {
            "Für die Monate, in denen das Arbeitszimmer zu Hause der Mittelpunkt der ganzen Arbeit war. openPrax rechnet den Betrag aus."
        }
        Some(K::HomeOfficeDays) => {
            "Für Tage, an denen überwiegend zu Hause gearbeitet wurde. openPrax rechnet den Betrag aus."
        }
        Some(K::Meals) => {
            "Pauschale für Verpflegung auf Reisen für die Praxis. openPrax rechnet den Betrag aus."
        }
        Some(K::PrivateCar) => {
            "Fahrten für die Praxis mit dem eigenen, privaten Auto. openPrax rechnet den Betrag aus."
        }
        Some(K::Commuting) => {
            "Die Pauschale für den Weg von der Wohnung zur Praxis. openPrax rechnet den Betrag aus."
        }
        Some(K::CommutingCosts) => {
            "Was in anderen Zeilen schon als Kosten dieser Wege enthalten ist und deshalb wieder abgezogen wird."
        }
        Some(K::CarPrivateUse) => {
            "Der Betrag für private Fahrten mit dem Praxisauto. openPrax berechnet ihn nicht."
        }
        Some(K::OtherPrivateUse) => {
            "Wert dessen, was aus der Praxis privat genutzt oder mitgenommen wurde."
        }
        Some(K::PrivateUseVat) => "Die Umsatzsteuer auf private Nutzung und Entnahmen.",
        Some(K::Withdrawal) => "Geld oder Sachen, die aus der Praxis privat entnommen wurden.",
        Some(K::Deposit) => "Geld oder Sachen, die privat in die Praxis eingebracht wurden.",
        None | Some(K::CashIncome) => "",
    }
}

pub fn note_label(kind: Option<YearItemKind>) -> &'static str {
    use YearItemKind as K;
    match kind {
        Some(K::Meals) => "Wann, wohin und warum? (nötig)",
        Some(k) if !k.is_computed() => "Wie wurde der Betrag ermittelt? (nötig)",
        _ => "Bemerkung (freiwillig)",
    }
}

#[derive(Debug, Clone, Default)]
pub struct ItemInput {
    pub months: Vec<bool>,
    pub days: String,
    pub kilometres: String,
    /// Away (0 a full day, 1 a part), breakfast, lunch, dinner.
    pub meals: Vec<(usize, bool, bool, bool)>,
    /// Days, distance, own car.
    pub ways: Vec<(String, String, bool)>,
    pub amount: String,
    pub note: String,
}

/// Read like an amount, so that „1.000“ is a thousand and „12.5“ is refused
/// instead of becoming 125.
fn number(text: &str, what: &str) -> Result<u32, String> {
    Cents::parse_german(text)
        .filter(|c| c.0 % 100 == 0)
        .and_then(|c| u32::try_from(c.0 / 100).ok())
        .ok_or_else(|| format!("Bitte {what} als ganze Zahl angeben."))
}

fn amount(text: &str) -> Result<Cents, String> {
    // The line of the form says how it counts, never a sign.
    Cents::parse_german(text)
        .filter(|c| *c >= Cents::ZERO)
        .ok_or_else(|| "Bitte einen Betrag ohne Minus angeben, z. B. 1.234,56.".into())
}

pub fn build(kind: YearItemKind, i: &ItemInput) -> Result<YearItemData, String> {
    use YearItemKind as K;
    let basis = match kind {
        K::HomeOfficeYear => Basis::HomeOfficeYear {
            months: (1_i8..)
                .zip(&i.months)
                .filter(|(_, on)| **on)
                .map(|(m, _)| m)
                .collect::<BTreeSet<_>>(),
        },
        K::HomeOfficeDays => Basis::HomeOfficeDays {
            days: number(&i.days, "die Tage")?,
        },
        K::Meals => Basis::Meals {
            days: i
                .meals
                .iter()
                .map(|(away, breakfast, lunch, dinner)| MealDay {
                    away: if *away == 0 {
                        Away::FullDay
                    } else {
                        Away::PartOfDay
                    },
                    breakfast: *breakfast,
                    lunch: *lunch,
                    dinner: *dinner,
                })
                .collect(),
        },
        K::PrivateCar => Basis::PrivateCar {
            kilometres: number(&i.kilometres, "die Kilometer")?,
        },
        K::Commuting => Basis::Commuting {
            ways: i
                .ways
                .iter()
                .map(|(days, distance, own_car)| {
                    Ok(Way {
                        days: number(days, "die Tage")?,
                        distance: number(distance, "die Kilometer")?,
                        own_car: *own_car,
                    })
                })
                .collect::<Result<_, String>>()?,
        },
        K::CashIncome => return Err("Monatssummen stehen weiter unten.".into()),
        _ => Basis::ByHand {
            kind,
            amount: amount(&i.amount)?,
        },
    };
    Ok(YearItemData {
        basis,
        note: i.note.clone(),
    })
}

/// The total of a month, without any text. An empty field is nothing.
pub fn cash(month: i8, parts: [&str; 3]) -> Result<YearItemData, String> {
    let of = |text: &str| {
        if text.trim().is_empty() {
            Ok(Cents::ZERO)
        } else {
            amount(text)
        }
    };
    Ok(YearItemData {
        basis: Basis::Cash(CashMonth {
            month,
            healing: of(parts[0])?,
            standard: of(parts[1])?,
            reduced: of(parts[2])?,
        }),
        note: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_is_refused_and_not_dropped() {
        let typed = ItemInput {
            amount: "-10".into(),
            ..ItemInput::default()
        };
        assert!(build(YearItemKind::Withdrawal, &typed).is_err());
        assert!(cash(3, ["10", "-1", ""]).is_err());
        let Basis::Cash(c) = cash(3, ["10", "", " "]).unwrap().basis else {
            panic!("not cash");
        };
        assert_eq!((c.healing, c.standard), (Cents(1_000), Cents::ZERO));
    }

    #[test]
    fn no_point_or_comma_makes_a_number_larger() {
        for (text, expected) in [
            ("12", Some(12)),
            (" 1.000 ", Some(1_000)),
            ("12,0", Some(12)),
            ("0", Some(0)),
            ("12.5", None),
            ("12,5", None),
            ("1.00.0", None),
            ("-3", None),
            ("", None),
            ("9999999999", None),
        ] {
            assert_eq!(number(text, "die Kilometer").ok(), expected, "{text}");
        }
    }

    #[test]
    fn months_and_ways_are_read_as_ticked() {
        let mut months = vec![false; 12];
        (months[0], months[11]) = (true, true);
        let typed = ItemInput {
            months,
            ways: vec![("200".into(), "1.000".into(), true)],
            ..ItemInput::default()
        };
        let got = build(YearItemKind::HomeOfficeYear, &typed).unwrap().basis;
        assert_eq!(
            got,
            Basis::HomeOfficeYear {
                months: [1, 12].into()
            }
        );
        let got = build(YearItemKind::Commuting, &typed).unwrap().basis;
        assert_eq!(
            got,
            Basis::Commuting {
                ways: vec![Way {
                    days: 200,
                    distance: 1_000,
                    own_car: true
                }]
            }
        );
    }
}
