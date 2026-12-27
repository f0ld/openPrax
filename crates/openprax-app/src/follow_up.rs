//! What is left to do after appointments (P5-17, P5-20, REQ-CAL-12).
//!
//! Appointments are deleted after some months, treatments are not. So the date
//! of every treatment has to be in the record by then, with an entry or a
//! service. Nothing here writes anything by itself (REQ-CAL-11).

use jiff::Timestamp;
use jiff::civil::Date;
use openprax_domain::calendar::{AppointmentState, claim_until, deletion_day};
use openprax_domain::{PatientId, Permission};
use openprax_store::StoreError;
use openprax_store::services::PerformedData;

use crate::appointments::{AppointmentView, Place, Who, view};
use crate::calendar::CalendarSettings;
use crate::{AppError, Session};

/// What is missing after an appointment of an earlier day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfinished {
    /// Nobody has said whether it took place.
    State,
    /// It is done, and the record has neither an entry nor a service of that
    /// day.
    Entry,
    /// It is done, for someone without a record.
    Record,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenEnd {
    pub appointment: AppointmentView,
    pub missing: Unfinished,
    /// The day on which the appointment is deleted, whatever is missing.
    pub deleted_on: Date,
}

/// An appointment that the patient missed or cancelled late.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissedAppointment {
    pub appointment: AppointmentView,
    /// Since when it was booked for this day and time.
    pub booked_at: Timestamp,
    pub deleted_on: Date,
}

/// The services of an appointment that is done, for the user to check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceProposal {
    /// Those of the type, with the fees of today. May be empty.
    pub services: Vec<PerformedData>,
    /// How many of the type are no longer in the price list.
    pub gone: usize,
}

/// When it is deleted. One that is overdue goes with the next run.
fn deleted_on(settings: &CalendarSettings, a: &AppointmentView, today: Date) -> Date {
    let day = a.data.day;
    let gone = if a.held {
        claim_until(day).tomorrow().unwrap_or(Date::MAX)
    } else {
        deletion_day(day, settings.delete_after_months)
    };
    gone.max(today)
}

impl Session {
    /// Appointments of earlier days that are not finished, oldest first. Those
    /// of today are in the list of today. Whether there is an entry is for those
    /// who may read entries.
    pub fn open_ends(&self, now: Timestamp) -> Result<Vec<OpenEnd>, AppError> {
        self.require(Permission::ReadCalendar)?;
        let clinical = self.user().role.allows(Permission::ReadClinical);
        let settings = self.calendar_settings()?;
        let today = settings.zone.today(now);
        let sight = self.sight(&settings)?;
        let mut out = Vec::new();
        for a in self.store.unfinished_appointments(today)? {
            if !sight.has(&a.data.person) {
                continue;
            }
            let a = view(&settings, a, Place::Calendar);
            let missing = if a.state.is_open() {
                Unfinished::State
            } else if !clinical {
                continue;
            } else if let Who::Patient(p) = &a.who {
                if self.has_entry_on(&settings, Some(p.id), a.data.day)? {
                    continue;
                }
                Unfinished::Entry
            } else {
                Unfinished::Record
            };
            out.push(OpenEnd {
                deleted_on: deleted_on(&settings, &a, today),
                appointment: a,
                missing,
            });
        }
        Ok(out)
    }

    /// How many [`Session::open_ends`] there are: first those that nobody said
    /// anything about, then those that are done without an entry. For the start
    /// page, which does not need the appointments themselves.
    pub fn open_end_counts(&self, now: Timestamp) -> Result<(usize, usize), AppError> {
        self.require(Permission::ReadCalendar)?;
        let clinical = self.user().role.allows(Permission::ReadClinical);
        let settings = self.calendar_settings()?;
        let sight = self.sight(&settings)?;
        let (mut open, mut unrecorded) = (0, 0);
        self.store.each_unfinished(settings.zone.today(now), |a| {
            if !sight.has(&a.person) {
                return Ok(());
            }
            if !a.done {
                open += 1;
            } else if clinical && !self.has_entry_on(&settings, a.patient, a.day)? {
                unrecorded += 1;
            }
            Ok(())
        })?;
        Ok((open, unrecorded))
    }

    /// Whether there is an entry of this day in the record, if there is one.
    fn has_entry_on(
        &self,
        settings: &CalendarSettings,
        patient: Option<PatientId>,
        day: Date,
    ) -> Result<bool, StoreError> {
        let Some(patient) = patient else {
            return Ok(false);
        };
        let start = |day| settings.zone.instant(day, 0);
        let next = day.tomorrow().unwrap_or(Date::MAX);
        self.store
            .has_entry_between(patient, start(day), start(next))
    }

    /// Appointments that were missed or cancelled late, and those kept for a
    /// claim; the newest first.
    pub fn missed_appointments(&self, now: Timestamp) -> Result<Vec<MissedAppointment>, AppError> {
        self.require(Permission::ReadCalendar)?;
        let settings = self.calendar_settings()?;
        let today = settings.zone.today(now);
        let sight = self.sight(&settings)?;
        let mut out = Vec::new();
        for (a, booked) in self.store.missed_appointments()? {
            if !sight.has(&a.data.person) {
                continue;
            }
            let a = view(&settings, a, Place::Calendar);
            if a.state != AppointmentState::Missed && !a.late && !a.held {
                continue;
            }
            out.push(MissedAppointment {
                booked_at: booked.parse().map_err(|_| AppError::NotFound)?,
                deleted_on: deleted_on(&settings, &a, today),
                appointment: a,
            });
        }
        Ok(out)
    }

    /// What to record for an appointment, or nothing: if it did not take place,
    /// if this user records no services, if there is no record or no price list,
    /// or if there are services of that day already.
    pub fn services_to_record(
        &self,
        a: &AppointmentView,
    ) -> Result<Option<ServiceProposal>, AppError> {
        let Who::Patient(patient) = &a.who else {
            return Ok(None);
        };
        let took_place = a.state.is_open() || a.state == AppointmentState::Done;
        let allowed = self.user().role.allows(Permission::RecordServices);
        if !took_place || !allowed || patient.blocked {
            return Ok(None);
        }
        let prices = self.services(false)?;
        let recorded = self.performed_services(patient.id)?;
        if prices.is_empty() || recorded.iter().any(|p| p.data.day == a.data.day) {
            return Ok(None);
        }
        let types = self.store.appointment_types()?;
        let wanted = types
            .into_iter()
            .find(|t| Some(&t.id) == a.data.type_id.as_ref())
            .map(|t| t.data.services)
            .unwrap_or_default();
        let services: Vec<PerformedData> = wanted
            .iter()
            .filter_map(|w| {
                let price = &prices.iter().find(|p| p.id == w.service_id)?.data;
                Some(PerformedData {
                    day: a.data.day,
                    service_id: Some(w.service_id.clone()),
                    number: price.number.clone(),
                    title: price.title.clone(),
                    by_analogy: false,
                    quantity: w.quantity,
                    fee: price.fee,
                    vat: price.vat,
                })
            })
            .collect();
        Ok(Some(ServiceProposal {
            gone: wanted.len() - services.len(),
            services,
        }))
    }
}
