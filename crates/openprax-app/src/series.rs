//! Series of appointments and changes that reach more than one (P5-14,
//! REQ-CAL-5).
//!
//! A series is a group of plain appointments with a common ID; nothing here is
//! stored apart from them. The preview and the booking are two steps with the
//! same checks: what changed in between is noticed, not overwritten.

use jiff::Timestamp;
use jiff::ToSpan;
use openprax_domain::Permission;
use openprax_domain::calendar::{AppointmentState, MAX_SERIES, TimeRange, series_days};
use openprax_store::appointments::{AppointmentData, NewAttendee};

use crate::appointments::{
    AppointmentRef, AppointmentView, ConflictHint, Hints, Place, Who, check_time, view,
};
use crate::billing::german;
use crate::calendar::invalid;
use crate::{AppError, Session};

/// How far a change to one appointment of a series reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// „Nur dieser Termin“
    OnlyThis,
    /// „Dieser und alle folgenden“: those after it that are still planned.
    ThisAndFollowing,
}

/// One date of a series as the preview shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesLine {
    pub data: AppointmentData,
    /// Holiday, closure, absence, hours, overlaps: what speaks against the
    /// date. Never a refusal.
    pub hints: Hints,
    /// Why the date cannot be booked at all, such as a time that does not exist
    /// on the day. The date stays in the list and has to be skipped or moved;
    /// nothing is shifted silently.
    pub refused: Option<String>,
}

/// Two dates of the same series on top of each other cannot be seen in the
/// calendar yet.
const AMONG_THEMSELVES: &str = "Dieser Termin überschneidet sich mit einem anderen der Serie.";

impl Session {
    /// The patient of a series: neither blocked nor deleted, and the treatment
    /// has not ended. A single appointment after the end of the treatment is a
    /// question („Behandlung wieder aufnehmen“); a whole series is not.
    pub(crate) fn check_series_attendee(&self, who: &NewAttendee) -> Result<(), AppError> {
        let NewAttendee::Patient(id) = who else {
            return Ok(());
        };
        self.bookable(*id)?;
        if let Some(end) = self.store.retention(*id)?.and_then(|r| r.treatment_end) {
            return Err(invalid(format!(
                "Die Behandlung wurde am {} beendet. Für eine Serie bitte zuerst \
                 die Behandlung wieder aufnehmen.",
                german(end)
            )));
        }
        Ok(())
    }

    /// The dates of a series for the preview: `first`, then every
    /// `every_weeks` weeks, `times` in all. Both numbers are always entered by
    /// the user (REQ-MDR-2). Writes nothing.
    pub fn preview_series(
        &self,
        who: &NewAttendee,
        first: &AppointmentData,
        every_weeks: u16,
        times: usize,
        now: Timestamp,
    ) -> Result<Vec<SeriesLine>, AppError> {
        self.require(Permission::WriteAppointments)?;
        let days =
            series_days(first.day, every_weeks, times).map_err(|e| invalid(e.to_string()))?;
        let wanted: Vec<_> = days
            .into_iter()
            .map(|day| AppointmentData {
                day,
                ..first.clone()
            })
            .collect();
        self.check_series(who, &wanted, now)
    }

    /// Looks at dates again, such as after one was moved. In the order given.
    pub fn check_series(
        &self,
        who: &NewAttendee,
        wanted: &[AppointmentData],
        now: Timestamp,
    ) -> Result<Vec<SeriesLine>, AppError> {
        self.require(Permission::WriteAppointments)?;
        if wanted.len() > MAX_SERIES {
            return Err(invalid(format!(
                "Eine Serie hat höchstens {MAX_SERIES} Termine."
            )));
        }
        self.check_series_attendee(who)?;
        let settings = self.calendar_settings()?;
        let mut hints = self.check_appointments(who, wanted, &[])?;
        for (i, (a, hint)) in wanted.iter().zip(&mut hints).enumerate() {
            let touches = |(j, b): (usize, &AppointmentData)| {
                j != i && a.day == b.day && a.time.overlaps(b.time)
            };
            if wanted.iter().enumerate().any(touches) {
                hint.conflicts.push(ConflictHint {
                    text: AMONG_THEMSELVES.into(),
                    who: None,
                });
            }
        }
        Ok(wanted
            .iter()
            .zip(hints)
            .map(|(data, hints)| SeriesLine {
                refused: check_time(&settings, data, now)
                    .err()
                    .map(|e| e.to_string()),
                data: data.clone(),
                hints,
            })
            .collect())
    }

    /// Books what the preview showed, all or none, as one series. Everything is
    /// checked once more: if something in the calendar changed since the
    /// preview, nothing is booked and the user looks again.
    pub fn book_series(
        &mut self,
        who: &NewAttendee,
        shown: &[SeriesLine],
        now: Timestamp,
    ) -> Result<Vec<String>, AppError> {
        self.require(Permission::WriteAppointments)?;
        if let Some(day) = shown.iter().find(|l| l.refused.is_some()) {
            let why = day.refused.as_deref().unwrap_or_default();
            return Err(invalid(format!(
                "Der Termin am {} lässt sich nicht eintragen: {why} Bitte überspringen oder verschieben.",
                german(day.data.day)
            )));
        }
        let wanted: Vec<_> = shown.iter().map(|l| l.data.clone()).collect();
        if self.check_series(who, &wanted, now)? != shown {
            return Err(invalid(
                "Seit der Vorschau hat sich im Kalender etwas geändert. \
                 Bitte die Vorschau noch einmal ansehen.",
            ));
        }
        let me = self.me();
        let for_somebody = *who != NewAttendee::Nobody;
        let wanted = wanted
            .into_iter()
            .map(|data| {
                Ok(AppointmentData {
                    title: self.title(&data, for_somebody)?,
                    ..data
                })
            })
            .collect::<Result<Vec<_>, AppError>>()?;
        Ok(self.store.book_appointments(me, who, &wanted)?)
    }

    // --- Changing one or more --------------------------------------------------

    /// The appointments a change reaches, the chosen one first: with
    /// `ThisAndFollowing` also those of its series that are later and still
    /// planned. Earlier ones, and those whose state somebody already changed
    /// (arrived, cancelled, missed, …), are never in it. Nor are those in a
    /// calendar that this user does not see.
    pub fn series_reach(
        &self,
        r: &AppointmentRef,
        scope: Scope,
    ) -> Result<Vec<AppointmentView>, AppError> {
        self.require(Permission::WriteAppointments)?;
        let settings = self.calendar_settings()?;
        let chosen = self.current(r)?;
        let mut reach = vec![chosen.clone()];
        if let (Scope::ThisAndFollowing, Some(series)) = (scope, &chosen.series) {
            let sight = self.sight(&settings)?;
            let all = self.store.series_appointments(series)?;
            let place = all.iter().position(|a| a.id == chosen.id);
            reach.extend(
                all.into_iter()
                    .skip(place.map_or(usize::MAX, |p| p + 1))
                    .filter(|a| a.state == AppointmentState::Planned && sight.has(&a.data.person)),
            );
        }
        Ok(reach
            .into_iter()
            .map(|a| view(&settings, a, Place::Calendar))
            .collect())
    }

    /// What the appointments of a change become when the chosen one gets
    /// `new`. The chosen one takes everything; those after it only what was
    /// changed: the same distance in days, a new time of day or length, another
    /// practitioner, room, type or note. Meant to be checked and then given to
    /// [`Session::change_appointments`], which does all or none.
    pub fn series_changes(
        &self,
        r: &AppointmentRef,
        new: &AppointmentData,
        scope: Scope,
    ) -> Result<Vec<(AppointmentRef, AppointmentData)>, AppError> {
        let reach = self.series_reach(r, scope)?;
        let Some((chosen, rest)) = reach.split_first() else {
            return Ok(Vec::new());
        };
        let mut changes = vec![(chosen.reference(), new.clone())];
        for a in rest {
            changes.push((
                a.reference(),
                carry_over(&chosen.data, new, &a.data, chosen.who == Who::Nobody)?,
            ));
        }
        Ok(changes)
    }
}

/// `other` with what differs between `old` and `new` applied to it.
fn carry_over(
    old: &AppointmentData,
    new: &AppointmentData,
    other: &AppointmentData,
    blocked_time: bool,
) -> Result<AppointmentData, AppError> {
    let days = new.day.since(old.day).map_or(0, |s| s.get_days());
    let day = other
        .day
        .checked_add(days.days())
        .map_err(|_| invalid("Das Datum liegt zu weit in der Zukunft."))?;
    let (start, minutes) = (new.time.start(), new.time.minutes());
    let start = if start == old.time.start() {
        other.time.start()
    } else {
        start
    };
    let minutes = if minutes == old.time.minutes() {
        other.time.minutes()
    } else {
        minutes
    };
    let time = TimeRange::lasting(start, minutes).ok_or_else(|| {
        invalid(format!(
            "Der Termin am {} würde erst nach Mitternacht enden.",
            german(day)
        ))
    })?;
    let pick = |changed: bool, new: &Option<String>, other: &Option<String>| {
        if changed { new.clone() } else { other.clone() }
    };
    Ok(AppointmentData {
        person: if new.person == old.person {
            other.person.clone()
        } else {
            new.person.clone()
        },
        room: pick(new.room != old.room, &new.room, &other.room),
        day,
        time,
        type_id: pick(new.type_id != old.type_id, &new.type_id, &other.type_id),
        // Only a blocked time has a title that was typed; next to a name it
        // stays what the type says (T43).
        title: if blocked_time && new.title != old.title {
            new.title.clone()
        } else {
            other.title.clone()
        },
        note: if new.note == old.note {
            other.note.clone()
        } else {
            new.note.clone()
        },
    })
}
