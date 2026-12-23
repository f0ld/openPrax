//! Reading another program's Access database and its RTF texts must never
//! crash or hang on arbitrary input (spec 9.4: 1 h without panics). `jetdb`
//! runs behind `catch_unwind`, which does not count here: libFuzzer reports
//! the panic all the same.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openprax_app::access_db::{AccessDb, Cell};
use openprax_app::rtf;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = rtf::to_text(text);
    }
    let Ok(mut db) = AccessDb::from_bytes(data.to_vec(), Some("x")) else {
        return;
    };
    let _ = db.structure().map(|s| s.to_string());
    for table in db.tables() {
        if let Ok(t) = db.read_table(&table) {
            for cell in t.rows.iter().flatten() {
                if let Cell::Text(s) = cell {
                    let _ = rtf::to_text(s);
                }
            }
        }
    }
});
