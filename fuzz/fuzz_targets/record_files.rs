//! Records of single patients from SoliPrax must never crash on arbitrary
//! input (spec 9.4: 1 h without panics): the print file as it is, and the
//! lines of the PDF report as any text at any place. Taking PDF files apart is
//! the work of a library whose panics are caught.
#![no_main]

use libfuzzer_sys::fuzz_target;
use openprax_app::read_patient_file;
use openprax_app::soliprax_disclosure::read_disclosure;
use openprax_docs::pdf_text::TextLine;

fuzz_target!(|data: &[u8]| {
    if data.starts_with(b"%PDF") {
        return;
    }
    let _ = read_patient_file(data);

    let text = String::from_utf8_lossy(data);
    let lines: Vec<TextLine> = text
        .lines()
        .map(|l| {
            let mut c = l.chars();
            let mut place = || c.next().map_or(0, |c| u32::from(c) % 128);
            let (page, left, top) = (place(), place(), place());
            TextLine {
                page: page as usize % 3,
                left: f64::from(left),
                top: f64::from(top) * 6.0,
                bold: [None, Some(true), Some(false)][page as usize / 3 % 3],
                text: c.as_str().to_owned(),
            }
        })
        .collect();
    let _ = read_disclosure(&lines);
});
