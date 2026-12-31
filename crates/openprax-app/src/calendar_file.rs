//! What a practitioner has in the calendar, as a file for other programs
//! (P5-19, REQ-CAL-14): times and „Belegt“, nothing else. If the Inhaber
//! chose so (owner's decision of 2026-12-27, A-31), the name of the person
//! instead of „Belegt“, and still nothing else.

use jiff::{Timestamp, ToSpan};
use openprax_domain::calendar::MAX_MONTHS_AHEAD;
use openprax_domain::ics::{self, Busy};
use openprax_domain::{Permission, Role};
use openprax_store::appointments::Attendee;
use openprax_store::calendar::{Resource, ResourceKind};
use sha2::{Digest, Sha256};

use crate::{AppError, Session};

/// The key in `practice_detail`; "1" is on, anything else is off. Not one of
/// the keys of [`crate::CalendarSettings`]: the page of the rules saves those
/// all at once, and this one needs its own, deliberate step.
const NAMES_KEY: &str = "calendar.file_names";

/// A calendar file, and what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcsFile {
    pub text: String,
    /// It names the persons with an appointment (not those of blocked records
    /// or blocked times). The user is told this wherever the file is saved.
    pub names: bool,
}

/// What [`Session::write_kept_file`] wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptWritten {
    /// The file names people.
    pub names: bool,
    /// The file held names before.
    pub before: bool,
}

impl Session {
    /// Whether the calendar file holds names. Off until the Inhaber says so.
    pub fn calendar_file_names(&self) -> Result<bool, AppError> {
        self.require(Permission::ReadCalendar)?;
        self.names_set()
    }

    fn names_set(&self) -> Result<bool, AppError> {
        Ok(self.store.details(&[NAMES_KEY])?[0] == "1")
    }

    /// Switches names in the calendar file on or off, for the whole practice.
    /// The change is in the audit log. Files that are kept up to date are
    /// written again by the program that holds them, not here.
    pub fn set_calendar_file_names(&mut self, on: bool) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        let value = if on { "1" } else { "0" };
        Ok(self.store.set_details(me, &[(NAMES_KEY, value)])?)
    }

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
    /// Cancelled and missed appointments leave the time free. Logged, with
    /// whether the file holds names.
    pub fn calendar_file(&mut self, person: &str, now: Timestamp) -> Result<IcsFile, AppError> {
        if !self.calendar_file_people()?.iter().any(|r| r.id == person) {
            return Err(AppError::Forbidden);
        }
        let file = self.busy_times(person, now)?;
        let me = self.me();
        let action = if file.names {
            "calendar_file_names"
        } else {
            "calendar_file"
        };
        self.store.log_access(me, None, action)?;
        Ok(file)
    }

    /// Writes the file that is kept up to date again, after a change of an
    /// appointment, of a name, of a blocked record or of a deletion. Whoever
    /// is signed in does this, also a role that may not see the calendar
    /// (Abrechnung changes master data, and the clean-up runs for everybody):
    /// the content goes to `write` and nowhere else, and only the fact whether
    /// it names people comes back. Nothing is logged unless the file starts to
    /// hold names; that is noted in the access log first (the entry of its
    /// first saving says „Belegt“), and `remember(true)` is called before the
    /// file is written, so that neither can say less than the disk does.
    /// `remember(false)` follows only a successful write without names.
    pub fn write_kept_file(
        &mut self,
        person: &str,
        now: Timestamp,
        before: bool,
        remember: &mut dyn FnMut(bool) -> Result<(), String>,
        write: &mut dyn FnMut(&str) -> Result<(), String>,
    ) -> Result<KeptWritten, String> {
        let file = self.busy_times(person, now).map_err(|e| e.to_string())?;
        if file.names && !before {
            let me = self.me();
            self.store
                .log_access(me, None, "calendar_file_kept_names")
                .map_err(|e| AppError::from(e).to_string())?;
            remember(true)?;
        }
        write(&file.text)?;
        if !file.names && before {
            // If this fails the file is taken for one with names for a while.
            let _ = remember(false);
        }
        Ok(KeptWritten {
            names: file.names,
            before,
        })
    }

    fn busy_times(&self, person: &str, now: Timestamp) -> Result<IcsFile, AppError> {
        let names = self.names_set()?;
        Ok(IcsFile {
            text: ics::write(&self.busy(person, names, now)?, now),
            names,
        })
    }

    /// When a practitioner is busy, today and later; also what a calendar at a
    /// provider gets ([`crate::calendar_link`]).
    pub(crate) fn busy(
        &self,
        person: &str,
        names: bool,
        now: Timestamp,
    ) -> Result<Vec<Busy>, AppError> {
        let zone = self.calendar_values()?.zone;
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
                name: names.then(|| name(&a.attendee)).flatten(),
            })
            .collect();
        Ok(busy)
    }
}

/// The name of the person, if there is one that may be named: not for a blocked
/// time, and not for a blocked record (REQ-CAL-10), whatever the screen shows
/// (T40 is about the screen only).
fn name(attendee: &Attendee) -> Option<String> {
    match attendee {
        Attendee::Patient(p) if !p.blocked => Some(p.display_name.clone()),
        Attendee::Contact(c) => Some(c.data.name.clone()),
        Attendee::Patient(_) | Attendee::Nobody => None,
    }
}

/// The ID itself says when the appointment was booked.
fn uid(id: &str) -> String {
    let hash = Sha256::digest(format!("openPrax calendar file\n{id}"));
    hex::encode(&hash[..16])
}
