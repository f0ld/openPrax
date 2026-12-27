//! The tables of the Anlage EÜR against the official forms (P7-02,
//! REQ-ACC-14).
//!
//! `euer/form-<year>.tsv` was read from the PDF of the BMF by a script, the
//! tables in `data/euer` were written by hand.

use std::collections::{HashMap, HashSet};

use openprax_catalogs::euer::{self, Field, Form, Sign};
use openprax_domain::accounting::{AssetKind, Rule, Side, VatRegime, YearItemKind};

const YEARS: [i16; 2] = [2025, 2026];

fn official(year: i16) -> HashMap<Field, u16> {
    let data = match year {
        2025 => include_str!("euer/form-2025.tsv"),
        2026 => include_str!("euer/form-2026.tsv"),
        _ => panic!("no form"),
    };
    data.lines()
        .map(|row| {
            let c: Vec<_> = row.split('\t').collect();
            let field = Field {
                form: if c[0] == "euer" {
                    Form::Euer
                } else {
                    Form::Aveuer
                },
                block: c[1].parse().unwrap(),
                kz: c[2].parse().unwrap(),
            };
            (field, c[3].parse().unwrap())
        })
        .collect()
}

#[test]
fn every_line_is_the_one_of_the_form() {
    for year in YEARS {
        let official = official(year);
        assert!(official.len() > 180, "the script found the whole form");
        let mut seen = HashSet::new();
        for l in euer::lines(year).unwrap() {
            assert_eq!(official.get(&l.field), Some(&l.no), "{year}: {l:?}");
            assert!(seen.insert(l.field), "{year}: {l:?} twice");
            assert!(!l.label.is_empty());
        }
        assert!(
            euer::lines(year)
                .unwrap()
                .is_sorted_by_key(|l| (l.field.form, l.no))
        );
        assert!(
            euer::source(year)
                .unwrap()
                .starts_with("https://www.bundesfinanzministerium.de/")
        );
    }
}

/// Read from the forms by eye, to notice a mistake in the script as well.
#[test]
fn some_lines_as_printed() {
    let line = |year, block, kz| {
        let form = if block == 40 {
            Form::Aveuer
        } else {
            Form::Euer
        };
        euer::line_of(year, Field { form, block, kz }).map(|l| l.no)
    };
    for (block, kz, in_2025, in_2026) in [
        (20, 111, 12, 12),
        (20, 103, 16, 16),
        (25, 100, 27, 29),
        (25, 110, 29, 30),
        (25, 130, 33, 34),
        (25, 150, 39, 40),
        (25, 280, 43, 44),
        (25, 185, 57, 58),
        (25, 183, 60, 61),
        (25, 175, 63, 64),
        (25, 176, 73, 74),
        (29, 122, 106, 107),
        (40, 404, 44, 44),
        (40, 499, 82, 82),
    ] {
        assert_eq!(line(2025, block, kz), Some(in_2025), "2025, {kz}");
        assert_eq!(line(2026, block, kz), Some(in_2026), "2026, {kz}");
    }
}

#[test]
fn no_line_numbers_for_an_unknown_year() {
    for year in [2024, 2027] {
        assert!(euer::lines(year).is_none());
        assert!(euer::source(year).is_none());
        assert!(euer::line_of(year, euer::INPUT_VAT).is_none());
    }
}

/// Whatever openPrax can compute has a place in the form of every year.
#[test]
fn everything_has_a_line_in_every_year() {
    let mut fields = vec![
        euer::INCOME_SUM,
        euer::EXPENSE_SUM,
        euer::SPECIAL_DEPRECIATION,
        euer::REMAINING_VALUE,
        euer::WITHDRAWALS,
        euer::DEPOSITS,
    ];
    for c in euer::categories() {
        for regime in [VatRegime::SmallBusiness, VatRegime::Regular] {
            let t = euer::targets(&c.key, regime).unwrap();
            fields.extend(
                [t.main, t.again, t.not_deductible, t.vat]
                    .into_iter()
                    .flatten(),
            );
        }
    }
    for kind in AssetKind::ALL {
        fields.push(euer::depreciation_field(kind));
        if let Some(f) = euer::asset_fields(kind) {
            fields.extend([
                f.cost,
                f.opening,
                f.additions,
                f.depreciation,
                f.disposals,
                f.closing,
            ]);
            fields.extend(f.special);
        }
    }
    for years_ago in 0..5 {
        let f = euer::pool_fields(years_ago).unwrap();
        fields.extend([f.cost, f.depreciation]);
        fields.extend(f.opening.into_iter().chain(f.closing));
    }
    assert!(euer::pool_fields(5).is_none());
    fields.extend(
        YearItemKind::ALL
            .into_iter()
            .filter_map(euer::year_item_field),
    );
    for year in YEARS {
        for f in &fields {
            assert!(euer::line_of(year, *f).is_some(), "{year}: {f:?}");
        }
    }
}

/// Section 4.1 of the specification.
#[test]
fn categories_and_their_fields() {
    let regular = |key: &str| euer::targets(key, VatRegime::Regular).unwrap();
    let kz = |key: &str| regular(key).main.map(|f| f.kz);
    for (key, expected) in [
        ("goods", 100),
        ("services", 110),
        ("staff", 120),
        ("low_value", 132),
        ("rent", 150),
        ("telecom", 280),
        ("travel", 221),
        ("training", 281),
        ("advice", 194),
        ("equipment_rent", 222),
        ("repair", 225),
        ("fees_insurance", 223),
        ("it", 228),
        ("supplies", 229),
        ("waste", 226),
        ("shipping", 227),
        ("advertising", 224),
        ("interest_assets", 232),
        ("interest_other", 234),
        ("vat_paid", 186),
        ("other", 183),
        ("gifts", 174),
        ("entertainment", 175),
        ("car_lease", 144),
        ("car_fixed", 145),
        ("car_other", 146),
        ("income_exempt", 103),
        ("income_taxed", 112),
        ("vat_refund", 141),
        ("asset_sale", 102),
        ("withdrawal", 122),
        ("deposit", 123),
    ] {
        assert_eq!(kz(key), Some(expected), "{key}");
    }
    assert_eq!((kz("asset"), kz("pool")), (None, None));
    assert_eq!(regular("gifts").not_deductible.unwrap().kz, 164);
    assert_eq!(regular("entertainment").not_deductible.unwrap().kz, 165);
    assert_eq!(euer::categories().count(), 34);
    assert!(euer::targets("cash", VatRegime::Regular).is_none());
    assert!(euer::category("meals").is_none(), "a yearly item");
}

/// Line 12 holds everything of a small business except lines 18 to 22, and
/// the exempt part of it stands in line 13 again.
#[test]
fn small_businesses_have_their_own_lines() {
    let small = |key: &str| euer::targets(key, VatRegime::SmallBusiness).unwrap();
    let exempt = small("income_exempt");
    assert_eq!(exempt.main, Some(euer::SMALL_BUSINESS_INCOME));
    assert_eq!(exempt.again, Some(euer::SMALL_BUSINESS_EXEMPT));
    let taxed = small("income_taxed");
    assert_eq!(taxed.main, Some(euer::SMALL_BUSINESS_INCOME));
    assert_eq!((taxed.again, taxed.vat), (None, None));
    let sale = small("asset_sale");
    assert_eq!((sale.main.unwrap().kz, sale.vat), (102, None));
    assert_eq!(small("vat_refund").main.unwrap().kz, 141);
    let regular = euer::targets("asset_sale", VatRegime::Regular).unwrap();
    assert_eq!(regular.vat, Some(euer::VAT_RECEIVED));
    assert_eq!(
        small("rent"),
        euer::targets("rent", VatRegime::Regular).unwrap()
    );
}

#[test]
fn categories_are_consistent() {
    let mut keys = HashSet::new();
    for c in euer::categories() {
        assert!(keys.insert(&c.key), "{} twice", c.key);
        assert!(!c.label.is_empty());
        assert_eq!(euer::category(&c.key), Some(c));
        let t = euer::targets(&c.key, VatRegime::Regular).unwrap();
        let block = t.main.map(|f| f.block);
        match c.side {
            Side::Expense if matches!(c.rule, Rule::Asset | Rule::Pool) => assert_eq!(block, None),
            Side::Expense => assert_eq!(block, Some(25), "{}", c.key),
            Side::Income => assert_eq!(block, Some(20), "{}", c.key),
            Side::Neutral => assert_eq!(block, Some(29), "{}", c.key),
        }
        assert_eq!(t.vat.is_some(), c.vat, "{}", c.key);
        // Nothing may invite to enter cash (REQ-KASSE-1).
        let text = format!("{} {}", c.label, c.hint).to_lowercase();
        assert!(
            !text
                .split(|c: char| !c.is_alphabetic())
                .any(|w| { w.starts_with("bar") || w.starts_with("kasse") }),
            "{text}"
        );
    }
    let hidden: Vec<_> = euer::categories()
        .filter(|c| c.owner_only)
        .map(|c| c.key.as_str())
        .collect();
    assert_eq!(hidden, ["staff", "withdrawal", "deposit"]);
}

/// Sums of the form: only fields that count in them have a sign.
#[test]
fn signs() {
    for year in YEARS {
        let sign = |f| euer::line_of(year, f).unwrap().sign;
        assert_eq!(sign(euer::SMALL_BUSINESS_EXEMPT), Sign::None, "davon");
        assert_eq!(
            sign(euer::year_item_field(YearItemKind::CommutingCosts).unwrap()),
            Sign::Minus
        );
        assert_eq!(
            sign(euer::year_item_field(YearItemKind::Commuting).unwrap()),
            Sign::Plus
        );
        assert_eq!(sign(euer::INCOME_SUM), Sign::Sum);
        for key in ["gifts", "entertainment"] {
            let t = euer::targets(key, VatRegime::Regular).unwrap();
            assert_eq!(sign(t.not_deductible.unwrap()), Sign::None);
            assert_eq!(sign(t.main.unwrap()), Sign::Plus);
        }
    }
}
