//! What a practitioner has in the calendar, as a file for other programs
//! (P5-19, REQ-CAL-14): times and „Belegt“, nothing else.

use jiff::{Timestamp, ToSpan};
use openprax_domain::calendar::MAX_MONTHS_AHEAD;
use openprax_domain::ics::{self, Busy};
use openprax_domain::{Permission, Role};
use openprax_store::calendar::{Resource, ResourceKind};
use sha2::{Digest, Sha256};

use crate::{AppError, Session};

impl Session {
    /// The practitioners whose file this user may have: all of them for the
    /// Inhaber, a Therapeut only their own times, the Empfang none.
    pub fn calendar_file_people(&self) -> Result<Vec<Resource>, AppError> {
        self.require(Permission::ReadCalendar)?;
        let me = self.me();
        let role = self.user().role;
        let mut people = self.store.calendar_resources()?;
        people.retain(|r| {
            r.data.kind == ResourceKind::Person
                && match role {
                    Role::Inhaber => true,
                    Role::Therapeut => r.data.user == Some(me),
                    Role::Empfang | Role::Abrechnung => false,
                }
        });
        Ok(people)
    }

    /// The file for one practitioner: today and everything booked after it.
    /// Cancelled and missed appointments leave the time free. Logged.
    pub fn calendar_file(&mut self, person: &str, now: Timestamp) -> Result<String, AppError> {
        if !self.calendar_file_people()?.iter().any(|r| r.id == person) {
            return Err(AppError::Forbidden);
        }
        let file = self.busy_times(person, now)?;
        let me = self.me();
        self.store.log_access(me, None, "calendar_file")?;
        Ok(file)
    }

    /// The same file again after a change, for one that is kept up to date.
    /// Whoever books does this, also without the right to choose the file, and
    /// it is not logged again.
    pub fn calendar_file_kept(&self, person: &str, now: Timestamp) -> Result<String, AppError> {
        self.require(Permission::ReadCalendar)?;
        self.busy_times(person, now)
    }

    fn busy_times(&self, person: &str, now: Timestamp) -> Result<String, AppError> {
        let zone = self.calendar_settings()?.zone;
        let today = zone.today(now);
        let last = today.saturating_add(MAX_MONTHS_AHEAD.months());
        let busy: Vec<Busy> = self
            .store
            .appointments(today, last)?
            .into_iter()
            .filter(|a| a.data.person == person && a.state.takes_time())
            .map(|a| Busy {
                uid: uid(&a.id),
                start: zone.instant(a.data.day, a.data.time.start()),
                end: zone.instant(a.data.day, a.data.time.end()),
            })
            .collect();
        Ok(ics::write(&busy, now))
    }
}

/// The ID itself says when the appointment was booked.
fn uid(id: &str) -> String {
    let hash = Sha256::digest(format!("openPrax calendar file\n{id}"));
    hex::encode(&hash[..16])
}
