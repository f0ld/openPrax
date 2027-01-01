//! What the accounting for the Einnahmenüberschussrechnung (EÜR) is made of
//! (spec phase 7, ADR-014): categories, assets, yearly items.
//!
//! The categories themselves and the lines of the form they belong to are data
//! of the catalogue crate. Here is only what a category can demand.

use std::fmt;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

/// How a receipt came in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReceiptKind {
    /// Paper that was scanned or photographed.
    Scan,
    /// Received as a file.
    File,
    /// The structured part is the bill, not the picture (§ 14 Abs. 1 UStG).
    EInvoice,
    /// Eigenbeleg: written by the practice, because there is no bill.
    Own,
}

impl ReceiptKind {
    pub const ALL: [Self; 4] = [Self::Scan, Self::File, Self::EInvoice, Self::Own];

    /// As stored in the database.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Scan => "scan",
            Self::File => "file",
            Self::EInvoice => "e_invoice",
            Self::Own => "own",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Scan => "Papierbeleg, eingescannt",
            Self::File => "Datei",
            Self::EInvoice => "E-Rechnung",
            Self::Own => "Eigenbeleg",
        }
    }
}

/// Number of a receipt within its year, without gaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReceiptNumber {
    pub year: i16,
    pub no: u32,
}

/// The letter keeps it apart from the number of an invoice.
impl fmt::Display for ReceiptNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "B{}-{:04}", self.year, self.no)
    }
}

/// Payments without cash have to be recorded within ten days; a receipt that
/// is older and not booked is pointed out (GoBD Rz. 47, REQ-ACC-4).
const BOOK_WITHIN_DAYS: i64 = 10;

#[must_use]
pub fn is_overdue(received_on: Date, today: Date) -> bool {
    received_on
        .checked_add(jiff::Span::new().days(BOOK_WITHIN_DAYS))
        .is_ok_and(|last| last < today)
}

/// Which way a category counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Expense,
    Income,
    /// Money between the practice and its owner: no effect on the profit.
    Neutral,
}

/// What a category demands beyond an amount.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rule {
    Plain,
    /// Up to 800 € net per item, or 250 € next to a Sammelposten (§ 6 Abs. 2,
    /// 2a EStG).
    LowValue,
    /// Counts only through its depreciation.
    Asset,
    /// Goes into the Sammelposten of its year (§ 6 Abs. 2a EStG).
    Pool,
    /// Money for an asset that was sold.
    AssetSale,
    /// Up to 50 € per person and year (§ 4 Abs. 5 Satz 1 Nr. 1 EStG).
    Gift,
    /// 70 % deductible, with a record of who and why (Nr. 2).
    Entertainment,
    /// Paid to the tax office. The only one that may use the exception for
    /// direct debits at the turn of the year.
    VatPaid,
    /// Received from the tax office; a line of its own in the form.
    VatRefund,
    /// From the account of the practice to its owner.
    Withdrawal,
    /// From the owner to the account of the practice.
    Deposit,
    /// Interest that is not for assets: above 2,050 € a year the Anlage SZ is
    /// needed, which openPrax does not fill in (§ 4 Abs. 4a EStG).
    OtherInterest,
}

/// A category of bookings, as shipped with the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    /// Stored in the database. Never changed and never used again.
    pub key: String,
    pub label: String,
    /// What belongs here, for the form.
    pub hint: String,
    pub side: Side,
    pub rule: Rule,
    /// Whether a bill of this kind can contain VAT.
    pub vat: bool,
    /// Wages and private withdrawals are only for the Inhaber (A-52).
    pub owner_only: bool,
}

/// How a practice is taxed for VAT in a year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VatRegime {
    /// § 19 UStG, also when all services are exempt anyway (A-55).
    SmallBusiness,
    Regular,
}

impl VatRegime {
    /// As stored in the database.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::SmallBusiness => "small_business",
            Self::Regular => "regular",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        [Self::SmallBusiness, Self::Regular]
            .into_iter()
            .find(|r| r.code() == code)
    }
}

/// Group of the Anlage AVEÜR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Car,
    Office,
    Other,
    Intangible,
    /// In the Sammelposten of its year.
    Pool,
    /// Written off at once in the year of delivery. Only needed when that is
    /// not the year of payment; otherwise the booking says it all.
    LowValue,
}

impl AssetKind {
    pub const ALL: [Self; 6] = [
        Self::Car,
        Self::Office,
        Self::Other,
        Self::Intangible,
        Self::Pool,
        Self::LowValue,
    ];

    /// As stored in the database.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Car => "car",
            Self::Office => "office",
            Self::Other => "other",
            Self::Intangible => "intangible",
            Self::Pool => "pool",
            Self::LowValue => "low_value",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Car => "Kfz",
            Self::Office => "Büroausstattung",
            Self::Other => "Andere, z. B. Praxisgeräte",
            Self::Intangible => "Immaterielle, z. B. Praxiswert",
            Self::Pool => "Sammelposten",
            Self::LowValue => "Geringwertiges Wirtschaftsgut",
        }
    }
}

/// Amounts of a year without a payment of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YearItemKind {
    /// Arbeitszimmer as the centre of all work: flat rate per year.
    HomeOfficeYear,
    /// Tagespauschale.
    HomeOfficeDays,
    Meals,
    /// Work trips by private car.
    PrivateCar,
    /// Entfernungspauschale between home and practice.
    Commuting,
    /// Real costs of the way to work that are contained in other lines, by
    /// hand. They are taken off again.
    CommutingCosts,
    /// Private use of a car of the practice, by hand.
    CarPrivateUse,
    /// Private use of other assets and private withdrawal of things, by hand.
    OtherPrivateUse,
    /// VAT on private use and on assets taken home, by hand.
    PrivateUseVat,
    Withdrawal,
    Deposit,
    /// The total of a month from the cash book on paper (P7-26). openPrax is no
    /// cash register: never a single payment, and no text.
    CashIncome,
}

impl YearItemKind {
    pub const ALL: [Self; 12] = [
        Self::HomeOfficeYear,
        Self::HomeOfficeDays,
        Self::Meals,
        Self::PrivateCar,
        Self::Commuting,
        Self::CommutingCosts,
        Self::CarPrivateUse,
        Self::OtherPrivateUse,
        Self::PrivateUseVat,
        Self::Withdrawal,
        Self::Deposit,
        Self::CashIncome,
    ];

    /// As stored in the database.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::HomeOfficeYear => "home_office_year",
            Self::HomeOfficeDays => "home_office_days",
            Self::Meals => "meals",
            Self::PrivateCar => "private_car",
            Self::Commuting => "commuting",
            Self::CommutingCosts => "commuting_costs",
            Self::CarPrivateUse => "car_private_use",
            Self::OtherPrivateUse => "other_private_use",
            Self::PrivateUseVat => "private_use_vat",
            Self::Withdrawal => "withdrawal",
            Self::Deposit => "deposit",
            Self::CashIncome => "cash_income",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }

    /// Has a form of its own: from a flat rate, or by kind of VAT. The other
    /// amounts are entered by hand.
    #[must_use]
    pub fn is_computed(self) -> bool {
        matches!(
            self,
            Self::HomeOfficeYear
                | Self::HomeOfficeDays
                | Self::Meals
                | Self::PrivateCar
                | Self::Commuting
                | Self::CashIncome
        )
    }

    /// Whether the law has one limit for the whole year, so that there can be
    /// only one entry.
    #[must_use]
    pub fn once_a_year(self) -> bool {
        matches!(
            self,
            Self::HomeOfficeYear | Self::HomeOfficeDays | Self::Commuting
        )
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::HomeOfficeYear => "Arbeitszimmer (Jahrespauschale)",
            Self::HomeOfficeDays => "Arbeit zu Hause (Tagespauschale)",
            Self::Meals => "Verpflegungsmehraufwand",
            Self::PrivateCar => "Dienstfahrten mit dem privaten Auto",
            Self::Commuting => "Wege zwischen Wohnung und Praxis",
            Self::CommutingCosts => "Tatsächliche Kosten dieser Wege",
            Self::CarPrivateUse => "Private Nutzung des Praxisautos",
            Self::OtherPrivateUse => "Andere private Nutzung oder Entnahme",
            Self::PrivateUseVat => "Umsatzsteuer auf private Nutzung",
            Self::Withdrawal => "Privatentnahme",
            Self::Deposit => "Privateinlage",
            Self::CashIncome => "Bareinnahmen laut Kassenbuch",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip() {
        for k in AssetKind::ALL {
            assert_eq!(AssetKind::from_code(k.code()), Some(k));
        }
        for k in YearItemKind::ALL {
            assert_eq!(YearItemKind::from_code(k.code()), Some(k));
        }
        for k in ReceiptKind::ALL {
            assert_eq!(ReceiptKind::from_code(k.code()), Some(k));
        }
        assert_eq!(AssetKind::from_code("cash"), None);
    }

    /// REQ-ACC-4.
    #[test]
    fn a_receipt_is_overdue_on_the_eleventh_day() {
        let day = |d| jiff::civil::date(2026, 6, d);
        assert!(!is_overdue(day(1), day(1)));
        assert!(!is_overdue(day(1), day(11)), "ten days later");
        assert!(is_overdue(day(1), day(12)));
    }

    #[test]
    fn numbers_of_receipts() {
        let n = ReceiptNumber { year: 2026, no: 17 };
        assert_eq!(n.to_string(), "B2026-0017");
    }
}
