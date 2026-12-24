//! What fits where in the calendar (P5-06): conflicts, the place of a block in
//! its column, the next free time. Pure functions without names: whose
//! appointment is in the way is only looked up where the rights are checked.

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};

use crate::PatientId;
use crate::calendar::{DAY_MINUTES, PracticeZone, TimeRange};

/// Time taken by an appointment or a blocked time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Booking {
    pub id: String,
    pub day: Date,
    pub time: TimeRange,
    /// The practitioner.
    pub person: String,
    pub room: Option<String>,
    pub patient: Option<PatientId>,
}

/// Working time on one day of the week.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkSlot {
    pub weekday: Weekday,
    pub time: TimeRange,
}

/// The working hours of a resource from a day on, until a later set replaces
/// them. No slot on a weekday means not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkHours {
    /// `None`: the opening hours of the practice. They hold for every
    /// practitioner without hours of their own.
    pub resource: Option<String>,
    pub valid_from: Date,
    pub slots: Vec<WorkSlot>,
}

/// Closed or away. There is no field for the reason: it could be an illness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Absence {
    /// `None`: the whole practice.
    pub resource: Option<String>,
    pub from: Date,
    /// The last day of it.
    pub to: Date,
    /// The part of each of these days; `None` is all day.
    pub time: Option<TimeRange>,
}

impl Absence {
    fn on(&self, day: Date) -> Option<TimeRange> {
        (self.from <= day && day <= self.to).then(|| self.time.unwrap_or(TimeRange::WHOLE_DAY))
    }
}

/// A public holiday that applies to this practice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedDay {
    pub day: Date,
    pub name: String,
}

/// Why a time is unusual. Always a hint and never a refusal (REQ-CAL-3): two
/// patients at once are normal in many practices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conflict {
    /// The practitioner has this other booking.
    PersonBusy(String),
    RoomBusy(String),
    PatientBusy(String),
    PracticeClosed,
    Holiday(String),
    PersonAway,
    RoomAway,
    /// Not completely within the hours of the practitioner.
    OutsidePersonHours,
    OutsideRoomHours,
}

/// Which part of the day is asked for; the begin counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DayPart {
    #[default]
    Any,
    Morning,
    Afternoon,
}

impl DayPart {
    const fn includes(self, start: u16) -> bool {
        match self {
            DayPart::Any => true,
            DayPart::Morning => start < DAY_MINUTES / 2,
            DayPart::Afternoon => start >= DAY_MINUTES / 2,
        }
    }
}

/// A search for free time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeSearch {
    pub person: String,
    pub room: Option<String>,
    pub minutes: u16,
    /// Empty: any day.
    pub weekdays: Vec<Weekday>,
    pub part: DayPart,
    /// Day and minute before which nothing is offered.
    pub from: (Date, u16),
    /// The last day to look at.
    pub until: Date,
    /// Appointments begin at a multiple of this many minutes.
    pub grid: u16,
    pub limit: usize,
}

/// Everything about a range of days that decides when an appointment is
/// possible.
#[derive(Debug, Clone)]
pub struct Agenda {
    zone: PracticeZone,
    hours: Vec<WorkHours>,
    absences: Vec<Absence>,
    holidays: Vec<ClosedDay>,
    /// By day.
    bookings: Vec<Booking>,
}

impl Agenda {
    /// `bookings` are only those that take time
    /// ([`crate::calendar::AppointmentState::takes_time`]).
    #[must_use]
    pub fn new(
        zone: PracticeZone,
        mut hours: Vec<WorkHours>,
        absences: Vec<Absence>,
        holidays: Vec<ClosedDay>,
        mut bookings: Vec<Booking>,
    ) -> Self {
        // The newest set comes first.
        hours.sort_by_key(|h| std::cmp::Reverse(h.valid_from));
        bookings.sort_by_key(|b| (b.day, b.time));
        Self {
            zone,
            hours,
            absences,
            holidays,
            bookings,
        }
    }

    fn on(&self, day: Date) -> &[Booking] {
        let from = self.bookings.partition_point(|b| b.day < day);
        let to = self.bookings.partition_point(|b| b.day <= day);
        &self.bookings[from..to]
    }

    /// The set in force for exactly this resource (or the practice).
    fn own_hours(&self, resource: Option<&str>, day: Date) -> Option<Vec<TimeRange>> {
        let set = self
            .hours
            .iter()
            .find(|h| h.resource.as_deref() == resource && h.valid_from <= day)?;
        let mut slots: Vec<_> = set
            .slots
            .iter()
            .filter(|s| s.weekday == day.weekday())
            .map(|s| s.time)
            .collect();
        slots.sort_unstable();
        Some(merged(&slots))
    }

    /// When a practitioner works on a day: their own hours, or else the opening
    /// hours. `None` if neither was entered, so that nobody is warned about it.
    /// Absences and holidays are not taken off.
    #[must_use]
    pub fn hours(&self, person: &str, day: Date) -> Option<Vec<TimeRange>> {
        self.own_hours(Some(person), day)
            .or_else(|| self.own_hours(None, day))
    }

    /// Name of the public holiday, if it is one.
    #[must_use]
    pub fn holiday(&self, day: Date) -> Option<&str> {
        self.holidays
            .iter()
            .find(|h| h.day == day)
            .map(|h| h.name.as_str())
    }

    /// When a resource (or the whole practice) is away on a day.
    #[must_use]
    pub fn away(&self, resource: Option<&str>, day: Date) -> Vec<TimeRange> {
        self.absences
            .iter()
            .filter(|a| a.resource.as_deref() == resource)
            .filter_map(|a| a.on(day))
            .collect()
    }

    /// Everything unusual about a booking. One with the same ID is left out:
    /// it is the same appointment before the change.
    #[must_use]
    pub fn conflicts(&self, wanted: &Booking) -> Vec<Conflict> {
        let Booking {
            day, time, person, ..
        } = wanted;
        let room = wanted.room.as_deref();
        let mut found = Vec::new();
        if let Some(name) = self.holiday(*day) {
            found.push(Conflict::Holiday(name.to_owned()));
        }
        let away = |resource| self.away(resource, *day).iter().any(|t| t.overlaps(*time));
        for (hit, conflict) in [
            (away(None), Conflict::PracticeClosed),
            (away(Some(person)), Conflict::PersonAway),
            (room.is_some_and(|r| away(Some(r))), Conflict::RoomAway),
        ] {
            if hit {
                found.push(conflict);
            }
        }
        let outside = |hours: Option<Vec<TimeRange>>| {
            hours.is_some_and(|h| !h.iter().any(|t| t.contains(*time)))
        };
        if outside(self.hours(person, *day)) {
            found.push(Conflict::OutsidePersonHours);
        }
        if room.is_some_and(|r| outside(self.own_hours(Some(r), *day))) {
            found.push(Conflict::OutsideRoomHours);
        }
        for other in self.on(*day) {
            if other.id == wanted.id || !other.time.overlaps(*time) {
                continue;
            }
            if other.person == *person {
                found.push(Conflict::PersonBusy(other.id.clone()));
            }
            if room.is_some() && other.room.as_deref() == room {
                found.push(Conflict::RoomBusy(other.id.clone()));
            }
            if wanted.patient.is_some() && other.patient == wanted.patient {
                found.push(Conflict::PatientBusy(other.id.clone()));
            }
        }
        found
    }

    /// Whether hours are known for this practitioner at any time up to `until`.
    /// Without them there is no telling what is free.
    #[must_use]
    pub fn has_hours(&self, person: &str, until: Date) -> bool {
        self.hours(person, until).is_some()
    }

    /// What is left of a day for a practitioner, and a room if one is wanted.
    fn free_on(&self, person: &str, room: Option<&str>, day: Date) -> Vec<TimeRange> {
        if self.holiday(day).is_some() {
            return Vec::new();
        }
        let mut free = self.hours(person, day).unwrap_or_default();
        if let Some(open) = room.and_then(|r| self.own_hours(Some(r), day)) {
            free = common(&free, &open);
        }
        let mut taken = self.away(None, day);
        taken.extend(self.away(Some(person), day));
        if room.is_some() {
            taken.extend(self.away(room, day));
        }
        taken.extend(
            self.on(day)
                .iter()
                .filter(|b| b.person == person || (room.is_some() && b.room.as_deref() == room))
                .map(|b| b.time),
        );
        for t in taken {
            free = without(&free, t);
        }
        free
    }

    /// The next free times, one after the other: what is offered never
    /// overlaps, so a free morning is not ten times nearly the same.
    #[must_use]
    pub fn free_times(&self, s: &FreeSearch) -> Vec<(Date, u16)> {
        let mut found = Vec::new();
        let grid = s.grid.clamp(1, DAY_MINUTES);
        let mut day = s.from.0;
        while day <= s.until && found.len() < s.limit {
            let earliest = if day == s.from.0 { s.from.1 } else { 0 };
            if s.weekdays.is_empty() || s.weekdays.contains(&day.weekday()) {
                for gap in self.free_on(&s.person, s.room.as_deref(), day) {
                    let mut start = gap.start().max(earliest).next_multiple_of(grid);
                    while found.len() < s.limit
                        && let Some(time) = TimeRange::lasting(start, s.minutes)
                        && gap.contains(time)
                    {
                        if s.part.includes(start) && self.zone.possible(day, time) {
                            found.push((day, start));
                            start = time.end().next_multiple_of(grid);
                        } else {
                            start += grid;
                        }
                    }
                }
            }
            let Ok(next) = day.checked_add(1.day()) else {
                break;
            };
            day = next;
        }
        found
    }
}

/// Joins ranges that touch or overlap; `sorted` by their begin.
fn merged(sorted: &[TimeRange]) -> Vec<TimeRange> {
    let mut out: Vec<TimeRange> = Vec::new();
    for t in sorted {
        match out.last_mut() {
            Some(last) if t.start() <= last.end() => {
                let end = last.end().max(t.end());
                *last = TimeRange::new(last.start(), end).expect("not shorter than before");
            }
            _ => out.push(*t),
        }
    }
    out
}

fn common(a: &[TimeRange], b: &[TimeRange]) -> Vec<TimeRange> {
    let mut out: Vec<_> = a
        .iter()
        .flat_map(|a| {
            b.iter()
                .filter_map(|b| TimeRange::new(a.start().max(b.start()), a.end().min(b.end())))
        })
        .collect();
    out.sort_unstable();
    out
}

fn without(ranges: &[TimeRange], taken: TimeRange) -> Vec<TimeRange> {
    ranges
        .iter()
        .flat_map(|r| {
            [
                TimeRange::new(r.start(), r.end().min(taken.start())),
                TimeRange::new(r.start().max(taken.end()), r.end()),
            ]
        })
        .flatten()
        .collect()
}

/// Where a block is drawn. Slint only multiplies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub column: usize,
    /// Side by side with others at the same time: number `lane` of `lanes`.
    pub lane: usize,
    pub lanes: usize,
    pub start: u16,
    pub minutes: u16,
}

/// Places appointments, given as column (a practitioner or a day) and time.
/// Blocks come back in the same order.
///
/// Appointments that overlap directly or by way of others share the width. They
/// need as many lanes as there are at most at the same moment, so nothing gets
/// narrower than necessary.
#[must_use]
pub fn blocks(items: &[(usize, TimeRange)]) -> Vec<Block> {
    let mut out: Vec<Block> = items
        .iter()
        .map(|&(column, time)| Block {
            column,
            lane: 0,
            lanes: 1,
            start: time.start(),
            minutes: time.minutes(),
        })
        .collect();
    let mut order: Vec<usize> = (0..items.len()).collect();
    // The longer one of two that begin together goes to the left.
    order.sort_by_key(|&i| {
        let (column, time) = items[i];
        (column, time.start(), std::cmp::Reverse(time.end()), i)
    });
    // The appointments connected so far, and when each of their lanes is free.
    let mut group: Vec<usize> = Vec::new();
    let mut free_at: Vec<u16> = Vec::new();
    for i in order {
        let (column, time) = items[i];
        let connected = group.last().is_some_and(|&last| items[last].0 == column)
            && free_at.iter().any(|&end| end > time.start());
        if !connected {
            group.clear();
            free_at.clear();
        }
        group.push(i);
        if let Some(lane) = free_at.iter().position(|&end| end <= time.start()) {
            free_at[lane] = time.end();
            out[i].lane = lane;
            out[i].lanes = free_at.len();
        } else {
            out[i].lane = free_at.len();
            free_at.push(time.end());
            for &j in &group {
                out[j].lanes = free_at.len();
            }
        }
    }
    out
}

/// Whether hours of the same weekday overlap: that would be a typing error.
#[must_use]
pub fn slots_overlap(slots: &[WorkSlot]) -> bool {
    slots.iter().enumerate().any(|(i, a)| {
        slots[..i]
            .iter()
            .any(|b| a.weekday == b.weekday && a.time.overlaps(b.time))
    })
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use proptest::prelude::*;

    use super::*;

    /// A Tuesday.
    const DAY: Date = date(2027, 6, 15);

    fn range(start: u16, end: u16) -> TimeRange {
        TimeRange::new(start, end).unwrap()
    }

    fn zone() -> PracticeZone {
        PracticeZone::from_name(PracticeZone::DEFAULT).unwrap()
    }

    fn booking(id: &str, person: &str, start: u16, end: u16) -> Booking {
        Booking {
            id: id.into(),
            day: DAY,
            time: range(start, end),
            person: person.into(),
            room: None,
            patient: None,
        }
    }

    fn hours(resource: Option<&str>, from: Date, times: &[TimeRange]) -> WorkHours {
        let slots = times
            .iter()
            .map(|&time| WorkSlot {
                weekday: Weekday::Tuesday,
                time,
            })
            .collect();
        WorkHours {
            resource: resource.map(Into::into),
            valid_from: from,
            slots,
        }
    }

    fn away(resource: Option<&str>, time: Option<TimeRange>) -> Absence {
        Absence {
            resource: resource.map(Into::into),
            from: date(2027, 6, 14),
            to: date(2027, 6, 16),
            time,
        }
    }

    fn agenda(hours: Vec<WorkHours>, absences: Vec<Absence>, bookings: Vec<Booking>) -> Agenda {
        Agenda::new(zone(), hours, absences, Vec::new(), bookings)
    }

    #[test]
    fn nothing_entered_means_no_hints() {
        let a = agenda(vec![], vec![], vec![]);
        assert_eq!(a.conflicts(&booking("n", "erika", 0, 1440)), []);
        assert_eq!(a.hours("erika", DAY), None);
        assert!(!a.has_hours("erika", DAY));
    }

    #[test]
    fn req_cal_3_the_practitioner_is_busy() {
        let a = agenda(vec![], vec![], vec![booking("a", "erika", 600, 660)]);
        let hit = [Conflict::PersonBusy("a".into())];
        assert_eq!(a.conflicts(&booking("n", "erika", 630, 690)), hit);
        assert_eq!(
            a.conflicts(&booking("n", "erika", 660, 690)),
            [],
            "after it"
        );
        assert_eq!(a.conflicts(&booking("n", "tom", 630, 690)), []);
        assert_eq!(a.conflicts(&booking("a", "erika", 630, 690)), [], "itself");
        let mut next_day = booking("n", "erika", 630, 690);
        next_day.day = date(2027, 6, 16);
        assert_eq!(a.conflicts(&next_day), []);
    }

    #[test]
    fn req_cal_3_the_room_or_the_patient_is_busy() {
        let patient = PatientId::new();
        let mut first = booking("a", "erika", 600, 660);
        first.room = Some("r1".into());
        first.patient = Some(patient);
        let a = agenda(vec![], vec![], vec![first]);
        let mut wanted = booking("n", "tom", 630, 690);
        assert_eq!(a.conflicts(&wanted), [], "no room is no conflict");
        wanted.room = Some("r2".into());
        assert_eq!(a.conflicts(&wanted), []);
        wanted.room = Some("r1".into());
        assert_eq!(a.conflicts(&wanted), [Conflict::RoomBusy("a".into())]);
        wanted.room = None;
        wanted.patient = Some(patient);
        assert_eq!(a.conflicts(&wanted), [Conflict::PatientBusy("a".into())]);
    }

    #[test]
    fn req_cal_3_closed_away_and_holidays() {
        let wanted = |room: Option<&str>| Booking {
            room: room.map(Into::into),
            ..booking("n", "erika", 600, 660)
        };
        let one = |absence| agenda(vec![], vec![absence], vec![]);
        assert_eq!(
            one(away(None, None)).conflicts(&wanted(None)),
            [Conflict::PracticeClosed]
        );
        let erika = one(away(Some("erika"), Some(range(540, 610))));
        assert_eq!(erika.conflicts(&wanted(None)), [Conflict::PersonAway]);
        let later = one(away(Some("erika"), Some(range(660, 700))));
        assert_eq!(later.conflicts(&wanted(None)), []);
        let room = one(away(Some("r1"), None));
        assert_eq!(room.conflicts(&wanted(None)), []);
        assert_eq!(room.conflicts(&wanted(Some("r1"))), [Conflict::RoomAway]);
        let mut after = wanted(None);
        after.day = date(2027, 6, 17);
        assert_eq!(one(away(None, None)).conflicts(&after), []);

        let holiday = ClosedDay {
            day: DAY,
            name: "Feiertag".into(),
        };
        let a = Agenda::new(zone(), vec![], vec![], vec![holiday], vec![]);
        let hit = [Conflict::Holiday("Feiertag".into())];
        assert_eq!(a.conflicts(&wanted(None)), hit);
    }

    #[test]
    fn req_cal_3_outside_the_hours() {
        let from = date(2027, 1, 1);
        let practice = hours(None, from, &[range(480, 720), range(780, 1080)]);
        let a = agenda(vec![practice.clone()], vec![], vec![]);
        let outside = [Conflict::OutsidePersonHours];
        assert_eq!(a.conflicts(&booking("n", "erika", 480, 720)), []);
        assert_eq!(a.conflicts(&booking("n", "erika", 700, 760)), outside);
        let mut wednesday = booking("n", "erika", 480, 540);
        wednesday.day = date(2027, 6, 16);
        assert_eq!(a.conflicts(&wednesday), outside, "no hours on that day");
        wednesday.day = date(2026, 6, 17);
        assert_eq!(a.conflicts(&wednesday), [], "before the first set");

        // Own hours replace the opening hours; the newest set counts.
        let old = hours(Some("erika"), from, &[range(480, 1080)]);
        let new = hours(Some("erika"), DAY, &[range(1080, 1200)]);
        let a = agenda(vec![old, new, practice], vec![], vec![]);
        assert_eq!(a.conflicts(&booking("n", "erika", 1080, 1140)), []);
        assert_eq!(a.conflicts(&booking("n", "erika", 480, 540)), outside);
        assert_eq!(a.conflicts(&booking("n", "tom", 480, 540)), []);
        let mut before = booking("n", "erika", 480, 540);
        before.day = date(2027, 6, 8);
        assert_eq!(a.conflicts(&before), [], "the older set still held");

        let room = hours(Some("r1"), from, &[range(480, 600)]);
        let a = agenda(vec![room], vec![], vec![]);
        let mut wanted = booking("n", "erika", 540, 660);
        assert_eq!(a.conflicts(&wanted), []);
        wanted.room = Some("r1".into());
        assert_eq!(a.conflicts(&wanted), [Conflict::OutsideRoomHours]);
    }

    #[test]
    fn hours_that_touch_are_one() {
        let set = hours(None, DAY, &[range(720, 1080), range(480, 720)]);
        let a = agenda(vec![set], vec![], vec![]);
        assert_eq!(a.hours("erika", DAY), Some(vec![range(480, 1080)]));
        assert_eq!(a.conflicts(&booking("n", "erika", 690, 750)), []);
    }

    #[test]
    fn overlapping_hours_are_noticed() {
        let set = |times: &[_]| hours(None, DAY, times).slots;
        assert!(!slots_overlap(&set(&[range(480, 720), range(720, 800)])));
        assert!(slots_overlap(&set(&[range(480, 720), range(700, 800)])));
        assert!(slots_overlap(&set(&[range(480, 720), range(480, 720)])));
        let mut two_days = set(&[range(480, 720), range(480, 720)]);
        two_days[0].weekday = Weekday::Monday;
        assert!(!slots_overlap(&two_days));
    }

    fn search(minutes: u16) -> FreeSearch {
        FreeSearch {
            person: "erika".into(),
            room: None,
            minutes,
            weekdays: Vec::new(),
            part: DayPart::Any,
            from: (DAY, 0),
            until: date(2027, 6, 30),
            grid: 15,
            limit: 3,
        }
    }

    #[test]
    fn the_next_free_times() {
        let practice = hours(None, DAY, &[range(480, 720), range(780, 900)]);
        let taken = booking("a", "erika", 540, 590);
        let a = agenda(vec![practice], vec![], vec![taken]);
        let next = date(2027, 6, 22);
        let free = a.free_times(&search(60));
        assert_eq!(free, [(DAY, 480), (DAY, 600), (DAY, 660)]);
        let mut s = search(60);
        s.from = (DAY, 601);
        assert_eq!(a.free_times(&s), [(DAY, 615), (DAY, 780), (DAY, 840)]);
        s.part = DayPart::Morning;
        assert_eq!(a.free_times(&s), [(DAY, 615), (next, 480), (next, 540)]);
        s.part = DayPart::Afternoon;
        assert_eq!(a.free_times(&s), [(DAY, 780), (DAY, 840), (next, 780)]);
        s.weekdays = vec![Weekday::Monday];
        assert_eq!(a.free_times(&s), [], "no hours on Mondays");
        assert_eq!(a.free_times(&search(0)), []);
        assert_eq!(a.free_times(&search(u16::MAX)), []);
    }

    /// Nobody is offered an hour that is not there.
    #[test]
    fn no_free_time_in_the_missing_hour() {
        let sunday = date(2027, 3, 28);
        let night = WorkHours {
            resource: None,
            valid_from: sunday,
            slots: vec![WorkSlot {
                weekday: Weekday::Sunday,
                time: range(60, 240),
            }],
        };
        let mut s = search(30);
        s.from = (sunday, 0);
        s.until = sunday;
        s.limit = 10;
        let a = agenda(vec![night], vec![], vec![]);
        let starts: Vec<_> = a.free_times(&s).into_iter().map(|(_, m)| m).collect();
        assert_eq!(starts, [60, 90, 180, 210]);
    }

    #[test]
    fn blocks_share_the_width_only_where_they_overlap() {
        let items = [
            (0, range(600, 660)),
            (0, range(540, 630)),
            (0, range(630, 700)),
            (0, range(700, 760)),
            (1, range(600, 660)),
        ];
        let placed: Vec<_> = blocks(&items)
            .into_iter()
            .map(|b| (b.column, b.lane, b.lanes))
            .collect();
        // The third takes the place of the second one again.
        assert_eq!(
            placed,
            [(0, 1, 2), (0, 0, 2), (0, 0, 2), (0, 0, 1), (1, 0, 1)]
        );
        assert_eq!(blocks(&[]), []);
    }

    fn any_range(grid: u16) -> impl Strategy<Value = TimeRange> {
        (0..1440 / grid, 1..=240 / grid)
            .prop_map(move |(s, n)| range(s * grid, (s * grid + n * grid).min(1440)))
    }

    fn any_booking() -> impl Strategy<Value = Booking> {
        (any_range(5), 0i64..7, 0usize..2, 0usize..3, any::<u64>()).prop_map(
            |(time, day, person, room, id)| Booking {
                id: id.to_string(),
                day: DAY.checked_add(day.days()).unwrap(),
                time,
                person: ["erika", "tom"][person].into(),
                room: [None, Some("r1".into()), Some("r2".into())][room].clone(),
                patient: None,
            },
        )
    }

    fn any_hours(resource: Option<&'static str>) -> impl Strategy<Value = WorkHours> {
        prop::collection::vec((1i8..=7, any_range(5)), 0..12).prop_map(move |slots| WorkHours {
            resource: resource.map(Into::into),
            valid_from: DAY,
            slots: slots
                .into_iter()
                .map(|(d, time)| WorkSlot {
                    weekday: Weekday::from_monday_one_offset(d).unwrap(),
                    time,
                })
                .collect(),
        })
    }

    proptest! {
        /// Blocks in one lane never overlap, nothing is lost, and there are as
        /// many lanes as appointments at most at the same moment.
        #[test]
        fn lanes(items in prop::collection::vec((0usize..3, any_range(5)), 0..40)) {
            let placed = blocks(&items);
            prop_assert_eq!(placed.len(), items.len());
            for (i, (b, (column, time))) in placed.iter().zip(&items).enumerate() {
                prop_assert_eq!((b.column, b.start, b.minutes), (*column, time.start(), time.minutes()));
                prop_assert!(b.lane < b.lanes);
                for (o, (other, other_time)) in placed.iter().zip(&items).skip(i + 1) {
                    if other == column && other_time.overlaps(*time) {
                        prop_assert_ne!(b.lane, o.lane);
                        prop_assert_eq!(b.lanes, o.lanes);
                    }
                }
            }
            for column in 0..3 {
                let widest = placed.iter().filter(|b| b.column == column).map(|b| b.lanes).max();
                let at_once = (0..1440)
                    .map(|m| {
                        items
                            .iter()
                            .filter(|(c, t)| *c == column && t.start() <= m && m < t.end())
                            .count()
                    })
                    .max();
                prop_assert_eq!(widest.unwrap_or(0), at_once.unwrap_or(0));
            }
        }

        /// What is offered has no conflict, and what is left out has one or
        /// overlaps with something offered.
        #[test]
        fn free_times_and_conflicts_agree(
            bookings in prop::collection::vec(any_booking(), 0..25),
            practice in any_hours(None),
            room_hours in prop::option::of(any_hours(Some("r1"))),
            gone in prop::option::of(any_range(5)),
            with_room in any::<bool>(),
            minutes in 5u16..180,
            part in prop::sample::select(vec![DayPart::Any, DayPart::Morning, DayPart::Afternoon]),
        ) {
            let absences = vec![away(Some("erika"), gone)];
            let mut sets = vec![practice];
            sets.extend(room_hours);
            let holiday = ClosedDay { day: date(2027, 6, 18), name: "F".into() };
            let a = Agenda::new(zone(), sets, absences, vec![holiday], bookings);
            let mut s = search(minutes);
            s.room = with_room.then(|| "r1".into());
            s.part = part;
            s.from = (DAY, 601);
            s.until = date(2027, 6, 21);
            s.limit = usize::MAX;
            let free = a.free_times(&s);
            prop_assert!(free.is_sorted());
            let mut day = DAY;
            while day <= s.until {
                for start in (0..1440).step_by(usize::from(s.grid)) {
                    let start = u16::try_from(start).unwrap();
                    let Some(time) = TimeRange::lasting(start, minutes) else { break };
                    let wanted = Booking {
                        id: "new".into(),
                        day,
                        time,
                        person: "erika".into(),
                        room: s.room.clone(),
                        patient: None,
                    };
                    let fits = (day, start) >= s.from
                        && part.includes(start)
                        && a.conflicts(&wanted).is_empty();
                    if free.contains(&(day, start)) {
                        prop_assert!(fits, "{day} {time}");
                    } else if fits {
                        let near = free.iter().any(|&(d, m)| {
                            d == day && TimeRange::lasting(m, minutes).unwrap().overlaps(time)
                        });
                        prop_assert!(near, "{day} {time} is missing");
                    }
                }
                day = day.tomorrow().unwrap();
            }
        }
    }
}
