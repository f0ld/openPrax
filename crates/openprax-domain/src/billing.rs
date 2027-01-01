//! Billing rules (phase 4, spec 8.1, ADR-011): VAT, totals, invoice numbers
//! and states. Amounts are gross, as prices for consumers must be.

use std::fmt;
use std::str::FromStr;

use jiff::civil::{Date, date};
use serde::{Deserialize, Serialize};

use crate::Cents;

/// The highest fee for one service: catches a missing comma.
pub const MAX_FEE: Cents = Cents(1_000_000);
/// The highest amount of an invoice or a payment: catches a wrong key, and no
/// sum of them can overflow.
pub const MAX_AMOUNT: Cents = Cents(1_000_000_000);
/// The highest quantity on one line.
pub const MAX_QUANTITY: u32 = 999;

/// How a service is treated for VAT (REQ-INV-2, REQ-INV-3). openPrax does not
/// decide this: whether a treatment serves to heal is up to the practice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VatKind {
    /// Healing treatment, exempt (§ 4 Nr. 14 lit. a UStG).
    Healing,
    /// Taxable by itself, but the practice is a Kleinunternehmer (§ 19 UStG).
    /// Never chosen for a service; see [`VatKind::for_practice`].
    SmallBusiness,
    /// Standard rate.
    Standard,
    /// Reduced rate.
    Reduced,
}

/// `(from, standard, reduced)` in percent, § 12 and § 28 Abs. 1 UStG.
const VAT_RATES: [(Date, u8, u8); 3] = [
    (date(2007, 1, 1), 19, 7),
    (date(2020, 7, 1), 16, 5),
    (date(2021, 1, 1), 19, 7),
];

impl VatKind {
    /// What a service can be marked as.
    pub const FOR_SERVICES: [VatKind; 3] = [VatKind::Healing, VatKind::Standard, VatKind::Reduced];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            VatKind::Healing => "healing",
            VatKind::SmallBusiness => "small_business",
            VatKind::Standard => "standard",
            VatKind::Reduced => "reduced",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        [
            VatKind::Healing,
            VatKind::SmallBusiness,
            VatKind::Standard,
            VatKind::Reduced,
        ]
        .into_iter()
        .find(|k| k.code() == code)
    }

    /// For the price list.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            VatKind::Healing => "Heilbehandlung (steuerfrei)",
            VatKind::SmallBusiness => "Kleinunternehmer (steuerfrei)",
            VatKind::Standard => "Regelsteuersatz",
            VatKind::Reduced => "Ermäßigter Steuersatz",
        }
    }

    /// The reason printed on the invoice when no tax is charged. Everyday
    /// words are enough (UStAE 14.5 Abs. 20).
    #[must_use]
    pub const fn exemption_note(self) -> Option<&'static str> {
        match self {
            VatKind::Healing => {
                Some("Umsatzsteuerfreie Heilbehandlung (§ 4 Nr. 14 Buchst. a UStG)")
            }
            VatKind::SmallBusiness => {
                Some("Umsatzsteuerfrei, Steuerbefreiung für Kleinunternehmer (§ 19 UStG)")
            }
            VatKind::Standard | VatKind::Reduced => None,
        }
    }

    /// The kind that goes on the invoice of a practice. Healing treatments
    /// stay exempt as such for a Kleinunternehmer too.
    #[must_use]
    pub const fn for_practice(self, small_business: bool) -> Self {
        match self {
            VatKind::Standard | VatKind::Reduced if small_business => VatKind::SmallBusiness,
            other => other,
        }
    }

    /// The rate in percent for a service given on `day`; 0 if exempt.
    #[must_use]
    pub fn percent(self, day: Date) -> u8 {
        let (_, standard, reduced) = VAT_RATES
            .iter()
            .rev()
            .find(|(from, ..)| *from <= day)
            .unwrap_or(&VAT_RATES[0]);
        match self {
            VatKind::Healing | VatKind::SmallBusiness => 0,
            VatKind::Standard => *standard,
            VatKind::Reduced => *reduced,
        }
    }
}

/// One position of a list of fees to compare with: the maximum amounts of the
/// Beihilfe, or a list the practice has imported (GebüH).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeeItem {
    /// `1`, `2a`, `39.13`
    pub number: String,
    /// Heading of the group; empty if unknown.
    pub heading: String,
    pub text: String,
    pub note: String,
    pub min: Option<Cents>,
    pub max: Option<Cents>,
}

impl FeeItem {
    /// The text for an invoice. „bei Tag“ needs its heading to be understood.
    #[must_use]
    pub fn title(&self) -> String {
        if self.text.starts_with(char::is_lowercase) && !self.heading.is_empty() {
            format!("{}: {}", self.heading, self.text)
        } else {
            self.text.clone()
        }
    }
}

/// Sorts the numbers of fee lists: 2 before 2a before 10 before 10.1.
#[must_use]
pub fn number_key(number: &str) -> (u32, u32, String) {
    let (main, sub) = number.split_once('.').unwrap_or((number, ""));
    let split = |s: &str| {
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        (s[..end].parse().unwrap_or(0), s[end..].to_owned())
    };
    let ((main, a), (sub, b)) = (split(main), split(sub));
    // Own numbers without a leading digit come last.
    let main = if number.starts_with(|c: char| c.is_ascii_digit()) {
        main
    } else {
        u32::MAX
    };
    (main, sub, a + &b)
}

/// What the total needs to know about a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineAmount {
    pub kind: VatKind,
    pub percent: u8,
    pub gross: Cents,
}

/// The part of a total with one kind and rate of VAT.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VatGroup {
    pub kind: VatKind,
    pub percent: u8,
    pub net: Cents,
    pub tax: Cents,
    pub gross: Cents,
}

/// The totals of an invoice, one group per kind and rate.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    pub groups: Vec<VatGroup>,
    pub net: Cents,
    pub tax: Cents,
    pub gross: Cents,
}

/// The tax contained in a gross amount, rounded to the nearest cent, halves
/// away from zero. A cancellation therefore gives exactly the same numbers
/// with the opposite sign.
#[must_use]
pub fn contained_tax(gross: Cents, percent: u8) -> Cents {
    let p = i128::from(percent);
    let doubled = 2 * i128::from(gross.0) * p;
    let base = 100 + p;
    let rounded = (doubled + doubled.signum() * base) / (2 * base);
    Cents(i64::try_from(rounded).expect("tax is smaller than the amount"))
}

/// Adds up the lines of an invoice. The tax is computed on the sum of each
/// rate, not line by line, so rounding errors do not add up. `None` if the
/// amounts are out of range.
#[must_use]
pub fn totals(lines: &[LineAmount]) -> Option<Totals> {
    let mut sums: Vec<LineAmount> = Vec::new();
    for l in lines {
        // An exempt line must not show tax (§ 14c UStG).
        let percent = if l.kind.exemption_note().is_some() {
            0
        } else {
            l.percent
        };
        match sums
            .iter_mut()
            .find(|s| s.kind == l.kind && s.percent == percent)
        {
            Some(s) => s.gross = s.gross.checked_add(l.gross)?,
            None => sums.push(LineAmount { percent, ..*l }),
        }
    }
    sums.sort_by_key(|s| (s.kind, std::cmp::Reverse(s.percent)));
    let mut t = Totals::default();
    for s in sums {
        let tax = contained_tax(s.gross, s.percent);
        let group = VatGroup {
            kind: s.kind,
            percent: s.percent,
            net: s.gross - tax,
            tax,
            gross: s.gross,
        };
        t.net = t.net.checked_add(group.net)?;
        t.tax = t.tax.checked_add(group.tax)?;
        t.gross = t.gross.checked_add(group.gross)?;
        t.groups.push(group);
    }
    Some(t)
}

/// `2027-00042`: one series per calendar year (REQ-GOBD-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct InvoiceNumber {
    pub year: i16,
    pub no: u32,
}

impl fmt::Display for InvoiceNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{:05}", self.year, self.no)
    }
}

impl From<InvoiceNumber> for String {
    fn from(n: InvoiceNumber) -> Self {
        n.to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidInvoiceNumber(pub String);

impl fmt::Display for InvalidInvoiceNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "„{}“ ist keine Rechnungsnummer", self.0)
    }
}

impl std::error::Error for InvalidInvoiceNumber {}

impl FromStr for InvoiceNumber {
    type Err = InvalidInvoiceNumber;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        s.trim()
            .split_once('-')
            .filter(|(year, no)| year.len() == 4 && digits(year) && digits(no))
            .and_then(|(year, no)| {
                Some(Self {
                    year: year.parse().ok()?,
                    no: no.parse().ok().filter(|n| *n > 0)?,
                })
            })
            .ok_or_else(|| InvalidInvoiceNumber(s.to_owned()))
    }
}

impl TryFrom<String> for InvoiceNumber {
    type Error = InvalidInvoiceNumber;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// How money arrived. There is deliberately no way to record cash: a program
/// that can do so is a cash register under § 146a AO (REQ-KASSE-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentWay {
    Transfer,
    Card,
    DirectDebit,
}

impl PaymentWay {
    pub const ALL: [PaymentWay; 3] = [
        PaymentWay::Transfer,
        PaymentWay::Card,
        PaymentWay::DirectDebit,
    ];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            PaymentWay::Transfer => "transfer",
            PaymentWay::Card => "card",
            PaymentWay::DirectDebit => "direct_debit",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.code() == code)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            PaymentWay::Transfer => "Überweisung",
            PaymentWay::Card => "Karte",
            PaymentWay::DirectDebit => "Lastschrift",
        }
    }
}

/// Where an invoice stands. Derived from its documents, never stored
/// (ADR-011).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InvoiceState {
    Open,
    PartlyPaid,
    /// Something is still open after the due date.
    Overdue,
    Paid,
    Cancelled,
    /// Not pursued any further, although not (fully) paid here.
    Closed,
}

impl InvoiceState {
    /// `paid` is the sum of all payments so far.
    #[must_use]
    pub fn derive(
        total: Cents,
        paid: Cents,
        due: Date,
        cancelled: bool,
        closed: bool,
        today: Date,
    ) -> Self {
        if cancelled {
            InvoiceState::Cancelled
        } else if paid >= total {
            InvoiceState::Paid
        } else if closed {
            InvoiceState::Closed
        } else if today > due {
            InvoiceState::Overdue
        } else if paid > Cents::ZERO {
            InvoiceState::PartlyPaid
        } else {
            InvoiceState::Open
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            InvoiceState::Open => "Offen",
            InvoiceState::PartlyPaid => "Teilweise bezahlt",
            InvoiceState::Overdue => "Überfällig",
            InvoiceState::Paid => "Bezahlt",
            InvoiceState::Cancelled => "Storniert",
            InvoiceState::Closed => "Erledigt",
        }
    }

    /// Whether the practice still waits for money.
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(
            self,
            InvoiceState::Open | InvoiceState::PartlyPaid | InvoiceState::Overdue
        )
    }
}

/// What is still to be paid; negative if money has to be returned (paid too
/// much, or paid and then cancelled).
#[must_use]
pub fn open_amount(total: Cents, paid: Cents, cancelled: bool) -> Cents {
    if cancelled {
        Cents::ZERO - paid
    } else {
        total - paid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Date = date(2027, 3, 1);

    fn line(kind: VatKind, gross: i64) -> LineAmount {
        LineAmount {
            kind,
            percent: kind.percent(DAY),
            gross: Cents(gross),
        }
    }

    #[test]
    fn req_inv_2_vat_per_line_and_rate() {
        let t = totals(&[
            line(VatKind::Healing, 8000),
            line(VatKind::Standard, 1190),
            line(VatKind::Reduced, 1070),
            line(VatKind::Healing, 2050),
            line(VatKind::Standard, 1190),
        ])
        .unwrap();
        assert_eq!(t.gross, Cents(13_500));
        assert_eq!(t.tax, Cents(380 + 70));
        assert_eq!(t.net, Cents(13_050));
        let kinds: Vec<_> = t.groups.iter().map(|g| (g.kind, g.tax.0)).collect();
        assert_eq!(
            kinds,
            [
                (VatKind::Healing, 0),
                (VatKind::Standard, 380),
                (VatKind::Reduced, 70)
            ]
        );
    }

    /// Net and tax always add up, and a cancellation mirrors its invoice to
    /// the cent.
    #[test]
    fn totals_add_up_and_mirror() {
        for gross in 0..3000 {
            for kind in VatKind::FOR_SERVICES {
                let t = totals(&[line(kind, gross)]).unwrap();
                assert_eq!(t.net + t.tax, Cents(gross));
                let p = i64::from(kind.percent(DAY));
                // Within half a cent of the exact value.
                let error = (t.tax.0 * (100 + p) - gross * p).abs() * 2;
                assert!(error <= 100 + p, "{gross} at {p} %: {t:?}");
                let m = totals(&[line(kind, -gross)]).unwrap();
                assert_eq!((m.net.0, m.tax.0), (-t.net.0, -t.tax.0));
            }
        }
    }

    /// Tax shown on an exempt line would be owed (§ 14c UStG).
    #[test]
    fn req_inv_3_exempt_lines_never_show_tax() {
        for kind in [VatKind::Healing, VatKind::SmallBusiness] {
            assert_eq!(kind.percent(DAY), 0);
            let forced = LineAmount {
                kind,
                percent: 19,
                gross: Cents(11_900),
            };
            let t = totals(&[forced]).unwrap();
            assert_eq!((t.tax, t.groups[0].percent), (Cents::ZERO, 0));
            assert!(kind.exemption_note().is_some());
        }
        assert_eq!(VatKind::Standard.for_practice(true), VatKind::SmallBusiness);
        assert_eq!(VatKind::Healing.for_practice(true), VatKind::Healing);
        assert_eq!(VatKind::Reduced.for_practice(false), VatKind::Reduced);
    }

    #[test]
    fn rates_follow_the_day_of_the_service() {
        assert_eq!(VatKind::Standard.percent(date(2020, 6, 30)), 19);
        assert_eq!(VatKind::Standard.percent(date(2020, 7, 1)), 16);
        assert_eq!(VatKind::Reduced.percent(date(2020, 12, 31)), 5);
        assert_eq!(VatKind::Reduced.percent(date(2021, 1, 1)), 7);
    }

    #[test]
    fn amounts_out_of_range_are_refused() {
        let huge = line(VatKind::Healing, i64::MAX);
        assert_eq!(totals(&[huge, line(VatKind::Healing, 1)]), None);
        assert_eq!(totals(&[]), Some(Totals::default()));
    }

    #[test]
    fn numbers() {
        let n = InvoiceNumber { year: 2027, no: 42 };
        assert_eq!(n.to_string(), "2027-00042");
        assert_eq!(" 2027-00042 ".parse(), Ok(n));
        assert_eq!("2027-42".parse(), Ok(n));
        for wrong in [
            "", "2027", "27-00042", "2027-0", "2027-", "2027-+4", "2027-4a",
        ] {
            assert!(wrong.parse::<InvoiceNumber>().is_err(), "{wrong}");
        }
        let many = InvoiceNumber {
            year: 2027,
            no: 123_456,
        };
        assert_eq!(many.to_string().parse(), Ok(many));
        assert!(n < many);
    }

    #[test]
    fn fee_numbers_sort_like_the_list() {
        let mut n = [
            "10.1", "2b", "X1", "2", "10", "39.13", "39.2", "2a", "1", "A",
        ];
        n.sort_by_key(|n| number_key(n));
        assert_eq!(
            n,
            [
                "1", "2", "2a", "2b", "10", "10.1", "39.2", "39.13", "A", "X1"
            ]
        );
    }

    #[test]
    fn states() {
        let due = date(2027, 3, 15);
        let late = date(2027, 3, 16);
        let state = |paid, cancelled, closed, today| {
            InvoiceState::derive(Cents(100), Cents(paid), due, cancelled, closed, today)
        };
        assert_eq!(state(0, false, false, due), InvoiceState::Open);
        assert_eq!(state(40, false, false, due), InvoiceState::PartlyPaid);
        assert_eq!(state(40, false, false, late), InvoiceState::Overdue);
        assert_eq!(state(100, false, false, late), InvoiceState::Paid);
        assert_eq!(state(120, false, true, late), InvoiceState::Paid);
        assert_eq!(state(0, false, true, late), InvoiceState::Closed);
        assert_eq!(state(100, true, false, late), InvoiceState::Cancelled);
        assert_eq!(open_amount(Cents(100), Cents(40), false), Cents(60));
        assert_eq!(open_amount(Cents(100), Cents(40), true), Cents(-40));
    }

    #[test]
    fn req_kasse_1_no_way_to_record_cash() {
        for way in PaymentWay::ALL {
            assert_eq!(PaymentWay::from_code(way.code()), Some(way));
            assert!(!way.label().to_lowercase().contains("bar"));
        }
        for cash in ["cash", "bar", "Bar", ""] {
            assert_eq!(PaymentWay::from_code(cash), None);
        }
    }
}
