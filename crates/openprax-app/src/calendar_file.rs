//! What a practitioner has in the calendar, as a file for other programs
//! (P5-19, REQ-CAL-14): times and „Belegt“, nothing else.

use jiff::{Timestamp, ToSpan};
use openprax_domain::Permission;
use openprax_domain::calendar::{AppointmentState, MAX_MONTHS_AHEAD};
use openprax_domain::ics::{self, Busy};
use openprax_store::calendar::ResourceKind;
use sha2::{Digest, Sha256};

use crate::{AppError, Session};

impl Session {
    /// The file for one practitioner: today and everything booked after it.
    /// Cancelled and missed appointments leave the time free.
    pub fn calendar_file(&self, person: &str, now: Timestamp) -> Result<String, AppError> {
        self.require(Permission::ReadCalendar)?;
        let known = self.store.calendar_resources()?;
        if !known
            .iter()
            .any(|r| r.id == person && r.data.kind == ResourceKind::Person)
        {
            return Err(AppError::NotFound);
        }
        let zone = self.calendar_settings()?.zone;
        let today = zone.today(now);
        let last = today.saturating_add(MAX_MONTHS_AHEAD.months());
        let busy: Vec<Busy> = self
            .store
            .appointments(today, last)?
            .into_iter()
            .filter(|a| a.data.person == person && takes_time(a.state))
            .map(|a| Busy {
                uid: uid(&a.id),
                start: zone.instant(a.data.day, a.data.time.start()),
                end: zone.instant(a.data.day, a.data.time.end()),
            })
            .collect();
        Ok(ics::write(&busy, now))
    }
}

fn takes_time(state: AppointmentState) -> bool {
    match state {
        AppointmentState::Planned | AppointmentState::Arrived | AppointmentState::Done => true,
        AppointmentState::CancelledByPatient
        | AppointmentState::CancelledByPractice
        | AppointmentState::Missed
        | AppointmentState::Withdrawn => false,
    }
}

/// The ID itself says when the appointment was booked.
fn uid(id: &str) -> String {
    let hash = Sha256::digest(format!("openPrax calendar file\n{id}"));
    hex::encode(&hash[..16])
}
