//! CSV import of the product list must never panic on arbitrary input, and
//! must keep its promises about what it takes over (spec 9.4, threat T59).
#![no_main]

use libfuzzer_sys::fuzz_target;
use openprax_app::Product;
use openprax_app::product_csv::{Column, guess_columns, plan, read_list, write_list};
use openprax_domain::Cents;
use openprax_domain::billing::VatKind;
use openprax_domain::product::{ProductData, SalePrice, Supply};

/// A list the file is compared with, so that known products are found, too.
fn known() -> Vec<Product> {
    let product = |n: u32, name: &str, pzn: &str, supply| Product {
        id: format!("p{n}"),
        version: 1,
        data: ProductData {
            name: name.into(),
            pzn: pzn.into(),
            package: "50 ml".into(),
            supply,
            active: n != 3,
            ..ProductData::default()
        },
        price: (supply == Supply::Free).then_some(SalePrice {
            amount: Cents(1_290),
            vat: VatKind::Standard,
        }),
    };
    vec![
        product(1, "Mittel A", "01234562", Supply::Rx),
        product(2, "Mittel B", "", Supply::Free),
        product(3, "Mittel C", "", Supply::Unknown),
    ]
}

fuzz_target!(|data: &[u8]| {
    // The first byte picks how many of the next bytes assign the columns by
    // hand; the rest is the file.
    let (columns, file) = match data.split_first() {
        Some((&n, rest)) => rest.split_at(usize::from(n % 16).min(rest.len())),
        None => (&[][..], data),
    };
    let columns: Vec<Column> = columns
        .iter()
        .map(|&b| Column::ALL[usize::from(b) % Column::ALL.len()])
        .collect();
    let known = known();
    // The whole input as a file, too, so seeds without the prefix work.
    for bytes in [data, file] {
        let Ok(table) = read_list(bytes) else {
            continue;
        };
        let guessed = guess_columns(&table.headers);
        assert_eq!(guessed.len(), table.headers.len());
        for columns in [&guessed, &columns] {
            for selling in [false, true] {
                let Ok(plan) = plan(&table, columns, &known, selling) else {
                    continue;
                };
                let taken = plan.decided(&[]);
                let ids = |id: &str| taken.iter().find(|l| l.id.as_ref().is_some_and(|i| i.0 == id));
                // Without a yes nothing on a sheet changes for a known product.
                for old in &known {
                    if let Some(line) = ids(&old.id) {
                        assert_eq!(line.data.supply, old.data.supply);
                        assert_eq!(line.data.instructions, old.data.instructions);
                    }
                }
                for line in &taken {
                    assert_eq!(line.data.checked().as_ref(), Ok(&line.data));
                    if let Some(price) = line.price {
                        assert!(price.check(line.data.supply).is_ok());
                    }
                }
                // What is taken over can be exported and read again.
                let list: Vec<Product> = taken
                    .into_iter()
                    .filter(|l| l.id.is_none())
                    .map(|l| Product {
                        id: String::new(),
                        version: 1,
                        data: l.data,
                        price: l.price,
                    })
                    .collect();
                let again = write_list(&list).expect("plain text");
                assert_eq!(read_list(&again).expect("own file").rows.len(), list.len());
            }
        }
    }
});
