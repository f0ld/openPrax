//! Reading a bank statement must never panic on arbitrary input, and must
//! never make up an amount (spec 9.4).
#![no_main]

use std::collections::HashSet;

use libfuzzer_sys::fuzz_target;
use openprax_app::camt::read_statement;

fuzz_target!(|data: &[u8]| {
    let Ok(statement) = read_statement(data) else {
        return;
    };
    let keys: HashSet<&str> = statement.credits.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(keys.len(), statement.credits.len(), "each entry once");
    assert!(statement.credits.iter().all(|c| c.amount.0 > 0));
    let sum: i64 = statement.credits.iter().map(|c| c.amount.0).sum();
    assert!(sum >= 0);
});
