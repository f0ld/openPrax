//! Reading another program's Access database and its RTF texts must never
//! crash or hang on arbitrary input (spec 9.4: 1 h without panics).
//!
//! `jetdb` itself does panic on some damaged files, such as page numbers that
//! overflow. `AccessDb` catches that and calls the file damaged, so these
//! panics are allowed here as long as they are caught: one that gets past
//! `AccessDb` ends the run, and so does any panic in our own code.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openprax_app::access_db::{AccessDb, Cell};
use openprax_app::rtf;

fn allow_caught_panics_in_jetdb() {
    // The hook of libFuzzer ends the process before anything is caught.
    let abort = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let in_jetdb = info
            .location()
            .is_some_and(|l| l.file().contains("/jetdb-"));
        if !in_jetdb {
            abort(info);
        }
    }));
}

fuzz_target!(init: allow_caught_panics_in_jetdb(), |data: &[u8]| {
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
