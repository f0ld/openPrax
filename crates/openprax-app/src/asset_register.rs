//! The register of assets for a year (P7-20): every asset with its day, cost
//! and book values (§ 4 Abs. 3 Satz 5 EStG), and what was written off at once
//! and still has to be listed (§ 6 Abs. 2 Satz 4 EStG).

use jiff::civil::Date;
use openprax_catalogs::euer;
use openprax_docs::year::{RegisterAsset, RegisterDoc, RegisterSmall};
use openprax_domain::Cents;
use openprax_domain::accounting::{AssetKind, Rule};
use openprax_domain::assets::DisposalKind;
use openprax_domain::depreciation::{AssetYear, Method};
use openprax_domain::tax_year::is_listed;
use openprax_store::assets::StoredAsset;
use openprax_store::bookings::StoredBooking;

use crate::AppError;
use crate::bookkeeping::{decimal, plain, sheet as csv};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterRow {
    pub name: String,
    pub kind: AssetKind,
    pub method: Method,
    pub pieces: u32,
    pub acquired_on: Date,
    pub net: Cents,
    pub cost: Cents,
    pub figures: AssetYear,
    /// Sold or gone in this year.
    pub left: Option<(DisposalKind, Date)>,
}

/// A low-value asset that was booked as an expense.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallPurchase {
    /// Delivery, or payment if no other day was entered.
    pub day: Date,
    pub text: String,
    /// "2026/12"
    pub booking: String,
    pub pieces: u32,
    pub net: Cents,
    /// With the VAT that was not deducted, and with a private part.
    pub cost: Cents,
    pub deducted: Cents,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Register {
    /// By the day of purchase.
    pub assets: Vec<RegisterRow>,
    pub small: Vec<SmallPurchase>,
}

fn sum(values: impl Iterator<Item = Cents>) -> Cents {
    values.fold(Cents::ZERO, |sum, c| sum + c)
}

fn german(day: Date) -> String {
    day.strftime("%d.%m.%Y").to_string()
}

impl RegisterRow {
    fn of(a: &StoredAsset, year: i16) -> Result<Option<Self>, AppError> {
        let Some(figures) = a.schedule()?.and_then(|s| s.year(year)) else {
            return Ok(None);
        };
        // The groups with lines of their own in the Anlage AVEÜR stay as long
        // as they are in use, also at 0 €. A low-value asset and a pool are
        // listed in the years in which they count.
        let counts = [figures.opening, figures.additions] != [Cents::ZERO; 2];
        if euer::asset_fields(a.data.kind).is_none() && !counts {
            return Ok(None);
        }
        let left = a.disposal.as_ref().filter(|d| d.day.year() == year);
        Ok(Some(Self {
            name: a.data.name.clone(),
            kind: a.data.kind,
            method: a.data.method,
            pieces: a.data.pieces,
            acquired_on: a.data.acquired_on,
            net: a.data.net,
            cost: a.data.cost,
            figures,
            left: left.map(|d| (d.kind, d.day)),
        }))
    }

    fn left(&self) -> String {
        self.left.map_or_else(String::new, |(kind, day)| {
            format!("{} am {}", kind.label(), german(day))
        })
    }
}

fn small(b: &StoredBooking) -> impl Iterator<Item = SmallPurchase> {
    b.data.lines.iter().filter_map(|l| {
        let category = euer::category(&l.category)?;
        let net = l.gross - l.vat;
        if category.rule != Rule::LowValue || !is_listed(net, l.pieces) {
            return None;
        }
        let shares = l.shares(category.rule);
        Some(SmallPurchase {
            day: l.details.delivered_on.unwrap_or(b.data.day),
            text: [&l.text, &b.data.text, &b.data.party]
                .into_iter()
                .filter(|t| !t.is_empty())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" · "),
            booking: b.number.to_string(),
            pieces: l.pieces,
            net,
            cost: l.gross - l.vat_apart,
            deducted: shares.main,
        })
    })
}

impl Register {
    /// `bookings` are those that count in the year.
    pub(crate) fn of(
        year: i16,
        assets: &[StoredAsset],
        bookings: &[StoredBooking],
    ) -> Result<Self, AppError> {
        let mut rows = Vec::new();
        for a in assets {
            rows.extend(RegisterRow::of(a, year)?);
        }
        rows.sort_by(|a, b| (a.acquired_on, &a.name).cmp(&(b.acquired_on, &b.name)));
        let mut small: Vec<_> = bookings.iter().flat_map(small).collect();
        small.sort_by_key(|s| s.day);
        Ok(Self {
            assets: rows,
            small,
        })
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.assets.is_empty() && self.small.is_empty()
    }

    /// The sum of one column.
    #[must_use]
    pub fn total(&self, column: fn(&AssetYear) -> Cents) -> Cents {
        sum(self.assets.iter().map(|a| column(&a.figures)))
    }

    pub(crate) fn doc(&self) -> RegisterDoc {
        // A row of zeros is easier to read without them.
        let or_dash = |c: Cents| {
            if c == Cents::ZERO {
                "–".to_owned()
            } else {
                c.to_string()
            }
        };
        let row = |y: &AssetYear| RegisterAsset {
            opening: y.opening.to_string(),
            additions: or_dash(y.additions),
            regular: or_dash(y.regular),
            special: or_dash(y.special),
            disposed: or_dash(y.disposed),
            closing: y.closing.to_string(),
            ..RegisterAsset::default()
        };
        let total = AssetYear {
            year: 0,
            opening: self.total(|y| y.opening),
            additions: self.total(|y| y.additions),
            regular: self.total(|y| y.regular),
            special: self.total(|y| y.special),
            disposed: self.total(|y| y.disposed),
            closing: self.total(|y| y.closing),
        };
        RegisterDoc {
            assets: self
                .assets
                .iter()
                .map(|a| RegisterAsset {
                    name: a.name.clone(),
                    info: [
                        a.kind.label().to_owned(),
                        a.method.describe(),
                        if a.pieces == 1 {
                            String::new()
                        } else {
                            format!("{} Stück", a.pieces)
                        },
                        a.left(),
                    ]
                    .into_iter()
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
                    day: german(a.acquired_on),
                    cost: a.cost.to_string(),
                    ..row(&a.figures)
                })
                .collect(),
            total: row(&total),
            small: self
                .small
                .iter()
                .map(|s| RegisterSmall {
                    day: german(s.day),
                    text: s.text.clone(),
                    booking: s.booking.clone(),
                    pieces: s.pieces.to_string(),
                    net: s.net.to_string(),
                    cost: s.cost.to_string(),
                    deducted: s.deducted.to_string(),
                })
                .collect(),
        }
    }

    /// Both lists in one table. A column that says nothing about a row is
    /// empty, not zero.
    pub(crate) fn csv(&self) -> Result<Vec<u8>, AppError> {
        let assets = self.assets.iter().map(|a| {
            let y = &a.figures;
            let mut row = vec![
                a.kind.label().to_owned(),
                plain(&a.name),
                String::new(),
                german(a.acquired_on),
                a.pieces.to_string(),
                decimal(a.net),
                decimal(a.cost),
                a.method.describe(),
            ];
            row.extend([y.opening, y.additions, y.regular, y.special, y.disposed].map(decimal));
            row.extend([decimal(y.closing), a.left()]);
            row
        });
        let small = self.small.iter().map(|s| {
            let mut row = vec![
                "Geringwertig, sofort abgezogen".to_owned(),
                plain(&s.text),
                s.booking.clone(),
                german(s.day),
                s.pieces.to_string(),
                decimal(s.net),
                decimal(s.cost),
                Method::AtOnce.describe(),
                String::new(),
                String::new(),
                decimal(s.deducted),
            ];
            row.resize(HEADER.len(), String::new());
            row
        });
        csv(&HEADER, &assets.chain(small).collect::<Vec<_>>())
    }
}

const HEADER: [&str; 15] = [
    "Art",
    "Bezeichnung",
    "Buchung",
    "Angeschafft am",
    "Stück",
    "Preis ohne USt",
    "Anschaffungskosten",
    "Abschreibung nach",
    "Wert am Jahresanfang",
    "Zugang",
    "Abschreibung im Jahr",
    "Sonderabschreibung",
    "Beim Abgang abgesetzt",
    "Wert am Jahresende",
    "Abgang",
];
