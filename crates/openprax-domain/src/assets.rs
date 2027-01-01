//! What is entered about an asset (P7-16, REQ-ACC-12, REQ-ACC-13). Its
//! depreciation is computed in [`crate::depreciation`].

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::Cents;
use crate::accounting::AssetKind;
use crate::depreciation::{Asset, AssetError, Method, Opening};
use crate::tax_year::{FIRST_YEAR, SmallAssetClass, SmallAssets, small_asset_class};

const MAX_NAME: usize = 200;
const MAX_NOTE: usize = 2_000;

/// An asset as entered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetData {
    pub name: String,
    /// Serial number, place, where the life comes from.
    pub note: String,
    pub kind: AssetKind,
    /// A car without emissions has fields of its own in the Anlage AVEÜR.
    pub electric: bool,
    /// Day of delivery. It decides, not the day of payment (§ 9a EStDV).
    pub acquired_on: Date,
    /// What is written off: without VAT that is deducted.
    pub cost: Cents,
    /// Price without VAT of all pieces, whether or not it is deducted.
    pub net: Cents,
    pub pieces: u32,
    pub method: Method,
    pub opening: Option<Opening>,
}

/// How `paid` compares with the cost. Each instalment rounds its VAT for
/// itself, so a few cents are no difference.
#[must_use]
pub fn compare_paid(paid: Cents, cost: Cents) -> std::cmp::Ordering {
    if paid.0.abs_diff(cost.0) <= 5 {
        std::cmp::Ordering::Equal
    } else {
        paid.cmp(&cost)
    }
}

/// Why an asset cannot be entered like this.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AssetDataError {
    #[error("Bitte eine Bezeichnung angeben.")]
    Name,
    #[error("Die Bezeichnung oder die Bemerkung ist zu lang.")]
    TooLong,
    #[error("Der Tag der Anschaffung liegt in der Zukunft.")]
    Future,
    #[error(
        "Der Preis ohne Umsatzsteuer muss über 0 € liegen und darf nicht höher sein als die Anschaffungskosten."
    )]
    Net,
    #[error("Bitte die Anzahl angeben.")]
    Pieces,
    #[error(
        "Für eine Anlage aus der Zeit vor {FIRST_YEAR} bitte den Buchwert zu Beginn von {FIRST_YEAR} oder einem späteren Jahr angeben."
    )]
    OpeningMissing,
    #[error(
        "Der Buchwert muss für den Beginn eines Jahres ab {FIRST_YEAR} gelten, das schon begonnen hat."
    )]
    OpeningYear,
    #[error("„Elektroauto“ passt nur zu einem Kfz.")]
    Electric,
    #[error("Als geringwertig gilt eine Anlage bis {limit} € ohne Umsatzsteuer je Stück.")]
    NotLowValue { limit: u32 },
    #[error(
        "In den Sammelposten gehören nur Anlagen über 250 € bis 1.000 € ohne Umsatzsteuer je Stück."
    )]
    NotPool,
    #[error(
        "Für {0} ist kein Sammelposten gewählt. Das lässt sich in den Angaben zum Jahr ändern."
    )]
    NoPool(i16),
    #[error(
        "Für {0} ist der Sammelposten gewählt. Er gilt für alle Anlagen über 250 € bis 1.000 € ohne Umsatzsteuer je Stück."
    )]
    PoolChosen(i16),
    #[error(transparent)]
    Depreciation(#[from] AssetError),
}

impl AssetData {
    /// Tidied, and only if there is a figure for every year.
    ///
    /// `choice` is what the practice does with small assets in the year of
    /// purchase; without an answer, there is no Sammelposten.
    ///
    /// # Errors
    ///
    /// Says what does not fit.
    pub fn checked(
        &self,
        choice: Option<SmallAssets>,
        today: Date,
    ) -> Result<Self, AssetDataError> {
        use AssetDataError as E;
        let data = Self {
            name: self.name.split_whitespace().collect::<Vec<_>>().join(" "),
            note: self.note.trim().to_owned(),
            ..self.clone()
        };
        if data.name.is_empty() {
            return Err(E::Name);
        }
        if data.name.chars().count() > MAX_NAME || data.note.chars().count() > MAX_NOTE {
            return Err(E::TooLong);
        }
        if data.acquired_on > today {
            return Err(E::Future);
        }
        if data.pieces == 0 {
            return Err(E::Pieces);
        }
        if data.electric && data.kind != AssetKind::Car {
            return Err(E::Electric);
        }
        if data.method == Method::ElectricCar && !data.electric {
            return Err(E::Depreciation(AssetError::Kind));
        }
        match data.opening {
            None if data.acquired_on.year() < FIRST_YEAR => return Err(E::OpeningMissing),
            Some(o) if !(FIRST_YEAR..=today.year()).contains(&o.year) => {
                return Err(E::OpeningYear);
            }
            _ => {}
        }
        data.asset(&[], None).schedule()?;
        if data.net <= Cents::ZERO || data.net > data.cost {
            return Err(E::Net);
        }
        data.check_limits(choice)?;
        Ok(data)
    }

    fn check_limits(&self, choice: Option<SmallAssets>) -> Result<(), AssetDataError> {
        use AssetDataError as E;
        let year = self.acquired_on.year();
        let choice = match choice {
            Some(choice) => choice,
            // A Sammelposten from before openPrax shows by itself what was
            // chosen in its year.
            None if year < FIRST_YEAR && self.kind == AssetKind::Pool => SmallAssets::Pool,
            None => SmallAssets::AtOnce,
        };
        let class = small_asset_class(self.net, self.pieces, choice);
        match self.kind {
            AssetKind::LowValue if class != SmallAssetClass::LowValue => Err(E::NotLowValue {
                limit: match choice {
                    SmallAssets::AtOnce => 800,
                    SmallAssets::Pool => 250,
                },
            }),
            AssetKind::Pool if choice != SmallAssets::Pool => Err(E::NoPool(year)),
            AssetKind::Pool if class != SmallAssetClass::Pool => Err(E::NotPool),
            // An asset of its own may cost less, but not next to a pool.
            AssetKind::Car | AssetKind::Office | AssetKind::Other
                if class == SmallAssetClass::Pool =>
            {
                Err(E::PoolChosen(year))
            }
            _ => Ok(()),
        }
    }

    /// For the computation, with what happened since.
    #[must_use]
    pub fn asset(&self, special: &[(i16, Cents)], disposed_on: Option<Date>) -> Asset {
        Asset {
            kind: self.kind,
            acquired_on: self.acquired_on,
            cost: self.cost,
            method: self.method,
            opening: self.opening,
            special: special.to_vec(),
            disposed_on,
        }
    }

    /// Whether everything is the same that decides about locked years. A name,
    /// a note and a later change to equal parts may still differ.
    #[must_use]
    pub fn same_figures(&self, other: &Self) -> bool {
        let bare = |d: &Self| Self {
            name: String::new(),
            note: String::new(),
            method: match d.method {
                Method::Declining { months, rate, .. } => Method::Declining {
                    months,
                    rate,
                    linear_from: None,
                },
                method => method,
            },
            ..d.clone()
        };
        bare(self) == bare(other)
    }
}

/// How an asset left the practice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisposalKind {
    Sold,
    Scrapped,
    /// Taken home by the owner; what it is worth then counts as income (§ 6
    /// Abs. 1 Nr. 4 EStG).
    Withdrawn {
        value: Cents,
    },
}

impl DisposalKind {
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Sold => "sold",
            Self::Scrapped => "scrapped",
            Self::Withdrawn { .. } => "withdrawn",
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Sold => "Verkauft",
            Self::Scrapped => "Ausgemustert",
            Self::Withdrawn { .. } => "Privat übernommen",
        }
    }

    #[must_use]
    pub fn value(self) -> Option<Cents> {
        match self {
            Self::Withdrawn { value } => Some(value),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn couch() -> AssetData {
        AssetData {
            name: "  Behandlungsliege  Holz ".into(),
            note: String::new(),
            kind: AssetKind::Other,
            electric: false,
            acquired_on: date(2026, 4, 15),
            cost: Cents(120_000),
            net: Cents(100_840),
            pieces: 1,
            method: Method::Linear { months: 120 },
            opening: None,
        }
    }

    const TODAY: Date = date(2026, 12, 24);

    #[track_caller]
    fn check(
        change: impl Fn(&mut AssetData),
        choice: Option<SmallAssets>,
    ) -> Result<AssetData, AssetDataError> {
        let mut data = couch();
        change(&mut data);
        data.checked(choice, TODAY)
    }

    #[test]
    fn instalments_may_differ_by_cents() {
        use std::cmp::Ordering::{Equal, Greater, Less};
        for (paid, expected) in [
            (99_994, Less),
            (99_995, Equal),
            (100_005, Equal),
            (100_006, Greater),
        ] {
            assert_eq!(
                compare_paid(Cents(paid), Cents(100_000)),
                expected,
                "{paid}"
            );
        }
    }

    #[test]
    fn what_is_entered_is_tidied_and_checked() {
        use AssetDataError as E;
        assert_eq!(check(|_| {}, None).unwrap().name, "Behandlungsliege Holz");
        for (change, error) in [
            ((|a| a.name = " ".into()) as fn(&mut AssetData), E::Name),
            (|a| a.name = "x".repeat(201), E::TooLong),
            (|a| a.note = "x".repeat(2_001), E::TooLong),
            (|a| a.acquired_on = date(2026, 12, 25), E::Future),
            (|a| a.pieces = 0, E::Pieces),
            (|a| a.net = Cents(0), E::Net),
            (|a| a.net = Cents(120_001), E::Net),
            (|a| a.electric = true, E::Electric),
            (|a| a.cost = Cents(0), E::Depreciation(AssetError::Cost)),
            (|a| a.acquired_on = date(2024, 12, 31), E::OpeningMissing),
        ] {
            assert_eq!(check(change, None), Err(error));
        }
        let electric = |on: bool| {
            check(
                |a| {
                    a.kind = AssetKind::Car;
                    a.method = Method::ElectricCar;
                    a.electric = on;
                },
                None,
            )
        };
        assert!(electric(true).is_ok());
        assert_eq!(electric(false), Err(E::Depreciation(AssetError::Kind)));
    }

    #[test]
    fn opening_values_start_in_a_year_of_these_books() {
        let opening = |year: i16| {
            check(
                |a| {
                    a.acquired_on = date(2023, 3, 1);
                    a.opening = Some(Opening {
                        year,
                        value: Cents(80_000),
                        special: Cents::ZERO,
                    });
                },
                None,
            )
        };
        assert!(opening(2025).is_ok());
        assert!(opening(2026).is_ok());
        for year in [2024, 2027] {
            assert_eq!(opening(year), Err(AssetDataError::OpeningYear), "{year}");
        }
    }

    /// § 6 Abs. 2 and 2a EStG, REQ-ACC-13.
    #[test]
    fn small_assets_follow_the_choice_of_the_year() {
        use AssetDataError as E;
        use SmallAssets::{AtOnce, Pool};
        let small = |kind: AssetKind, net: i64, choice| {
            check(
                |a| {
                    a.kind = kind;
                    a.net = Cents(net);
                    a.method = match kind {
                        AssetKind::LowValue => Method::AtOnce,
                        AssetKind::Pool => Method::Pool,
                        _ => Method::Linear { months: 36 },
                    };
                },
                choice,
            )
            .map(drop)
        };
        let (low, pool, other) = (AssetKind::LowValue, AssetKind::Pool, AssetKind::Other);
        for (kind, net, choice, expected) in [
            (low, 80_000, None, Ok(())),
            (low, 80_001, None, Err(E::NotLowValue { limit: 800 })),
            (low, 25_000, Some(Pool), Ok(())),
            (low, 25_001, Some(Pool), Err(E::NotLowValue { limit: 250 })),
            (pool, 50_000, None, Err(E::NoPool(2026))),
            (pool, 50_000, Some(AtOnce), Err(E::NoPool(2026))),
            (pool, 50_000, Some(Pool), Ok(())),
            (pool, 25_000, Some(Pool), Err(E::NotPool)),
            (pool, 100_001, Some(Pool), Err(E::NotPool)),
            (other, 50_000, Some(AtOnce), Ok(())),
            (other, 50_000, Some(Pool), Err(E::PoolChosen(2026))),
            (other, 25_000, Some(Pool), Ok(())),
            (other, 100_001, Some(Pool), Ok(())),
        ] {
            assert_eq!(
                small(kind, net, choice),
                expected,
                "{kind:?} {net} {choice:?}"
            );
        }
        // Two of them for the price of one.
        let two = check(
            |a| {
                a.kind = AssetKind::LowValue;
                a.method = Method::AtOnce;
                a.pieces = 2;
            },
            None,
        );
        assert!(two.is_ok());
        // A Sammelposten from earlier books needs no answer for its year.
        let old = check(
            |a| {
                a.kind = AssetKind::Pool;
                a.method = Method::Pool;
                a.net = Cents(50_000);
                a.acquired_on = date(2024, 5, 1);
                a.opening = Some(Opening {
                    year: 2025,
                    value: Cents(96_000),
                    special: Cents::ZERO,
                });
            },
            None,
        );
        assert!(old.is_ok(), "{old:?}");
    }

    #[test]
    fn what_stays_open_after_a_lock() {
        let mut old = couch();
        old.method = Method::Declining {
            months: 120,
            rate: 3000,
            linear_from: None,
        };
        let mut new = old.clone();
        new.name = "Liege, Raum 2".into();
        new.note = "Nr. 17".into();
        new.method = Method::Declining {
            months: 120,
            rate: 3000,
            linear_from: Some(2030),
        };
        assert!(old.same_figures(&new));
        new.pieces = 2;
        assert!(!old.same_figures(&new));
        let mut rate = old.clone();
        rate.method = Method::Declining {
            months: 120,
            rate: 2000,
            linear_from: None,
        };
        assert!(!old.same_figures(&rate));
    }
}
