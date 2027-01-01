//! Looking for an e-invoice inside a PDF must never panic, and never unpack
//! more than allowed (spec 9.4, T63). Taking the file apart is the work of a
//! library whose panics are caught, so only our own ones count here.
#![no_main]

use std::sync::Once;

use libfuzzer_sys::fuzz_target;
use openprax_docs::pdf_files::embedded_xml;

const LIMIT: usize = 1 << 20;

static QUIET: Once = Once::new();

fuzz_target!(|data: &[u8]| {
    // The hook of libfuzzer ends the program before a panic can be caught. One
    // that gets out of here still does.
    QUIET.call_once(|| std::panic::set_hook(Box::new(|_| {})));
    let Ok(files) = embedded_xml(data, LIMIT) else {
        return;
    };
    let unpacked: usize = files.iter().filter_map(|f| f.data.as_ref()).map(Vec::len).sum();
    assert!(unpacked <= LIMIT);
    assert!(files.iter().all(|f| f.name.to_lowercase().ends_with(".xml")));
});
