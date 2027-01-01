//! Figures about the practice without figures about a person (P7-24).
//!
//! On paper and in files a group of fewer than [`SMALLEST_GROUP`] patients is
//! not shown (REQ-STAT-3): who knows that one patient had a rare treatment
//! would otherwise read off what it cost.

use std::collections::HashSet;

use jiff::civil::Date;

use crate::Cents;

/// Our own choice; there is no legal minimum (L-42).
pub const SMALLEST_GROUP: usize = 5;

/// What belongs together, for example a service.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Group {
    pub label: String,
    /// How often.
    pub count: i64,
    pub amount: Cents,
    /// Their numbers, only to count them.
    pub patients: HashSet<i64>,
}

impl Group {
    fn add(&mut self, other: &Self) {
        self.count += other.count;
        self.amount = self.amount + other.amount;
        self.patients.extend(&other.patients);
    }

    fn is_small(&self) -> bool {
        self.patients.len() < SMALLEST_GROUP
    }
}

/// Sums up the groups; the label stays empty.
#[must_use]
pub fn total(groups: &[Group]) -> Group {
    groups.iter().fold(Group::default(), |mut sum, g| {
        sum.add(g);
        sum
    })
}

/// The `most` most frequent groups, and the sum of the others if there are
/// any.
#[must_use]
pub fn most_frequent(mut groups: Vec<Group>, most: usize) -> (Vec<Group>, Option<Group>) {
    groups.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.label.cmp(&b.label)));
    let rest = groups.split_off(most.min(groups.len()));
    let others = (!rest.is_empty()).then(|| total(&rest));
    (groups, others)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Figures {
    pub count: i64,
    pub amount: Cents,
    pub patients: usize,
}

impl From<&Group> for Figures {
    fn from(g: &Group) -> Self {
        Self {
            count: g.count,
            amount: g.amount,
            patients: g.patients.len(),
        }
    }
}

/// How a group appears on paper and in files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Figures(Figures),
    /// Fewer than [`SMALLEST_GROUP`] patients; part of the others.
    Small,
    /// Large enough, but part of the others all the same: otherwise a small
    /// group would be the difference between two figures.
    WithOthers,
}

/// Groups as they may leave the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub rows: Vec<(String, Shown)>,
    pub others: Option<Figures>,
}

/// Hides what is too small. `others` are groups that have no row of their own.
/// `None` if there are too few patients to show anything.
#[must_use]
pub fn publish(groups: &[Group], others: Option<Group>) -> Option<Published> {
    let mut hidden: Vec<bool> = groups.iter().map(Group::is_small).collect();
    let nothing_hidden = !hidden.contains(&true) && others.as_ref().is_none_or(|o| !o.is_small());
    if nothing_hidden {
        return Some(Published {
            rows: groups
                .iter()
                .map(|g| (g.label.clone(), Shown::Figures(g.into())))
                .collect(),
            others: others.as_ref().map(Figures::from),
        });
    }
    let mut rest = others.unwrap_or_default();
    for (g, _) in groups.iter().zip(&hidden).filter(|(_, h)| **h) {
        rest.add(g);
    }
    // The others are a group like any other. The smallest of the rest joins
    // them until there are enough patients.
    while rest.is_small() {
        let next = (0..groups.len())
            .filter(|n| !hidden[*n])
            .min_by_key(|n| groups[*n].patients.len())?;
        hidden[next] = true;
        rest.add(&groups[next]);
    }
    let row = |(g, hidden): (&Group, &bool)| {
        let shown = match (hidden, g.is_small()) {
            (false, _) => Shown::Figures(g.into()),
            (true, true) => Shown::Small,
            (true, false) => Shown::WithOthers,
        };
        (g.label.clone(), shown)
    };
    Some(Published {
        rows: groups.iter().zip(&hidden).map(row).collect(),
        others: Some((&rest).into()),
    })
}

/// Numbers of patients, for example per month, as they may leave the program:
/// `None` stands for „unter 5“. The sum only if nothing is hidden, because it
/// would tell a single hidden number.
#[must_use]
pub fn publish_counts(counts: &[usize]) -> (Vec<Option<usize>>, Option<usize>) {
    let shown: Vec<_> = counts
        .iter()
        .map(|n| (*n == 0 || *n >= SMALLEST_GROUP).then_some(*n))
        .collect();
    let sum = shown.iter().copied().sum();
    (shown, sum)
}

/// How long something is overdue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Age {
    NotDue,
    Days30,
    Days60,
    Days90,
    Older,
}

impl Age {
    pub const ALL: [Self; 5] = [
        Self::NotDue,
        Self::Days30,
        Self::Days60,
        Self::Days90,
        Self::Older,
    ];

    /// On the day itself it is not overdue.
    #[must_use]
    pub fn of(due: Date, today: Date) -> Self {
        match (today - due).get_days() {
            ..=0 => Self::NotDue,
            1..=30 => Self::Days30,
            31..=60 => Self::Days60,
            61..=90 => Self::Days90,
            _ => Self::Older,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::NotDue => "Noch nicht fällig",
            Self::Days30 => "Bis 30 Tage überfällig",
            Self::Days60 => "31 bis 60 Tage überfällig",
            Self::Days90 => "61 bis 90 Tage überfällig",
            Self::Older => "Länger überfällig",
        }
    }
}

/// The value in the middle; between two values the higher one.
#[must_use]
pub fn median(mut values: Vec<i32>) -> Option<i32> {
    values.sort_unstable();
    values.get(values.len() / 2).copied()
}

/// The day on which `gross` was reached by payments in the order of their day.
#[must_use]
pub fn paid_on(gross: Cents, payments: &[(Date, Cents)]) -> Option<Date> {
    let mut sorted = payments.to_vec();
    sorted.sort_by_key(|(day, _)| *day);
    let sum = sorted.iter().fold(Cents::ZERO, |s, (_, c)| s + *c);
    if gross <= Cents::ZERO || sum < gross {
        return None;
    }
    // From the end: after a refund it is paid when the rest came.
    let mut left = sum;
    for (day, amount) in sorted.iter().rev() {
        left = left - *amount;
        if left < gross {
            return Some(*day);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use proptest::prelude::*;

    use super::*;

    fn group(label: &str, count: i64, amount: i64, patients: std::ops::Range<i64>) -> Group {
        Group {
            label: label.into(),
            count,
            amount: Cents(amount),
            patients: patients.collect(),
        }
    }

    fn figures(count: i64, amount: i64, patients: usize) -> Figures {
        Figures {
            count,
            amount: Cents(amount),
            patients,
        }
    }

    #[test]
    fn req_stat_3_small_groups_join_the_others() {
        let groups = [
            group("Akupunktur", 30, 3_000, 0..20),
            group("Massage", 9, 900, 0..6),
            group("Beratung", 12, 1_200, 0..12),
            group("Selten", 1, 777, 3..4),
        ];
        // One small group alone would be the others: the next one joins it.
        let p = publish(&groups, None).unwrap();
        let shown: Vec<_> = p.rows.iter().map(|(_, s)| *s).collect();
        assert_eq!(
            shown,
            [
                Shown::Figures(figures(30, 3_000, 20)),
                Shown::WithOthers,
                Shown::Figures(figures(12, 1_200, 12)),
                Shown::Small,
            ]
        );
        assert_eq!(p.others, Some(figures(10, 1_677, 6)));

        let p = publish(&groups[..3], None).unwrap();
        assert!(p.others.is_none() && p.rows.iter().all(|(_, s)| matches!(s, Shown::Figures(_))));
        // The others can be too small by themselves.
        let p = publish(&groups[..3], Some(group("", 2, 5, 90..92))).unwrap();
        assert_eq!(p.others, Some(figures(11, 905, 8)));
        assert_eq!(p.rows[1].1, Shown::WithOthers);
        // Two small groups with the same patients are no larger together.
        let same = [group("a", 1, 1, 0..4), group("b", 1, 1, 0..4)];
        assert_eq!(publish(&same, None), None);
        assert!(publish(&[], None).unwrap().rows.is_empty());
    }

    #[test]
    fn counts_of_a_few_are_hidden() {
        assert_eq!(
            publish_counts(&[0, 4, 5, 12]),
            (vec![Some(0), None, Some(5), Some(12)], None)
        );
        assert_eq!(publish_counts(&[0, 5]), (vec![Some(0), Some(5)], Some(5)));
    }

    #[test]
    fn the_most_frequent_come_first() {
        let list = vec![
            group("b", 2, 10, 0..2),
            group("c", 9, 20, 0..3),
            group("a", 2, 30, 5..6),
        ];
        let (top, rest) = most_frequent(list.clone(), 2);
        let labels: Vec<_> = top.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, ["c", "a"]);
        assert_eq!(rest.unwrap().amount, Cents(10));
        assert_eq!(most_frequent(list, 3).1, None);
    }

    #[test]
    fn ages_and_the_median() {
        let due = date(2026, 1, 1);
        let on = |n| Age::of(due, due.checked_add(jiff::Span::new().days(n)).unwrap());
        assert_eq!(
            [-5, 0, 1, 30, 31, 60, 61, 90, 91, 400].map(on),
            [
                Age::NotDue,
                Age::NotDue,
                Age::Days30,
                Age::Days30,
                Age::Days60,
                Age::Days60,
                Age::Days90,
                Age::Days90,
                Age::Older,
                Age::Older
            ]
        );
        assert_eq!(median(vec![]), None);
        assert_eq!(median(vec![9, 1, 3]), Some(3));
        assert_eq!(median(vec![1, 9]), Some(9));
    }

    #[test]
    fn an_invoice_is_paid_when_the_last_part_came() {
        let d = |n| date(2026, 3, n);
        let paid = |list: &[(i8, i64)]| {
            let list: Vec<_> = list.iter().map(|(n, c)| (d(*n), Cents(*c))).collect();
            paid_on(Cents(100), &list)
        };
        assert_eq!(paid(&[(5, 60), (2, 40)]), Some(d(5)));
        assert_eq!(paid(&[(2, 100), (9, 20)]), Some(d(2)), "too much later");
        assert_eq!(paid(&[(2, 99)]), None);
        assert_eq!(paid(&[(2, 100), (3, -100), (8, 100)]), Some(d(8)));
        assert_eq!(paid(&[(2, 130), (3, -30)]), Some(d(2)));
        assert_eq!(paid_on(Cents::ZERO, &[]), None);
        assert_eq!(paid_on(Cents(-5), &[]), None);
    }

    proptest! {
        /// Nothing gets lost, and the others are never a small group.
        #[test]
        fn what_is_published_adds_up(
            sizes in prop::collection::vec((0i64..9, 0i64..30, 1i64..5_000), 0..12)
        ) {
            let groups: Vec<_> = sizes
                .iter()
                .map(|(size, from, amount)| group("x", *size, *amount, *from..from + size))
                .collect();
            let all = total(&groups);
            match publish(&groups, None) {
                Some(p) => {
                    let mut sum = p.others.map_or(0, |o| o.amount.0);
                    for (g, (_, shown)) in groups.iter().zip(&p.rows) {
                        if let Shown::Figures(f) = shown {
                            prop_assert!(f.patients >= SMALLEST_GROUP);
                            prop_assert_eq!(*f, Figures::from(g));
                            sum += f.amount.0;
                        }
                    }
                    prop_assert_eq!(sum, all.amount.0);
                    let hidden = p.rows.iter().filter(|(_, s)| !matches!(s, Shown::Figures(_)));
                    let hidden = hidden.count();
                    prop_assert!(hidden != 1 && (hidden == 0) == p.others.is_none());
                    prop_assert!(p.others.is_none_or(|o| o.patients >= SMALLEST_GROUP));
                }
                None => prop_assert!(all.patients.len() < SMALLEST_GROUP),
            }
        }
    }
}
