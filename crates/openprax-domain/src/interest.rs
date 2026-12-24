//! Default interest towards consumers (P4-13; §§ 247, 288 Abs. 1 `BGB`,
//! legal review L-25).

use jiff::ToSpan;
use jiff::civil::{Date, date};

use crate::Cents;

/// `(from, base rate in hundredths of a percent)`, published by the Deutsche
/// Bundesbank. It can change on 1 January and 1 July.
const BASE_RATES: [(Date, i64); 4] = [
    (date(2025, 1, 1), 227),
    (date(2025, 7, 1), 127),
    (date(2026, 7, 1), 152),
    (date(2027, 1, 1), 202),
];

/// Consumers owe 5 percentage points above the base rate.
const ABOVE_BASE: i64 = 500;

/// The day after which the table has no confirmed values: the next possible
/// change after the last entry.
#[must_use]
pub fn rates_known_until() -> Date {
    let (last, _) = BASE_RATES[BASE_RATES.len() - 1];
    let next = last.checked_add(6.months()).expect("within the calendar");
    next.yesterday().expect("within the calendar")
}

/// The yearly rate for a day in hundredths of a percent; `None` outside the
/// table.
#[must_use]
pub fn consumer_rate(day: Date) -> Option<i64> {
    if day > rates_known_until() {
        return None;
    }
    BASE_RATES
        .iter()
        .rev()
        .find(|(from, _)| *from <= day)
        .map(|(_, base)| base + ABOVE_BASE)
}

/// Interest for the days after `default_since` up to and including `until`.
/// `open` is the sum still owed on a day, so part payments count from the day
/// they arrived. Rounded down to the cent. `None` if a rate is not known.
pub fn default_interest(
    default_since: Date,
    until: Date,
    open: impl Fn(Date) -> Cents,
) -> Option<Cents> {
    let mut sum: i128 = 0;
    let mut day = default_since;
    while day < until {
        day = day.tomorrow().ok()?;
        let owed = open(day).max(Cents::ZERO);
        sum += i128::from(owed.0) * i128::from(consumer_rate(day)?);
    }
    // Hundredths of a percent of a year of 365 days.
    i64::try_from(sum / (10_000 * 365)).ok().map(Cents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_follow_the_table() {
        assert_eq!(consumer_rate(date(2024, 12, 31)), None);
        assert_eq!(consumer_rate(date(2026, 6, 30)), Some(627));
        assert_eq!(consumer_rate(date(2026, 7, 1)), Some(652));
        assert_eq!(consumer_rate(date(2027, 1, 1)), Some(702));
        assert_eq!(rates_known_until(), date(2027, 6, 30));
        assert_eq!(consumer_rate(date(2027, 7, 1)), None, "never guessed");
    }

    #[test]
    fn interest_per_day() {
        let full = |_| Cents(100_000);
        // 1,000 € for 73 days (a fifth of a year) at 6.52 %.
        let (from, to) = (date(2026, 9, 1), date(2026, 11, 13));
        assert_eq!(default_interest(from, to, full), Some(Cents(1304)));
        assert_eq!(default_interest(from, from, full), Some(Cents::ZERO));
        assert_eq!(default_interest(to, from, full), Some(Cents::ZERO));
        // Half of it paid after 36 days: 36 full days, 37 with the rest.
        let paid = date(2026, 10, 8);
        let half = |d| Cents(if d < paid { 100_000 } else { 50_000 });
        assert_eq!(default_interest(from, to, half), Some(Cents(973)));
        // Across a change of the rate: 10 days at 6.52 %, 10 at 7.02 %.
        let (from, to) = (date(2026, 12, 21), date(2027, 1, 10));
        assert_eq!(default_interest(from, to, full), Some(Cents(370)));
        assert_eq!(default_interest(from, date(2027, 7, 1), full), None);
        // Paid too much is not a credit.
        assert_eq!(default_interest(from, to, |_| Cents(-5)), Some(Cents::ZERO));
    }
}
