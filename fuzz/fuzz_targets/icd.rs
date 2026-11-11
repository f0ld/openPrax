//! ICD-10-GM importer must never panic on arbitrary input (spec 9.4: 1 h without panics).
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Format detection plus ClaML, BfArM TXT (P3-08) and CSV.
    let _ = openprax_catalogs::icd::parse_any(data, "fuzz");
    // The BfArM TXT parser directly, without the detection in front of it.
    let _ = openprax_catalogs::icd::parse_bfarm_txt(&String::from_utf8_lossy(data), "icd10gm2026");
});
