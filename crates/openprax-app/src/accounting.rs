//! Bookings and the answers about a year (P7-08).

use openprax_domain::Permission;
use openprax_domain::tax_year::YearAnswers;

use crate::{AppError, Session};

impl Session {
    /// What the practice has answered about a year. Whoever records expenses
    /// needs it, because it decides about VAT and small assets.
    pub fn year_answers(&self, year: i16) -> Result<YearAnswers, AppError> {
        self.require(Permission::RecordExpenses)?;
        Ok(self.store.year_answers(year)?)
    }

    pub fn save_year_answers(&mut self, year: i16, answers: &YearAnswers) -> Result<(), AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.save_year_answers(me, year, answers)?)
    }
}
