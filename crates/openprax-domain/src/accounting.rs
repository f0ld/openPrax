//! What the accounting for the Einnahmenüberschussrechnung (EÜR) is made of
//! (spec phase 7, ADR-014): categories, assets, yearly items.
//!
//! The categories themselves and the lines of the form they belong to are data
//! of the catalogue crate. Here is only what a category can demand.

use serde::{Deserialize, Serialize};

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
    /// Up to 50 € per person and year (§ 4 Abs. 5 Satz 1 Nr. 1 EStG).
    Gift,
    /// 70 % deductible, with a record of who and why (Nr. 2).
    Entertainment,
    /// Paid to the tax office. The only one that may use the exception for
    /// direct debits at the turn of the year.
    VatPaid,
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
    Withdrawal,
    Deposit,
}

impl YearItemKind {
    pub const ALL: [Self; 10] = [
        Self::HomeOfficeYear,
        Self::HomeOfficeDays,
        Self::Meals,
        Self::PrivateCar,
        Self::Commuting,
        Self::CommutingCosts,
        Self::CarPrivateUse,
        Self::OtherPrivateUse,
        Self::Withdrawal,
        Self::Deposit,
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
            Self::Withdrawal => "withdrawal",
            Self::Deposit => "deposit",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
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
            Self::Withdrawal => "Privatentnahme",
            Self::Deposit => "Privateinlage",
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
        assert_eq!(AssetKind::from_code("cash"), None);
    }
}
