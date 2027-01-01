//! Rules of the profit computation (Einnahmenüberschussrechnung) that need
//! no more than the numbers of a booking or of a year (P7-04, REQ-ACC-9 to
//! REQ-ACC-13).
//!
//! **Rounding.** Every split is computed once, for the part that does not
//! count, halves up; the other part is the difference. So both parts always
//! add up, and an odd cent is never deducted (assumption A-59). Amounts paid
//! back are treated like the payment with the opposite sign, so a reversal
//! undoes a booking exactly.

use std::collections::BTreeMap;

use jiff::civil::{Date, Weekday, date};

use crate::Cents;
use crate::accounting::{Rule, VatRegime};

/// The first year openPrax keeps books for.
pub const FIRST_YEAR: i16 = 2025;

// ---------------------------------------------------------------------------
// The year in which a payment counts
// ---------------------------------------------------------------------------

/// What is needed to know the year of a payment that recurs, such as rent,
/// insurance or the advance VAT payment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recurring {
    /// The day it was due by contract or by law.
    pub due_on: Date,
    /// The year it is paid for.
    pub belongs_to: i16,
    /// An advance VAT payment. Its due day does not move after a weekend.
    pub vat: bool,
    /// VAT paid by a direct debit that was allowed in time counts as paid on
    /// the due day, whenever the tax office collects it.
    pub direct_debit: bool,
}

/// The year a recurring payment is for if nobody says it. VAT that is due by
/// 10 January is never for the year that has just begun.
#[must_use]
pub fn usual_year(due_on: Date, vat: bool) -> i16 {
    let before = vat && due_on.month() == 1 && legal_vat_due_day(due_on).day() <= 10;
    due_on.year() - i16::from(before)
}

/// The year in which a payment counts: the one in which it was made (§ 11
/// Abs. 2 Satz 1 EStG). A recurring one that is due **and** paid shortly
/// before or after the turn of the year counts in the year it belongs to
/// (Satz 2). Shortly means ten days, and 10 January does not move when it is
/// no working day (assumption A-57). The same holds for income (Abs. 1).
///
/// This is not a choice: the law says „gelten als“.
#[must_use]
pub fn year_of(paid_on: Date, recurring: Option<Recurring>) -> i16 {
    let actual = paid_on.year();
    let Some(r) = recurring else {
        return actual;
    };
    let due_on = if r.vat {
        legal_vat_due_day(r.due_on)
    } else {
        r.due_on
    };
    let belongs_to = if r.belongs_to == due_on.year() {
        usual_year(due_on, r.vat)
    } else {
        r.belongs_to
    };
    let collected_later = r.vat
        && r.direct_debit
        && due_on <= paid_on
        && due_on.year() == actual
        && paid_on.month() == 1;
    let counted_on = if collected_later { due_on } else { paid_on };
    match (turn_of_year(due_on), turn_of_year(counted_on)) {
        // The year that ends and the one that begins.
        (Some(due), Some(paid)) if due == paid && [due - 1, due].contains(&belongs_to) => {
            belongs_to
        }
        _ => actual,
    }
}

/// Whether the year it is paid for decides where a recurring payment counts.
#[must_use]
pub fn year_decides(paid_on: Date, due_on: Date) -> bool {
    turn_of_year(paid_on).is_some_and(|turn| turn_of_year(due_on) == Some(turn))
}

/// The year that begins, for the days from 22 December to 10 January.
fn turn_of_year(day: Date) -> Option<i16> {
    match (day.month(), day.day()) {
        (12, 22..) => Some(day.year() + 1),
        (1, ..=10) => Some(day.year()),
        _ => None,
    }
}

/// VAT is due on the 10th (§ 18 Abs. 1 UStG). For the year in which it counts
/// the later day after a weekend does not matter (BFH X R 44/16).
#[must_use]
pub fn legal_vat_due_day(due_on: Date) -> Date {
    let tenth = date(due_on.year(), due_on.month(), 10);
    let moved = match tenth.weekday() {
        Weekday::Saturday => due_on.day() <= 12,
        Weekday::Sunday => due_on.day() <= 11,
        _ => false,
    };
    if due_on > tenth && moved {
        tenth
    } else {
        due_on
    }
}

// ---------------------------------------------------------------------------
// Splitting an amount
// ---------------------------------------------------------------------------

/// `percent` of an amount, to the nearest cent, halves away from zero.
fn percent_of(amount: Cents, percent: u8) -> Cents {
    let doubled = 2 * i128::from(amount.0) * i128::from(percent.min(100));
    let rounded = (doubled + doubled.signum() * 100) / 200;
    Cents(i64::try_from(rounded).expect("a part of an amount"))
}

/// The private part of an amount that is used for the practice and at home
/// (REQ-ACC-10). It never reaches the Anlage EÜR.
#[must_use]
pub fn private_part(amount: Cents, percent: u8) -> Cents {
    percent_of(amount, percent)
}

/// Of entertainment only 70 % count (§ 4 Abs. 5 Satz 1 Nr. 2 EStG).
const ENTERTAINMENT_LOST: u8 = 30;

/// How the parts of a booked line count. They add up to the gross amount.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shares {
    /// Goes to the line of its category.
    pub main: Cents,
    /// Goes to the column „nicht abziehbar“.
    pub not_deductible: Cents,
    /// VAT with a line of its own: input tax that is deducted, or VAT received
    /// with income.
    pub vat: Cents,
    pub private: Cents,
}

/// Splits a line. `vat` is the part of `gross` that gets its own line; it
/// belongs to the business part only.
///
/// Gifts are left whole here, because the limit is one of the year: see
/// [`gifts`].
#[must_use]
pub fn shares(rule: Rule, gross: Cents, private: Cents, vat: Cents) -> Shares {
    let business = gross - private - vat;
    let not_deductible = if rule == Rule::Entertainment {
        percent_of(business, ENTERTAINMENT_LOST)
    } else {
        Cents::ZERO
    };
    Shares {
        main: business - not_deductible,
        not_deductible,
        vat,
        private,
    }
}

// ---------------------------------------------------------------------------
// Limits
// ---------------------------------------------------------------------------

/// What a practice does with small assets of a year. One choice for all of
/// them (§ 6 Abs. 2a Satz 5 EStG).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmallAssets {
    /// Up to 800 € at once.
    AtOnce,
    /// Up to 250 € at once, more than that and up to 1,000 € into the
    /// Sammelposten.
    Pool,
}

impl SmallAssets {
    /// As stored in the database.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::AtOnce => "at_once",
            Self::Pool => "pool",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        [Self::AtOnce, Self::Pool]
            .into_iter()
            .find(|c| c.code() == code)
    }
}

/// What the practice has answered about a year. `None`: not answered yet,
/// which is never taken for a yes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YearAnswers {
    pub vat_regime: Option<VatRegime>,
    /// Whether input tax is deducted at all. A small business cannot.
    pub input_tax: Option<bool>,
    pub small_assets: Option<SmallAssets>,
    /// Answers that only the year page needs, by the key of the question.
    pub other: BTreeMap<String, String>,
}

impl YearAnswers {
    #[must_use]
    pub fn deducts_input_tax(&self) -> bool {
        self.vat_regime == Some(VatRegime::Regular) && self.input_tax == Some(true)
    }
}

/// Net price of one piece.
const AT_ONCE_UP_TO: Cents = Cents(80_000);
const POOL_ABOVE: Cents = Cents(25_000);
const POOL_UP_TO: Cents = Cents(100_000);

/// Where an asset goes, by the net price of one piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmallAssetClass {
    LowValue,
    Pool,
    /// Has to be written off over its life.
    Asset,
}

/// `net` is the price of all pieces together without VAT, also if the VAT is
/// not deducted (R 9b Abs. 2 EStR, REQ-ACC-13).
#[must_use]
pub fn small_asset_class(net: Cents, pieces: u32, choice: SmallAssets) -> SmallAssetClass {
    let up_to = |limit: Cents| i128::from(net.0) <= i128::from(limit.0) * i128::from(pieces.max(1));
    match choice {
        SmallAssets::AtOnce if up_to(AT_ONCE_UP_TO) => SmallAssetClass::LowValue,
        SmallAssets::Pool if up_to(POOL_ABOVE) => SmallAssetClass::LowValue,
        SmallAssets::Pool if up_to(POOL_UP_TO) => SmallAssetClass::Pool,
        _ => SmallAssetClass::Asset,
    }
}

/// Whether something written off at once has to be in a register with its day
/// and cost (§ 6 Abs. 2 Satz 4 EStG). A refund has a negative price and counts
/// by its amount.
#[must_use]
pub fn is_listed(net: Cents, pieces: u32) -> bool {
    i128::from(net.0).abs() > i128::from(POOL_ABOVE.0) * i128::from(pieces.max(1))
}

/// Interest beyond this needs the computation of excess withdrawals (§ 4
/// Abs. 4a EStG), which openPrax does not do.
const OTHER_INTEREST_UP_TO: Cents = Cents(205_000);

/// The interest of a year that counts, `None` if that cannot be said
/// (REQ-ACC-16).
#[must_use]
pub fn other_interest(sum: Cents) -> Option<Cents> {
    (sum <= OTHER_INTEREST_UP_TO).then_some(sum)
}

/// Per person and year (§ 4 Abs. 5 Satz 1 Nr. 1 EStG).
const GIFTS_UP_TO: Cents = Cents(5_000);

/// One gift to a business friend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gift {
    pub recipient: String,
    /// What it really cost: without the input tax that was deducted.
    pub cost: Cents,
    pub input_tax: Cents,
}

/// The gifts of a year to one person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gifts {
    pub recipient: String,
    pub cost: Cents,
    /// All of it or nothing: the limit is a Freigrenze.
    pub deductible: bool,
    /// Input tax was deducted that is lost now (§ 15 Abs. 1a UStG). The
    /// amounts have to be corrected before there is a figure.
    pub input_tax_to_correct: Cents,
}

/// Small differences in writing a name do not make another person.
fn name_key(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl Gifts {
    /// Whether these are the gifts to somebody of that name.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        name_key(&self.recipient) == name_key(name)
    }
}

/// Adds up the gifts of a year per person.
#[must_use]
pub fn gifts(year: &[Gift]) -> Vec<Gifts> {
    let mut people: Vec<(String, Gifts)> = Vec::new();
    for g in year {
        let k = name_key(&g.recipient);
        let i = people.iter().position(|(other, _)| *other == k);
        let i = i.unwrap_or_else(|| {
            let empty = Gifts {
                recipient: g.recipient.trim().to_owned(),
                cost: Cents::ZERO,
                deductible: true,
                input_tax_to_correct: Cents::ZERO,
            };
            people.push((k, empty));
            people.len() - 1
        });
        let sum = &mut people[i].1;
        sum.cost = sum.cost + g.cost;
        sum.input_tax_to_correct = sum.input_tax_to_correct + g.input_tax;
    }
    for (_, sum) in &mut people {
        sum.deductible = sum.cost <= GIFTS_UP_TO;
        if sum.deductible {
            sum.input_tax_to_correct = Cents::ZERO;
        }
    }
    people.into_iter().map(|(_, sum)| sum).collect()
}

// ---------------------------------------------------------------------------
// Flat rates of a year
// ---------------------------------------------------------------------------

/// The flat rates of a year. They are laid down by law and change with it, so
/// a year without an entry has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlatRates {
    /// Commuting: per kilometre of distance up to the 20th, and from the 21st
    /// on (§ 4 Abs. 5 Satz 1 Nr. 6, § 9 Abs. 1 Satz 3 Nr. 4 EStG).
    commuting: (Cents, Cents),
}

/// Without a car of one's own (§ 9 Abs. 1 Satz 3 Nr. 4 Satz 2 EStG).
pub(crate) const COMMUTING_UP_TO: Cents = Cents(450_000);
/// § 9 Abs. 1 Satz 3 Nr. 4a EStG with § 5 Abs. 2 BRKG.
const PRIVATE_CAR_PER_KM: Cents = Cents(30);
/// § 4 Abs. 5 Satz 1 Nr. 6b EStG: 1,260 € a year, a twelfth per month.
const HOME_OFFICE_PER_MONTH: Cents = Cents(10_500);
/// § 4 Abs. 5 Satz 1 Nr. 6c EStG.
const HOME_OFFICE_PER_DAY: Cents = Cents(600);
const HOME_OFFICE_UP_TO: Cents = Cents(126_000);
/// § 4 Abs. 5 Satz 1 Nr. 5, § 9 Abs. 4a EStG.
const MEALS_FULL_DAY: Cents = Cents(2_800);
const MEALS_PART_OF_DAY: Cents = Cents(1_400);
/// 20 % and 40 % of the rate of a full day for meals that were provided.
const BREAKFAST: Cents = Cents(560);
const LUNCH_OR_DINNER: Cents = Cents(1_120);

/// The flat rates of a year, `None` if they were not checked for it.
///
/// Checked in the law as in force on 24 December 2026, for 2027 on 1 January
/// 2027 (A-100). The rate for commuting is the only one that differs between the
/// years.
#[must_use]
pub fn flat_rates(year: i16) -> Option<FlatRates> {
    let commuting = match year {
        2025 => (Cents(30), Cents(38)),
        2026 | 2027 => (Cents(38), Cents(38)),
        _ => return None,
    };
    Some(FlatRates { commuting })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Away {
    /// 24 hours.
    FullDay,
    /// More than 8 hours, or a day of travel with a night away.
    PartOfDay,
}

/// A day of a business trip within Germany.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MealDay {
    pub away: Away,
    /// Meals that were provided or are part of another bill.
    pub breakfast: bool,
    pub lunch: bool,
    pub dinner: bool,
}

impl FlatRates {
    /// The way between home and practice. `distance` is the shortest way in
    /// full kilometres, one direction. `None` if the number is out of range.
    #[must_use]
    pub fn commuting(&self, days: u32, distance: u32, own_car: bool) -> Option<Cents> {
        let (near, far) = self.commuting;
        let per_day =
            near.checked_mul(distance.min(20))? + far.checked_mul(distance.saturating_sub(20))?;
        let sum = per_day.checked_mul(days)?;
        (days <= 366).then_some(if own_car {
            sum
        } else {
            sum.min(COMMUTING_UP_TO)
        })
    }

    /// Business trips with a private car, in full kilometres.
    #[must_use]
    pub fn private_car(&self, kilometres: u32) -> Option<Cents> {
        PRIVATE_CAR_PER_KM.checked_mul(kilometres)
    }

    /// For the months in which the home office is the centre of all work.
    #[must_use]
    pub fn home_office_months(&self, months: u32) -> Option<Cents> {
        HOME_OFFICE_PER_MONTH
            .checked_mul(months)
            .filter(|_| months <= 12)
    }

    /// For the days on which most of the work was done at home. Not for the
    /// months counted in [`Self::home_office_months`].
    #[must_use]
    pub fn home_office_days(&self, days: u32) -> Option<Cents> {
        let sum = HOME_OFFICE_PER_DAY.checked_mul(days)?;
        (days <= 366).then_some(sum.min(HOME_OFFICE_UP_TO))
    }

    #[must_use]
    pub fn meals(&self, days: &[MealDay]) -> Cents {
        days.iter().fold(Cents::ZERO, |sum, d| {
            let mut day = match d.away {
                Away::FullDay => MEALS_FULL_DAY,
                Away::PartOfDay => MEALS_PART_OF_DAY,
            };
            for (provided, cut) in [
                (d.breakfast, BREAKFAST),
                (d.lunch, LUNCH_OR_DINNER),
                (d.dinner, LUNCH_OR_DINNER),
            ] {
                if provided {
                    day = (day - cut).max(Cents::ZERO);
                }
            }
            sum + day
        })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn rent(due_on: Date, belongs_to: i16) -> Recurring {
        Recurring {
            due_on,
            belongs_to,
            vat: false,
            direct_debit: false,
        }
    }

    fn vat(due_on: Date, belongs_to: i16) -> Recurring {
        Recurring {
            vat: true,
            direct_debit: true,
            ..rent(due_on, belongs_to)
        }
    }

    fn vat_by_transfer(due_on: Date, belongs_to: i16) -> Recurring {
        Recurring {
            direct_debit: false,
            ..vat(due_on, belongs_to)
        }
    }

    /// BFH X R 44/16, A-57: what the tax office names after a weekend does not
    /// move the year, whatever the way of payment.
    #[test]
    fn vat_by_transfer_has_to_arrive_by_the_tenth() {
        for due in [date(2027, 1, 10), date(2027, 1, 11)] {
            for belongs_to in [2026, 2027] {
                let r = vat_by_transfer(due, belongs_to);
                assert_eq!(year_of(date(2027, 1, 8), Some(r)), 2026);
                assert_eq!(year_of(date(2027, 1, 10), Some(r)), 2026);
                assert_eq!(year_of(date(2027, 1, 11), Some(r)), 2027);
                // Paid in advance, in the year it is for.
                assert_eq!(year_of(date(2026, 12, 28), Some(r)), 2026);
            }
        }
        // VAT of an older year is not the regular payment.
        let old = vat_by_transfer(date(2027, 1, 5), 2025);
        assert_eq!(year_of(date(2027, 1, 5), Some(old)), 2027);
        assert_eq!(usual_year(date(2027, 1, 11), true), 2026);
        assert_eq!(usual_year(date(2027, 1, 12), true), 2027);
        assert_eq!(usual_year(date(2027, 2, 10), true), 2027);
        assert_eq!(usual_year(date(2027, 1, 3), false), 2027);
        assert!(year_decides(date(2026, 12, 22), date(2027, 1, 10)));
        assert!(!year_decides(date(2027, 1, 10), date(2027, 1, 11)));
        assert!(!year_decides(date(2026, 1, 10), date(2026, 12, 22)));
    }

    #[test]
    fn payments_count_when_they_are_made() {
        assert_eq!(year_of(date(2026, 12, 31), None), 2026);
        assert_eq!(year_of(date(2027, 1, 1), None), 2027);
        // Recurring, but in the middle of the year.
        let r = rent(date(2026, 6, 1), 2025);
        assert_eq!(year_of(date(2026, 6, 3), Some(r)), 2026);
    }

    /// REQ-ACC-9.
    #[test]
    fn ten_days_around_the_turn_of_the_year() {
        for (paid, due, belongs_to, counts_in, why) in [
            (
                (2026, 12, 28),
                (2027, 1, 1),
                2027,
                2027,
                "January in advance",
            ),
            ((2027, 1, 5), (2026, 12, 31), 2026, 2026, "December, late"),
            ((2027, 1, 10), (2026, 12, 22), 2026, 2026, "the last days"),
            ((2027, 1, 11), (2026, 12, 31), 2026, 2027, "paid too late"),
            ((2026, 12, 21), (2027, 1, 1), 2027, 2026, "paid too early"),
            ((2027, 1, 5), (2026, 12, 21), 2026, 2027, "due too early"),
            ((2026, 12, 28), (2027, 1, 11), 2027, 2026, "due too late"),
            ((2027, 1, 5), (2027, 1, 1), 2027, 2027, "nothing to move"),
            ((2027, 1, 5), (2027, 1, 1), 2025, 2027, "an older year"),
            (
                (2026, 12, 28),
                (2026, 1, 5),
                2025,
                2026,
                "due a year before",
            ),
        ] {
            let day = |(y, m, d)| date(y, m, d);
            let r = rent(day(due), belongs_to);
            assert_eq!(year_of(day(paid), Some(r)), counts_in, "{why}");
        }
    }

    /// The advance payment for December, due on 10 January.
    #[test]
    fn vat_by_direct_debit_counts_on_the_due_day() {
        let due = date(2027, 1, 10);
        for day in 1..=31 {
            assert_eq!(
                year_of(date(2027, 1, day), Some(vat(due, 2026))),
                2026,
                "{day}"
            );
        }
        assert_eq!(year_of(date(2027, 2, 1), Some(vat(due, 2026))), 2027);
        // A transfer has to arrive in time.
        assert_eq!(year_of(date(2027, 1, 12), Some(rent(due, 2026))), 2027);
        // 10 January 2027 is a Sunday; the tax office names the 11th.
        assert_eq!(due.weekday(), Weekday::Sunday);
        let moved = date(2027, 1, 11);
        assert_eq!(year_of(date(2027, 1, 13), Some(vat(moved, 2026))), 2026);
        assert_eq!(legal_vat_due_day(moved), due);
        assert_eq!(legal_vat_due_day(date(2027, 1, 12)), date(2027, 1, 12));
        assert_eq!(legal_vat_due_day(date(2026, 1, 12)), date(2026, 1, 10));
        assert_eq!(legal_vat_due_day(date(2025, 1, 11)), date(2025, 1, 11));
        assert_eq!(legal_vat_due_day(date(2026, 1, 9)), date(2026, 1, 9));
    }

    #[test]
    fn private_share() {
        // REQ-ACC-10: 50.00 € with 30 % private use.
        let private = private_part(Cents(5_000), 30);
        assert_eq!(private, Cents(1_500));
        let s = shares(Rule::Plain, Cents(5_000), private, Cents::ZERO);
        assert_eq!((s.main, s.private), (Cents(3_500), Cents(1_500)));
        // The odd cent is private.
        assert_eq!(private_part(Cents(1_001), 50), Cents(501));
        assert_eq!(private_part(Cents(-1_001), 50), Cents(-501));
        assert_eq!(private_part(Cents(99), 0), Cents::ZERO);
        assert_eq!(private_part(Cents(99), 100), Cents(99));
    }

    #[test]
    fn entertainment_counts_to_seventy_percent() {
        let s = shares(Rule::Entertainment, Cents(10_000), Cents::ZERO, Cents::ZERO);
        assert_eq!((s.main, s.not_deductible), (Cents(7_000), Cents(3_000)));
        // The input tax is deducted in full (§ 15 Abs. 1a Satz 2 UStG).
        let s = shares(
            Rule::Entertainment,
            Cents(11_900),
            Cents::ZERO,
            Cents(1_900),
        );
        assert_eq!(
            (s.main, s.not_deductible, s.vat),
            (Cents(7_000), Cents(3_000), Cents(1_900))
        );
        let s = shares(Rule::Entertainment, Cents(5), Cents::ZERO, Cents::ZERO);
        assert_eq!(
            (s.main, s.not_deductible),
            (Cents(3), Cents(2)),
            "1.5 cents lost"
        );
        let s = shares(Rule::Plain, Cents(10_000), Cents::ZERO, Cents::ZERO);
        assert_eq!((s.main, s.not_deductible), (Cents(10_000), Cents::ZERO));
    }

    /// REQ-ACC-13: 952.00 € gross are 800.00 € net.
    #[test]
    fn small_assets() {
        use crate::billing::contained_tax;
        use SmallAssetClass::{Asset, LowValue, Pool};
        let net = |gross: i64| Cents(gross) - contained_tax(Cents(gross), 19);
        let class = |net, pieces, choice| small_asset_class(net, pieces, choice);
        assert_eq!(class(net(95_200), 1, SmallAssets::AtOnce), LowValue);
        assert_eq!(class(net(95_300), 1, SmallAssets::AtOnce), Asset);
        assert_eq!(class(Cents(80_001), 1, SmallAssets::AtOnce), Asset);
        assert_eq!(class(Cents(160_000), 2, SmallAssets::AtOnce), LowValue);
        assert_eq!(class(Cents(160_001), 2, SmallAssets::AtOnce), Asset);
        for (net, expected) in [
            (25_000, LowValue),
            (25_001, Pool),
            (80_000, Pool),
            (100_000, Pool),
            (100_001, Asset),
        ] {
            assert_eq!(class(Cents(net), 1, SmallAssets::Pool), expected, "{net}");
        }
        assert_eq!(
            class(Cents(80_001), 0, SmallAssets::AtOnce),
            Asset,
            "no division by zero"
        );
    }

    /// § 6 Abs. 2 Satz 4 EStG: „250 Euro übersteigt“.
    #[test]
    fn small_assets_with_a_register() {
        assert!(!is_listed(Cents(25_000), 1));
        assert!(is_listed(Cents(25_001), 1));
        assert!(!is_listed(Cents(50_000), 2));
        assert!(is_listed(Cents(-25_001), 1), "a refund");
        assert!(is_listed(Cents(25_001), 0), "no division by zero");
    }

    #[test]
    fn gifts_count_per_person_and_year() {
        let gift = |recipient: &str, cost, input_tax| Gift {
            recipient: recipient.into(),
            cost: Cents(cost),
            input_tax: Cents(input_tax),
        };
        let sums = gifts(&[
            gift("Praxis Beispiel", 3_000, 570),
            gift("Kim Muster", 5_000, 0),
            gift(" praxis  beispiel ", 2_001, 0),
            gift("Alex Probe", 5_000, 950),
        ]);
        assert_eq!(sums.len(), 3);
        assert_eq!(sums[0].recipient, "Praxis Beispiel");
        assert_eq!((sums[0].cost, sums[0].deductible), (Cents(5_001), false));
        assert_eq!(sums[0].input_tax_to_correct, Cents(570));
        assert_eq!((sums[1].cost, sums[1].deductible), (Cents(5_000), true));
        assert_eq!(
            (sums[2].deductible, sums[2].input_tax_to_correct),
            (true, Cents::ZERO)
        );
        // A gift that was sent back.
        let sums = gifts(&[gift("Kim Muster", 6_000, 0), gift("Kim Muster", -6_000, 0)]);
        assert_eq!((sums[0].cost, sums[0].deductible), (Cents::ZERO, true));
    }

    #[test]
    fn interest_above_the_limit_has_no_figure() {
        assert_eq!(other_interest(Cents(205_000)), Some(Cents(205_000)));
        assert_eq!(other_interest(Cents(205_001)), None);
    }

    #[test]
    fn flat_rates_only_for_checked_years() {
        for year in [2024, 2028] {
            assert_eq!(flat_rates(year), None, "{year}");
        }
        let (old, new) = (flat_rates(2025).unwrap(), flat_rates(2026).unwrap());
        assert_eq!(flat_rates(2027), Some(new));
        // 25 km on 200 days: 200 × (20 × 0.30 + 5 × 0.38) and 200 × 25 × 0.38.
        assert_eq!(old.commuting(200, 25, true), Some(Cents(158_000)));
        assert_eq!(new.commuting(200, 25, true), Some(Cents(190_000)));
        assert_eq!(new.commuting(220, 100, true), Some(Cents(836_000)));
        assert_eq!(new.commuting(220, 100, false), Some(Cents(450_000)));
        assert_eq!(new.commuting(367, 1, true), None);
        assert_eq!(new.private_car(1_234), Some(Cents(37_020)));
    }

    #[test]
    fn home_office() {
        let r = flat_rates(2026).unwrap();
        assert_eq!(r.home_office_months(12), Some(Cents(126_000)));
        assert_eq!(r.home_office_months(7), Some(Cents(73_500)));
        assert_eq!(r.home_office_months(13), None);
        assert_eq!(r.home_office_days(100), Some(Cents(60_000)));
        assert_eq!(r.home_office_days(210), Some(Cents(126_000)));
        assert_eq!(r.home_office_days(300), Some(Cents(126_000)));
        assert_eq!(r.home_office_days(367), None);
    }

    #[test]
    fn meals() {
        let r = flat_rates(2026).unwrap();
        let part = MealDay {
            away: Away::PartOfDay,
            breakfast: false,
            lunch: false,
            dinner: false,
        };
        let full = MealDay {
            away: Away::FullDay,
            ..part
        };
        assert_eq!(r.meals(&[part, full, part]), Cents(5_600));
        let breakfast = MealDay {
            breakfast: true,
            ..full
        };
        assert_eq!(r.meals(&[breakfast]), Cents(2_240));
        let all = MealDay {
            lunch: true,
            dinner: true,
            ..breakfast
        };
        assert_eq!(r.meals(&[all]), Cents::ZERO);
        // Never below zero, so one day does not take from another.
        let conference = MealDay {
            lunch: true,
            dinner: true,
            ..part
        };
        assert_eq!(r.meals(&[conference, part]), Cents(1_400));
        assert_eq!(r.meals(&[]), Cents::ZERO);
    }

    proptest! {
        #[test]
        fn no_cent_is_lost(
            gross in -100_000_000i64..100_000_000,
            percent in 0u8..=100,
            vat_share in 0u8..=19,
            entertainment: bool,
        ) {
            let rule = if entertainment { Rule::Entertainment } else { Rule::Plain };
            let split = |gross: i64| {
                let private = private_part(Cents(gross), percent);
                let vat = percent_of(Cents(gross) - private, vat_share);
                shares(rule, Cents(gross), private, vat)
            };
            let s = split(gross);
            prop_assert_eq!(s.main + s.not_deductible + s.vat + s.private, Cents(gross));
            for part in [s.main, s.not_deductible, s.vat, s.private] {
                prop_assert!(part.0.signum() * gross.signum() >= 0);
                prop_assert!(part.0.abs() <= gross.abs());
            }
            // A reversal undoes every part.
            let r = split(-gross);
            prop_assert_eq!(s.main + r.main, Cents::ZERO);
            prop_assert_eq!(s.not_deductible + r.not_deductible, Cents::ZERO);
            prop_assert_eq!(s.private + r.private, Cents::ZERO);
        }

        /// A payment never counts in a year that is not next to it.
        #[test]
        fn at_most_one_year_away(
            paid in 0i32..2_000, due in 0i32..2_000, belongs_to in 2024i16..2033, vat: bool,
            direct_debit: bool,
        ) {
            let day = |n| date(2025, 1, 1) + jiff::Span::new().days(n);
            let r = Recurring {
                due_on: day(due),
                belongs_to,
                vat,
                direct_debit,
            };
            let year = year_of(day(paid), Some(r));
            let actual = day(paid).year();
            prop_assert!((year - actual).abs() <= 1);
            if year != actual && !vat {
                prop_assert_eq!(year, belongs_to);
            }
        }
    }
}
