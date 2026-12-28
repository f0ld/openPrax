//! Appointments in practice time (P5-02, ADR-012): a day and minutes since
//! midnight, as the clock on the wall shows them. „Montag um zehn“ stays at ten,
//! whatever happens to summer time. Only what is a moment (when somebody
//! cancelled, when something was recorded) is UTC.

use std::fmt;

use jiff::civil::{Date, Time, date};
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::{SignedDuration, Span, Timestamp, ToSpan};

/// Minutes of a day. The two days with a changed clock have as many: on the
/// clock on the wall, 24:00 still comes after 23:59.
pub const DAY_MINUTES: u16 = 24 * 60;
/// Shortest appointment.
pub const MIN_MINUTES: u16 = 5;
/// How far ahead appointments can be booked. Further away it is more likely
/// a wrong year than a wish.
pub const MAX_MONTHS_AHEAD: i32 = 24;
/// Most appointments booked together (REQ-CAL-5).
pub const MAX_SERIES: usize = 52;

/// Part of a day, in minutes since midnight. Never empty and never past
/// midnight; the end is the first minute that is free again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeRange {
    start: u16,
    end: u16,
}

impl TimeRange {
    pub const WHOLE_DAY: Self = Self {
        start: 0,
        end: DAY_MINUTES,
    };

    #[must_use]
    pub const fn new(start: u16, end: u16) -> Option<Self> {
        if start < end && end <= DAY_MINUTES {
            Some(Self { start, end })
        } else {
            None
        }
    }

    /// From `start` for `minutes`; `None` if that is nothing or crosses
    /// midnight.
    #[must_use]
    pub const fn lasting(start: u16, minutes: u16) -> Option<Self> {
        match start.checked_add(minutes) {
            Some(end) => Self::new(start, end),
            None => None,
        }
    }

    #[must_use]
    pub const fn start(self) -> u16 {
        self.start
    }

    #[must_use]
    pub const fn end(self) -> u16 {
        self.end
    }

    #[must_use]
    pub const fn minutes(self) -> u16 {
        self.end - self.start
    }

    /// Whether both share a minute. One after the other is no overlap.
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.start <= other.start && other.end <= self.end
    }
}

/// „14:30 bis 15:15“
impl fmt::Display for TimeRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bis {}", clock(self.start), clock(self.end))
    }
}

/// Minutes since midnight as on a clock: „09:05“, and „24:00“ for the end of
/// the day.
#[must_use]
pub fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// What the clock on the wall shows at `minute` of a day. The midnight that ends
/// it belongs to the next day.
fn wall(day: Date, minute: u16) -> Option<jiff::civil::DateTime> {
    if minute >= DAY_MINUTES {
        return Some(day.tomorrow().ok()?.at(0, 0, 0, 0));
    }
    let time = Time::midnight().checked_add(i64::from(minute).minutes());
    Some(day.to_datetime(time.ok()?))
}

/// The time zone of the practice. „Today“ in the calendar follows it, not the
/// computer, which may be set to another zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PracticeZone(TimeZone);

impl PracticeZone {
    pub const DEFAULT: &'static str = "Europe/Berlin";

    /// A zone by its IANA name, e.g. `Europe/Berlin`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let zone = TimeZone::get(name).ok()?;
        zone.iana_name().is_some().then_some(Self(zone))
    }

    #[must_use]
    pub fn name(&self) -> &str {
        self.0.iana_name().unwrap_or_default()
    }

    /// Day and minute on the practice's clock.
    #[must_use]
    pub fn wall_clock(&self, now: Timestamp) -> (Date, u16) {
        let now = self.0.to_datetime(now);
        let minutes = i32::from(now.hour()) * 60 + i32::from(now.minute());
        (now.date(), u16::try_from(minutes).unwrap_or(0))
    }

    #[must_use]
    pub fn today(&self, now: Timestamp) -> Date {
        self.wall_clock(now).0
    }

    /// Whether the clock shows this time on that day. It does not between two
    /// and three in the night to summer time.
    #[must_use]
    pub fn exists(&self, day: Date, minute: u16) -> bool {
        wall(day, minute).is_some_and(|t| {
            !matches!(
                self.0.to_ambiguous_timestamp(t).offset(),
                AmbiguousOffset::Gap { .. }
            )
        })
    }

    /// Whether an appointment can be at this time: begin and end are on the
    /// clock. Ending at the minute the clock jumps is fine, and so is a time
    /// that goes on across the jump (a blocked night).
    #[must_use]
    pub fn possible(&self, day: Date, time: TimeRange) -> bool {
        self.exists(day, time.start)
            && (self.exists(day, time.end) || self.exists(day, time.end - 1))
    }

    /// The moment of a time on the practice's clock. Of an hour that comes
    /// twice the first one counts. A time that does not exist (possible only
    /// if the zone was changed after booking) counts as if the clock had not
    /// been changed yet.
    #[must_use]
    pub fn instant(&self, day: Date, minute: u16) -> Timestamp {
        wall(day, minute)
            .and_then(|t| {
                let t = self.0.to_ambiguous_timestamp(t);
                t.compatible().ok()
            })
            // Only on a day beyond the end of the calendar.
            .unwrap_or(Timestamp::MAX)
    }

    /// Whether a cancellation came later than the practice asks for.
    ///
    /// „24 Stunden vorher“ is ambiguous when the clock was changed in between:
    /// 24 hours that have passed, or the same time on the day before. The later
    /// of the two counts, in favour of the patient (assumption A-35).
    #[must_use]
    pub fn is_late(
        &self,
        day: Date,
        start: u16,
        cancelled_at: Timestamp,
        notice_hours: u16,
    ) -> bool {
        let hours = i64::from(notice_hours);
        let passed = self
            .instant(day, start)
            .checked_sub(SignedDuration::from_hours(hours));
        let on_the_clock = wall(day, start)
            .and_then(|t| t.checked_sub(hours.hours()).ok())
            .and_then(|t| self.0.to_ambiguous_timestamp(t).compatible().ok());
        let deadline = match (passed.ok(), on_the_clock) {
            (Some(a), Some(b)) => a.max(b),
            (a, b) => a.or(b).unwrap_or(Timestamp::MIN),
        };
        cancelled_at > deadline
    }
}

/// What a person said about an appointment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppointmentState {
    Planned,
    Arrived,
    Done,
    Missed,
    CancelledByPatient,
    CancelledByPractice,
    /// Booked by mistake: no longer shown, only in the history.
    Withdrawn,
}

/// Why a state cannot follow; the text is shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StepError {
    #[error("„{0}“ passt nicht auf „{1}“. Bitte den Termin zuerst wieder auf „Geplant“ setzen.")]
    NotAfter(&'static str, &'static str),
    #[error("Eine Sperrzeit lässt sich nur eintragen oder entfernen.")]
    BlockedTime,
    #[error("Der Termin ist erst an einem anderen Tag.")]
    NotYetTheDay,
    #[error("Der Termin hat noch nicht begonnen.")]
    NotStarted,
}

impl AppointmentState {
    pub const ALL: [Self; 7] = [
        Self::Planned,
        Self::Arrived,
        Self::Done,
        Self::Missed,
        Self::CancelledByPatient,
        Self::CancelledByPractice,
        Self::Withdrawn,
    ];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Arrived => "arrived",
            Self::Done => "done",
            Self::Missed => "missed",
            Self::CancelledByPatient => "cancelled_patient",
            Self::CancelledByPractice => "cancelled_practice",
            Self::Withdrawn => "withdrawn",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.code() == code)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Planned => "Geplant",
            Self::Arrived => "Angekommen",
            Self::Done => "Erledigt",
            Self::Missed => "Nicht erschienen",
            Self::CancelledByPatient => "Abgesagt (Patient)",
            Self::CancelledByPractice => "Abgesagt (Praxis)",
            Self::Withdrawn => "Fehleingabe",
        }
    }

    /// Whether somebody or something is taken for this time. A cancelled or
    /// missed appointment leaves room for another one.
    #[must_use]
    pub const fn takes_time(self) -> bool {
        matches!(self, Self::Planned | Self::Arrived | Self::Done)
    }

    /// Whether the appointment is still ahead, once its day has come.
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Planned | Self::Arrived)
    }

    /// Whether a claim can follow from it, so that it may be kept longer.
    #[must_use]
    pub const fn may_be_held(self) -> bool {
        matches!(self, Self::Missed | Self::CancelledByPatient)
    }

    /// Whether `next` can follow directly. Every state can be corrected, if
    /// need be by way of „Geplant“: what a claim rests on (missed, cancelled)
    /// is never one click away from „Erledigt“.
    const fn can_become(self, next: Self) -> bool {
        use AppointmentState as S;
        match self {
            S::Planned => !matches!(next, S::Planned),
            // Gone before the treatment, or sent home.
            S::Arrived => !matches!(next, S::Arrived | S::Missed),
            S::Done => matches!(next, S::Planned | S::Arrived | S::Withdrawn),
            // Came late after all, or had left a message.
            S::Missed => !matches!(next, S::Missed | S::Done),
            // The same again: the time of the message was wrong.
            S::CancelledByPatient => matches!(
                next,
                S::Planned
                    | S::Missed
                    | S::CancelledByPatient
                    | S::CancelledByPractice
                    | S::Withdrawn
            ),
            S::CancelledByPractice => {
                matches!(next, S::Planned | S::CancelledByPatient | S::Withdrawn)
            }
            S::Withdrawn => matches!(next, S::Planned),
        }
    }

    /// Checks a step from this state to `next`. `with_someone` is false for a
    /// blocked time. `now` is day and minute on the practice's clock.
    pub fn check_step(
        self,
        next: Self,
        with_someone: bool,
        (day, start): (Date, u16),
        now: (Date, u16),
    ) -> Result<(), StepError> {
        if !with_someone && !matches!(next, Self::Planned | Self::Withdrawn) {
            return Err(StepError::BlockedTime);
        }
        if !self.can_become(next) {
            return Err(StepError::NotAfter(next.label(), self.label()));
        }
        match next {
            Self::Arrived | Self::Done if now.0 < day => Err(StepError::NotYetTheDay),
            Self::Missed if now < (day, start) => Err(StepError::NotStarted),
            _ => Ok(()),
        }
    }
}

// --- Series (REQ-CAL-5) --------------------------------------------------------

/// Longest gap between two appointments of a series: the whole time ahead.
pub const MAX_SERIES_WEEKS: u16 = 104;

/// Why no dates can be made of what was typed. The texts are shown to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SeriesError {
    #[error("Bitte angeben, alle wie viele Wochen der Termin wiederholt wird.")]
    NoInterval,
    #[error("Bitte angeben, wie viele Termine es werden sollen.")]
    NoCount,
    #[error("Eine Serie hat mindestens 2 Termine.")]
    TooFew,
    #[error("Eine Serie hat höchstens {MAX_SERIES} Termine.")]
    TooMany,
    #[error("Der Abstand darf höchstens {MAX_SERIES_WEEKS} Wochen sein.")]
    IntervalTooLong,
    #[error("Das Datum liegt zu weit in der Zukunft.")]
    OutOfRange,
}

/// The days of a series: the first one, then every `every_weeks` weeks, `times`
/// in all. Nothing is assumed: 0 means that the user has not said (REQ-MDR-2).
///
/// Only days, no clock: the time of day is the same on all of them, so a change
/// of the clock in between does not move anything (REQ-CAL-2). Whether a day is
/// too far ahead or a time is missing on it is checked where the appointments
/// are made.
pub fn series_days(first: Date, every_weeks: u16, times: usize) -> Result<Vec<Date>, SeriesError> {
    if every_weeks == 0 {
        return Err(SeriesError::NoInterval);
    }
    if times == 0 {
        return Err(SeriesError::NoCount);
    }
    if times < 2 {
        return Err(SeriesError::TooFew);
    }
    if times > MAX_SERIES {
        return Err(SeriesError::TooMany);
    }
    if every_weeks > MAX_SERIES_WEEKS {
        return Err(SeriesError::IntervalTooLong);
    }
    let step = Span::new().weeks(i32::from(every_weeks));
    let mut days = Vec::with_capacity(times);
    let mut day = first;
    for _ in 0..times {
        days.push(day);
        day = day.checked_add(step).map_err(|_| SeriesError::OutOfRange)?;
    }
    Ok(days)
}

// --- Deletion (REQ-CAL-7) ----------------------------------------------------

/// Months a past appointment is kept: what the practice can choose, and what
/// applies until it does (assumption A-28).
pub const DELETE_AFTER_MONTHS: std::ops::RangeInclusive<u8> = 1..=12;
pub const DEFAULT_DELETE_AFTER_MONTHS: u8 = 3;
/// A claim is time-barred this many years after the end of its year (§§ 195,
/// 199 BGB).
const CLAIM_YEARS: i16 = 3;

/// Whether an appointment of this day is no longer needed: the months after it
/// have passed completely.
#[must_use]
pub fn is_deletion_due(day: Date, months: u8, today: Date) -> bool {
    day.checked_add(Span::new().months(i32::from(months)))
        .is_ok_and(|last| last < today)
}

/// The first day whose appointments are still kept.
#[must_use]
pub fn deletion_cutoff(months: u8, today: Date) -> Date {
    let mut day = today
        .checked_sub(Span::new().months(i32::from(months)))
        .unwrap_or(Date::MIN);
    // Months are not equally long: 28 February and three months is 28 May,
    // but 31 May less three months is 28 February as well.
    while is_deletion_due(day, months, today) {
        day = day.tomorrow().unwrap_or(Date::MAX);
    }
    day
}

/// The day on which an appointment of `day` is deleted, if openPrax is used on
/// it: the first one after its months.
#[must_use]
pub fn deletion_day(day: Date, months: u8) -> Date {
    day.saturating_add(Span::new().months(i32::from(months)))
        .tomorrow()
        .unwrap_or(Date::MAX)
}

/// The first day whose appointments may still be kept for a claim.
#[must_use]
pub fn claim_cutoff(today: Date) -> Date {
    Date::new((today.year() - CLAIM_YEARS).max(1), 1, 1).unwrap_or(Date::MIN)
}

/// The last day on which an appointment can be kept for a claim.
#[must_use]
pub fn claim_until(day: Date) -> Date {
    date((day.year() + CLAIM_YEARS).min(9999), 12, 31)
}

/// What the daily deletion may do. It cannot be undone, and it trusts the
/// computer's clock, so it looks at the clock first (threat T48).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanUpStep {
    /// Has run today.
    NotDue,
    Delete,
    /// The first run, or the first one after a break: note the day, delete
    /// from the next day on. So a clock that is wrong for a day does nothing.
    OnlyNote,
    /// Set back, or far ahead of the last run. Somebody has to look at it.
    AskAboutClock,
}

/// A break up to this many days is a long weekend, not worth a second look.
const SHORT_BREAK: i32 = 7;
/// A longer break than this is a question to the user: more than a holiday.
const LONG_BREAK: i32 = 40;

/// Decides by the day of the last run, which was found plausible itself.
///
/// A clock that is wrong by less than what is asked about cannot reach an
/// appointment that is still ahead: the shortest month has 28 days.
#[must_use]
pub fn clean_up_step(last_run: Option<Date>, today: Date, months: u8) -> CleanUpStep {
    let Some(last) = last_run else {
        return CleanUpStep::OnlyNote;
    };
    let days = today.since(last).map_or(i32::MAX, |s| s.get_days());
    let longest = LONG_BREAK.min(28 * i32::from(months));
    if days == 0 {
        CleanUpStep::NotDue
    } else if days < 0 || days > longest {
        CleanUpStep::AskAboutClock
    } else if days <= SHORT_BREAK {
        CleanUpStep::Delete
    } else {
        CleanUpStep::OnlyNote
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const SPRING: Date = date(2027, 3, 28);
    const AUTUMN: Date = date(2027, 10, 31);

    fn berlin() -> PracticeZone {
        PracticeZone::from_name(PracticeZone::DEFAULT).unwrap()
    }

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn range(start: u16, end: u16) -> TimeRange {
        TimeRange::new(start, end).unwrap()
    }

    #[test]
    fn a_range_ends_at_midnight_at_the_latest() {
        assert_eq!(TimeRange::new(600, 600), None);
        assert_eq!(TimeRange::new(600, 1441), None);
        assert_eq!(TimeRange::lasting(1430, 15), None);
        assert_eq!(TimeRange::lasting(u16::MAX, 15), None);
        assert_eq!(TimeRange::lasting(1430, 10), TimeRange::new(1430, 1440));
        assert_eq!(range(870, 915).to_string(), "14:30 bis 15:15");
        assert_eq!(range(5, 1440).to_string(), "00:05 bis 24:00");
        let morning = range(480, 720);
        assert!(!morning.overlaps(range(720, 780)), "one after the other");
        assert!(morning.overlaps(range(719, 780)));
        assert!(morning.contains(range(480, 720)) && !morning.contains(range(479, 500)));
    }

    /// REQ-CAL-2: ten o'clock stays ten o'clock.
    #[test]
    fn req_cal_2_summer_time_does_not_move_appointments() {
        let z = berlin();
        let saturday = z.instant(date(2027, 3, 27), 600);
        let sunday = z.instant(SPRING, 600);
        assert_eq!(saturday, at("2027-03-27T09:00Z"));
        assert_eq!(sunday, at("2027-03-28T08:00Z"));
        assert_eq!(z.wall_clock(saturday), (date(2027, 3, 27), 600));
        assert_eq!(z.wall_clock(sunday), (SPRING, 600));
    }

    /// REQ-CAL-2: half past two is missing in spring and there twice in autumn.
    #[test]
    fn req_cal_2_the_missing_and_the_double_hour() {
        let z = berlin();
        assert!(z.exists(SPRING, 119) && !z.exists(SPRING, 120));
        assert!(!z.exists(SPRING, 179) && z.exists(SPRING, 180));
        assert!(
            !z.possible(SPRING, range(150, 210)),
            "begins at half past two"
        );
        assert!(!z.possible(SPRING, range(60, 150)), "ends at half past two");
        assert!(
            z.possible(SPRING, range(60, 120)),
            "ends when the clock jumps"
        );
        assert!(
            z.possible(SPRING, range(60, 240)),
            "goes on across the jump"
        );
        assert!(z.possible(SPRING, TimeRange::WHOLE_DAY));

        assert!(z.possible(AUTUMN, range(150, 180)));
        assert_eq!(z.instant(AUTUMN, 150), at("2027-10-31T00:30Z"), "the first");
        assert_eq!(z.instant(AUTUMN, 180), at("2027-10-31T02:00Z"));
        // The line for „now“ stands at the same place in both hours.
        assert_eq!(z.wall_clock(at("2027-10-31T00:30Z")), (AUTUMN, 150));
        assert_eq!(z.wall_clock(at("2027-10-31T01:30Z")), (AUTUMN, 150));
    }

    /// A zone changed after booking must not make the calendar fail.
    #[test]
    fn a_time_that_does_not_exist_still_has_a_moment() {
        let z = berlin();
        assert_eq!(z.instant(SPRING, 150), at("2027-03-28T01:30Z"));
        assert_eq!(z.instant(Date::MAX, 1440), Timestamp::MAX);
    }

    /// Not every zone is like Berlin's: other hours, half an hour, midnight.
    #[test]
    fn zones_with_other_rules() {
        let canary = PracticeZone::from_name("Atlantic/Canary").unwrap();
        assert!(!canary.exists(SPRING, 90) && canary.exists(SPRING, 150));
        assert_eq!(canary.instant(SPRING, 600), at("2027-03-28T09:00Z"));
        assert_eq!(canary.today(at("2027-01-01T00:30Z")), date(2027, 1, 1));
        assert_eq!(berlin().today(at("2026-12-31T23:30Z")), date(2027, 1, 1));

        // Lord Howe moves by half an hour.
        let howe = PracticeZone::from_name("Australia/Lord_Howe").unwrap();
        let day = date(2027, 10, 3);
        assert!(howe.exists(day, 119) && !howe.exists(day, 120));
        assert!(!howe.exists(day, 149) && howe.exists(day, 150));

        // Cairo has no midnight on that day.
        let cairo = PracticeZone::from_name("Africa/Cairo").unwrap();
        let friday = date(2027, 4, 30);
        assert!(!cairo.exists(friday, 0) && cairo.exists(friday, 60));
        assert!(!cairo.possible(friday, range(0, 90)));
        let thursday = date(2027, 4, 29);
        assert!(
            cairo.possible(thursday, range(1380, 1440)),
            "until midnight"
        );
        assert_eq!(cairo.instant(thursday, 1440), cairo.instant(friday, 60));
    }

    #[test]
    fn zones_have_names() {
        assert_eq!(berlin().name(), "Europe/Berlin");
        assert_eq!(PracticeZone::from_name("Musterland/Nirgendwo"), None);
        assert_eq!(PracticeZone::from_name(""), None);
    }

    #[test]
    fn when_a_cancellation_is_late() {
        let z = berlin();
        let day = date(2027, 6, 15);
        let late = |t: &str| z.is_late(day, 600, at(t), 24);
        assert!(!late("2027-06-14T08:00Z"), "24 hours to the minute");
        assert!(late("2027-06-14T08:01Z"));
        assert!(late("2027-06-15T09:00Z"), "afterwards");
        assert!(!z.is_late(day, 600, at("2027-06-15T08:00Z"), 0));
        assert!(z.is_late(day, 600, at("2027-06-15T08:00:01Z"), 0));
    }

    /// In doubt the message was in time.
    #[test]
    fn a_changed_clock_favours_the_patient() {
        let z = berlin();
        // Spring: at ten on Saturday only 23 hours are left.
        assert!(!z.is_late(SPRING, 600, at("2027-03-27T09:00Z"), 24));
        assert!(z.is_late(SPRING, 600, at("2027-03-27T09:01Z"), 24));
        // Autumn: at eleven on Saturday it is 24 hours, at ten it was 25.
        assert!(!z.is_late(AUTUMN, 600, at("2027-10-30T09:00Z"), 24));
        assert!(z.is_late(AUTUMN, 600, at("2027-10-30T09:01Z"), 24));
    }

    /// REQ-CAL-5: the user says how often and how far apart; nothing is guessed.
    #[test]
    fn a_series_needs_an_interval_and_a_count() {
        let first = date(2027, 3, 21);
        assert_eq!(series_days(first, 0, 5), Err(SeriesError::NoInterval));
        assert_eq!(series_days(first, 1, 0), Err(SeriesError::NoCount));
        assert_eq!(series_days(first, 1, 1), Err(SeriesError::TooFew));
        assert_eq!(series_days(first, 1, 53), Err(SeriesError::TooMany));
        assert_eq!(
            series_days(first, 105, 3),
            Err(SeriesError::IntervalTooLong)
        );
        assert_eq!(series_days(Date::MAX, 1, 2), Err(SeriesError::OutOfRange));
        assert_eq!(series_days(first, 1, 52).map(|d| d.len()), Ok(52));
        assert_eq!(
            series_days(first, 2, 3),
            Ok(vec![first, date(2027, 4, 4), date(2027, 4, 18)])
        );
    }

    /// REQ-CAL-2: every date of a series is at the same time on the wall, also
    /// over the change to and from summer time.
    #[test]
    fn a_series_keeps_the_time_on_the_wall() {
        let z = berlin();
        let days = series_days(date(2027, 3, 20), 1, 3).unwrap();
        let moments: Vec<_> = days.iter().map(|d| z.instant(*d, 600)).collect();
        assert_eq!(
            moments,
            [
                at("2027-03-20T09:00Z"),
                at("2027-03-27T09:00Z"),
                at("2027-04-03T08:00Z")
            ]
        );
        for (day, moment) in days.iter().zip(moments) {
            assert_eq!(z.wall_clock(moment), (*day, 600));
        }
        // And in autumn, one hour the other way.
        let days = series_days(date(2027, 10, 24), 1, 2).unwrap();
        assert_eq!(z.instant(days[1], 600), at("2027-10-31T09:00Z"));
        assert_eq!(z.instant(days[0], 600), at("2027-10-24T08:00Z"));
    }

    #[test]
    fn states_round_trip() {
        for s in AppointmentState::ALL {
            assert_eq!(AppointmentState::from_code(s.code()), Some(s));
        }
        assert_eq!(AppointmentState::from_code("lost"), None);
    }

    #[test]
    fn steps_between_states() {
        use AppointmentState as S;
        // Rows: from; columns in the order of `ALL`.
        let table = [
            (S::Planned, [0, 1, 1, 1, 1, 1, 1]),
            (S::Arrived, [1, 0, 1, 0, 1, 1, 1]),
            (S::Done, [1, 1, 0, 0, 0, 0, 1]),
            (S::Missed, [1, 1, 0, 0, 1, 1, 1]),
            (S::CancelledByPatient, [1, 0, 0, 1, 1, 1, 1]),
            (S::CancelledByPractice, [1, 0, 0, 0, 1, 0, 1]),
            (S::Withdrawn, [1, 0, 0, 0, 0, 0, 0]),
        ];
        let day = date(2027, 6, 15);
        for (from, row) in table {
            for (next, allowed) in S::ALL.into_iter().zip(row) {
                let step = from.check_step(next, true, (day, 600), (day, 700));
                assert_eq!(step.is_ok(), allowed == 1, "{from:?} -> {next:?}");
            }
            assert!(
                from == S::Planned || from.can_become(S::Planned),
                "every state can be corrected"
            );
        }
    }

    #[test]
    fn steps_need_their_time() {
        use AppointmentState as S;
        let day = date(2027, 6, 15);
        let step = |next, now| S::Planned.check_step(next, true, (day, 600), now);
        let yesterday = (date(2027, 6, 14), 1439);
        assert_eq!(step(S::Arrived, yesterday), Err(StepError::NotYetTheDay));
        assert_eq!(step(S::Done, yesterday), Err(StepError::NotYetTheDay));
        assert_eq!(step(S::Arrived, (day, 540)), Ok(()), "an hour early");
        assert_eq!(step(S::Missed, (day, 599)), Err(StepError::NotStarted));
        assert_eq!(step(S::Missed, (day, 600)), Ok(()));
        assert_eq!(step(S::CancelledByPatient, yesterday), Ok(()));
    }

    #[test]
    fn a_blocked_time_is_there_or_not() {
        use AppointmentState as S;
        let day = date(2027, 6, 15);
        for next in S::ALL {
            let step = S::Planned.check_step(next, false, (day, 600), (day, 700));
            assert_eq!(step.is_ok(), next == S::Withdrawn, "{next:?}");
        }
        let back = S::Withdrawn.check_step(S::Planned, false, (day, 600), (day, 700));
        assert_eq!(back, Ok(()));
    }

    #[test]
    fn only_lost_time_can_be_claimed() {
        use AppointmentState as S;
        let held: Vec<_> = S::ALL.into_iter().filter(|s| s.may_be_held()).collect();
        assert_eq!(held, [S::Missed, S::CancelledByPatient]);
        assert!(S::ALL.iter().all(|s| !(s.takes_time() && s.may_be_held())));
    }

    /// REQ-CAL-7: gone the day after the period.
    #[test]
    fn req_cal_7_when_an_appointment_goes() {
        let day = date(2027, 1, 15);
        assert!(!is_deletion_due(day, 3, date(2027, 4, 15)));
        assert!(is_deletion_due(day, 3, date(2027, 4, 16)));
        // Short months, leap year.
        assert!(!is_deletion_due(date(2027, 11, 30), 3, date(2028, 2, 29)));
        assert!(is_deletion_due(date(2027, 11, 30), 3, date(2028, 3, 1)));
        assert_eq!(deletion_cutoff(3, date(2027, 4, 16)), date(2027, 1, 16));
        // 28 February and three months: over on 28 May, so gone on the 31st.
        assert_eq!(deletion_cutoff(3, date(2027, 5, 31)), date(2027, 3, 1));
    }

    #[test]
    fn a_claim_ends_with_the_third_year() {
        assert_eq!(claim_until(date(2026, 1, 1)), date(2029, 12, 31));
        assert_eq!(claim_until(date(2026, 12, 31)), date(2029, 12, 31));
        assert_eq!(claim_cutoff(date(2029, 12, 31)), date(2026, 1, 1));
        assert_eq!(claim_cutoff(date(2030, 1, 1)), date(2027, 1, 1));
    }

    #[test]
    fn the_clock_is_checked_before_anything_is_deleted() {
        use CleanUpStep as C;
        let today = date(2027, 6, 15);
        let step = |last, months| clean_up_step(Some(last), today, months);
        assert_eq!(clean_up_step(None, today, 3), C::OnlyNote);
        assert_eq!(step(today, 3), C::NotDue);
        assert_eq!(step(date(2027, 6, 14), 3), C::Delete);
        assert_eq!(step(date(2027, 6, 8), 3), C::Delete, "a week");
        assert_eq!(step(date(2027, 6, 7), 3), C::OnlyNote);
        assert_eq!(step(date(2027, 5, 6), 3), C::OnlyNote, "40 days");
        assert_eq!(step(date(2027, 5, 5), 3), C::AskAboutClock);
        assert_eq!(step(date(2027, 5, 18), 1), C::OnlyNote, "28 days");
        assert_eq!(step(date(2027, 5, 17), 1), C::AskAboutClock);
        assert_eq!(step(date(2020, 1, 1), 3), C::AskAboutClock);
        assert_eq!(step(date(2027, 6, 16), 3), C::AskAboutClock, "set back");
    }

    fn any_day() -> impl Strategy<Value = Date> {
        (0i64..20_000).prop_map(|n| date(2000, 1, 1).checked_add(n.days()).unwrap())
    }

    proptest! {
        #[test]
        fn the_cutoff_splits_the_days(today in any_day(), months in DELETE_AFTER_MONTHS, off in -5i64..400) {
            let cutoff = deletion_cutoff(months, today);
            prop_assert!(!is_deletion_due(cutoff, months, today));
            prop_assert!(is_deletion_due(cutoff.yesterday().unwrap(), months, today));
            let day = today.checked_sub(off.days()).unwrap();
            prop_assert_eq!(is_deletion_due(day, months, today), day < cutoff);
            let gone = deletion_day(day, months);
            prop_assert!(is_deletion_due(day, months, gone));
            prop_assert!(!is_deletion_due(day, months, gone.yesterday().unwrap()));
            prop_assert_eq!(claim_until(day) < today, day < claim_cutoff(today));
        }

        /// A series is the same weekday at the same distance, and nothing else.
        #[test]
        fn series_days_are_evenly_spaced(
            first in any_day(), every in 1u16..=MAX_SERIES_WEEKS, times in 2usize..=MAX_SERIES,
        ) {
            let days = series_days(first, every, times).unwrap();
            prop_assert_eq!(days.len(), times);
            prop_assert_eq!(days[0], first);
            for pair in days.windows(2) {
                prop_assert_eq!(pair[1].since(pair[0]).unwrap().get_days(), i32::from(every) * 7);
            }
            prop_assert!(days.iter().all(|d| d.weekday() == first.weekday()));
        }

        /// What the comment at `clean_up_step` promises: after one wrong jump
        /// that nobody was asked about, the run of the next day still deletes
        /// nothing that is ahead.
        #[test]
        fn an_unnoticed_jump_reaches_no_coming_appointment(
            real in any_day(), jump in 0i64..400, months in DELETE_AFTER_MONTHS,
        ) {
            let last = real.yesterday().unwrap();
            let wrong = real.checked_add(jump.days()).unwrap();
            if clean_up_step(Some(last), wrong, months) == CleanUpStep::AskAboutClock {
                return Ok(());
            }
            let next_day = wrong.tomorrow().unwrap();
            prop_assert!(deletion_cutoff(months, next_day) <= real.tomorrow().unwrap());
        }

        /// Begin and end of every possible appointment follow each other, in
        /// every zone, also on the days with a changed clock.
        #[test]
        fn moments_follow_the_clock(
            zone in prop::sample::select(vec![
                "Europe/Berlin", "Atlantic/Canary", "Africa/Cairo", "America/Havana",
                "Australia/Lord_Howe", "Pacific/Apia", "Asia/Kolkata",
            ]),
            day in any_day(), start in 0u16..1440, minutes in 5u16..1440,
        ) {
            let z = PracticeZone::from_name(zone).unwrap();
            if let Some(time) = TimeRange::lasting(start, minutes)
                && z.possible(day, time)
            {
                prop_assert_eq!(z.wall_clock(z.instant(day, start)), (day, start));
                prop_assert!(z.instant(day, start) < z.instant(day, time.end()));
            }
        }
    }
}
