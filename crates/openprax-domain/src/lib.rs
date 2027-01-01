//! Domain model of openPrax.
//!
//! This crate holds entities, value objects and business rules. It performs no
//! I/O and depends on no other openPrax crate, so every rule can be tested in
//! isolation.

pub mod accounting;
pub mod assets;
pub mod authority;
pub mod bank;
pub mod batch;
pub mod billing;
pub mod booking;
pub mod calendar;
pub mod consent;
pub mod depreciation;
pub mod diagnosis;
pub mod diff;
pub mod entry;
pub mod holiday;
pub mod ics;
pub mod ids;
pub mod interest;
pub mod money;
pub mod patient;
pub mod planning;
pub mod prescription;
pub mod product;
pub mod quick_line;
pub mod retention;
pub mod role;
pub mod search;
pub mod snippet;
pub mod statistics;
pub mod tax_year;
pub mod typed;
pub mod year_items;

pub use ids::{EntryId, PatientId, UserId};
pub use money::Cents;
pub use role::{Permission, Role};
