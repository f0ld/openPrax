//! Whose appointments a user sees and changes (owner's decision E-18 of
//! 2026-12-27, A-32).
//!
//! In a small practice everybody stands in for everybody, so all is the
//! default. The Inhaber can limit the Therapeuten to the calendars that are
//! their own ([`crate::ResourceData::user`]). The Inhaber and the reception
//! always see all of them; the reception could not book otherwise.
//!
//! Every way to an appointment asks here. What stays visible of the others:
//! their names, hours and absences, that a room or a patient is taken at a time
//! (without for whom or with whom), and what the law wants to be complete, the
//! answer to a request under Art. 15 DSGVO.

use openprax_domain::{Permission, Role};
use openprax_store::appointments::NewAttendee;

use crate::calendar::CalendarSettings;
use crate::{AppError, AppointmentData, Session};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sight {
    Everybody,
    /// Only the calendars with these IDs. None at all, if the Inhaber has not
    /// said yet which calendar belongs to this user.
    Own(Vec<String>),
}

impl Sight {
    /// Whether the appointments of this practitioner are in it.
    #[must_use]
    pub fn has(&self, person: &str) -> bool {
        match self {
            Self::Everybody => true,
            Self::Own(own) => own.iter().any(|id| id == person),
        }
    }
}

impl Session {
    /// Whose appointments the signed-in user sees and changes.
    pub fn calendar_sight(&self) -> Result<Sight, AppError> {
        self.sight(&self.calendar_settings()?)
    }

    pub(crate) fn sight(&self, settings: &CalendarSettings) -> Result<Sight, AppError> {
        self.require(Permission::ReadCalendar)?;
        if self.user().role != Role::Therapeut || settings.therapists_see_all {
            return Ok(Sight::Everybody);
        }
        let me = self.me();
        let mut own = self.store.calendar_resources()?;
        own.retain(|r| r.data.user == Some(me));
        Ok(Sight::Own(own.into_iter().map(|r| r.id).collect()))
    }

    /// Refuses appointments in somebody else's calendar.
    pub(crate) fn check_own<'a>(
        sight: &Sight,
        wanted: impl IntoIterator<Item = &'a AppointmentData>,
    ) -> Result<(), AppError> {
        if wanted.into_iter().all(|data| sight.has(&data.person)) {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    /// Someone without a record is known only through their appointments: who
    /// sees none of them does not see the person either.
    pub(crate) fn check_contact(&self, sight: &Sight, contact: &str) -> Result<(), AppError> {
        if *sight == Sight::Everybody {
            return Ok(());
        }
        let all = self.store.contact_appointments(contact)?;
        if all.iter().any(|a| sight.has(&a.data.person)) {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    pub(crate) fn check_attendee(&self, sight: &Sight, who: &NewAttendee) -> Result<(), AppError> {
        match who {
            NewAttendee::Contact(id) => self.check_contact(sight, id),
            NewAttendee::Nobody | NewAttendee::Patient(_) | NewAttendee::NewContact(_) => Ok(()),
        }
    }
}
