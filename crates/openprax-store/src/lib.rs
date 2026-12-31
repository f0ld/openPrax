//! Storage layer of openPrax.
//!
//! One practice is one data directory ([`DataDir`]) holding a SQLCipher
//! database, the key slots that unlock it, and folders for attachments,
//! backups and logs (spec 5.3). Every write goes through a transaction that
//! also appends to the hash-chained audit log ([`audit`]).

pub mod access;
pub mod appointments;
pub mod attachments;
pub mod audit;
pub mod backup;
pub mod calendar;
pub mod calendar_link;
pub mod consents;
mod datadir;
pub mod details;
pub mod entries;
mod error;
pub mod export;
pub mod export_billing;
pub mod export_calendar;
pub mod export_prescriptions;
pub mod fee_lists;
pub mod fulltext;
pub mod icd;
pub mod import;
pub mod invoices;
pub mod job;
pub mod keyslots;
pub mod ledger;
mod migrate;
pub mod patient_files;
pub mod patients;
pub mod prescriptions;
pub mod product_use;
pub mod products;
pub mod purge;
pub mod retention;
pub mod services;
pub mod snippets;
mod store;
pub mod users;

pub use datadir::DataDir;
pub use error::StoreError;
pub use migrate::SCHEMA_VERSION;
/// Limits a fee list has to keep, so that its items can be recorded as services.
pub const SERVICE_LIMITS: (usize, usize) = (services::MAX_NUMBER_LEN, services::MAX_TITLE_LEN);
pub use store::{PracticeInfo, Store};

/// Current UTC time as stored in the database.
pub(crate) fn now() -> String {
    jiff::Timestamp::now().to_string()
}
