//! CSV import of patient master data and lists of fees must never panic on
//! arbitrary input
//! (spec 9.4: 1 h without panics).
#![no_main]

use jiff::civil::Date;
use libfuzzer_sys::fuzz_target;
use openprax_app::csv_import::{Target, guess_mapping, map_rows, read_table};

fuzz_target!(|data: &[u8]| {
    // The first byte picks how many of the next bytes form a column mapping
    // of the user's choice; the rest is the file.
    let (mapping, file) = match data.split_first() {
        Some((&n, rest)) => rest.split_at(usize::from(n % 24).min(rest.len())),
        None => (&[][..], data),
    };
    let mapping: Vec<Target> = mapping
        .iter()
        .map(|&b| Target::ALL[usize::from(b) % Target::ALL.len()])
        .collect();
    let _ = openprax_app::fee_csv::parse_fee_list(data);
    let today = Date::constant(2026, 11, 14);
    // The whole input as a file, too, so seeds without the prefix byte work.
    for bytes in [data, file] {
        let Ok(table) = read_table(bytes) else {
            continue;
        };
        // The proposal the dialog opens with, then the user's own mapping.
        let guessed = guess_mapping(&table.headers);
        assert_eq!(guessed.len(), table.headers.len());
        for rows in [
            map_rows(&table, &guessed, today),
            map_rows(&table, &mapping, today),
        ] {
            assert_eq!(rows.len(), table.rows.len());
        }
    }
});
