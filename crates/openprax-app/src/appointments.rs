//! Appointments as a user may see and change them (P5-07, P5-22, REQ-CAL-9,
//! REQ-CAL-10).
//!
//! Names are resolved in one place, [`who`]: a blocked record is „Gesperrte
//! Akte“ wherever the calendar shows it, for every role. The Inhaber gets to the
//! name only by opening the record with a reason, which is logged. Then the
//! appointments of this one record are readable too, but not in the calendar.
//! Looking at the calendar itself is not logged, like lists of invoices (T35).

use std::collections::{BTreeSet, HashMap};
use std::fmt;

use jiff::civil::Date;
use jiff::{Timestamp, ToSpan};
use openprax_docs::contact::{ContactAppointment, ContactDoc, contact_pdf};
use openprax_docs::{Field, PracticeHeader};
use openprax_domain::calendar::{
    AppointmentState, MAX_MONTHS_AHEAD, MIN_MINUTES, PracticeZone, clock, deletion_cutoff,
};
use openprax_domain::planning::{Agenda, Booking, Conflict, FreeSearch};
use openprax_domain::{PatientId, Permission};
use openprax_store::appointments::{
    Appointment, AppointmentData, AppointmentPatient, Attendee, Contact, ContactData, NewAttendee,
};
use openprax_store::calendar::AbsenceEntry;
use openprax_store::patients::PatientRecord;

use crate::billing::german;
use crate::calendar::{CalendarSettings, invalid};
use crate::calendar_sight::Sight;
use crate::{AppError, Session};

/// Whom an appointment is for, as this user may see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    /// Blocked time („Sperrzeit“).
    Nobody,
    /// A blocked record. There is nothing in here that could name it.
    Hidden,
    Patient(AppointmentPatient),
    /// Someone without a record.
    Contact(Contact),
}

impl Who {
    /// „Muster, Max“, „Gesperrte Akte“, „Sperrzeit“
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Self::Nobody => "Sperrzeit",
            Self::Hidden => "Gesperrte Akte",
            Self::Patient(p) => &p.display_name,
            Self::Contact(c) => &c.data.name,
        }
    }

    /// The same without a name, for a screen that others can see (threat T40):
    /// „M., A.“
    #[must_use]
    pub fn initials(&self) -> String {
        match self {
            Self::Nobody | Self::Hidden => self.label().to_owned(),
            Self::Patient(_) | Self::Contact(_) => initials(self.label()),
        }
    }
}

/// „Müller-Lüdenscheidt, Anna“ becomes „M., A.“, „Jo Berg“ becomes „J. B.“
#[must_use]
pub fn initials(name: &str) -> String {
    let short = |word: &str| {
        let first = word.chars().find(|c| c.is_alphanumeric());
        let comma = if word.ends_with(',') { "," } else { "" };
        first.map(|c| format!("{c}.{comma}"))
    };
    let words: Vec<String> = name.split_whitespace().filter_map(short).collect();
    words.join(" ")
}

/// An appointment, or one version of it, as this user may see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppointmentView {
    pub id: String,
    pub version: u32,
    pub series: Option<String>,
    pub who: Who,
    /// Title and note are empty if the record is blocked.
    pub data: AppointmentData,
    pub state: AppointmentState,
    /// When the patient cancelled, as a user says; `None` if nobody knows.
    pub cancelled_at: Option<Timestamp>,
    /// Cancelled after the notice period had begun.
    pub late: bool,
    pub held: bool,
    pub author: String,
    pub changed_at: String,
}

/// An appointment as it was shown to the user who changes it. If somebody else
/// changed it in the meantime, the change is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppointmentRef {
    pub id: String,
    pub version: u32,
}

impl AppointmentView {
    #[must_use]
    pub fn reference(&self) -> AppointmentRef {
        AppointmentRef {
            id: self.id.clone(),
            version: self.version,
        }
    }
}

/// Some days of the calendar.
#[derive(Debug, Clone)]
pub struct CalendarView {
    /// Day and minute on the clock of the practice.
    pub now: (Date, u16),
    pub appointments: Vec<AppointmentView>,
    pub absences: Vec<AbsenceEntry>,
    /// Hours, closures and holidays of these days, for drawing.
    pub agenda: Agenda,
}

/// Something in the way of an appointment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictHint {
    /// A sentence for the user, without a name.
    pub text: String,
    /// Whom the other appointment is for, by itself, so that the name can be
    /// hidden on the screen (threat T40).
    pub who: Option<String>,
}

/// „Raum 1 ist von 14:00 bis 15:00 belegt (Müller, Anna).“
impl fmt::Display for ConflictHint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.who {
            Some(who) => write!(f, "{} ({who}).", self.text.trim_end_matches('.')),
            None => f.write_str(&self.text),
        }
    }
}

/// What to know before an appointment is saved. Never a refusal (REQ-CAL-3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hints {
    pub conflicts: Vec<ConflictHint>,
    /// The treatment of this patient has ended.
    pub treatment_ended: Option<Date>,
    /// The patient is marked as deceased.
    pub deceased: bool,
}

/// Where an appointment is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Calendar,
    /// With the record it belongs to, after [`Session::check_readable`].
    Record,
}

/// The one place where the calendar learns a name.
fn who(attendee: Attendee, place: Place) -> Who {
    match attendee {
        Attendee::Nobody => Who::Nobody,
        Attendee::Patient(p) if p.blocked && place == Place::Calendar => Who::Hidden,
        Attendee::Patient(p) => Who::Patient(p),
        Attendee::Contact(c) => Who::Contact(c),
    }
}

fn patient_of(a: &Appointment) -> Option<PatientId> {
    match &a.attendee {
        Attendee::Patient(p) => Some(p.id),
        _ => None,
    }
}

pub(crate) fn view(settings: &CalendarSettings, a: Appointment, place: Place) -> AppointmentView {
    let who = who(a.attendee, place);
    let mut data = a.data;
    if who == Who::Hidden {
        data.title.clear();
        data.note.clear();
    }
    let late = a.cancelled_at.is_some_and(|at| {
        let (day, start) = (data.day, data.time.start());
        settings.notice_hours > 0 && settings.zone.is_late(day, start, at, settings.notice_hours)
    });
    AppointmentView {
        id: a.id,
        version: a.version,
        series: a.series,
        who,
        data,
        state: a.state,
        cancelled_at: a.cancelled_at,
        late,
        held: a.held,
        author: a.author,
        changed_at: a.changed_at,
    }
}

/// Whether the state still allows moving it. What a claim rests on must not
/// change its day afterwards.
const fn can_be_moved(state: AppointmentState) -> bool {
    matches!(state, AppointmentState::Planned | AppointmentState::Arrived)
}

pub(crate) fn check_time(
    settings: &CalendarSettings,
    data: &AppointmentData,
    now: Timestamp,
) -> Result<(), AppError> {
    let today = settings.zone.today(now);
    let day = german(data.day);
    if data.time.minutes() < MIN_MINUTES {
        return Err(invalid(format!(
            "Ein Termin dauert mindestens {MIN_MINUTES} Minuten."
        )));
    }
    if !settings.zone.possible(data.day, data.time) {
        return Err(invalid(format!(
            "Diese Uhrzeit gibt es am {day} nicht, weil die Uhr umgestellt wird."
        )));
    }
    let last = today.saturating_add(MAX_MONTHS_AHEAD.months());
    if data.day > last {
        return Err(invalid(format!(
            "Termine sind bis zum {} möglich. Bitte das Jahr prüfen.",
            german(last)
        )));
    }
    if data.day < deletion_cutoff(settings.delete_after_months, today) {
        return Err(invalid(format!(
            "Der {day} liegt so weit zurück, dass der Termin gleich wieder gelöscht würde."
        )));
    }
    Ok(())
}

/// The appointment that is in the way.
struct Other<'a> {
    /// „von 10:00 bis 11:00“
    time: String,
    /// For whom and with whom, if this user sees it.
    seen: Option<(String, &'a str)>,
}

impl Session {
    /// The appointments of one record, or of one person without one, as far as
    /// this user sees them. The caller has checked that a blocked record was
    /// opened.
    fn views(&self, all: Vec<Appointment>) -> Result<Vec<AppointmentView>, AppError> {
        let settings = self.calendar_settings()?;
        let sight = self.sight(&settings)?;
        Ok(all
            .into_iter()
            .filter(|a| sight.has(&a.data.person))
            .map(|a| view(&settings, a, Place::Record))
            .collect())
    }

    fn agenda(
        &self,
        settings: &CalendarSettings,
        (from, to): (Date, Date),
        bookings: Vec<Booking>,
    ) -> Result<Agenda, AppError> {
        let absences = self.store.absences(from, to)?;
        Ok(Agenda::new(
            settings.zone.clone(),
            self.store.work_hours()?,
            absences.into_iter().map(|a| a.absence).collect(),
            self.public_holidays(from, to)?,
            bookings,
        ))
    }

    /// Names of practitioners and rooms by ID.
    pub(crate) fn resource_names(&self) -> Result<HashMap<String, String>, AppError> {
        let all = self.store.calendar_resources()?;
        Ok(all.into_iter().map(|r| (r.id, r.data.name)).collect())
    }

    // --- Reading -------------------------------------------------------------

    /// Days of the calendar, both included. Those booked by mistake are left
    /// out, and those of others if this user sees only their own.
    pub fn calendar(&self, from: Date, to: Date, now: Timestamp) -> Result<CalendarView, AppError> {
        let settings = self.calendar_settings()?;
        let sight = self.sight(&settings)?;
        let mut appointments = self.store.appointments(from, to)?;
        appointments.retain(|a| sight.has(&a.data.person));
        let mut bookings = self.store.bookings(from, to)?;
        bookings.retain(|b| sight.has(&b.person));
        Ok(CalendarView {
            now: settings.zone.wall_clock(now),
            appointments: appointments
                .into_iter()
                .map(|a| view(&settings, a, Place::Calendar))
                .collect(),
            absences: self.store.absences(from, to)?,
            agenda: self.agenda(&settings, (from, to), bookings)?,
        })
    }

    /// Every version, oldest first. That of a blocked record only after it was
    /// opened with a reason. Whose calendar it is in now decides who sees it,
    /// also the versions from when it was in another one.
    pub fn appointment_history(&self, id: &str) -> Result<Vec<AppointmentView>, AppError> {
        let settings = self.calendar_settings()?;
        let history = self.store.appointment_history(id)?;
        if let Some(newest) = history.last() {
            Self::check_own(&self.sight(&settings)?, [&newest.data])?;
        }
        if let Some(patient) = history.last().and_then(patient_of) {
            self.check_readable(patient)?;
        }
        let view = |a| view(&settings, a, Place::Record);
        Ok(history.into_iter().map(view).collect())
    }

    /// Those of one patient that are not deleted yet, oldest first.
    pub fn patient_appointments(
        &self,
        patient: PatientId,
    ) -> Result<Vec<AppointmentView>, AppError> {
        self.require(Permission::ReadCalendar)?;
        self.check_readable(patient)?;
        self.views(self.store.patient_appointments(patient)?)
    }

    /// Those of one patient that have not begun and that nobody cancelled.
    pub fn coming_appointments(
        &self,
        patient: PatientId,
        now: Timestamp,
    ) -> Result<Vec<AppointmentView>, AppError> {
        let now = self.calendar_settings()?.zone.wall_clock(now);
        let mut all = self.patient_appointments(patient)?;
        all.retain(|a| a.state.is_open() && (a.data.day, a.data.time.start()) > now);
        Ok(all)
    }

    /// Why the record cannot be deleted yet because of its appointments, if so.
    pub fn appointments_keep_record(
        &self,
        patient: PatientId,
        today: Date,
    ) -> Result<Option<&'static str>, AppError> {
        self.require(Permission::DeleteRecords)?;
        Ok(self.store.appointments_keep_record(patient, today)?)
    }

    /// Opens the record behind „Gesperrte Akte“: with a reason, logged, and for
    /// the Inhaber only, like every other way to a blocked record.
    pub fn open_blocked_appointment(
        &mut self,
        id: &str,
        reason: &str,
    ) -> Result<PatientRecord, AppError> {
        self.require(Permission::ReadCalendar)?;
        let appointment = self.store.appointment(id)?;
        let patient = appointment.as_ref().and_then(patient_of);
        self.open_patient(patient.ok_or(AppError::NotFound)?, Some(reason))
    }

    // --- Before saving -------------------------------------------------------

    /// What speaks against these appointments, in the same order. `moved` are
    /// those being changed: they are not in their own way.
    pub fn check_appointments(
        &self,
        who: &NewAttendee,
        wanted: &[AppointmentData],
        moved: &[AppointmentRef],
    ) -> Result<Vec<Hints>, AppError> {
        self.require(Permission::WriteAppointments)?;
        let settings = self.calendar_settings()?;
        let sight = self.sight(&settings)?;
        Self::check_own(&sight, wanted)?;
        self.check_attendee(&sight, who)?;
        let patient = match who {
            NewAttendee::Patient(id) => Some(self.bookable(*id)?),
            _ => None,
        };
        let days: BTreeSet<Date> = wanted.iter().map(|d| d.day).collect();
        let (Some(first), Some(last)) = (days.first(), days.last()) else {
            return Ok(Vec::new());
        };
        // Day by day: a series over a year must not read the whole year.
        let mut bookings = Vec::new();
        for day in &days {
            bookings.extend(self.store.bookings(*day, *day)?);
        }
        bookings.retain(|b| !moved.iter().any(|m| m.id == b.id));
        let agenda = self.agenda(&settings, (*first, *last), bookings)?;
        let names = self.resource_names()?;
        let treatment_ended = match patient {
            Some(id) => self.store.retention(id)?.and_then(|r| r.treatment_end),
            None => None,
        };
        let deceased = match patient {
            Some(id) => self.store.is_deceased(id)?,
            None => false,
        };
        wanted
            .iter()
            .map(|data| {
                let conflicts = agenda.conflicts(&Booking {
                    id: String::new(),
                    day: data.day,
                    time: data.time,
                    person: data.person.clone(),
                    room: data.room.clone(),
                    patient,
                });
                Ok(Hints {
                    conflicts: conflicts
                        .into_iter()
                        .map(|c| self.conflict_text(c, data, &names, &sight))
                        .collect::<Result<_, _>>()?,
                    treatment_ended,
                    deceased,
                })
            })
            .collect()
    }

    /// Of an appointment that this user does not see, the hint says when it is
    /// and nothing else.
    fn conflict_text(
        &self,
        conflict: Conflict,
        data: &AppointmentData,
        names: &HashMap<String, String>,
        sight: &Sight,
    ) -> Result<ConflictHint, AppError> {
        let name = |id: &str| names.get(id).map_or("", String::as_str);
        let person = name(&data.person);
        let room = data.room.as_deref().map_or("", name);
        // When, for whom and with whom the other one is.
        let other = |id: &str| -> Result<Other<'_>, AppError> {
            let a = self.store.appointment(id)?.ok_or(AppError::NotFound)?;
            let time = format!("von {}", a.data.time);
            if !sight.has(&a.data.person) {
                return Ok(Other { time, seen: None });
            }
            let person = name(&a.data.person);
            let who = who(a.attendee, Place::Calendar).label().to_owned();
            Ok(Other {
                time,
                seen: Some((who, person)),
            })
        };
        let mut in_the_way = None;
        let text = match conflict {
            Conflict::PersonBusy(id) => {
                let Other { time, seen } = other(&id)?;
                in_the_way = seen.map(|(who, _)| who);
                format!("{person} hat {time} schon einen Termin.")
            }
            Conflict::RoomBusy(id) => {
                let Other { time, seen } = other(&id)?;
                in_the_way = seen.map(|(who, _)| who);
                format!("{room} ist {time} belegt.")
            }
            Conflict::PatientBusy(id) => {
                let Other { time, seen } = other(&id)?;
                let with = seen.map_or_else(String::new, |(_, with)| format!(", bei: {with}"));
                format!("Für diese Person ist {time} schon ein Termin eingetragen{with}.")
            }
            Conflict::PracticeClosed => "Die Praxis ist geschlossen.".into(),
            Conflict::Holiday(name) => format!("Feiertag: {name}."),
            Conflict::PersonAway => format!("{person} ist abwesend."),
            Conflict::RoomAway => format!("{room} ist nicht verfügbar."),
            Conflict::OutsidePersonHours => format!("Außerhalb der Arbeitszeit von {person}."),
            Conflict::OutsideRoomHours => format!("Außerhalb der Zeiten von {room}."),
        };
        Ok(ConflictHint {
            text,
            who: in_the_way,
        })
    }

    /// The next free times. Nothing before `now` is offered.
    pub fn free_times(
        &self,
        search: &FreeSearch,
        now: Timestamp,
    ) -> Result<Vec<(Date, u16)>, AppError> {
        let settings = self.calendar_settings()?;
        if !self.sight(&settings)?.has(&search.person) {
            return Err(AppError::Forbidden);
        }
        let now = settings.zone.wall_clock(now);
        let mut search = search.clone();
        search.from = search.from.max(now);
        let last = now.0.saturating_add(MAX_MONTHS_AHEAD.months());
        search.until = search.until.min(last);
        let (from, until) = (search.from.0, search.until);
        if from > until {
            return Ok(Vec::new());
        }
        let bookings = self.store.bookings(from, until)?;
        let agenda = self.agenda(&settings, (from, until), bookings)?;
        if !agenda.has_hours(&search.person, until) {
            return Err(invalid(
                "Für die Suche fehlen noch die Arbeitszeiten. \
                 Sie lassen sich in den Einstellungen des Kalenders eintragen.",
            ));
        }
        Ok(agenda.free_times(&search))
    }

    // --- Booking and changing ------------------------------------------------

    /// A patient who can get an appointment: neither deleted nor blocked.
    pub(crate) fn bookable(&self, id: PatientId) -> Result<PatientId, AppError> {
        self.store.patient(id)?.ok_or(AppError::NotFound)?;
        self.check_not_blocked(id)?;
        Ok(id)
    }

    /// The title is the name of the type. Only a blocked time has one that was
    /// typed: next to a name it would be the place for an illness (T43).
    pub(crate) fn title(
        &self,
        data: &AppointmentData,
        for_somebody: bool,
    ) -> Result<String, AppError> {
        match &data.type_id {
            Some(id) => self
                .store
                .appointment_types()?
                .into_iter()
                .find(|t| t.id == *id && t.data.active)
                .map(|t| t.data.title)
                .ok_or_else(|| invalid("Diese Terminart steht nicht mehr zur Auswahl.")),
            None if for_somebody => Ok(String::new()),
            None => Ok(data.title.clone()),
        }
    }

    /// Books appointments, all or none; more than one are a series. Conflicts
    /// do not stop it: [`Session::check_appointments`] shows them before.
    /// Returns the IDs in the same order.
    pub fn book_appointments(
        &mut self,
        who: &NewAttendee,
        wanted: &[AppointmentData],
        now: Timestamp,
    ) -> Result<Vec<String>, AppError> {
        self.require(Permission::WriteAppointments)?;
        let sight = self.calendar_sight()?;
        Self::check_own(&sight, wanted)?;
        self.check_attendee(&sight, who)?;
        if let NewAttendee::Patient(id) = who {
            self.bookable(*id)?;
        }
        if wanted.len() > 1 {
            // More than one is a series, whichever way it was made.
            self.check_series_attendee(who)?;
        }
        let settings = self.calendar_settings()?;
        let for_somebody = *who != NewAttendee::Nobody;
        let wanted = wanted
            .iter()
            .map(|data| {
                check_time(&settings, data, now)?;
                Ok(AppointmentData {
                    title: self.title(data, for_somebody)?,
                    ..data.clone()
                })
            })
            .collect::<Result<Vec<_>, AppError>>()?;
        let me = self.me();
        Ok(self.store.book_appointments(me, who, &wanted)?)
    }

    /// The newest version, if it is still the one the user saw. Every change
    /// begins here, so nobody changes what they do not see.
    pub(crate) fn current(&self, r: &AppointmentRef) -> Result<Appointment, AppError> {
        let a = self
            .store
            .appointment(&r.id)?
            .ok_or_else(|| invalid("Diesen Termin gibt es nicht mehr."))?;
        Self::check_own(&self.calendar_sight()?, [&a.data])?;
        if a.version == r.version {
            Ok(a)
        } else {
            Err(invalid(
                "Der Termin wurde inzwischen geändert. Bitte noch einmal ansehen.",
            ))
        }
    }

    /// Moves or edits appointments, all or none. Once it took place, was missed
    /// or cancelled, only the note can change.
    pub fn change_appointments(
        &mut self,
        changes: &[(AppointmentRef, AppointmentData)],
        now: Timestamp,
    ) -> Result<(), AppError> {
        self.require(Permission::WriteAppointments)?;
        let settings = self.calendar_settings()?;
        // Nor may they be given away: the user could not take them back.
        Self::check_own(&self.sight(&settings)?, changes.iter().map(|c| &c.1))?;
        let mut new = Vec::new();
        for (r, data) in changes {
            let a = self.current(r)?;
            new.extend(self.changed(&settings, a, data, now)?);
        }
        let me = self.me();
        Ok(self.store.change_appointments(me, &new)?)
    }

    /// The appointment with the new data; `None` if nothing is different.
    fn changed(
        &self,
        settings: &CalendarSettings,
        mut a: Appointment,
        data: &AppointmentData,
        now: Timestamp,
    ) -> Result<Option<Appointment>, AppError> {
        if let Some(patient) = patient_of(&a) {
            self.check_not_blocked(patient)?;
        }
        if a.state == AppointmentState::Withdrawn {
            return Err(invalid("Der Termin ist als Fehleingabe entfernt."));
        }
        let mut data = data.clone();
        let for_somebody = a.attendee != Attendee::Nobody;
        if data.type_id != a.data.type_id {
            data.title = self.title(&data, for_somebody)?;
        } else if for_somebody || data.type_id.is_some() {
            data.title.clone_from(&a.data.title);
        }
        if data == a.data {
            return Ok(None);
        }
        let only_the_note = AppointmentData {
            note: data.note.clone(),
            ..a.data.clone()
        };
        if data != only_the_note && !can_be_moved(a.state) {
            return Err(invalid(format!(
                "Der Termin ist „{}“. Ändern lässt sich nur noch die Notiz.",
                a.state.label()
            )));
        }
        if (data.day, data.time) != (a.data.day, a.data.time) {
            check_time(settings, &data, now)?;
        }
        if data.day != a.data.day {
            // Whoever was there will have to come again.
            a.state = AppointmentState::Planned;
        }
        a.data = data;
        Ok(Some(a))
    }

    /// Says what became of appointments, all or none. `cancelled_at` is when
    /// the message of the patient came, if anybody knows; without it nothing is
    /// called late. Nothing is billed or recorded (REQ-CAL-11).
    pub fn set_appointment_state(
        &mut self,
        appointments: &[AppointmentRef],
        next: AppointmentState,
        cancelled_at: Option<Timestamp>,
        now: Timestamp,
    ) -> Result<(), AppError> {
        use AppointmentState as S;
        self.require(Permission::WriteAppointments)?;
        if cancelled_at.is_some() && next != S::CancelledByPatient {
            return Err(invalid(
                "Eine Zeit der Absage gibt es nur, wenn der Patient abgesagt hat.",
            ));
        }
        if cancelled_at.is_some_and(|at| at > now) {
            return Err(invalid("Die Absage kann nicht in der Zukunft liegen."));
        }
        // For a blocked record nothing new is recorded, but an appointment that
        // will not take place has to go.
        let ends = matches!(
            next,
            S::CancelledByPatient | S::CancelledByPractice | S::Withdrawn
        );
        let zone: PracticeZone = self.calendar_settings()?.zone;
        let mut changed = Vec::new();
        for r in appointments {
            let mut a = self.current(r)?;
            if let Some(patient) = patient_of(&a)
                && !ends
            {
                self.check_not_blocked(patient)?;
            }
            let with_someone = a.attendee != Attendee::Nobody;
            let when = (a.data.day, a.data.time.start());
            a.state
                .check_step(next, with_someone, when, zone.wall_clock(now))
                .map_err(|e| invalid(e.to_string()))?;
            // A claim rests on what happened; the same again only corrects the
            // time of the message.
            a.held &= a.state == next;
            a.state = next;
            a.cancelled_at = cancelled_at;
            changed.push(a);
        }
        let me = self.me();
        Ok(self.store.change_appointments(me, &changed)?)
    }

    /// The practice cancels everything that is still ahead, because the
    /// treatment has ended or the record is blocked. Returns how many.
    pub fn cancel_coming_appointments(
        &mut self,
        patient: PatientId,
        now: Timestamp,
    ) -> Result<usize, AppError> {
        let coming = self.coming_appointments(patient, now)?;
        let coming: Vec<_> = coming.iter().map(AppointmentView::reference).collect();
        self.set_appointment_state(&coming, AppointmentState::CancelledByPractice, None, now)?;
        Ok(coming.len())
    }

    /// Keeps a missed or cancelled appointment for a claim, or no longer.
    pub fn hold_appointment(&mut self, r: &AppointmentRef, held: bool) -> Result<(), AppError> {
        self.require(Permission::WriteAppointments)?;
        let mut a = self.current(r)?;
        if a.held == held {
            return Ok(());
        }
        if held && !a.state.may_be_held() {
            return Err(invalid(
                "Behalten lassen sich nur Termine, die der Patient versäumt oder abgesagt hat.",
            ));
        }
        a.held = held;
        let me = self.me();
        Ok(self.store.change_appointments(me, &[a])?)
    }

    // --- Persons without a record --------------------------------------------

    /// Those who still have appointments (that this user sees), by name.
    pub fn contacts(&self) -> Result<Vec<Contact>, AppError> {
        let sight = self.calendar_sight()?;
        let mut seen = Vec::new();
        for contact in self.store.contacts()? {
            match self.check_contact(&sight, &contact.id) {
                Ok(()) => seen.push(contact),
                Err(AppError::Forbidden) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(seen)
    }

    pub fn contact_appointments(&self, contact: &str) -> Result<Vec<AppointmentView>, AppError> {
        self.require(Permission::ReadCalendar)?;
        let mut all = self.store.contact_appointments(contact)?;
        all.retain(|a| a.state != AppointmentState::Withdrawn);
        self.views(all)
    }

    pub fn save_contact(&mut self, contact: &str, data: &ContactData) -> Result<(), AppError> {
        self.require(Permission::WriteAppointments)?;
        self.check_contact(&self.calendar_sight()?, contact)?;
        let me = self.me();
        Ok(self.store.save_contact(me, contact, data)?)
    }

    /// Someone without a record has become a patient: their appointments move
    /// to the record, also those with others: it is the same person. Returns how
    /// many.
    pub fn contact_to_patient(
        &mut self,
        contact: &str,
        patient: PatientId,
    ) -> Result<usize, AppError> {
        self.require(Permission::WriteAppointments)?;
        self.check_contact(&self.calendar_sight()?, contact)?;
        self.bookable(patient)?;
        let me = self.me();
        Ok(self.store.contact_to_patient(me, contact, patient)?)
    }

    /// Everything stored about someone without a record, as a PDF (Art. 15
    /// DSGVO). Who may export records may do this too; logged without the name.
    /// Always complete, also with the appointments of others: half an answer
    /// would be a wrong one.
    pub fn contact_sheet(&mut self, contact: &str, now: Timestamp) -> Result<Vec<u8>, AppError> {
        self.require(Permission::ExportRecords)?;
        self.check_contact(&self.calendar_sight()?, contact)?;
        let pdf = contact_pdf(&self.contact_doc(contact, now)?)?;
        let me = self.me();
        self.store.log_access(me, None, "contact_sheet")?;
        Ok(pdf)
    }

    fn contact_doc(&self, id: &str, now: Timestamp) -> Result<ContactDoc, AppError> {
        let settings = self.calendar_settings()?;
        let contact = self.store.contact(id)?.ok_or(AppError::NotFound)?;
        let moment = |t: Timestamp| {
            let (day, minute) = settings.zone.wall_clock(t);
            format!("{}, {} Uhr", german(day), clock(minute))
        };
        let names = self.resource_names()?;
        let current = self.store.contact_appointments(id)?;
        if current.is_empty() {
            // They have a record now, and the export of that record.
            return Err(AppError::NotFound);
        }
        let mut appointments = Vec::new();
        for a in current {
            let versions = self.store.appointment_history(&a.id)?;
            appointments.push(ContactAppointment {
                versions: versions
                    .iter()
                    .map(|v| version_fields(v, &names, &moment))
                    .collect(),
            });
        }
        let practice = self.practice()?;
        Ok(ContactDoc {
            practice: PracticeHeader {
                name: practice.name,
                owner: practice.owner,
                address: practice.address.replace('\n', ", "),
            },
            name: contact.data.name,
            phone: contact.data.phone,
            changed: contact
                .changed_at
                .parse()
                .map_or_else(|_| contact.changed_at.clone(), moment),
            changed_by: contact.author,
            delete_after_months: settings.delete_after_months,
            appointments,
            printed: moment(now),
        })
    }
}

/// One version for the sheet. What is empty is said to be empty, because the
/// sheet claims to be complete.
fn version_fields(
    v: &Appointment,
    names: &HashMap<String, String>,
    moment: &impl Fn(Timestamp) -> String,
) -> Vec<Field> {
    let text = |s: &str| if s.is_empty() { "–" } else { s }.to_owned();
    let name = |id: &str| names.get(id).cloned().unwrap_or_default();
    let written = v
        .changed_at
        .parse()
        .map_or_else(|_| v.changed_at.clone(), moment);
    let mut fields = vec![
        ("Tag", german(v.data.day)),
        ("Uhrzeit", v.data.time.to_string()),
        ("Bei", name(&v.data.person)),
        ("Raum", v.data.room.as_deref().map_or("–".into(), name)),
        ("Art", text(&v.data.title)),
        ("Notiz", text(&v.data.note)),
        ("Stand", v.state.label().to_owned()),
    ];
    if let Some(at) = v.cancelled_at {
        fields.push(("Abgesagt am", moment(at)));
    }
    if v.held {
        fields.push(("Aufbewahrt", "für eine Forderung der Praxis".into()));
    }
    if v.series.is_some() {
        fields.push(("Serie", "zusammen mit weiteren Terminen eingetragen".into()));
    }
    fields.push(("Eingetragen", format!("{written} von {}", v.author)));
    fields
        .into_iter()
        .map(|(label, value)| Field {
            label: label.into(),
            value,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use openprax_crypto::KdfParams;
    use openprax_domain::calendar::TimeRange;
    use openprax_store::calendar::{ResourceData, ResourceKind};
    use openprax_store::{DataDir, PracticeInfo};

    use super::*;
    use crate::{SetupRequest, setup_practice};

    /// Two appointments of someone without a record, with something in every
    /// column.
    fn with_a_contact(now: Timestamp) -> (tempfile::TempDir, Session) {
        let tmp = tempfile::TempDir::new().unwrap();
        let request = SetupRequest {
            practice: PracticeInfo::default(),
            owner_login: "erika".into(),
            owner_name: "Erika Autorin".into(),
            owner_password: "ein-langes-passwort".into(),
        };
        let dir = DataDir::new(tmp.path().join("p"));
        let (mut s, _) = setup_practice(&dir, &request, KdfParams::insecure_for_tests()).unwrap();
        let mut resource = |kind, name: &str| {
            let data = ResourceData {
                kind,
                user: None,
                name: name.into(),
                colour: 0,
                active: true,
            };
            s.save_calendar_resource(None, &data).unwrap()
        };
        let person = resource(ResourceKind::Person, "Tom Behandler");
        let room = resource(ResourceKind::Room, "Blauer Raum");
        let kind = openprax_store::calendar::AppointmentTypeData {
            title: "Erstgespräch".into(),
            minutes: 45,
            colour: 0,
            active: true,
            services: vec![],
        };
        let type_id = s.save_appointment_type(None, &kind).unwrap();
        let data = |day| AppointmentData {
            person: person.clone(),
            room: Some(room.clone()),
            day,
            time: TimeRange::lasting(615, 45).unwrap(),
            type_id: Some(type_id.clone()),
            title: String::new(),
            note: "Hintereingang".into(),
        };
        let who = NewAttendee::NewContact(ContactData {
            name: "Neumann".into(),
            phone: "030 1234".into(),
        });
        let both = [data(date(2027, 6, 15)), data(date(2027, 6, 22))];
        let ids = s.book_appointments(&who, &both, now).unwrap();
        let mut r = AppointmentRef {
            id: ids[0].clone(),
            version: 1,
        };
        let cancelled = "2027-06-14T07:30:00Z".parse().ok();
        let next = AppointmentState::CancelledByPatient;
        s.set_appointment_state(std::slice::from_ref(&r), next, cancelled, now)
            .unwrap();
        r.version = 2;
        s.hold_appointment(&r, true).unwrap();
        // One that was booked by mistake belongs to it as well.
        r = AppointmentRef {
            id: ids[1].clone(),
            version: 1,
        };
        let next = AppointmentState::Withdrawn;
        s.set_appointment_state(&[r], next, None, now).unwrap();
        (tmp, s)
    }

    /// REQ-CAL-15: every stored column is on the sheet, or it is said here why
    /// not. A new column makes this test fail.
    #[test]
    fn req_cal_15_the_sheet_is_complete() {
        // What identifies a row and says nothing about the person.
        const TECHNICAL: &[&str] = &[
            "id",
            "appointment_id",
            "version",
            "contact_id",
            "patient_id",
            "type_id",
        ];
        let now: Timestamp = "2027-06-14T10:00:00Z".parse().unwrap();
        let (_tmp, s) = with_a_contact(now);
        let contact = s.contacts().unwrap().remove(0);
        let doc = s.contact_doc(&contact.id, now).unwrap();
        let versions: Vec<_> = doc.appointments.iter().map(|a| a.versions.len()).collect();
        assert_eq!(versions, [3, 2]);
        let text = format!("{doc:?}");
        let written = {
            let at = s.store.contact(&contact.id).unwrap().unwrap().changed_at;
            let (day, _) = PracticeZone::from_name(PracticeZone::DEFAULT)
                .unwrap()
                .wall_clock(at.parse().unwrap());
            german(day)
        };
        let expected = [
            ("name", "Neumann"),
            ("phone", "030 1234"),
            ("updated_at", written.as_str()),
            ("author_id", "Erika Autorin"),
            ("series_id", "zusammen mit weiteren Terminen"),
            ("person_id", "Tom Behandler"),
            ("room_id", "Blauer Raum"),
            ("day", "15.06.2027"),
            ("start_min", "10:15"),
            ("duration_min", "11:00"),
            ("title", "Erstgespräch"),
            ("note", "Hintereingang"),
            ("status", "Abgesagt (Patient)"),
            ("status", "Fehleingabe"),
            ("notice_at", "14.06.2027, 09:30 Uhr"),
            ("hold", "für eine Forderung"),
            ("valid_from", written.as_str()),
        ];
        let conn = s.store.conn();
        let mut stmt = conn
            .prepare(
                "SELECT name FROM pragma_table_info('appointment_version') \
                 UNION SELECT name FROM pragma_table_info('appointment_contact')",
            )
            .unwrap();
        let columns: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for column in columns.iter().filter(|c| !TECHNICAL.contains(&c.as_str())) {
            let mut found = expected.iter().filter(|(c, _)| c == column).peekable();
            assert!(found.peek().is_some(), "{column} is on no sheet");
            for (_, value) in found {
                assert!(
                    text.contains(value),
                    "{column}: {value} is missing in {text}"
                );
            }
        }
    }
}
