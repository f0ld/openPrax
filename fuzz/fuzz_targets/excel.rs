//! Reading Excel files and the export of SoliPrax must never crash on
//! arbitrary input (spec 9.4: 1 h without panics).
//!
//! Panics inside `calamine` and the crates it uses are caught and mean a
//! damaged file. A panic in our own code ends the run.
#![no_main]

use jiff::civil::Date;
use libfuzzer_sys::fuzz_target;
use openprax_app::excel::{as_csv_table, read_rows};
use openprax_app::soliprax::read_patients;

fn allow_caught_panics_in_libraries() {
    // The hook of libFuzzer ends the process before anything is caught.
    let abort = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let ours = info
            .location()
            .is_none_or(|l| l.file().contains("openprax-"));
        if ours {
            abort(info);
        }
    }));
}

fuzz_target!(init: allow_caught_panics_in_libraries(), |data: &[u8]| {
    let Ok(rows) = read_rows(data.to_vec()) else {
        return;
    };
    let _ = read_patients(&rows, Date::constant(2026, 12, 25));
    let _ = as_csv_table(rows);
});
