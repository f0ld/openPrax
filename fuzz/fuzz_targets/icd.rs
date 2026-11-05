//! ICD-10-GM importer must never panic on arbitrary input (spec 9.4: 1 h without panics).
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = openprax_catalogs::icd::parse_any(data, "fuzz");
});
