//! Depreciation (Absetzung für Abnutzung, AfA) of assets, computed from their
//! data whenever it is needed (P7-03, REQ-ACC-12; §§ 6, 7, 7a, 7g EStG).
//!
//! **Rounding.** Amounts of equal parts are differences of cumulative sums:
//! after `k` of `n` months, `value × k / n`, rounded once to the nearest cent.
//! So the years of an asset always add up to its cost, and no year is off by
//! more than a cent. The degressive method rounds each year once, because the
//! law takes the percentage from the book value of that year.
//!
//! **Partial years** count in full months: the month of purchase is the first
//! one (§ 7 Abs. 1 Satz 4 EStG), the month of disposal does not count any more
//! (R 7.4 Abs. 8 EStR, assumption A-58).

use jiff::civil::{Date, date};
use serde::{Deserialize, Serialize};

use crate::Cents;
use crate::accounting::AssetKind;
use crate::billing::MAX_AMOUNT;

/// How the cost is spread over the years.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Equal parts over the usual life (§ 7 Abs. 1 EStG).
    Linear { months: u32 },
    /// A fixed percentage of the book value (§ 7 Abs. 2 EStG).
    Declining {
        months: u32,
        /// In hundredths of a percent. Three times the linear rate for a life
        /// of 13 years is 23.07 %, so whole percents are not enough.
        rate: u32,
        /// The year from which on the rest is written off in equal parts
        /// (§ 7 Abs. 3 EStG). There is no way back.
        linear_from: Option<i16>,
    },
    /// All of it in the year of purchase: computers with an assumed life of
    /// one year (BMF 22 Feb 2022), low-value assets.
    AtOnce,
    /// 75, 10, 5, 5, 3 and 2 % (§ 7 Abs. 2a EStG).
    ElectricCar,
    /// A fifth per year (§ 6 Abs. 2a EStG).
    Pool,
    /// Does not wear out; counts when it is sold (§ 4 Abs. 3 Satz 4 EStG).
    Never,
}

impl Method {
    /// As stored in the database, next to its numbers.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Linear { .. } => "linear",
            Self::Declining { .. } => "declining",
            Self::AtOnce => "at_once",
            Self::ElectricCar => "electric_car",
            Self::Pool => "pool",
            Self::Never => "never",
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear { .. } => "Linear",
            Self::Declining { .. } => "Degressiv",
            Self::AtOnce => "Sofort in voller Höhe",
            Self::ElectricCar => "Elektroauto (75 % im ersten Jahr)",
            Self::Pool => "Sammelposten über fünf Jahre",
            Self::Never => "Keine, weil sie nicht an Wert verliert",
        }
    }

    /// With its numbers, for a sentence or a table.
    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::Linear { months } => format!("{} über {}", self.label(), life(months)),
            Self::Declining {
                months,
                rate,
                linear_from,
            } => {
                let change = linear_from
                    .map(|y| format!(", ab {y} in gleichen Teilen"))
                    .unwrap_or_default();
                format!(
                    "{} mit {} %, Nutzungsdauer {}{change}",
                    self.label(),
                    Cents(i64::from(rate)).plain(),
                    life(months)
                )
            }
            other => other.label().to_owned(),
        }
    }
}

/// „13 Jahre“, „1 Jahr“, „30 Monate“.
fn life(months: u32) -> String {
    match months {
        1 => "1 Monat".into(),
        12 => "1 Jahr".into(),
        m if m.is_multiple_of(12) => format!("{} Jahre", m / 12),
        m => format!("{m} Monate"),
    }
}

/// The state at the start of a year, taken over from earlier books.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opening {
    pub year: i16,
    pub value: Cents,
    /// Special depreciation taken before that year. It decides whether the
    /// usual depreciation still runs on the full cost (§ 7a Abs. 4 EStG).
    pub special: Cents,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub kind: AssetKind,
    pub acquired_on: Date,
    /// Without VAT that is deducted.
    pub cost: Cents,
    pub method: Method,
    pub opening: Option<Opening>,
    /// Special depreciation per year (§ 7g Abs. 5 EStG).
    pub special: Vec<(i16, Cents)>,
    pub disposed_on: Option<Date>,
}

/// What happened to the value of an asset in one year.
///
/// `opening + additions - regular - special - disposed == closing`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetYear {
    pub year: i16,
    pub opening: Cents,
    pub additions: Cents,
    pub regular: Cents,
    pub special: Cents,
    /// Remaining book value, deducted when the asset goes.
    pub disposed: Cents,
    pub closing: Cents,
}

/// The years of an asset, from the first one in these books to the last one in
/// which something happens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    years: Vec<AssetYear>,
    disposed: bool,
}

impl Schedule {
    #[must_use]
    pub fn years(&self) -> &[AssetYear] {
        &self.years
    }

    /// `None` before the first year and after the disposal. An asset that is
    /// written off but still in use has a row of zeros.
    #[must_use]
    pub fn year(&self, year: i16) -> Option<AssetYear> {
        if let Some(y) = self.years.iter().find(|y| y.year == year) {
            return Some(*y);
        }
        let last = self.years.last()?;
        (year > last.year && !self.disposed).then_some(AssetYear {
            year,
            opening: last.closing,
            additions: Cents::ZERO,
            regular: Cents::ZERO,
            special: Cents::ZERO,
            disposed: Cents::ZERO,
            closing: last.closing,
        })
    }
}

/// Why there is no figure for an asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AssetError {
    #[error("Bitte Anschaffungskosten über 0 € angeben.")]
    Cost,
    #[error(
        "Die Nutzungsdauer muss über einem Jahr und darf höchstens 50 Jahre betragen. Ist sie kürzer, zählt die Anlage sofort als Ausgabe."
    )]
    Life,
    #[error("Diese Abschreibung passt nicht zu dieser Art von Anlage.")]
    Kind,
    #[error(
        "Für den Tag der Anschaffung ist keine degressive Abschreibung erlaubt. Bitte linear abschreiben."
    )]
    DecliningNotAllowed,
    #[error("Der Prozentsatz ist zu hoch. Erlaubt sind höchstens {} %.", percent(*.max))]
    Rate { max: u32 },
    #[error(
        "Der Wechsel zur linearen Abschreibung muss in einem Jahr der Nutzungsdauer nach der Anschaffung liegen."
    )]
    Change,
    #[error(
        "Diese Abschreibung gilt nur für Elektroautos, die vom 1. Juli 2025 bis zum 31. Dezember 2027 gekauft wurden."
    )]
    ElectricCarNotAllowed,
    #[error(
        "Der übernommene Buchwert muss zwischen 0 € und den Anschaffungskosten liegen und für ein Jahr nach der Anschaffung gelten."
    )]
    Opening,
    #[error(
        "Die Nutzungsdauer ist abgelaufen, aber es ist noch ein Buchwert da. Bitte die Nutzungsdauer oder den Buchwert prüfen."
    )]
    LifeOver,
    #[error(
        "Eine Sonderabschreibung ist nur für bewegliche Anlagen möglich, die linear oder degressiv abgeschrieben werden, im Jahr der Anschaffung und den vier Jahren danach."
    )]
    SpecialNotAllowed,
    #[error(
        "Die Sonderabschreibung ist zu hoch: Erlaubt sind insgesamt {percent} % der Anschaffungskosten und nie mehr als der Buchwert."
    )]
    SpecialTooHigh { percent: u8 },
    #[error(
        "Für eine Sonderabschreibung muss die Praxis die Anlage bis zum Ende des Jahres nach der Anschaffung nutzen. Bitte fragen Sie Ihre Steuerberatung."
    )]
    SpecialLost,
    /// What was left when the method changed would be needed, and is not known.
    #[error(
        "Diese übernommene Anlage hat eine Sonderabschreibung und wurde schon früher auf linear umgestellt. Das kann openPrax nicht berechnen. Bitte fragen Sie Ihre Steuerberatung."
    )]
    NotCovered,
    #[error("Der Tag des Abgangs liegt vor der Anschaffung oder vor dem übernommenen Jahr.")]
    Disposal,
    #[error(
        "Ein Sammelposten bleibt bestehen, auch wenn ein Gegenstand verkauft wird. Nur der Erlös wird gebucht."
    )]
    PoolStays,
}

fn percent(hundredths: u32) -> String {
    format!("{},{:02}", hundredths / 100, hundredths % 100)
}

/// `value × part / whole`, rounded to the nearest cent, halves up. For values
/// that are not negative.
fn share(value: Cents, part: i64, whole: i64) -> Cents {
    debug_assert!(value >= Cents::ZERO && part >= 0 && whole > 0);
    let (value, part, whole) = (i128::from(value.0), i128::from(part), i128::from(whole));
    let rounded = (2 * value * part + whole) / (2 * whole);
    Cents(i64::try_from(rounded).expect("a part of an amount"))
}

/// The highest degressive rate for an asset, in hundredths of a percent.
/// `None` if it may not be written off that way at all.
///
/// Overview in the official handbook, Anhang 1 I 1 EStH 2025: only movable
/// assets, and only from three periods of purchase.
#[must_use]
pub fn highest_rate(kind: AssetKind, acquired_on: Date, months: u32) -> Option<u32> {
    // (from, to, times the linear rate in halves, at most)
    const PERIODS: [(Date, Date, u32, u32); 3] = [
        (date(2020, 1, 1), date(2022, 12, 31), 5, 2500),
        (date(2024, 4, 1), date(2024, 12, 31), 4, 2000),
        (date(2025, 7, 1), date(2027, 12, 31), 6, 3000),
    ];
    if !matches!(kind, AssetKind::Car | AssetKind::Office | AssetKind::Other) || months == 0 {
        return None;
    }
    let (_, _, halves, cap) = PERIODS
        .into_iter()
        .find(|(from, to, ..)| (*from..=*to).contains(&acquired_on))?;
    // The linear rate is 12 / months. Rounded down: never above the limit.
    Some((halves * 60_000 / months).min(cap))
}

/// Share of the cost that may be written off in addition (§ 7g Abs. 5 EStG),
/// all years together, in percent.
#[must_use]
pub fn special_limit(acquired_on: Date) -> u8 {
    if acquired_on < date(2024, 1, 1) {
        20
    } else {
        40
    }
}

/// The first and the last year in which a special depreciation is possible.
#[must_use]
pub fn special_years(acquired_on: Date) -> (i16, i16) {
    (acquired_on.year(), acquired_on.year() + 4)
}

impl Asset {
    fn months(&self) -> Option<u32> {
        match self.method {
            Method::Linear { months } | Method::Declining { months, .. } => Some(months),
            _ => None,
        }
    }

    /// The first year in these books.
    #[must_use]
    pub fn first_year(&self) -> i16 {
        self.opening.map_or(self.acquired_on.year(), |o| o.year)
    }

    /// Full months of use from the purchase to the end of a year, or to the
    /// month before the disposal.
    fn months_until_end_of(&self, year: i16) -> i64 {
        let months = |y: i16, m: i8| {
            i64::from(y - self.acquired_on.year()) * 12 + i64::from(m - self.acquired_on.month())
        };
        match self.disposed_on {
            Some(d) if d.year() == year => months(year, d.month()),
            _ => (months(year, 12) + 1).max(0),
        }
    }

    fn special_in(&self, year: i16) -> Cents {
        self.special
            .iter()
            .filter(|(y, _)| *y == year)
            .fold(Cents::ZERO, |sum, (_, amount)| sum + *amount)
    }

    /// Everything that can be said without computing the years.
    fn check(&self) -> Result<(), AssetError> {
        if self.cost <= Cents::ZERO || self.cost > MAX_AMOUNT {
            return Err(AssetError::Cost);
        }
        if self.months().is_some_and(|m| !(13..=600).contains(&m)) {
            return Err(AssetError::Life);
        }
        self.check_method()?;
        if let Some(o) = self.opening
            && (o.year <= self.acquired_on.year()
                || !(Cents::ZERO..=self.cost).contains(&o.value)
                || o.special < Cents::ZERO
                || o.special > self.cost - o.value
                || matches!(self.method, Method::AtOnce) && o.value != Cents::ZERO)
        {
            return Err(AssetError::Opening);
        }
        if let Some(day) = self.disposed_on {
            if self.method == Method::Pool {
                return Err(AssetError::PoolStays);
            }
            if day < self.acquired_on || day.year() < self.first_year() {
                return Err(AssetError::Disposal);
            }
        }
        self.check_special()
    }

    fn check_method(&self) -> Result<(), AssetError> {
        let first = self.acquired_on.year();
        let fits = match self.kind {
            AssetKind::Pool => self.method == Method::Pool,
            AssetKind::LowValue => self.method == Method::AtOnce,
            AssetKind::Car | AssetKind::Office | AssetKind::Other => self.method != Method::Pool,
            AssetKind::Intangible => !matches!(
                self.method,
                Method::Pool | Method::Declining { .. } | Method::ElectricCar
            ),
        };
        if !fits || self.method == Method::ElectricCar && self.kind != AssetKind::Car {
            return Err(AssetError::Kind);
        }
        match self.method {
            Method::ElectricCar
                if !(date(2025, 7, 1)..=date(2027, 12, 31)).contains(&self.acquired_on) =>
            {
                Err(AssetError::ElectricCarNotAllowed)
            }
            Method::Declining {
                months,
                rate,
                linear_from,
            } => {
                let max = highest_rate(self.kind, self.acquired_on, months)
                    .ok_or(AssetError::DecliningNotAllowed)?;
                if rate == 0 || rate > max {
                    return Err(AssetError::Rate { max });
                }
                let last = self.end_of_life();
                if linear_from.is_some_and(|y| y <= first || y > last) {
                    return Err(AssetError::Change);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn check_special(&self) -> Result<(), AssetError> {
        let before = self.opening.map_or(Cents::ZERO, |o| o.special);
        if self.special.is_empty() && before == Cents::ZERO {
            return Ok(());
        }
        let (first, last) = special_years(self.acquired_on);
        let movable = matches!(
            self.kind,
            AssetKind::Car | AssetKind::Office | AssetKind::Other
        );
        let method = matches!(
            self.method,
            Method::Linear { .. } | Method::Declining { .. }
        );
        let first = first.max(self.first_year());
        if !movable
            || !method
            || self
                .special
                .iter()
                .any(|(y, amount)| !(first..=last).contains(y) || *amount <= Cents::ZERO)
        {
            return Err(AssetError::SpecialNotAllowed);
        }
        // § 7g Abs. 6 Nr. 2 EStG asks for the use in the following year too.
        if self
            .disposed_on
            .is_some_and(|d| d.year() <= self.acquired_on.year() + 1)
        {
            return Err(AssetError::SpecialLost);
        }
        if let (
            Some(o),
            Method::Declining {
                linear_from: Some(change),
                ..
            },
        ) = (self.opening, self.method)
            && before > Cents::ZERO
            && change < o.year
            && o.year <= last
        {
            return Err(AssetError::NotCovered);
        }
        let percent = special_limit(self.acquired_on);
        let sum = self
            .special
            .iter()
            .try_fold(before, |sum, (_, amount)| sum.checked_add(*amount));
        // Compared without rounding.
        if sum.is_none_or(|s| i128::from(s.0) * 100 > i128::from(self.cost.0) * i128::from(percent))
        {
            return Err(AssetError::SpecialTooHigh { percent });
        }
        Ok(())
    }

    /// The year in which the life ends.
    fn end_of_life(&self) -> i16 {
        let months = i32::try_from(self.months().unwrap_or(1)).expect("checked");
        let last = i32::from(self.acquired_on.month()) - 1 + months - 1;
        self.acquired_on.year() + i16::try_from(last / 12).expect("at most 50 years")
    }

    /// The depreciation of every year, or the reason why there is none.
    ///
    /// # Errors
    ///
    /// Says what does not fit together. It never returns a figure for a case
    /// it does not cover (REQ-ACC-16).
    pub fn schedule(&self) -> Result<Schedule, AssetError> {
        self.check()?;
        let first = self.first_year();
        let taken_over = self.opening.is_some();
        let mut book = self.opening.map_or(self.cost, |o| o.value);
        // Equal parts of `value` over the months from `from` to the end.
        let mut parts = self.first_parts(book)?;
        let mut had_special = self.opening.is_some_and(|o| o.special > Cents::ZERO);
        let mut years = Vec::new();
        for year in first.. {
            let opening = if year == first && !taken_over {
                Cents::ZERO
            } else {
                book
            };
            if self.starts_over(year, had_special) {
                parts = self.rest(book, year)?;
            }
            let regular = match &parts {
                Parts::Equal { .. } | Parts::Weighted { .. } => parts.of(self, year),
                Parts::Rate(rate) => self.declining(book, *rate, year),
                Parts::Nothing => Cents::ZERO,
            }
            .min(book);
            book = book - regular;
            let special = self.special_in(year);
            if special > book {
                return Err(AssetError::SpecialTooHigh {
                    percent: special_limit(self.acquired_on),
                });
            }
            book = book - special;
            had_special |= special > Cents::ZERO;
            let goes = self.disposed_on.is_some_and(|d| d.year() == year);
            let disposed = if goes { book } else { Cents::ZERO };
            book = book - disposed;
            years.push(AssetYear {
                year,
                opening,
                additions: if year == first && !taken_over {
                    self.cost
                } else {
                    Cents::ZERO
                },
                regular,
                special,
                disposed,
                closing: book,
            });
            let nothing_left = book == Cents::ZERO || self.method == Method::Never;
            if goes || (nothing_left && self.disposed_on.is_none()) {
                break;
            }
        }
        // Entered for a year in which nothing is left: never drop it silently.
        let last = years.last().map_or(first, |y| y.year);
        if self.special.iter().any(|(year, _)| *year > last) {
            return Err(AssetError::SpecialTooHigh {
                percent: special_limit(self.acquired_on),
            });
        }
        Ok(Schedule {
            years,
            disposed: self.disposed_on.is_some(),
        })
    }

    fn first_parts(&self, book: Cents) -> Result<Parts, AssetError> {
        let first = self.first_year();
        Ok(match self.method {
            Method::Linear { months } => match self.opening {
                // Within the first five years the usual depreciation runs on
                // the full cost, next to the special one (§ 7a Abs. 4 EStG).
                Some(o) if o.special == Cents::ZERO => self.rest(book, first)?,
                _ => Parts::Equal {
                    value: self.cost,
                    from: 0,
                    months: i64::from(months),
                },
            },
            Method::Declining { rate, .. } => Parts::Rate(rate),
            Method::AtOnce => Parts::weighted(&[100], self.acquired_on.year(), first, book),
            Method::ElectricCar => {
                Parts::weighted(&[75, 10, 5, 5, 3, 2], self.acquired_on.year(), first, book)
            }
            Method::Pool => Parts::weighted(&[1; 5], self.acquired_on.year(), first, book),
            Method::Never => Parts::Nothing,
        })
        .and_then(|parts| match &parts {
            // A value is left, but the years to write it off are over.
            Parts::Weighted { weights, .. } if weights.is_empty() && book > Cents::ZERO => {
                Err(AssetError::LifeOver)
            }
            _ => Ok(parts),
        })
    }

    /// Whether the rest is spread anew from this year on: after the change
    /// from the degressive method, and when the five years of a special
    /// depreciation are over (§ 7a Abs. 9 EStG).
    fn starts_over(&self, year: i16, had_special: bool) -> bool {
        let changed = match self.method {
            Method::Declining { linear_from, .. } => {
                linear_from.is_some_and(|y| y.max(self.first_year()) == year)
            }
            Method::Linear { .. } => false,
            _ => return false,
        };
        let after = special_years(self.acquired_on).1 + 1;
        changed || had_special && year == after.max(self.first_year())
    }

    /// Equal parts of what is left over the rest of the life.
    fn rest(&self, book: Cents, year: i16) -> Result<Parts, AssetError> {
        let life = i64::from(self.months().unwrap_or(0));
        let from = self.months_until_end_of(year - 1);
        if from < life {
            Ok(Parts::Equal {
                value: book,
                from,
                months: life - from,
            })
        } else if book == Cents::ZERO {
            Ok(Parts::Nothing)
        } else {
            Err(AssetError::LifeOver)
        }
    }

    /// A percentage of the book value. In the last year of its life an asset
    /// loses all that is left (assumption A-58).
    fn declining(&self, book: Cents, rate: u32, year: i16) -> Cents {
        let life = i64::from(self.months().unwrap_or(0));
        let end = self.months_until_end_of(year);
        if end >= life {
            return book;
        }
        let used = end - self.months_until_end_of(year - 1);
        share(book, i64::from(rate) * used, 10_000 * 12)
    }
}

/// How the depreciation of the coming years is computed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Parts {
    /// `value` in equal parts over `months`, beginning `from` months after the
    /// purchase.
    Equal {
        value: Cents,
        from: i64,
        months: i64,
    },
    /// `value` in parts of fixed weight per year, beginning in `first`.
    Weighted {
        value: Cents,
        first: i16,
        weights: Vec<i64>,
    },
    Rate(u32),
    Nothing,
}

impl Parts {
    /// Leaves out the years before `first`, which are not in these books.
    fn weighted(weights: &[i64], acquired: i16, first: i16, value: Cents) -> Self {
        let skip = usize::try_from(first - acquired).expect("first is not before the purchase");
        Self::Weighted {
            value,
            first,
            weights: weights.iter().skip(skip).copied().collect(),
        }
    }

    fn of(&self, asset: &Asset, year: i16) -> Cents {
        match self {
            Self::Equal {
                value,
                from,
                months,
            } => {
                let until = |k: i64| share(*value, (k - from).clamp(0, *months), *months);
                until(asset.months_until_end_of(year)) - until(asset.months_until_end_of(year - 1))
            }
            Self::Weighted {
                value,
                first,
                weights,
            } => {
                let n = usize::try_from(year - first).expect("not before the first year");
                let whole: i64 = weights.iter().sum();
                if n >= weights.len() {
                    return Cents::ZERO;
                }
                let until = |n: usize| share(*value, weights[..n].iter().sum(), whole);
                let full = until(n + 1) - until(n);
                // One year of life counts as used up on the day of purchase.
                match asset.disposed_on {
                    Some(d) if d.year() == year && asset.method == Method::ElectricCar => {
                        let start = if year == asset.acquired_on.year() {
                            asset.acquired_on.month()
                        } else {
                            1
                        };
                        share(full, i64::from(d.month() - start), 12)
                    }
                    _ => full,
                }
            }
            Self::Rate(_) | Self::Nothing => Cents::ZERO,
        }
    }
}

/// The first year in which equal parts of the rest are at least as much as the
/// degressive depreciation: a proposal for `linear_from`.
#[must_use]
pub fn best_change(acquired_on: Date, months: u32, rate: u32) -> Option<i16> {
    let asset = Asset {
        kind: AssetKind::Other,
        acquired_on,
        cost: Cents(1),
        method: Method::Linear { months },
        opening: None,
        special: Vec::new(),
        disposed_on: None,
    };
    let life = i64::from(months);
    (acquired_on.year() + 1..=asset.end_of_life()).find(|year| {
        let left = life - asset.months_until_end_of(year - 1);
        // 12 / left >= rate / 10,000
        120_000 >= i64::from(rate) * left
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const LINEAR_10: Method = Method::Linear { months: 120 };

    #[test]
    fn a_method_in_words() {
        let linear = |months| Method::Linear { months }.describe();
        assert_eq!(
            [1, 12, 30, 156].map(linear),
            [
                "Linear über 1 Monat",
                "Linear über 1 Jahr",
                "Linear über 30 Monate",
                "Linear über 13 Jahre"
            ]
        );
        assert_eq!(
            declining(156, 2_307, Some(2030)).describe(),
            "Degressiv mit 23,07 %, Nutzungsdauer 13 Jahre, ab 2030 in gleichen Teilen"
        );
        assert_eq!(Method::AtOnce.describe(), "Sofort in voller Höhe");
    }

    fn declining(months: u32, rate: u32, linear_from: Option<i16>) -> Method {
        Method::Declining {
            months,
            rate,
            linear_from,
        }
    }

    fn asset(kind: AssetKind, acquired_on: Date, cost: i64, method: Method) -> Asset {
        Asset {
            kind,
            acquired_on,
            cost: Cents(cost),
            method,
            opening: None,
            special: Vec::new(),
            disposed_on: None,
        }
    }

    fn couch(method: Method) -> Asset {
        asset(AssetKind::Other, date(2026, 4, 15), 120_000, method)
    }

    fn regular(a: &Asset) -> Vec<(i16, i64)> {
        let s = a.schedule().unwrap();
        s.years().iter().map(|y| (y.year, y.regular.0)).collect()
    }

    /// Everything that was ever deducted.
    fn deducted(s: &Schedule) -> Cents {
        s.years().iter().fold(Cents::ZERO, |sum, y| {
            sum + y.regular + y.special + y.disposed
        })
    }

    /// REQ-ACC-12: a couch for 1,200.00 € bought on 15 April 2026, 10 years.
    #[test]
    fn worked_example_linear() {
        let s = couch(LINEAR_10).schedule().unwrap();
        assert_eq!(s.year(2026).unwrap().regular, Cents(9_000));
        assert_eq!(s.year(2027).unwrap().regular, Cents(12_000));
        assert_eq!(s.year(2036).unwrap().regular, Cents(3_000), "three months");
        assert_eq!(s.years().len(), 11);
        assert_eq!(deducted(&s), Cents(120_000));
        assert_eq!(s.year(2025), None);
        let later = s.year(2040).unwrap();
        assert_eq!(
            (later.opening, later.regular, later.closing),
            Default::default()
        );
    }

    #[test]
    fn worked_example_declining() {
        let s = couch(declining(120, 3000, None)).schedule().unwrap();
        let first = s.year(2026).unwrap();
        assert_eq!(
            (first.opening, first.additions),
            (Cents::ZERO, Cents(120_000))
        );
        assert_eq!(
            (first.regular, first.closing),
            (Cents(27_000), Cents(93_000))
        );
        let second = s.year(2027).unwrap();
        assert_eq!(
            (second.opening, second.regular),
            (Cents(93_000), Cents(27_900))
        );
        assert_eq!(s.years().last().unwrap().year, 2036, "the end of its life");
        assert_eq!(deducted(&s), Cents(120_000));
    }

    /// The official example with a change to equal parts, H 7.4 EStH 2025:
    /// 60,000 €, April 2024, 6 years, 20 %.
    #[test]
    fn official_example_with_change() {
        let machine = asset(
            AssetKind::Other,
            date(2024, 4, 1),
            6_000_000,
            declining(72, 2000, Some(2026)),
        );
        assert_eq!(
            regular(&machine),
            [
                (2024, 900_000),
                (2025, 1_020_000),
                (2026, 960_000),
                (2027, 960_000),
                (2028, 960_000),
                (2029, 960_000),
                (2030, 240_000),
            ]
        );
        assert_eq!(
            highest_rate(AssetKind::Other, date(2024, 4, 1), 72),
            Some(2000)
        );
    }

    #[test]
    fn highest_rates() {
        let rate = |y, m, d, months| highest_rate(AssetKind::Office, date(y, m, d), months);
        assert_eq!(rate(2025, 6, 30, 120), None);
        assert_eq!(rate(2025, 7, 1, 120), Some(3000));
        assert_eq!(rate(2027, 12, 31, 120), Some(3000));
        assert_eq!(rate(2028, 1, 1, 120), None);
        assert_eq!(rate(2026, 1, 1, 156), Some(2307), "never rounded up");
        assert_eq!(rate(2026, 1, 1, 36), Some(3000));
        assert_eq!(rate(2021, 1, 1, 120), Some(2500));
        assert_eq!(rate(2022, 12, 31, 240), Some(1250), "2.5 times 5 %");
        assert_eq!(rate(2023, 6, 1, 120), None);
        assert_eq!(rate(2024, 3, 31, 120), None);
        assert_eq!(rate(2024, 12, 31, 120), Some(2000));
        assert_eq!(rate(2025, 1, 1, 120), None);
        for kind in [AssetKind::Intangible, AssetKind::Pool, AssetKind::LowValue] {
            assert_eq!(highest_rate(kind, date(2026, 1, 1), 120), None, "{kind:?}");
        }
        assert_eq!(rate(2026, 1, 1, 0), None);
    }

    #[test]
    fn at_once_and_electric_car() {
        let computer = asset(
            AssetKind::Office,
            date(2026, 11, 3),
            150_000,
            Method::AtOnce,
        );
        assert_eq!(regular(&computer), [(2026, 150_000)]);
        // Sold within the year: still all of it, and no value is left.
        let sold = Asset {
            disposed_on: Some(date(2026, 12, 1)),
            ..computer
        };
        let y = sold.schedule().unwrap().year(2026).unwrap();
        assert_eq!((y.regular, y.disposed), (Cents(150_000), Cents::ZERO));

        let car = asset(
            AssetKind::Car,
            date(2026, 12, 31),
            4_000_001,
            Method::ElectricCar,
        );
        let years = regular(&car);
        assert_eq!(years[0], (2026, 3_000_001), "no part of a year");
        assert_eq!(
            years[1..],
            [
                (2027, 400_000),
                (2028, 200_000),
                (2029, 200_000),
                (2030, 120_000),
                (2031, 80_000)
            ]
        );
        for day in [date(2025, 6, 30), date(2028, 1, 1)] {
            let mut car = car.clone();
            car.acquired_on = day;
            assert_eq!(car.schedule(), Err(AssetError::ElectricCarNotAllowed));
        }
        let mut no_car = car;
        no_car.kind = AssetKind::Other;
        assert_eq!(no_car.schedule(), Err(AssetError::Kind));
    }

    #[test]
    fn pool_is_spread_over_five_years_whatever_happens() {
        let pool = asset(AssetKind::Pool, date(2026, 12, 20), 100_000, Method::Pool);
        assert_eq!(
            regular(&pool),
            [2026, 2027, 2028, 2029, 2030].map(|y| (y, 20_000))
        );
        let odd = asset(AssetKind::Pool, date(2026, 1, 1), 100_003, Method::Pool);
        assert_eq!(deducted(&odd.schedule().unwrap()), Cents(100_003));
        let sold = Asset {
            disposed_on: Some(date(2027, 5, 1)),
            ..pool
        };
        assert_eq!(sold.schedule(), Err(AssetError::PoolStays));
    }

    /// § 7a Abs. 4 and 9 EStG: the usual depreciation runs on the full cost
    /// for five years, the rest is spread over the rest of the life.
    #[test]
    fn special_depreciation() {
        let mut a = asset(AssetKind::Other, date(2026, 1, 10), 1_000_000, LINEAR_10);
        a.special = vec![(2026, Cents(250_000)), (2028, Cents(150_000))];
        let s = a.schedule().unwrap();
        for year in 2026..=2030 {
            assert_eq!(s.year(year).unwrap().regular, Cents(100_000), "{year}");
        }
        assert_eq!(s.year(2028).unwrap().special, Cents(150_000));
        assert_eq!(s.year(2030).unwrap().closing, Cents(100_000));
        for year in 2031..=2035 {
            assert_eq!(s.year(year).unwrap().regular, Cents(20_000), "{year}");
        }
        assert_eq!(deducted(&s), Cents(1_000_000));

        // A short life ends early, never below zero.
        a.method = Method::Linear { months: 36 };
        a.special = vec![(2026, Cents(400_000))];
        let s = a.schedule().unwrap();
        // 10,000 - 3,333.33 - 4,000: all that is left, not another 3,333.34.
        assert_eq!(s.year(2027).unwrap().regular, Cents(266_667));
        assert_eq!(s.year(2028).unwrap().regular, Cents::ZERO);
        assert_eq!(deducted(&s), Cents(1_000_000));
    }

    #[test]
    fn limits_of_the_special_depreciation() {
        let with = |acquired_on, method, special: &[(i16, i64)]| {
            let mut a = asset(AssetKind::Other, acquired_on, 100_000, method);
            a.special = special.iter().map(|(y, c)| (*y, Cents(*c))).collect();
            a.schedule().map(|_| ())
        };
        let day = date(2026, 5, 1);
        assert_eq!(with(day, LINEAR_10, &[(2026, 40_000)]), Ok(()));
        assert_eq!(
            with(day, LINEAR_10, &[(2026, 40_001)]),
            Err(AssetError::SpecialTooHigh { percent: 40 })
        );
        assert_eq!(with(day, LINEAR_10, &[(2030, 1)]), Ok(()));
        for wrong in [(2025, 1), (2031, 1), (2026, 0), (2026, -5)] {
            assert_eq!(
                with(day, LINEAR_10, &[wrong]),
                Err(AssetError::SpecialNotAllowed),
                "{wrong:?}"
            );
        }
        assert_eq!(
            with(day, Method::AtOnce, &[(2026, 1)]),
            Err(AssetError::SpecialNotAllowed)
        );
        // Bought before 2024: 20 %.
        let old = date(2023, 12, 31);
        assert_eq!(with(old, LINEAR_10, &[(2025, 20_000)]), Ok(()));
        assert_eq!(
            with(old, LINEAR_10, &[(2025, 20_001)]),
            Err(AssetError::SpecialTooHigh { percent: 20 })
        );
        // More than is left.
        assert_eq!(
            with(day, Method::Linear { months: 24 }, &[(2027, 40_000)]),
            Err(AssetError::SpecialTooHigh { percent: 40 })
        );
        // Written off before, or gone.
        assert_eq!(
            with(day, Method::Linear { months: 13 }, &[(2029, 1)]),
            Err(AssetError::SpecialTooHigh { percent: 40 })
        );
        let mut gone = asset(AssetKind::Other, day, 100_000, LINEAR_10);
        gone.special = vec![(2030, Cents(1))];
        gone.disposed_on = Some(date(2029, 3, 1));
        assert_eq!(
            gone.schedule(),
            Err(AssetError::SpecialTooHigh { percent: 40 })
        );
        // Not used until the end of the following year.
        let mut a = asset(AssetKind::Other, day, 100_000, LINEAR_10);
        a.special = vec![(2026, Cents(10_000))];
        a.disposed_on = Some(date(2027, 12, 31));
        assert_eq!(a.schedule(), Err(AssetError::SpecialLost));
        a.disposed_on = Some(date(2028, 1, 1));
        assert!(a.schedule().is_ok());
        let mut software = asset(AssetKind::Intangible, day, 100_000, LINEAR_10);
        software.special = vec![(2026, Cents(1))];
        assert_eq!(software.schedule(), Err(AssetError::SpecialNotAllowed));
    }

    #[test]
    fn disposal_deducts_the_rest() {
        let mut a = couch(LINEAR_10);
        a.disposed_on = Some(date(2028, 8, 20));
        let s = a.schedule().unwrap();
        let y = s.year(2028).unwrap();
        assert_eq!(y.regular, Cents(7_000), "January to July");
        assert_eq!(y.disposed, Cents(120_000 - 9_000 - 12_000 - 7_000));
        assert_eq!(y.closing, Cents::ZERO);
        assert_eq!(s.year(2029), None, "it is gone");
        // In the month of purchase: nothing is worn yet.
        a.disposed_on = Some(date(2026, 4, 30));
        let y = a.schedule().unwrap().year(2026).unwrap();
        assert_eq!((y.regular, y.disposed), (Cents::ZERO, Cents(120_000)));
        a.disposed_on = Some(date(2026, 4, 14));
        assert_eq!(a.schedule(), Err(AssetError::Disposal));
        // Written off long ago.
        a.disposed_on = Some(date(2040, 1, 5));
        let s = a.schedule().unwrap();
        assert_eq!(s.year(2040).unwrap().disposed, Cents::ZERO);
        assert_eq!(s.year(2041), None);
        // Land and art lose nothing until they go.
        let mut picture = couch(Method::Never);
        assert_eq!(
            picture.schedule().unwrap().year(2050).unwrap().closing,
            Cents(120_000)
        );
        picture.disposed_on = Some(date(2050, 3, 1));
        let y = picture.schedule().unwrap().year(2050).unwrap();
        assert_eq!((y.regular, y.disposed), (Cents::ZERO, Cents(120_000)));
    }

    #[test]
    fn taken_over_from_earlier_books() {
        let mut a = asset(
            AssetKind::Other,
            date(2022, 7, 1),
            480_000,
            Method::Linear { months: 96 },
        );
        // 4,800 € over 8 years: 600 € a year, 42 months used by the end of 2025.
        a.opening = Some(Opening {
            year: 2026,
            value: Cents(270_000),
            special: Cents::ZERO,
        });
        let s = a.schedule().unwrap();
        let y = s.year(2026).unwrap();
        assert_eq!(
            (y.opening, y.additions, y.regular),
            (Cents(270_000), Cents::ZERO, Cents(60_000))
        );
        assert_eq!(s.years().last().unwrap().year, 2030);
        assert_eq!(s.year(2025), None);
        assert_eq!(deducted(&s), Cents(270_000));

        // Another value is spread over the same rest of the life.
        a.opening = Some(Opening {
            year: 2026,
            value: Cents(54_000),
            special: Cents::ZERO,
        });
        assert_eq!(
            a.schedule().unwrap().year(2026).unwrap().regular,
            Cents(12_000)
        );

        for (year, value, error) in [
            (2022, 1, AssetError::Opening),
            (2026, 480_001, AssetError::Opening),
            (2026, -1, AssetError::Opening),
            (2031, 100, AssetError::LifeOver),
        ] {
            a.opening = Some(Opening {
                year,
                value: Cents(value),
                special: Cents::ZERO,
            });
            assert_eq!(a.schedule(), Err(error), "{year}, {value}");
        }
        // Written off, but still there: a row for the register.
        a.opening = Some(Opening {
            year: 2031,
            value: Cents::ZERO,
            special: Cents::ZERO,
        });
        let s = a.schedule().unwrap();
        assert_eq!(s.year(2031).unwrap().closing, Cents::ZERO);

        // A special depreciation taken earlier: full parts until 2028.
        let mut b = asset(AssetKind::Other, date(2024, 1, 1), 1_000_000, LINEAR_10);
        b.opening = Some(Opening {
            year: 2026,
            value: Cents(400_000),
            special: Cents(400_000),
        });
        let s = b.schedule().unwrap();
        let years: Vec<_> = s.years().iter().map(|y| y.regular.0).collect();
        assert_eq!(
            years,
            [
                100_000, 100_000, 100_000, 20_000, 20_000, 20_000, 20_000, 20_000
            ]
        );
        b.special = vec![(2026, Cents(1))];
        assert_eq!(
            b.schedule(),
            Err(AssetError::SpecialTooHigh { percent: 40 })
        );

        // Changed before with a special depreciation still running: no figure.
        b.special.clear();
        b.acquired_on = date(2024, 5, 1);
        for (change, error) in [(2025, true), (2026, false), (2027, false)] {
            b.method = declining(120, 2000, Some(change));
            let refused = b.schedule() == Err(AssetError::NotCovered);
            assert_eq!(refused, error, "{change}");
        }

        let mut pool = asset(AssetKind::Pool, date(2024, 3, 1), 50_000, Method::Pool);
        pool.opening = Some(Opening {
            year: 2026,
            value: Cents(30_000),
            special: Cents::ZERO,
        });
        assert_eq!(
            regular(&pool),
            [(2026, 10_000), (2027, 10_000), (2028, 10_000)]
        );
        pool.opening = Some(Opening {
            year: 2029,
            value: Cents(1),
            special: Cents::ZERO,
        });
        assert_eq!(pool.schedule(), Err(AssetError::LifeOver));
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        let day = date(2026, 4, 15);
        let e = |kind, cost, method| asset(kind, day, cost, method).schedule().unwrap_err();
        assert_eq!(e(AssetKind::Other, 0, LINEAR_10), AssetError::Cost);
        assert_eq!(e(AssetKind::Other, -5, LINEAR_10), AssetError::Cost);
        for months in [0, 12, 601] {
            assert_eq!(
                e(AssetKind::Other, 100, Method::Linear { months }),
                AssetError::Life
            );
        }
        assert_eq!(e(AssetKind::Pool, 100, LINEAR_10), AssetError::Kind);
        assert_eq!(e(AssetKind::Other, 100, Method::Pool), AssetError::Kind);
        assert_eq!(e(AssetKind::LowValue, 100, LINEAR_10), AssetError::Kind);
        assert_eq!(
            e(AssetKind::Intangible, 100, declining(120, 3000, None)),
            AssetError::Kind
        );
        for rate in [0, 3001] {
            assert_eq!(
                e(AssetKind::Other, 100, declining(120, rate, None)),
                AssetError::Rate { max: 3000 }
            );
        }
        assert_eq!(
            AssetError::Rate { max: 2307 }.to_string(),
            "Der Prozentsatz ist zu hoch. Erlaubt sind höchstens 23,07 %."
        );
        for change in [2025, 2026, 2037] {
            assert_eq!(
                e(AssetKind::Other, 100, declining(120, 3000, Some(change))),
                AssetError::Change
            );
        }
        let old = asset(
            AssetKind::Other,
            date(2025, 3, 1),
            100,
            declining(120, 2000, None),
        );
        assert_eq!(old.schedule(), Err(AssetError::DecliningNotAllowed));
    }

    #[test]
    fn best_year_for_the_change() {
        // From 2033 on 39 months are left: a year of them is more than 30 %.
        assert_eq!(best_change(date(2026, 4, 15), 120, 3000), Some(2033));
        let sum_until = |change| {
            let s = couch(declining(120, 3000, change)).schedule().unwrap();
            (2026..=2034).fold(0, |sum, y| sum + s.year(y).unwrap().regular.0)
        };
        let best = sum_until(Some(2033));
        for other in [None, Some(2030), Some(2032), Some(2034), Some(2036)] {
            assert!(best >= sum_until(other), "{other:?}");
        }
    }

    prop_compose! {
        fn any_asset()(
            year in 2020i16..2030,
            month in 1i8..=12,
            day in 1i8..=28,
            cost in 1i64..5_000_000,
            months in 13u32..400,
            rate in 1u32..=3000,
            method in 0u8..6,
            change in proptest::option::of(1i16..40),
            special in 0u8..=40,
            special_year in 0i16..5,
        ) -> Asset {
            let acquired_on = date(year, month, day);
            let mut a = asset(AssetKind::Other, acquired_on, cost, Method::Linear { months });
            match method {
                0 | 1 => {}
                2 | 3 => if let Some(max) = highest_rate(AssetKind::Other, acquired_on, months) {
                    let last = a.end_of_life();
                    a.method = declining(
                        months,
                        rate.min(max),
                        change.map(|c| (year + c).min(last)).filter(|y| *y > year),
                    );
                },
                4 => (a.kind, a.method) = (AssetKind::Pool, Method::Pool),
                _ => {
                    a.kind = AssetKind::Car;
                    a.acquired_on = date(2026, month, day);
                    a.method = Method::ElectricCar;
                }
            }
            if method < 4 && special > 0 {
                let amount = cost * i64::from(special.min(special_limit(acquired_on))) / 100;
                if amount > 0 {
                    a.special = vec![(year + special_year, Cents(amount))];
                }
            }
            a
        }
    }

    proptest! {
        /// No cent is lost or invented, whatever the method.
        #[test]
        fn adds_up_to_the_cost(a in any_asset(), disposed in proptest::option::of(0i32..20_000)) {
            let mut a = a;
            if a.kind != AssetKind::Pool {
                a.disposed_on = disposed.map(|d| a.acquired_on + jiff::Span::new().days(d));
            }
            let s = match a.schedule() {
                Ok(s) => s,
                // The special depreciation did not fit into the rest.
                Err(AssetError::SpecialTooHigh { .. } | AssetError::SpecialLost) => return Ok(()),
                Err(e) => return Err(TestCaseError::fail(format!("{e:?}"))),
            };
            prop_assert_eq!(deducted(&s), a.cost);
            let special = s.years().iter().fold(Cents::ZERO, |sum, y| sum + y.special);
            prop_assert_eq!(special, a.special.iter().fold(Cents::ZERO, |sum, (_, c)| sum + *c));
            let mut book = Cents::ZERO;
            for (i, y) in s.years().iter().enumerate() {
                prop_assert_eq!(y.opening, book);
                prop_assert_eq!(y.year, a.acquired_on.year() + i16::try_from(i).unwrap());
                for part in [y.additions, y.regular, y.special, y.disposed, y.closing] {
                    prop_assert!(part >= Cents::ZERO);
                }
                book = y.opening + y.additions - y.regular - y.special - y.disposed;
                prop_assert_eq!(y.closing, book);
            }
            prop_assert_eq!(book, Cents::ZERO);
        }

        /// Full years of the linear method differ by a cent at most.
        #[test]
        fn linear_years_are_equal(cost in 1i64..100_000_000, months in 13u32..=600, month in 1i8..=12) {
            let a = asset(AssetKind::Other, date(2026, month, 1), cost, Method::Linear { months });
            let years = regular(&a);
            let full = &years[1..years.len() - 1];
            if let (Some(min), Some(max)) = (
                full.iter().map(|y| y.1).min(),
                full.iter().map(|y| y.1).max(),
            ) {
                prop_assert!(max - min <= 1, "{min} to {max}");
            }
        }

        /// Whoever takes an asset over with its book value goes on as if the
        /// earlier years had been in the same books.
        #[test]
        fn taking_over_changes_nothing(a in any_asset(), after in 1i16..12) {
            let Ok(whole) = a.schedule() else { return Ok(()) };
            let year = a.acquired_on.year() + after;
            let Some(before) = whole.year(year - 1) else { return Ok(()) };
            let (earlier, later): (Vec<_>, Vec<_>) =
                a.special.iter().copied().partition(|(y, _)| *y < year);
            let taken = Asset {
                opening: Some(Opening {
                    year,
                    value: before.closing,
                    special: earlier.iter().fold(Cents::ZERO, |sum, (_, c)| sum + *c),
                }),
                special: later,
                ..a.clone()
            };
            let s = match taken.schedule() {
                Err(AssetError::NotCovered) => return Ok(()),
                s => s.unwrap(),
            };
            prop_assert_eq!(deducted(&s), before.closing);
            for y in s.years() {
                let same = whole.year(y.year).unwrap();
                prop_assert!((y.regular.0 - same.regular.0).abs() <= 1, "{:?} {:?}", y, same);
                prop_assert_eq!(y.special, same.special);
            }
        }
    }
}
