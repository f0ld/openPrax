//! What the practice sets for its calendar, the month at a glance, and the
//! automatic deletion (P5-08, P5-09, ADR-012). Appointments themselves are in
//! `appointments.rs`.
//!
//! Every function that depends on the time takes `now` from the caller and
//! looks at it in the time zone of the practice, never in that of the computer.

use std::collections::HashMap;

use jiff::Timestamp;
use jiff::civil::Date;
use openprax_domain::Permission;
use openprax_domain::calendar::{
    AppointmentState, CleanUpStep, DEFAULT_DELETE_AFTER_MONTHS, DELETE_AFTER_MONTHS, PracticeZone,
    claim_cutoff, clean_up_step, deletion_cutoff,
};
use openprax_domain::holiday::{FIRST_YEAR, State, holidays};
use openprax_domain::planning::{Absence, ClosedDay, WorkHours};
use openprax_store::StoreError;
use openprax_store::appointments::{Attendee, CleanUpReport};
use openprax_store::calendar::{
    AbsenceEntry, AppointmentType, AppointmentTypeData, Resource, ResourceData,
};

use crate::calendar_sight::Sight;
use crate::{AppError, Session};

pub(crate) fn invalid(message: impl Into<String>) -> AppError {
    AppError::Store(StoreError::Invalid(message.into()))
}

// --- Settings ----------------------------------------------------------------

/// Minutes between two lines of the calendar that can be chosen.
pub const GRID_MINUTES: [u16; 6] = [5, 10, 15, 20, 30, 60];
/// Longest notice period: a week.
const MAX_NOTICE_HOURS: u16 = 7 * 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarSettings {
    pub zone: PracticeZone,
    /// The Bundesland; without one no public holidays are shown.
    pub state: Option<State>,
    /// Which of the days in [`local_holidays`] are holidays where the practice
    /// is. By name, because Bavaria has two that hold in different places.
    pub local_holidays: Vec<String>,
    pub grid_minutes: u16,
    /// Months after which past appointments are deleted (A-28).
    pub delete_after_months: u8,
    /// Hours before an appointment until which cancelling is in time (A-35).
    /// Zero: there is no such rule.
    pub notice_hours: u16,
    /// Therapeuten see and change the appointments of everybody (A-32), or
    /// only those in their own calendars.
    pub therapists_see_all: bool,
}

impl Default for CalendarSettings {
    fn default() -> Self {
        Self {
            zone: PracticeZone::from_name(PracticeZone::DEFAULT).expect("built in"),
            state: None,
            local_holidays: Vec::new(),
            grid_minutes: 15,
            delete_after_months: DEFAULT_DELETE_AFTER_MONTHS,
            notice_hours: 24,
            therapists_see_all: true,
        }
    }
}

const KEYS: [&str; 7] = [
    "calendar.time_zone",
    "calendar.state",
    "calendar.local_holidays",
    "calendar.grid_min",
    "calendar.delete_after_months",
    "calendar.notice_hours",
    "calendar.therapists_see_all",
];

impl CalendarSettings {
    /// A stored value that makes no sense counts as not set. Only the deletion
    /// period is then the longest one: deleting too early cannot be undone. And
    /// whose appointments a Therapeut sees is then only their own.
    fn from_values(values: Vec<String>) -> Self {
        let mut s = Self::default();
        let mut v = values.into_iter();
        let mut next = || v.next().unwrap_or_default();
        if let Some(zone) = PracticeZone::from_name(&next()) {
            s.zone = zone;
        }
        s.state = State::from_code(&next());
        s.local_holidays = next().lines().map(str::to_owned).collect();
        if let Ok(grid) = next().parse()
            && GRID_MINUTES.contains(&grid)
        {
            s.grid_minutes = grid;
        }
        let months = next();
        if !months.is_empty() {
            s.delete_after_months = months
                .parse()
                .ok()
                .filter(|m| DELETE_AFTER_MONTHS.contains(m))
                .unwrap_or(*DELETE_AFTER_MONTHS.end());
        }
        if let Ok(hours) = next().parse()
            && hours <= MAX_NOTICE_HOURS
        {
            s.notice_hours = hours;
        }
        s.therapists_see_all = matches!(next().as_str(), "" | "1");
        s
    }

    fn values(&self) -> [String; 7] {
        [
            self.zone.name().to_owned(),
            self.state.map_or("", State::code).to_owned(),
            self.local_holidays.join("\n"),
            self.grid_minutes.to_string(),
            self.delete_after_months.to_string(),
            self.notice_hours.to_string(),
            if self.therapists_see_all { "1" } else { "0" }.to_owned(),
        ]
    }

    fn check(&self) -> Result<(), AppError> {
        if !GRID_MINUTES.contains(&self.grid_minutes) {
            return Err(invalid("Dieses Raster gibt es nicht."));
        }
        if !DELETE_AFTER_MONTHS.contains(&self.delete_after_months) {
            return Err(invalid(format!(
                "Vergangene Termine lassen sich nach {} bis {} Monaten löschen.",
                DELETE_AFTER_MONTHS.start(),
                DELETE_AFTER_MONTHS.end()
            )));
        }
        if self.notice_hours > MAX_NOTICE_HOURS {
            return Err(invalid(format!(
                "Die Absagefrist kann höchstens {MAX_NOTICE_HOURS} Stunden betragen."
            )));
        }
        Ok(())
    }
}

// --- Public holidays ---------------------------------------------------------

/// Holidays that hold only in some municipalities of a state, by name: the
/// practice has to say for each whether it is in one of them.
#[must_use]
pub fn local_holidays(state: State) -> Vec<&'static str> {
    let mut names = Vec::new();
    // Rules can begin later than the table.
    for h in (FIRST_YEAR..=LAST_YEAR).flat_map(|year| holidays(state, year)) {
        if !h.everywhere && !names.contains(&h.name) {
            names.push(h.name);
        }
    }
    names
}

/// Far enough for every rule that is known today.
const LAST_YEAR: i16 = 2050;

/// The holidays where the practice is, between two days (both included). None
/// before [`FIRST_YEAR`]: they are not known.
fn closed_days(settings: &CalendarSettings, from: Date, to: Date) -> Vec<ClosedDay> {
    let Some(state) = settings.state else {
        return Vec::new();
    };
    (from.year()..=to.year())
        .flat_map(|year| holidays(state, year))
        .filter(|h| from <= h.day && h.day <= to)
        .filter(|h| h.everywhere || settings.local_holidays.iter().any(|l| l == h.name))
        .map(|h| ClosedDay {
            day: h.day,
            name: h.name.to_owned(),
        })
        .collect()
}

// --- Views -------------------------------------------------------------------

/// A day in the month view. There is no name in it (REQ-CAL-1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthDay {
    pub day: Date,
    /// Without blocked times and what was cancelled.
    pub appointments: u32,
    pub holiday: Option<String>,
    /// The whole practice is closed all day.
    pub closed: bool,
}

/// What became of the daily deletion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanUp {
    /// Has run today.
    NotDue,
    /// First run, or the first one after a break: from tomorrow on.
    Tomorrow,
    Done(CleanUpReport),
    /// The computer's date does not fit the last run. Nothing is deleted until
    /// the Inhaber says that it is right ([`Session::confirm_date`]).
    CheckClock {
        today: Date,
        last: Date,
        /// Appointments that would go with this date.
        due: usize,
    },
}

impl Session {
    pub fn calendar_settings(&self) -> Result<CalendarSettings, AppError> {
        self.require(Permission::ReadCalendar)?;
        self.calendar_values()
    }

    /// For the program itself, whoever is signed in.
    pub(crate) fn calendar_values(&self) -> Result<CalendarSettings, AppError> {
        Ok(CalendarSettings::from_values(self.store.details(&KEYS)?))
    }

    pub fn set_calendar_settings(&mut self, settings: &CalendarSettings) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        let mut settings = settings.clone();
        // Those of another state would come back with it.
        let known = settings.state.map(local_holidays).unwrap_or_default();
        settings
            .local_holidays
            .retain(|name| known.contains(&name.as_str()));
        settings.check()?;
        let values = settings.values();
        let pairs: Vec<(&str, &str)> = KEYS
            .into_iter()
            .zip(values.iter().map(String::as_str))
            .collect();
        let me = self.me();
        Ok(self.store.set_details(me, &pairs)?)
    }

    // --- Practitioners, rooms, types, hours, absences -----------------------

    /// Practitioners first, then rooms, in the order the practice chose; also
    /// those no longer in use.
    pub fn calendar_resources(&self) -> Result<Vec<Resource>, AppError> {
        self.require(Permission::ReadCalendar)?;
        Ok(self.store.calendar_resources()?)
    }

    /// Adds a practitioner or room (`id` is `None`) or changes one; returns the
    /// ID.
    pub fn save_calendar_resource(
        &mut self,
        id: Option<&str>,
        data: &ResourceData,
    ) -> Result<String, AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        Ok(self.store.save_calendar_resource(me, id, data)?)
    }

    pub fn order_calendar_resources(&mut self, ids: &[String]) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        Ok(self.store.order_calendar_resources(me, ids)?)
    }

    pub fn appointment_types(&self) -> Result<Vec<AppointmentType>, AppError> {
        self.require(Permission::ReadCalendar)?;
        Ok(self.store.appointment_types()?)
    }

    pub fn save_appointment_type(
        &mut self,
        id: Option<&str>,
        data: &AppointmentTypeData,
    ) -> Result<String, AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        Ok(self.store.save_appointment_type(me, id, data)?)
    }

    pub fn work_hours(&self) -> Result<Vec<WorkHours>, AppError> {
        self.require(Permission::ReadCalendar)?;
        Ok(self.store.work_hours()?)
    }

    /// Saves the hours that hold from a day on, in place of a set with the
    /// same first day.
    pub fn set_work_hours(&mut self, hours: &WorkHours) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        Ok(self.store.set_work_hours(me, hours)?)
    }

    pub fn delete_work_hours(
        &mut self,
        resource: Option<&str>,
        valid_from: Date,
    ) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        Ok(self.store.delete_work_hours(me, resource, valid_from)?)
    }

    /// Absences and closures that touch these days. No reason is stored, so
    /// colleagues see only „abwesend“ (threat T46).
    pub fn absences(&self, from: Date, to: Date) -> Result<Vec<AbsenceEntry>, AppError> {
        self.require(Permission::ReadCalendar)?;
        Ok(self.store.absences(from, to)?)
    }

    pub fn save_absence(
        &mut self,
        id: Option<&str>,
        absence: &Absence,
    ) -> Result<String, AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        Ok(self.store.save_absence(me, id, absence)?)
    }

    pub fn delete_absence(&mut self, id: &str) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        Ok(self.store.delete_absence(me, id)?)
    }

    /// Public holidays where the practice is, both days included. The table
    /// begins in 2017; before that they are not known.
    pub fn public_holidays(&self, from: Date, to: Date) -> Result<Vec<ClosedDay>, AppError> {
        let settings = self.calendar_settings()?;
        Ok(closed_days(&settings, from, to))
    }

    /// Numbers, holidays and closures for every day (both included).
    pub fn calendar_overview(&self, from: Date, to: Date) -> Result<Vec<MonthDay>, AppError> {
        let holidays = self.public_holidays(from, to)?;
        let closures = self.store.absences(from, to)?;
        let counts = self.appointments_per_day(from, to)?;
        let days = from.series(jiff::Span::new().days(1));
        Ok(days
            .take_while(|day| *day <= to)
            .map(|day| MonthDay {
                day,
                appointments: counts.get(&day).copied().unwrap_or_default(),
                holiday: holidays
                    .iter()
                    .find(|h| h.day == day)
                    .map(|h| h.name.clone()),
                closed: closures.iter().map(|c| &c.absence).any(|a| {
                    a.resource.is_none() && a.time.is_none() && a.from <= day && day <= a.to
                }),
            })
            .collect())
    }

    /// How many of the appointments that this user sees are on each day.
    fn appointments_per_day(&self, from: Date, to: Date) -> Result<HashMap<Date, u32>, AppError> {
        let sight = self.calendar_sight()?;
        if sight == Sight::Everybody {
            let counts = self.store.appointment_counts(from, to)?;
            return Ok(counts
                .into_iter()
                .map(|c| (c.day, c.appointments))
                .collect());
        }
        let mut counts = HashMap::new();
        for a in self.store.appointments(from, to)? {
            // The same ones as in the count of the store.
            let counted = a.state.takes_time() || a.state == AppointmentState::Missed;
            if counted && a.attendee != Attendee::Nobody && sight.has(&a.data.person) {
                *counts.entry(a.data.day).or_default() += 1;
            }
        }
        Ok(counts)
    }

    // --- Automatic deletion (REQ-CAL-7) -------------------------------------

    /// Deletes appointments whose time is over, once a day. The program calls
    /// this after signing in; nobody needs a right for it, because nobody
    /// chooses what is deleted.
    pub fn clean_up_calendar(&mut self, now: Timestamp) -> Result<CleanUp, AppError> {
        let settings = self.calendar_values()?;
        let today = settings.zone.today(now);
        let last = self.store.last_clean_up()?;
        let cutoff = deletion_cutoff(settings.delete_after_months, today);
        let claims = claim_cutoff(today);
        match (
            clean_up_step(last, today, settings.delete_after_months),
            last,
        ) {
            (CleanUpStep::NotDue, _) => Ok(CleanUp::NotDue),
            (CleanUpStep::Delete, _) => {
                let report = self.store.clean_up_calendar(cutoff, claims, today)?;
                Ok(CleanUp::Done(report))
            }
            (CleanUpStep::AskAboutClock, Some(last)) => Ok(CleanUp::CheckClock {
                today,
                last,
                due: self.store.count_deletable(cutoff, claims)?,
            }),
            (CleanUpStep::OnlyNote | CleanUpStep::AskAboutClock, _) => {
                self.store.note_clean_up(None, today)?;
                Ok(CleanUp::Tomorrow)
            }
        }
    }

    /// The Inhaber has looked at the date of the computer and says that it is
    /// right. Deletes nothing yet: that happens with the next daily run, so
    /// there is a day to notice a mistake.
    pub fn confirm_date(&mut self, now: Timestamp) -> Result<(), AppError> {
        self.require(Permission::DeleteRecords)?;
        let today = self.calendar_values()?.zone.today(now);
        let me = self.me();
        Ok(self.store.note_clean_up(Some(me), today)?)
    }

    /// How many appointments a deletion period would delete, for the settings.
    pub fn appointments_due(&self, months: u8, now: Timestamp) -> Result<usize, AppError> {
        self.require(Permission::ManagePractice)?;
        if !DELETE_AFTER_MONTHS.contains(&months) {
            return Ok(0);
        }
        let today = self.calendar_values()?.zone.today(now);
        let cutoff = deletion_cutoff(months, today);
        Ok(self.store.count_deletable(cutoff, claim_cutoff(today))?)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    /// 8 August is a holiday only in Augsburg, 15 August in most of Bavaria:
    /// one switch for both would be wrong everywhere.
    #[test]
    fn local_holidays_are_chosen_one_by_one() {
        let augsburg = "Augsburger Friedensfest";
        let assumption = "Mariä Himmelfahrt";
        assert_eq!(local_holidays(State::Bayern), [augsburg, assumption]);
        assert_eq!(local_holidays(State::Berlin), [""; 0]);

        let days = |s: &CalendarSettings| -> Vec<i8> {
            let found = closed_days(s, date(2027, 8, 1), date(2027, 8, 31));
            found.into_iter().map(|h| h.day.day()).collect()
        };
        let mut s = CalendarSettings::default();
        assert_eq!(days(&s), [0; 0], "no state");
        s.state = Some(State::Bayern);
        assert_eq!(days(&s), [0; 0], "none chosen");
        s.local_holidays = vec![assumption.into()];
        assert_eq!(days(&s), [15]);
        s.local_holidays.push(augsburg.into());
        assert_eq!(days(&s), [8, 15]);
    }

    #[test]
    fn holidays_of_a_range_over_the_turn_of_the_year() {
        let s = CalendarSettings {
            state: Some(State::Berlin),
            ..Default::default()
        };
        let days = |from, to| -> Vec<Date> {
            let found = closed_days(&s, from, to);
            found.into_iter().map(|h| h.day).collect()
        };
        assert_eq!(
            days(date(2027, 12, 26), date(2028, 1, 1)),
            [date(2027, 12, 26), date(2028, 1, 1)]
        );
        assert_eq!(days(date(2027, 12, 27), date(2027, 12, 31)), []);
    }

    #[test]
    fn settings_survive_storing_and_damage() {
        let s = CalendarSettings {
            zone: PracticeZone::from_name("Atlantic/Canary").unwrap(),
            state: Some(State::Bayern),
            local_holidays: vec!["Mariä Himmelfahrt".into(), "Augsburger Friedensfest".into()],
            grid_minutes: 10,
            delete_after_months: 12,
            notice_hours: 48,
            therapists_see_all: false,
        };
        assert_eq!(CalendarSettings::from_values(s.values().to_vec()), s);
        let default = CalendarSettings::default();
        assert_eq!(CalendarSettings::from_values(vec![]), default);

        let damaged = ["Mars/Olympus", "XX", "", "7", "0", "9999", "ja"].map(str::to_owned);
        let damaged = CalendarSettings::from_values(damaged.to_vec());
        assert_eq!(damaged.delete_after_months, 12, "rather too late");
        assert!(!damaged.therapists_see_all, "rather too little");
        let damaged = CalendarSettings {
            delete_after_months: default.delete_after_months,
            therapists_see_all: true,
            ..damaged
        };
        assert_eq!(damaged, default);
    }
}
