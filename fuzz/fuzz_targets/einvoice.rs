//! Reading an e-invoice must never panic on arbitrary input, and what it
//! proposes for a booking must be the amount of the invoice (spec 9.4, T63).
#![no_main]

use libfuzzer_sys::fuzz_target;
use openprax_app::einvoice::read_einvoice;

fuzz_target!(|data: &[u8]| {
    let Ok(invoice) = read_einvoice(data) else {
        return;
    };
    for text in [&invoice.number, &invoice.seller, &invoice.buyer] {
        assert!(text.chars().count() <= 5_000);
        assert!(!text.chars().any(char::is_control));
    }
    let Ok(lines) = invoice.proposal() else {
        return;
    };
    assert!(!lines.is_empty());
    let sum: i64 = lines.iter().map(|l| l.gross.0).sum();
    assert_eq!(sum.abs(), invoice.gross.0.abs());
    assert_eq!(invoice.payable, invoice.gross);
    let tax: i64 = lines.iter().map(|l| l.vat.0).sum();
    assert_eq!(tax.abs(), invoice.vat.0.abs());
});
