//! Amounts of a year without a payment of their own (P7-18): flat rates and
//! private use, each with what it was computed from.

use std::collections::BTreeSet;

use jiff::civil::date;
use serde::{Deserialize, Serialize};

use crate::Cents;
use crate::accounting::YearItemKind;
use crate::billing::{MAX_AMOUNT, VatKind, contained_tax};
use crate::tax_year::{COMMUTING_UP_TO, FlatRates, MealDay, flat_rates};

const MAX_NOTE: usize = 2_000;

/// A way to work that was used for a part of the year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Way {
    pub days: u32,
    /// Shortest way in full kilometres, one direction.
    pub distance: u32,
    pub own_car: bool,
}

/// What was received in a month, by kind of VAT, as the cash book on paper says
/// (P7-26). Tax is contained.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CashMonth {
    /// 1 to 12
    pub month: i8,
    pub healing: Cents,
    pub standard: Cents,
    pub reduced: Cents,
}

impl CashMonth {
    /// Kind, amount and the tax in it, without empty ones. A small business
    /// charges none.
    #[must_use]
    pub fn parts(&self, year: i16, small_business: bool) -> Vec<(VatKind, Cents, Cents)> {
        [
            (VatKind::Healing, self.healing),
            (VatKind::Standard, self.standard),
            (VatKind::Reduced, self.reduced),
        ]
        .into_iter()
        .filter(|(_, gross)| *gross != Cents::ZERO)
        .map(|(kind, gross)| {
            let kind = kind.for_practice(small_business);
            let percent = kind.percent(date(year, self.month, 1));
            (kind, gross, contained_tax(gross, percent))
        })
        .collect()
    }

    fn total(&self) -> Result<Cents, YearItemError> {
        if !(1..=12).contains(&self.month) {
            return Err(YearItemError::TooMuch);
        }
        let mut sum = Cents::ZERO;
        for part in [self.healing, self.standard, self.reduced] {
            if part < Cents::ZERO {
                return Err(YearItemError::Amount);
            }
            sum = sum.checked_add(part).ok_or(YearItemError::TooMuch)?;
        }
        if sum == Cents::ZERO {
            return Err(YearItemError::Amount);
        }
        Ok(sum)
    }
}

/// What an amount is computed from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// The months (1 to 12) in which the home office was the centre of all
    /// work.
    HomeOfficeYear {
        months: BTreeSet<i8>,
    },
    /// Days on which most of the work was done at home, in the other months.
    HomeOfficeDays {
        days: u32,
    },
    Meals {
        days: Vec<MealDay>,
    },
    PrivateCar {
        kilometres: u32,
    },
    Commuting {
        ways: Vec<Way>,
    },
    Cash(CashMonth),
    /// What openPrax does not compute.
    ByHand {
        kind: YearItemKind,
        amount: Cents,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearItemData {
    pub basis: Basis,
    /// The trip, or how an amount was determined.
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum YearItemError {
    #[error(
        "Für {0} kennt openPrax die Pauschalen nicht. Sie ändern sich mit dem Gesetz. Bitte openPrax aktualisieren."
    )]
    NoRates(i16),
    #[error("Bitte einen Betrag über 0 € angeben.")]
    Amount,
    #[error("Bitte angeben, für welche Tage, Monate oder Kilometer die Pauschale gilt.")]
    Nothing,
    #[error("Diese Zahl ist für ein Jahr zu hoch.")]
    TooMuch,
    #[error("Bitte kurz angeben, wie der Betrag ermittelt wurde.")]
    Note,
    #[error("Bitte angeben, für welche Reise die Verpflegung gilt: wann, wohin und warum.")]
    Trip,
    #[error(
        "Zu einer Monatssumme gehört kein Text. Einzelheiten stehen in Ihrem Kassenbuch auf Papier."
    )]
    NoText,
    #[error("Die Bemerkung ist zu lang.")]
    TooLong,
    /// Asked for by a caller, never by the interface.
    #[error("Dieser Betrag wird berechnet und nicht von Hand eingetragen.")]
    Computed,
}

/// Days of a year without the months counted in full.
fn days_outside(year: i16, months: &BTreeSet<i8>) -> u32 {
    (1..=12)
        .filter(|m| !months.contains(m))
        .map(|m| u32::try_from(date(year, m, 1).days_in_month()).expect("at most 31"))
        .sum()
}

impl Basis {
    #[must_use]
    pub fn kind(&self) -> YearItemKind {
        match self {
            Self::HomeOfficeYear { .. } => YearItemKind::HomeOfficeYear,
            Self::HomeOfficeDays { .. } => YearItemKind::HomeOfficeDays,
            Self::Meals { .. } => YearItemKind::Meals,
            Self::PrivateCar { .. } => YearItemKind::PrivateCar,
            Self::Commuting { .. } => YearItemKind::Commuting,
            Self::Cash(_) => YearItemKind::CashIncome,
            Self::ByHand { kind, .. } => *kind,
        }
    }

    fn flat(&self, year: i16, rates: FlatRates) -> Result<Cents, YearItemError> {
        use YearItemError as E;
        let sum = match self {
            Self::HomeOfficeYear { months } => {
                if months.iter().any(|m| !(1..=12).contains(m)) {
                    return Err(E::TooMuch);
                }
                rates.home_office_months(u32::try_from(months.len()).map_err(|_| E::TooMuch)?)
            }
            Self::HomeOfficeDays { days } => {
                if *days > days_outside(year, &BTreeSet::new()) {
                    return Err(E::TooMuch);
                }
                rates.home_office_days(*days)
            }
            Self::Meals { days } => (days.len() <= 366).then(|| rates.meals(days)),
            Self::PrivateCar { kilometres } => rates.private_car(*kilometres),
            Self::Commuting { ways } => {
                let days = ways
                    .iter()
                    .try_fold(0_u32, |sum, w| sum.checked_add(w.days));
                if days.is_none_or(|d| d > days_outside(year, &BTreeSet::new())) {
                    return Err(E::TooMuch);
                }
                // The limit is one of the year, not of each way.
                let of = |own_car: bool| {
                    ways.iter()
                        .filter(|w| w.own_car == own_car)
                        .try_fold(Cents::ZERO, |sum, w| {
                            sum.checked_add(rates.commuting(w.days, w.distance, own_car)?)
                        })
                };
                match (of(true), of(false)) {
                    (Some(own), Some(other)) => own.checked_add(other.min(COMMUTING_UP_TO)),
                    _ => None,
                }
            }
            Self::Cash(_) | Self::ByHand { .. } => None,
        };
        sum.ok_or(E::TooMuch)
    }
}

impl YearItemData {
    /// The amount for a year. It is always positive; the line of the form
    /// says how it counts.
    ///
    /// # Errors
    ///
    /// Says what is missing, or that there is no figure for that year.
    pub fn amount(&self, year: i16) -> Result<Cents, YearItemError> {
        use YearItemError as E;
        if self.note.chars().count() > MAX_NOTE {
            return Err(E::TooLong);
        }
        let noted = !self.note.trim().is_empty();
        let sum = if let Basis::ByHand { kind, amount } = &self.basis {
            if kind.is_computed() {
                return Err(E::Computed);
            }
            if *amount <= Cents::ZERO {
                return Err(E::Amount);
            }
            if !noted {
                return Err(E::Note);
            }
            *amount
        } else if let Basis::Cash(cash) = &self.basis {
            // Otherwise a single payment could be described here.
            if noted {
                return Err(E::NoText);
            }
            cash.total()?
        } else {
            let rates = flat_rates(year).ok_or(E::NoRates(year))?;
            let sum = self.basis.flat(year, rates)?;
            if sum == Cents::ZERO {
                return Err(E::Nothing);
            }
            // § 4 Abs. 5 Satz 1 Nr. 5 EStG: the trip has to be known.
            if matches!(self.basis, Basis::Meals { .. }) && !noted {
                return Err(E::Trip);
            }
            sum
        };
        if sum > MAX_AMOUNT {
            return Err(E::TooMuch);
        }
        Ok(sum)
    }
}

/// Whether the days worked at home fit next to the months in which the home
/// office was the centre of all work: no day may count twice (§ 4 Abs. 5
/// Satz 1 Nr. 6c Satz 3 EStG).
#[must_use]
pub fn home_office_fits(year: i16, months: &BTreeSet<i8>, days: u32) -> bool {
    days <= days_outside(year, months)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tax_year::Away;

    fn item(basis: Basis) -> YearItemData {
        YearItemData {
            basis,
            note: "Kurs in Musterstadt".into(),
        }
    }

    fn ways(ways: &[(u32, u32, bool)]) -> Basis {
        Basis::Commuting {
            ways: ways
                .iter()
                .map(|&(days, distance, own_car)| Way {
                    days,
                    distance,
                    own_car,
                })
                .collect(),
        }
    }

    #[test]
    fn amounts_come_from_the_flat_rates_of_the_year() {
        let day = MealDay {
            away: Away::FullDay,
            breakfast: true,
            lunch: false,
            dinner: false,
        };
        for (basis, year, cents) in [
            // Three months of 105 €.
            (
                Basis::HomeOfficeYear {
                    months: BTreeSet::from([1, 2, 12]),
                },
                2026,
                31_500,
            ),
            (Basis::HomeOfficeDays { days: 40 }, 2026, 24_000),
            (Basis::HomeOfficeDays { days: 211 }, 2026, 126_000),
            // 28.00 € - 5.60 €
            (Basis::Meals { days: vec![day] }, 2026, 2_240),
            (Basis::PrivateCar { kilometres: 310 }, 2026, 9_300),
            // 100 days × 25 km: 20 × 0.30 € + 5 × 0.38 € = 7.90 € in 2025.
            (ways(&[(100, 25, true)]), 2025, 79_000),
            // 25 × 0.38 € = 9.50 € since 2026.
            (ways(&[(100, 25, true)]), 2026, 95_000),
            // By train: 200 × 40 × 0.38 € = 3,040 € and 60 × 80 × 0.38 € =
            // 1,824 €, together not more than 4,500 €.
            (ways(&[(200, 40, false), (60, 80, false)]), 2026, 450_000),
            // The limit does not touch the days with the car: + 10 × 3.80 €.
            (
                ways(&[(200, 40, false), (60, 80, false), (10, 10, true)]),
                2026,
                453_800,
            ),
            (
                Basis::ByHand {
                    kind: YearItemKind::CarPrivateUse,
                    amount: Cents(480_000),
                },
                2030,
                480_000,
            ),
        ] {
            assert_eq!(
                item(basis.clone()).amount(year),
                Ok(Cents(cents)),
                "{basis:?}"
            );
        }
    }

    #[test]
    fn no_figure_without_a_basis() {
        use YearItemError as E;
        let by_hand = |kind, cents| Basis::ByHand {
            kind,
            amount: Cents(cents),
        };
        for (basis, year, why) in [
            (Basis::PrivateCar { kilometres: 1 }, 2028, E::NoRates(2028)),
            (Basis::PrivateCar { kilometres: 0 }, 2026, E::Nothing),
            (Basis::Meals { days: vec![] }, 2026, E::Nothing),
            (Basis::HomeOfficeDays { days: 366 }, 2026, E::TooMuch),
            (
                Basis::HomeOfficeYear {
                    months: BTreeSet::from([0]),
                },
                2026,
                E::TooMuch,
            ),
            (ways(&[(200, 5, true), (166, 5, false)]), 2026, E::TooMuch),
            (
                Basis::PrivateCar {
                    kilometres: u32::MAX,
                },
                2026,
                E::TooMuch,
            ),
            (by_hand(YearItemKind::Deposit, 0), 2026, E::Amount),
            (by_hand(YearItemKind::Meals, 1), 2026, E::Computed),
        ] {
            assert_eq!(
                item(basis.clone()).amount(year),
                Err(why),
                "{basis:?} {year}"
            );
        }
        let silent = |basis| YearItemData {
            basis,
            note: "  ".into(),
        };
        let trip = Basis::Meals {
            days: vec![MealDay {
                away: Away::PartOfDay,
                breakfast: false,
                lunch: false,
                dinner: false,
            }],
        };
        assert_eq!(silent(trip).amount(2026), Err(E::Trip));
        let by_hand = by_hand(YearItemKind::Deposit, 1);
        assert_eq!(silent(by_hand).amount(2026), Err(E::Note));
        let car = silent(Basis::PrivateCar { kilometres: 10 });
        assert_eq!(car.amount(2026), Ok(Cents(300)));
    }

    #[test]
    fn a_month_of_cash_has_kinds_and_no_text() {
        use YearItemError as E;
        let of = |month, healing, standard, reduced| {
            Basis::Cash(CashMonth {
                month,
                healing: Cents(healing),
                standard: Cents(standard),
                reduced: Cents(reduced),
            })
        };
        let silent = |basis| YearItemData {
            basis,
            note: " ".into(),
        };
        let full = of(5, 100, 11_900, 10_700);
        // Also in a year without flat rates.
        assert_eq!(silent(full.clone()).amount(2040), Ok(Cents(22_700)));
        assert_eq!(item(full).amount(2026), Err(E::NoText));
        for (basis, why) in [
            (of(0, 1, 0, 0), E::TooMuch),
            (of(13, 1, 0, 0), E::TooMuch),
            (of(1, 0, 0, 0), E::Amount),
            (of(1, 200, -100, 0), E::Amount),
        ] {
            assert_eq!(silent(basis.clone()).amount(2026), Err(why), "{basis:?}");
        }
        let by_hand = Basis::ByHand {
            kind: YearItemKind::CashIncome,
            amount: Cents(1),
        };
        assert_eq!(item(by_hand).amount(2026), Err(E::Computed));
    }

    #[test]
    fn home_office_days_lie_in_other_months() {
        let months = |n: i8| (1..=n).collect::<BTreeSet<_>>();
        // January 2026 has 31 days, so 334 are left; 2028 is a leap year.
        assert!(home_office_fits(2026, &months(1), 334));
        assert!(!home_office_fits(2026, &months(1), 335));
        assert!(home_office_fits(2028, &months(1), 335));
        assert!(!home_office_fits(2026, &months(12), 1));
        assert!(home_office_fits(2026, &months(0), 365));
    }
}
