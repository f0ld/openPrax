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
    let debits = &statement.paid_out.entries;
    let keys: HashSet<&str> = statement
        .credits
        .iter()
        .map(|c| c.key.as_str())
        .chain(debits.iter().map(|d| d.key.as_str()))
        .collect();
    let all = statement.credits.len() + debits.len();
    assert_eq!(keys.len(), all, "each entry once, in one direction");
    assert!(debits.iter().all(|d| d.amount.0 > 0));
    assert!(statement.credits.iter().all(|c| c.amount.0 > 0));
    let sum: i64 = statement.credits.iter().map(|c| c.amount.0).sum();
    assert!(sum >= 0);
});
