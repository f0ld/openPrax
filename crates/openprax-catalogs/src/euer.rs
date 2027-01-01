//! Categories of expenses and other income, and where they belong in the
//! official form Anlage EÜR (P7-02, REQ-ACC-14).
//!
//! The lines of the form move every year, the Kennzahlen hardly ever do. So
//! everything points to a [`Field`], and one table per year says which line
//! that is. For a year without a table there is no line number, and nothing
//! may guess one.
//!
//! Each autumn, when the BMF has published the form: add `lines-<year>.tsv` by
//! reading the form, and `tests/euer/form-<year>.tsv` with the script next to
//! it. The tests compare the two. A second person checks both.

use std::sync::LazyLock;

use openprax_domain::accounting::{AssetKind, Category, Rule, Side, VatRegime, YearItemKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Form {
    /// Anlage EÜR.
    Euer,
    /// Anlage AVEÜR, the register of assets.
    Aveuer,
}

/// A field of the form. The Kennzahl alone is not unique: 123 is both a
/// surcharge on the profit and private deposits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Field {
    pub form: Form,
    pub block: u8,
    pub kz: u16,
}

const fn field(block: u8, kz: u16) -> Field {
    let form = if block == 40 {
        Form::Aveuer
    } else {
        Form::Euer
    };
    Field { form, block, kz }
}

pub const SMALL_BUSINESS_INCOME: Field = field(20, 111);
/// The exempt part of [`SMALL_BUSINESS_INCOME`], named a second time.
pub const SMALL_BUSINESS_EXEMPT: Field = field(20, 119);
pub const TAXED_INCOME: Field = field(20, 112);
pub const EXEMPT_INCOME: Field = field(20, 103);
pub const VAT_RECEIVED: Field = field(20, 140);
pub const INCOME_SUM: Field = field(20, 159);
pub const INPUT_VAT: Field = field(25, 185);
pub const LOW_VALUE: Field = field(25, 132);
pub const POOL: Field = field(25, 137);
pub const SPECIAL_DEPRECIATION: Field = field(25, 134);
/// What was left of an asset when it was sold or scrapped.
pub const REMAINING_VALUE: Field = field(25, 135);
pub const EXPENSE_SUM: Field = field(25, 199);
/// Money for assets that were sold or taken home.
pub const ASSET_SALES: Field = field(20, 102);
pub const GIFTS: Field = field(25, 174);
/// Above the limit of the year.
pub const GIFTS_LOST: Field = field(25, 164);
pub const OTHER_INTEREST: Field = field(25, 234);
pub const COMMUTING_COSTS: Field = field(25, 142);
pub const CAR_PRIVATE_USE: Field = field(20, 106);
pub const WITHDRAWALS: Field = field(29, 122);
pub const DEPOSITS: Field = field(29, 123);
/// Whether there is a car without emissions: 1 for yes, 2 for no. The only
/// field that is no amount.
pub const ELECTRIC_CAR: Field = field(40, 407);
pub const SPECIAL_SUM: Field = field(40, 480);
pub const DEPRECIATION_SUM: Field = field(40, 490);
pub const POOL_SUM: Field = field(40, 499);

/// How a field counts in the sum of its form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Plus,
    Minus,
    Sum,
    /// Shown only, part of no sum.
    None,
}

/// One line of the form of a year.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub field: Field,
    pub no: u16,
    pub sign: Sign,
    /// What the form calls it, shortened.
    pub label: &'static str,
}

struct Table {
    year: i16,
    source: &'static str,
    lines: Vec<Line>,
}

static TABLES: LazyLock<Vec<Table>> = LazyLock::new(|| {
    [
        (
            2025,
            "https://www.bundesfinanzministerium.de/Content/DE/Downloads/BMF_Schreiben/Steuerarten/Einkommensteuer/2025-08-29-anlage-EUER-2025.pdf?__blob=publicationFile",
            include_str!("../data/euer/lines-2025.tsv"),
        ),
        (
            2026,
            "https://www.bundesfinanzministerium.de/Content/DE/Downloads/BMF_Schreiben/Steuerarten/Einkommensteuer/2026-09-01-anlage-EUER-2026.pdf?__blob=publicationFile&v=4",
            include_str!("../data/euer/lines-2026.tsv"),
        ),
    ]
    .into_iter()
    .map(|(year, source, data)| Table {
        year,
        source,
        lines: data.lines().map(line).collect(),
    })
    .collect()
});

fn line(row: &'static str) -> Line {
    let [form, block, kz, no, sign, label] = columns(row);
    let field = field(number(block), number(kz));
    assert_eq!(field.form == Form::Aveuer, form == "aveuer", "{row}");
    Line {
        field,
        no: number(no),
        sign: match sign {
            "+" => Sign::Plus,
            "-" => Sign::Minus,
            "=" => Sign::Sum,
            _ => Sign::None,
        },
        label,
    }
}

fn columns<const N: usize>(row: &'static str) -> [&'static str; N] {
    let columns: Vec<_> = row.split('\t').collect();
    columns.try_into().expect("checked by the tests")
}

fn number<T: std::str::FromStr>(s: &str) -> T {
    s.parse().ok().expect("checked by the tests")
}

/// The lines openPrax can fill in, in the order of the form. `None` if the
/// form of that year is not known.
#[must_use]
pub fn lines(year: i16) -> Option<&'static [Line]> {
    let table = TABLES.iter().find(|t| t.year == year)?;
    Some(&table.lines)
}

/// The lines of the newest form, for the order and the labels of a year whose
/// form is not known.
#[must_use]
pub fn newest_lines() -> &'static [Line] {
    let newest = TABLES.iter().max_by_key(|t| t.year);
    &newest.expect("at least one form").lines
}

/// Where the form of a year was published.
#[must_use]
pub fn source(year: i16) -> Option<&'static str> {
    TABLES.iter().find(|t| t.year == year).map(|t| t.source)
}

/// The line of a field in a year, if the form of that year is known.
#[must_use]
pub fn line_of(year: i16, field: Field) -> Option<&'static Line> {
    lines(year)?.iter().find(|l| l.field == field)
}

struct Entry {
    category: Category,
    main: Option<Field>,
    not_deductible: Option<Field>,
}

static CATEGORIES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    include_str!("../data/euer/categories.tsv")
        .lines()
        .map(entry)
        .collect()
});

fn entry(row: &'static str) -> Entry {
    let [
        key,
        side,
        rule,
        vat,
        owner,
        block,
        kz,
        not_deductible,
        label,
        hint,
    ] = columns(row);
    let of = |kz: &str| (!kz.is_empty()).then(|| field(number(block), number(kz)));
    Entry {
        category: Category {
            key: key.into(),
            label: label.into(),
            hint: hint.into(),
            side: match side {
                "expense" => Side::Expense,
                "income" => Side::Income,
                "neutral" => Side::Neutral,
                _ => unreachable!("checked by the tests: {row}"),
            },
            rule: match rule {
                "plain" => Rule::Plain,
                "low_value" => Rule::LowValue,
                "asset" => Rule::Asset,
                "pool" => Rule::Pool,
                "asset_sale" => Rule::AssetSale,
                "vat_refund" => Rule::VatRefund,
                "withdrawal" => Rule::Withdrawal,
                "deposit" => Rule::Deposit,
                "gift" => Rule::Gift,
                "entertainment" => Rule::Entertainment,
                "vat_paid" => Rule::VatPaid,
                "other_interest" => Rule::OtherInterest,
                _ => unreachable!("checked by the tests: {row}"),
            },
            vat: vat == "vat",
            owner_only: owner == "owner",
        },
        main: of(kz),
        not_deductible: of(not_deductible),
    }
}

/// All categories, in the order in which they are offered.
pub fn categories() -> impl Iterator<Item = &'static Category> {
    CATEGORIES.iter().map(|e| &e.category)
}

#[must_use]
pub fn category(key: &str) -> Option<&'static Category> {
    categories().find(|c| c.key == key)
}

/// Where the amounts of a category go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Targets {
    /// The amount without the VAT that has a field of its own. `None` for
    /// assets, of which only the depreciation counts.
    pub main: Option<Field>,
    /// Where `main` is named a second time.
    pub again: Option<Field>,
    /// The part of gifts and entertainment that does not count.
    pub not_deductible: Option<Field>,
    /// Input VAT of expenses, or VAT received with income. `None` if VAT is
    /// part of `main`.
    pub vat: Option<Field>,
}

/// The fields of a category. `None` if there is no such category.
///
/// Input VAT has a field also for a small business: whether any is deducted is
/// said by the booking, and there it is 0.
#[must_use]
pub fn targets(key: &str, regime: VatRegime) -> Option<Targets> {
    let e = CATEGORIES.iter().find(|e| e.category.key == key)?;
    let mut t = Targets {
        main: e.main,
        again: None,
        not_deductible: e.not_deductible,
        vat: match e.category.side {
            Side::Expense if e.category.vat => Some(INPUT_VAT),
            Side::Income if e.category.vat => Some(VAT_RECEIVED),
            _ => None,
        },
    };
    if regime == VatRegime::SmallBusiness && e.category.side == Side::Income {
        t.vat = None;
        // Line 12 is „ohne Beträge laut Zeilen 18 bis 22“: refunds and sold
        // assets keep their own lines.
        if e.main == Some(EXEMPT_INCOME) {
            t.main = Some(SMALL_BUSINESS_INCOME);
            t.again = Some(SMALL_BUSINESS_EXEMPT);
        } else if e.main == Some(TAXED_INCOME) {
            t.main = Some(SMALL_BUSINESS_INCOME);
        }
    }
    Some(t)
}

/// Where the yearly depreciation of an asset is entered.
#[must_use]
pub fn depreciation_field(kind: AssetKind) -> Field {
    match kind {
        AssetKind::Car | AssetKind::Office | AssetKind::Other => field(25, 130),
        AssetKind::Intangible => field(25, 131),
        AssetKind::Pool => POOL,
        AssetKind::LowValue => LOW_VALUE,
    }
}

/// The fields of a group of assets in the Anlage AVEÜR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetFields {
    pub cost: Field,
    pub opening: Field,
    pub additions: Field,
    /// § 7g Abs. 5 EStG. Not for intangible assets.
    pub special: Option<Field>,
    pub depreciation: Field,
    pub disposals: Field,
    pub closing: Field,
}

/// `None` for low-value assets, which are not listed there, and for the
/// Sammelposten, see [`pool_fields`].
#[must_use]
pub fn asset_fields(kind: AssetKind) -> Option<AssetFields> {
    let base = match kind {
        AssetKind::Intangible => 320,
        AssetKind::Car => 400,
        AssetKind::Office => 410,
        AssetKind::Other => 420,
        AssetKind::Pool | AssetKind::LowValue => return None,
    };
    Some(AssetFields {
        cost: field(40, base),
        opening: field(40, base + 1),
        additions: field(40, base + 2),
        special: (kind != AssetKind::Intangible).then_some(field(40, base + 3)),
        depreciation: field(40, base + 4),
        disposals: field(40, base + 5),
        closing: field(40, base + 6),
    })
}

/// The fields of the Sammelposten formed `years_ago` years before the year of
/// the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolFields {
    pub cost: Field,
    /// Not in the year in which it is formed.
    pub opening: Option<Field>,
    pub depreciation: Field,
    /// Not in the fifth year, when nothing is left.
    pub closing: Option<Field>,
}

#[must_use]
pub fn pool_fields(years_ago: u8) -> Option<PoolFields> {
    let base = match years_ago {
        0 => 430,
        1..=4 => 430 + 10 * u16::from(years_ago),
        _ => return None,
    };
    let first = years_ago == 0;
    Some(PoolFields {
        cost: field(40, if first { base + 2 } else { base }),
        opening: (!first).then_some(field(40, base + 1)),
        depreciation: field(40, base + 4),
        closing: (years_ago < 4).then_some(field(40, base + 6)),
    })
}

/// Where a yearly item is entered. `None` for cash income, which goes to
/// several fields like the payments of invoices.
#[must_use]
pub fn year_item_field(kind: YearItemKind) -> Option<Field> {
    Some(match kind {
        YearItemKind::HomeOfficeYear => field(25, 172),
        YearItemKind::HomeOfficeDays => field(25, 163),
        YearItemKind::Meals => field(25, 171),
        YearItemKind::PrivateCar => field(25, 147),
        YearItemKind::Commuting => field(25, 176),
        YearItemKind::CommutingCosts => field(25, 142),
        YearItemKind::CarPrivateUse => field(20, 106),
        YearItemKind::OtherPrivateUse => field(20, 108),
        YearItemKind::PrivateUseVat => VAT_RECEIVED,
        YearItemKind::Withdrawal => WITHDRAWALS,
        YearItemKind::Deposit => DEPOSITS,
        YearItemKind::CashIncome => return None,
    })
}
