//! What the calendar page draws (P5-10, P5-11): appointments as blocks, rows and
//! texts. Everything here is computed from data that was already read, without a
//! window, so it can be tested by itself.

use jiff::civil::{Date, Weekday};
use jiff::{Timestamp, ToSpan};
use openprax_app::{
    AppointmentType, AppointmentView, CalendarSettings, CalendarView, MonthDay, Resource,
    ResourceKind, Who,
};
use openprax_domain::calendar::{AppointmentState, DAY_MINUTES, TimeRange, clock};
use openprax_domain::planning::{Block, blocks};
use openprax_domain::typed::{long_day, month_name, weekday_name};

use crate::services_ui::german;
use crate::{
    ActionRow, CardAppointment, GridBlock, GridColumn, GridShade, ListRow, MonthCell, StepRow,
};
use slint::ModelRc;

/// The colour of a blocked time.
const GREY: i32 = 7;
/// Shown if no working hours are known.
const USUAL_HOURS: (u16, u16) = (8 * 60, 18 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Day,
    Week,
    Month,
    List,
}

impl View {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::List => "list",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Day, Self::Week, Self::Month, Self::List]
            .into_iter()
            .find(|v| v.name() == name)
    }
}

pub fn monday_of(day: Date) -> Date {
    let past = day.weekday().to_monday_zero_offset();
    day.saturating_sub(i32::from(past).days())
}

pub fn next_day(day: Date, days: i32) -> Date {
    day.saturating_add(days.days())
}

/// The days a view shows, both included.
pub fn shown_days(view: View, day: Date) -> (Date, Date) {
    match view {
        View::Day => (day, day),
        View::Week | View::List => {
            let monday = monday_of(day);
            (monday, next_day(monday, 6))
        }
        // Whole weeks.
        View::Month => (
            monday_of(day.first_of_month()),
            next_day(monday_of(day.last_of_month()), 6),
        ),
    }
}

/// What the head says.
pub fn title(view: View, day: Date) -> String {
    match view {
        View::Day => long_day(day),
        View::Week | View::List => {
            let (from, to) = shown_days(view, day);
            let week = from.iso_week_date().week();
            format!(
                "Woche {week}: {} bis {}",
                from.strftime("%d.%m."),
                german(to)
            )
        }
        View::Month => format!("{} {}", month_name(day), day.year()),
    }
}

/// „Mo 28.12.“
fn short_day(day: Date) -> String {
    let name: String = weekday_name(day).chars().take(2).collect();
    format!("{name} {}", day.strftime("%d.%m."))
}

/// A practitioner or a room on one day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub day: Date,
    pub resource: String,
}

/// Whether an appointment is in the calendar of this practitioner or room.
pub fn belongs(a: &AppointmentView, resource: &str) -> bool {
    a.data.person == resource || a.data.room.as_deref() == Some(resource)
}

/// What the practice has set, and how names are shown.
#[derive(Debug, Clone, Default)]
pub struct Stock {
    pub settings: CalendarSettings,
    pub resources: Vec<Resource>,
    pub types: Vec<AppointmentType>,
    pub hide_names: bool,
    /// The only calendars this user sees (E-18); `None` if they see all.
    pub own: Option<Vec<String>>,
}

/// Empty for a blocked time: there it is the title.
fn kind(a: &AppointmentView) -> &str {
    match a.who {
        Who::Nobody if a.data.title.is_empty() => "",
        Who::Nobody => "Sperrzeit",
        _ => &a.data.title,
    }
}

impl Stock {
    pub fn resource(&self, id: &str) -> Option<&Resource> {
        self.resources.iter().find(|r| r.id == id)
    }

    pub fn name(&self, id: &str) -> &str {
        self.resource(id).map_or("", |r| r.data.name.as_str())
    }

    pub fn is_room(&self, id: &str) -> bool {
        self.resource(id)
            .is_some_and(|r| r.data.kind == ResourceKind::Room)
    }

    /// Whether this is offered to the user. Rooms always are: the form needs
    /// them.
    pub fn sees(&self, r: &Resource) -> bool {
        r.data.kind != ResourceKind::Person
            || self.own.as_ref().is_none_or(|own| own.contains(&r.id))
    }

    pub const fn limited(&self) -> bool {
        self.own.is_some()
    }

    /// Limited, and no calendar is theirs yet.
    pub fn without_own(&self) -> bool {
        self.own.as_ref().is_some_and(Vec::is_empty)
    }

    /// Those that can be booked.
    pub fn active(&self, kind: ResourceKind) -> impl Iterator<Item = &Resource> {
        self.resources
            .iter()
            .filter(move |r| r.data.kind == kind && r.data.active && self.sees(r))
    }

    /// The type decides, else the practitioner. A blocked time is grey.
    fn colour(&self, a: &AppointmentView) -> i32 {
        if a.who == Who::Nobody {
            return GREY;
        }
        let of_type = a
            .data
            .type_id
            .as_ref()
            .and_then(|id| self.types.iter().find(|t| t.id == *id))
            .map(|t| t.data.colour);
        let colour = of_type.or_else(|| self.resource(&a.data.person).map(|r| r.data.colour));
        colour.map_or(0, i32::from)
    }

    /// „Müller, Anna“, with hidden names „M., A.“, or what a blocked time is for
    pub fn who(&self, a: &AppointmentView) -> String {
        if a.who == Who::Nobody && !a.data.title.is_empty() {
            a.data.title.clone()
        } else if self.hide_names {
            a.who.initials()
        } else {
            a.who.label().to_owned()
        }
    }

    /// A note can name somebody.
    fn note<'a>(&self, a: &'a AppointmentView) -> &'a str {
        if self.hide_names { "" } else { &a.data.note }
    }

    /// Where and with whom, except for what the column says already.
    fn other_place(&self, a: &AppointmentView, column: Option<&str>) -> String {
        let person = a.data.person.as_str();
        let places = [Some(person), a.data.room.as_deref()];
        let names: Vec<&str> = places
            .into_iter()
            .flatten()
            .filter(|id| Some(*id) != column)
            .map(|id| self.name(id))
            .collect();
        names.join(" · ")
    }

    /// Everything about an appointment in one sentence, for the screen reader.
    fn label(&self, a: &AppointmentView) -> String {
        let state = match a.state {
            AppointmentState::Planned => String::new(),
            _ => state_text(a),
        };
        let place = self.other_place(a, None).replace(" · ", ", ");
        joined(
            &[
                &a.data.time.to_string(),
                &self.who(a),
                kind(a),
                &format!("bei {place}"),
                &state,
            ],
            ", ",
        )
    }
}

/// „09:00–09:45“
pub fn short_time(time: TimeRange) -> String {
    format!("{}–{}", clock(time.start()), clock(time.end()))
}

fn joined(parts: &[&str], between: &str) -> String {
    let parts: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    parts.join(between)
}

/// It did not or will not take place. Such blocks are struck through.
pub fn is_over(state: AppointmentState) -> bool {
    use AppointmentState as S;
    matches!(
        state,
        S::Missed | S::CancelledByPatient | S::CancelledByPractice | S::Withdrawn
    )
}

/// The state as a word: a colour or a line alone is not a sign.
pub fn state_text(a: &AppointmentView) -> String {
    use AppointmentState as S;
    match a.state {
        S::Planned => "geplant",
        S::Arrived => "angekommen",
        S::Done => "erledigt",
        S::Missed => "nicht erschienen",
        S::CancelledByPatient if a.late => "kurzfristig abgesagt",
        S::CancelledByPatient => "abgesagt",
        S::CancelledByPractice => "von der Praxis abgesagt",
        S::Withdrawn => "Fehleingabe",
    }
    .to_owned()
}

/// In front of the name.
fn sign(state: AppointmentState) -> &'static str {
    match state {
        AppointmentState::Done => "✓ ",
        AppointmentState::Arrived => "da · ",
        _ => "",
    }
}

// --- Day and week ------------------------------------------------------------

/// A column per practitioner, or per day of one of them.
pub fn columns(
    view: View,
    day: Date,
    only: Option<&str>,
    stock: &Stock,
    data: &CalendarView,
) -> Vec<Column> {
    let column = |day, resource: &str| Column {
        day,
        resource: resource.to_owned(),
    };
    let booked = |day: Date, resource: &str| {
        data.appointments
            .iter()
            .any(|a| a.data.day == day && belongs(a, resource))
    };
    match (view, only) {
        (View::Day, Some(only)) => vec![column(day, only)],
        // Somebody who no longer works here can still have appointments.
        (View::Day, None) => stock
            .resources
            .iter()
            .filter(|r| r.data.kind == ResourceKind::Person && stock.sees(r))
            .filter(|r| r.data.active || booked(day, &r.id))
            .map(|r| column(day, &r.id))
            .collect(),
        (View::Week, Some(only)) => {
            let monday = monday_of(day);
            (0..7)
                .map(|i| next_day(monday, i))
                .filter(|d| {
                    let weekend = matches!(d.weekday(), Weekday::Saturday | Weekday::Sunday);
                    let works = || {
                        let hours = data.agenda.hours(only, *d);
                        hours.is_some_and(|h| !h.is_empty())
                    };
                    !weekend || *d == day || booked(*d, only) || works()
                })
                .map(|d| column(d, only))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Why nobody works on a day: a holiday, a closure, or an absence. „“ if
/// somebody does.
pub fn day_note(day: Date, resource: Option<&str>, data: &CalendarView) -> String {
    let all_day = |resource| {
        let away = data.agenda.away(resource, day);
        away.contains(&TimeRange::WHOLE_DAY)
    };
    if let Some(holiday) = data.agenda.holiday(day) {
        holiday.to_owned()
    } else if all_day(None) {
        "geschlossen".into()
    } else if resource.is_some() && all_day(resource) {
        "abwesend".into()
    } else {
        String::new()
    }
}

pub fn grid_columns(
    view: View,
    columns: &[Column],
    stock: &Stock,
    data: &CalendarView,
) -> Vec<GridColumn> {
    let row = |c: &Column| {
        let name = stock.name(&c.resource);
        let (title, long) = match view {
            View::Week => (short_day(c.day), long_day(c.day)),
            _ => (name.to_owned(), name.to_owned()),
        };
        let note = day_note(c.day, Some(&c.resource), data);
        GridColumn {
            title: title.into(),
            label: joined(&[&long, &note], ", ").into(),
            note: note.into(),
            today: view == View::Week && c.day == data.now.0,
        }
    };
    columns.iter().map(row).collect()
}

/// From when to when the grid goes: whole hours around the working time,
/// everything that is booked, the cursor, and what is being entered or moved.
pub fn hours_shown(
    columns: &[Column],
    cursor: TimeRange,
    ghost: Option<TimeRange>,
    data: &CalendarView,
) -> (u16, u16) {
    let ghost = ghost.unwrap_or(cursor);
    let mut from = cursor.start().min(ghost.start());
    let mut to = cursor.end().max(ghost.end());
    let mut include = |a: u16, b: u16| {
        from = from.min(a);
        to = to.max(b);
    };
    let mut known = false;
    for c in columns {
        for t in data
            .agenda
            .hours(&c.resource, c.day)
            .iter()
            .flatten()
            .copied()
        {
            known = true;
            include(t.start().saturating_sub(60), t.end() + 60);
        }
    }
    if !known {
        include(USUAL_HOURS.0, USUAL_HOURS.1);
    }
    for a in shown(columns, data) {
        include(a.2.data.time.start(), a.2.data.time.end());
    }
    (from / 60 * 60, to.div_ceil(60).min(24) * 60)
}

/// Appointments with their column and their number in the data.
fn shown<'a>(
    columns: &[Column],
    data: &'a CalendarView,
) -> impl Iterator<Item = (usize, usize, &'a AppointmentView)> {
    let columns = columns.to_vec();
    data.appointments
        .iter()
        .enumerate()
        .flat_map(move |(i, a)| {
            let places: Vec<usize> = columns
                .iter()
                .enumerate()
                .filter(|(_, c)| c.day == a.data.day && belongs(a, &c.resource))
                .map(|(column, _)| column)
                .collect();
            places.into_iter().map(move |column| (column, i, a))
        })
}

/// Why a minute is not working time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Free {
    /// Working time, or nobody said when that is.
    No,
    Outside,
    Away,
}

fn free_minutes(c: &Column, data: &CalendarView) -> Vec<Free> {
    let whole = usize::from(DAY_MINUTES);
    if data.agenda.holiday(c.day).is_some() {
        return vec![Free::Away; whole];
    }
    let mut minutes = match data.agenda.hours(&c.resource, c.day) {
        None => vec![Free::No; whole],
        Some(hours) => {
            let mut minutes = vec![Free::Outside; whole];
            for t in hours {
                minutes[usize::from(t.start())..usize::from(t.end())].fill(Free::No);
            }
            minutes
        }
    };
    let away = data.agenda.away(Some(&c.resource), c.day);
    for t in away.into_iter().chain(data.agenda.away(None, c.day)) {
        minutes[usize::from(t.start())..usize::from(t.end())].fill(Free::Away);
    }
    minutes
}

/// Where the grid is hatched, between two minutes of the day.
pub fn shades(columns: &[Column], (from, to): (u16, u16), data: &CalendarView) -> Vec<GridShade> {
    let mut out = Vec::new();
    for (i, c) in columns.iter().enumerate() {
        let minutes = free_minutes(c, data);
        let mut start = from;
        for run in minutes[usize::from(from)..usize::from(to)].chunk_by(|a, b| a == b) {
            let length = u16::try_from(run.len()).unwrap_or(DAY_MINUTES);
            if run[0] != Free::No {
                out.push(GridShade {
                    column: count(i),
                    start: start.into(),
                    minutes: length.into(),
                    away: run[0] == Free::Away,
                });
            }
            start += length;
        }
    }
    out
}

pub fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// An appointment in the grid: which one, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    /// Its number in the data.
    pub appointment: usize,
    pub block: Block,
}

/// From left to right, and in a column by time and lane: the order in which the
/// arrows go.
pub fn placed(columns: &[Column], data: &CalendarView) -> Vec<Placed> {
    let all: Vec<_> = shown(columns, data).collect();
    let items: Vec<_> = all.iter().map(|(c, _, a)| (*c, a.data.time)).collect();
    let mut out: Vec<Placed> = all
        .iter()
        .zip(blocks(&items))
        .map(|((_, appointment, _), block)| Placed {
            appointment: *appointment,
            block,
        })
        .collect();
    out.sort_by_key(|p| (p.block.column, p.block.start, p.block.lane));
    out
}

/// Height of a minute in tenths of the font size. A finer grid needs more room
/// for a slot to be seen.
pub fn minute_height(grid: u16) -> f32 {
    if grid < 15 {
        1.5 / f32::from(grid)
    } else {
        0.1
    }
}

/// How many lines of text fit into a block.
fn lines(minutes: u16, grid: u16) -> i32 {
    let height = f32::from(minutes) * minute_height(grid);
    match height {
        h if h >= 4.1 => 3,
        h if h >= 2.8 => 2,
        _ => 1,
    }
}

pub fn grid_block(
    p: &Placed,
    column: &Column,
    chosen: Option<&str>,
    stock: &Stock,
    data: &CalendarView,
) -> GridBlock {
    let a = &data.appointments[p.appointment];
    let over = is_over(a.state);
    let state = if over { state_text(a) } else { String::new() };
    let lines = lines(p.block.minutes, stock.settings.grid_minutes);
    let title = format!("{}{}", sign(a.state), stock.who(a));
    let kind = kind(a);
    let place = stock.other_place(a, Some(&column.resource));
    let info = joined(&[&state, &clock(p.block.start), kind, &place], " · ");
    let without = matches!(a.who, Who::Contact(_)).then_some("ohne Akte");
    GridBlock {
        column: count(p.block.column),
        lane: count(p.block.lane),
        lanes: count(p.block.lanes),
        start: p.block.start.into(),
        minutes: p.block.minutes.into(),
        lines,
        colour: stock.colour(a),
        title: match lines {
            1 => joined(&[&title, &state, kind], " · "),
            _ => title,
        }
        .into(),
        info: info.into(),
        more: joined(&[without.unwrap_or_default(), stock.note(a)], " · ").into(),
        over,
        selected: chosen == Some(a.id.as_str()),
        label: stock.label(a).into(),
    }
}

/// What the free time under the cursor is, for the panel and the screen reader.
pub fn free_place(c: &Column, minute: u16, stock: &Stock, data: &CalendarView) -> String {
    let note = day_note(c.day, Some(&c.resource), data);
    let why = match free_minutes(c, data)[usize::from(minute.min(DAY_MINUTES - 1))] {
        Free::No => "frei",
        Free::Outside => "außerhalb der Arbeitszeit",
        Free::Away if note.is_empty() => "abwesend oder geschlossen",
        Free::Away => &note,
    };
    format!(
        "{}, {} Uhr, {}: {why}",
        long_day(c.day),
        clock(minute),
        stock.name(&c.resource),
    )
}

// --- List --------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// The heading of a day. A new appointment is entered from here.
    Day(Date),
    /// Its number in the data.
    Appointment(usize),
}

/// Every working day has a heading, also without appointments.
pub fn rows(view: View, day: Date, only: Option<&str>, data: &CalendarView) -> Vec<Row> {
    let (from, to) = shown_days(view, day);
    let mut out = Vec::new();
    let mut d = from;
    while d <= to {
        let of_day: Vec<usize> = data
            .appointments
            .iter()
            .enumerate()
            .filter(|(_, a)| a.data.day == d && only.is_none_or(|r| belongs(a, r)))
            .map(|(i, _)| i)
            .collect();
        let weekend = matches!(d.weekday(), Weekday::Saturday | Weekday::Sunday);
        if !weekend || d == day || !of_day.is_empty() {
            out.push(Row::Day(d));
            out.extend(of_day.into_iter().map(Row::Appointment));
        }
        d = next_day(d, 1);
    }
    out
}

pub fn list_row(
    row: &Row,
    selected: bool,
    only: Option<&str>,
    empty: bool,
    stock: &Stock,
    data: &CalendarView,
) -> ListRow {
    match row {
        Row::Day(day) => {
            let today = (*day == data.now.0).then_some("heute");
            let nothing = empty.then_some("keine Termine");
            let title = joined(
                &[
                    &long_day(*day),
                    today.unwrap_or_default(),
                    &day_note(*day, only, data),
                    nothing.unwrap_or_default(),
                ],
                " · ",
            );
            ListRow {
                header: true,
                label: title.replace(" · ", ", ").into(),
                title: title.into(),
                colour: -1,
                selected,
                ..ListRow::default()
            }
        }
        Row::Appointment(i) => {
            let a = &data.appointments[*i];
            let over = is_over(a.state);
            let state = if over { state_text(a) } else { String::new() };
            let place = stock.other_place(a, only);
            let without = matches!(a.who, Who::Contact(_)).then_some("ohne Akte");
            let without = without.unwrap_or_default();
            let info = joined(&[&state, kind(a), without, &place, stock.note(a)], " · ");
            ListRow {
                header: false,
                time: short_time(a.data.time).into(),
                title: format!("{}{}", sign(a.state), stock.who(a)).into(),
                info: info.into(),
                over,
                colour: stock.colour(a),
                selected,
                label: stock.label(a).into(),
            }
        }
    }
}

// --- Month -------------------------------------------------------------------

/// Numbers, holidays and closures: there is no name in what this gets.
pub fn month_cells(days: &[MonthDay], cursor: Date, today: Date) -> Vec<MonthCell> {
    let cell = |d: &MonthDay| {
        let appointments = match d.appointments {
            0 => "keine Termine".to_owned(),
            1 => "1 Termin".to_owned(),
            n => format!("{n} Termine"),
        };
        let note = match &d.holiday {
            Some(name) => name.as_str(),
            None if d.closed => "geschlossen",
            None => "",
        };
        let is_today = (d.day == today).then_some("heute");
        let label = [
            long_day(d.day),
            is_today.unwrap_or_default().to_owned(),
            appointments,
            note.to_owned(),
        ];
        let label: Vec<&str> = label.iter().map(String::as_str).collect();
        MonthCell {
            number: d.day.day().to_string().into(),
            appointments: i32::try_from(d.appointments).unwrap_or(i32::MAX),
            note: note.into(),
            inside: d.day.month() == cursor.month(),
            today: d.day == today,
            selected: d.day == cursor,
            label: joined(&label, ", ").into(),
        }
    };
    days.iter().map(cell).collect()
}

/// What the screen reader says about an appointment.
pub fn spoken(a: &AppointmentView, stock: &Stock) -> String {
    format!("{}, {}", long_day(a.data.day), stock.label(a))
}

/// What the panel shows about the chosen appointment, below the name.
pub fn facts(a: &AppointmentView, stock: &Stock) -> Vec<String> {
    let minutes = a.data.time.minutes();
    let mut facts = vec![
        long_day(a.data.day),
        format!("{} Uhr ({minutes} Minuten)", a.data.time),
        kind(a).to_owned(),
        format!("Bei {}", stock.name(&a.data.person)),
    ];
    if let Some(room) = &a.data.room {
        facts.push(stock.name(room).to_owned());
    }
    match &a.who {
        Who::Patient(p) if !stock.hide_names => {
            let born = p
                .birth_date
                .map_or(String::new(), |d| format!("geb. {}", german(d)));
            facts.push(joined(&[&born, &format!("Nr. {}", p.patient_no)], " · "));
        }
        Who::Contact(c) if !stock.hide_names && !c.data.phone.is_empty() => {
            facts.push(format!("Ohne Akte · Telefon {}", c.data.phone));
        }
        Who::Contact(_) => facts.push("Ohne Akte".into()),
        _ => {}
    }
    if !stock.note(a).is_empty() {
        facts.push(format!("Notiz: {}", a.data.note));
    }
    facts.retain(|f| !f.is_empty());
    facts
}

/// The state for the panel, and whether it needs attention.
pub fn state_line(a: &AppointmentView, stock: &Stock) -> (String, bool) {
    use AppointmentState as S;
    if a.who == Who::Nobody {
        return (String::new(), false);
    }
    let text = match a.state {
        S::Done => "✓ Erledigt".to_owned(),
        S::CancelledByPatient => {
            let when = a.cancelled_at.map_or_else(
                || ", Zeitpunkt unbekannt".to_owned(),
                |at| format!(" am {}", moment(at, stock)),
            );
            let late = if a.late {
                "Kurzfristig abgesagt"
            } else {
                "Abgesagt"
            };
            format!("{late}{when}")
        }
        S::CancelledByPractice => "Von der Praxis abgesagt".to_owned(),
        state => state.label().to_owned(),
    };
    (text, a.late || a.state == S::Missed)
}

/// „24.12.2026, 10:02 Uhr“ on the clock of the practice.
fn moment(at: Timestamp, stock: &Stock) -> String {
    let (day, minute) = stock.settings.zone.wall_clock(at);
    format!("{}, {} Uhr", german(day), clock(minute))
}

/// A row on the card of the patient: „Mo 28.12.2026, 10:00–11:00“ and the rest.
pub fn card_row(a: &AppointmentView, stock: &Stock) -> CardAppointment {
    let over = is_over(a.state);
    let state = match a.state {
        AppointmentState::Planned => String::new(),
        _ => state_text(a),
    };
    let day = format!("{}{}", short_day(a.data.day), a.data.day.year());
    let place = stock.other_place(a, None);
    CardAppointment {
        when: format!("{day}, {}", short_time(a.data.time)).into(),
        info: joined(&[&state, kind(a), &place, stock.note(a)], " · ").into(),
        over,
        label: joined(
            &[
                &long_day(a.data.day),
                &a.data.time.to_string(),
                kind(a),
                &place.replace(" · ", ", "),
                &state,
                stock.note(a),
            ],
            ", ",
        )
        .into(),
    }
}

/// A row of „Nachbereitung“, with its day. Those that are cancelled say when.
pub fn follow_row(
    a: &AppointmentView,
    note: &str,
    steps: ModelRc<ActionRow>,
    stock: &Stock,
) -> StepRow {
    let state = match a.state {
        AppointmentState::Missed | AppointmentState::CancelledByPatient => state_line(a, stock).0,
        _ => String::new(),
    };
    let without = matches!(a.who, Who::Contact(_)).then_some("ohne Akte");
    let without = without.unwrap_or_default();
    let place = stock.other_place(a, None);
    let time = short_time(a.data.time);
    let label = joined(
        &[&spoken(a, stock), &state, &note.replace(" · ", ", ")],
        ", ",
    );
    StepRow {
        row: ListRow {
            time: format!("{}{}", short_day(a.data.day), a.data.day.year()).into(),
            title: stock.who(a).into(),
            info: joined(&[&state, &time, kind(a), without, &place], " · ").into(),
            colour: stock.colour(a),
            label: label.into(),
            ..ListRow::default()
        },
        note: note.into(),
        late: false,
        steps,
    }
}

/// What can go into the record about an appointment that did not take place, as
/// a draft: whether it matters for the treatment is for the practice to say.
pub fn record_note(a: &AppointmentView, stock: &Stock) -> Option<String> {
    use AppointmentState as S;
    let what = match a.state {
        S::Missed => "nicht erschienen".to_owned(),
        S::CancelledByPatient => {
            let when = a.cancelled_at.map_or_else(
                || ", Zeitpunkt der Absage nicht bekannt".to_owned(),
                |at| format!(" am {}", moment(at, stock)),
            );
            let late = if a.late { " (kurzfristig)" } else { "" };
            format!("abgesagt{when}{late}")
        }
        S::CancelledByPractice => "von der Praxis abgesagt".to_owned(),
        _ => return None,
    };
    let (day, start) = (german(a.data.day), clock(a.data.time.start()));
    Some(format!("Termin am {day}, {start} Uhr: {what}."))
}

/// What happened to an appointment, newest first: when and by whom, and what.
pub fn history(versions: &[AppointmentView], stock: &Stock) -> Vec<(String, String)> {
    let mut lines: Vec<(String, String)> = versions
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let before = i.checked_sub(1).and_then(|i| versions.get(i));
            let when = v
                .changed_at
                .parse()
                .map_or_else(|_| v.changed_at.clone(), |at| moment(at, stock));
            let what = before.map_or_else(
                || format!("Eingetragen: {}", place_of(v, stock)),
                |before| changes(before, v, stock).join("\n"),
            );
            (format!("{when}, {}", v.author), what)
        })
        .collect();
    lines.reverse();
    lines
}

/// „Montag, 28. Dezember 2026, 10:00 bis 11:00 Uhr, Eva Beispiel, Raum 1“
pub fn place_of(a: &AppointmentView, stock: &Stock) -> String {
    let with = stock.other_place(a, None).replace(" · ", ", ");
    format!("{}, {} Uhr, {with}", long_day(a.data.day), a.data.time)
}

fn changes(old: &AppointmentView, new: &AppointmentView, stock: &Stock) -> Vec<String> {
    let mut out = Vec::new();
    let (a, b) = (&old.data, &new.data);
    if (a.day, a.time, &a.person, &a.room) != (b.day, b.time, &b.person, &b.room) {
        out.push(format!("Geändert auf {}", place_of(new, stock)));
    }
    if (old.state, old.cancelled_at) != (new.state, new.cancelled_at) {
        let (text, _) = state_line(new, stock);
        // A blocked time has no state to show.
        out.push(if text.is_empty() {
            new.state.label().to_owned()
        } else {
            text
        });
    }
    if a.type_id != b.type_id || a.title != b.title {
        out.push(format!("Art: {}", or_none(&b.title)));
    }
    if a.note != b.note {
        let note = if stock.hide_names {
            "geändert"
        } else {
            or_none(&b.note)
        };
        out.push(format!("Notiz: {note}"));
    }
    if old.held != new.held {
        let held = "Wird für eine Forderung aufbewahrt";
        let not = "Wird nicht mehr für eine Forderung aufbewahrt";
        out.push(if new.held { held } else { not }.into());
    }
    if old.who != new.who {
        out.push(format!("Zugeordnet: {}", stock.who(new)));
    }
    if out.is_empty() {
        out.push("Keine sichtbare Änderung".into());
    }
    out
}

fn or_none(text: &str) -> &str {
    if text.is_empty() { "keine" } else { text }
}

#[cfg(test)]
pub(crate) mod tests {
    use jiff::civil::date;
    use openprax_app::{AppointmentData, AppointmentPatient, AppointmentTypeData, Contact};
    use openprax_app::{ContactData, ResourceData};
    use openprax_domain::PatientId;
    use openprax_domain::planning::{Absence, Agenda, ClosedDay, WorkHours, WorkSlot};

    use super::*;

    pub(crate) const MONDAY: Date = date(2026, 12, 28);

    pub(crate) fn stock() -> Stock {
        let resource = |id: &str, kind, name: &str, colour| Resource {
            id: id.into(),
            data: ResourceData {
                kind,
                user: None,
                name: name.into(),
                colour,
                active: true,
            },
        };
        Stock {
            own: None,
            settings: CalendarSettings::default(),
            resources: vec![
                resource("eva", ResourceKind::Person, "Eva Beispiel", 1),
                resource("tom", ResourceKind::Person, "Tom Muster", 2),
                resource("blau", ResourceKind::Room, "Blauer Raum", 0),
            ],
            types: vec![AppointmentType {
                id: "first".into(),
                data: AppointmentTypeData {
                    title: "Erstgespräch".into(),
                    minutes: 90,
                    colour: 3,
                    active: true,
                    services: vec![],
                },
            }],
            hide_names: false,
        }
    }

    pub(crate) fn appointment(
        id: &str,
        day: Date,
        start: u16,
        minutes: u16,
        person: &str,
    ) -> AppointmentView {
        AppointmentView {
            id: id.into(),
            version: 1,
            series: None,
            who: Who::Patient(AppointmentPatient {
                id: PatientId::new(),
                blocked: false,
                patient_no: 12,
                display_name: "Müller, Anna".into(),
                birth_date: Some(date(1980, 3, 12)),
            }),
            data: AppointmentData {
                person: person.into(),
                room: None,
                day,
                time: TimeRange::lasting(start, minutes).unwrap(),
                type_id: None,
                title: String::new(),
                note: String::new(),
            },
            state: AppointmentState::Planned,
            cancelled_at: None,
            late: false,
            held: false,
            author: "Eva Beispiel".into(),
            changed_at: "2026-12-01T08:00:00Z".into(),
        }
    }

    /// Everybody works on Monday to Friday from 9 to 12 and from 14 to 18.
    pub(crate) fn hours() -> Vec<WorkHours> {
        let slots = Weekday::Monday
            .cycle_forward()
            .take(5)
            .flat_map(|weekday| {
                [(540, 720), (840, 1080)].map(|(a, b)| WorkSlot {
                    weekday,
                    time: TimeRange::new(a, b).unwrap(),
                })
            })
            .collect();
        vec![WorkHours {
            resource: None,
            valid_from: date(2026, 1, 1),
            slots,
        }]
    }

    fn with(
        appointments: Vec<AppointmentView>,
        hours: Vec<WorkHours>,
        absences: Vec<Absence>,
        holidays: Vec<ClosedDay>,
    ) -> CalendarView {
        let zone = CalendarSettings::default().zone;
        CalendarView {
            now: (MONDAY, 600),
            appointments,
            absences: vec![],
            agenda: Agenda::new(zone, hours, absences, holidays, vec![]),
        }
    }

    pub(crate) fn data(appointments: Vec<AppointmentView>, hours: Vec<WorkHours>) -> CalendarView {
        with(appointments, hours, vec![], vec![])
    }

    fn day_columns(data: &CalendarView) -> Vec<Column> {
        columns(View::Day, MONDAY, None, &stock(), data)
    }

    #[test]
    fn a_draft_only_about_what_did_not_take_place() {
        let mut a = appointment("a", MONDAY, 600, 60, "eva");
        let note = |a: &AppointmentView| record_note(a, &stock());
        for state in [
            AppointmentState::Planned,
            AppointmentState::Arrived,
            AppointmentState::Done,
            AppointmentState::Withdrawn,
        ] {
            a.state = state;
            assert_eq!(note(&a), None, "{state:?}");
        }
        a.state = AppointmentState::Missed;
        let text = note(&a).unwrap();
        assert_eq!(text, "Termin am 28.12.2026, 10:00 Uhr: nicht erschienen.");
        a.state = AppointmentState::CancelledByPatient;
        a.cancelled_at = "2026-12-28T07:10:00Z".parse().ok();
        a.late = true;
        let text = note(&a).unwrap();
        // The clock of the practice, not that of Greenwich.
        assert!(text.contains("08:10"), "{text}");
        assert!(text.ends_with("(kurzfristig)."), "{text}");
        // Nobody claims more than is known.
        a.cancelled_at = None;
        a.late = false;
        let text = note(&a).unwrap();
        assert!(text.contains("nicht bekannt"), "{text}");
        assert!(!text.contains("kurzfristig"), "{text}");
    }

    #[test]
    fn a_row_on_the_card() {
        let mut a = appointment("a", MONDAY, 600, 60, "eva");
        let row = card_row(&a, &stock());
        assert_eq!(row.when, "Mo 28.12.2026, 10:00–11:00");
        assert!(!row.over && row.info.contains("Eva Beispiel"), "{row:?}");
        a.state = AppointmentState::Missed;
        let row = card_row(&a, &stock());
        // Not only the colour says it.
        assert!(row.over && row.info.contains("icht erschienen"), "{row:?}");
        assert!(row.label.contains("icht erschienen"), "{row:?}");
    }

    #[test]
    fn a_column_per_practitioner_and_no_room() {
        let mut stock = stock();
        stock.resources[1].data.active = false;
        let none = data(vec![], hours());
        let ids = |data: &CalendarView, stock: &Stock| -> Vec<String> {
            let all = columns(View::Day, MONDAY, None, stock, data);
            all.into_iter().map(|c| c.resource).collect()
        };
        assert_eq!(ids(&none, &stock), ["eva"]);
        // Tom has left, but not without appointments.
        let one = data(vec![appointment("a", MONDAY, 600, 60, "tom")], hours());
        assert_eq!(ids(&one, &stock), ["eva", "tom"]);
    }

    #[test]
    fn the_weekend_is_shown_only_if_something_is_there() {
        let saturday = date(2027, 1, 2);
        let days =
            |day, data: &CalendarView| columns(View::Week, day, Some("eva"), &stock(), data).len();
        let none = data(vec![], hours());
        assert_eq!(days(MONDAY, &none), 5);
        assert_eq!(days(saturday, &none), 6);
        let one = data(vec![appointment("a", saturday, 600, 60, "eva")], hours());
        assert_eq!(days(MONDAY, &one), 6);
        let other = data(vec![appointment("a", saturday, 600, 60, "tom")], hours());
        assert_eq!(days(MONDAY, &other), 5);
    }

    #[test]
    fn the_grid_shows_working_hours_and_everything_booked() {
        let slot = TimeRange::lasting(600, 15).unwrap();
        let at = |a, b| TimeRange::new(a, b).unwrap();
        let none = data(vec![], hours());
        let columns = day_columns(&none);
        assert_eq!(hours_shown(&columns, slot, None, &none), (480, 1140));
        let late = at(1200, 1290);
        assert_eq!(hours_shown(&columns, slot, Some(late), &none), (480, 1320));
        let early = data(vec![appointment("a", MONDAY, 410, 30, "tom")], hours());
        assert_eq!(hours_shown(&columns, slot, None, &early), (360, 1140));
        // Nobody said when the practice is open.
        let unknown = data(vec![], vec![]);
        assert_eq!(hours_shown(&columns, slot, None, &unknown), (480, 1080));
        let midnight = at(1425, 1440);
        assert_eq!(hours_shown(&columns, midnight, None, &none), (480, 1440));
    }

    #[test]
    fn time_without_work_is_hatched() {
        let away = Absence {
            resource: Some("eva".into()),
            from: MONDAY,
            to: MONDAY,
            time: TimeRange::new(840, 900),
        };
        let data = with(vec![], hours(), vec![away], vec![]);
        let columns = day_columns(&data);
        let all = shades(&columns, (480, 1140), &data);
        let of = |column| -> Vec<(i32, i32, bool)> {
            all.iter()
                .filter(|s| s.column == column)
                .map(|s| (s.start, s.minutes, s.away))
                .collect()
        };
        assert_eq!(
            of(0),
            [
                (480, 60, false),
                (720, 120, false),
                (840, 60, true),
                (1080, 60, false)
            ]
        );
        assert_eq!(of(1).len(), 3);
        // Nobody is warned about hours that nobody entered.
        let unknown = with(vec![], vec![], vec![], vec![]);
        assert!(shades(&columns, (480, 1140), &unknown).is_empty());
    }

    #[test]
    fn a_holiday_and_a_closure_have_a_name() {
        let holiday = ClosedDay {
            day: MONDAY,
            name: "Heilige Drei Könige".into(),
        };
        let data = with(vec![], hours(), vec![], vec![holiday]);
        let columns = day_columns(&data);
        let shades = shades(&columns, (480, 1140), &data);
        assert_eq!(shades.len(), 2);
        assert!(shades.iter().all(|s| s.away && s.minutes == 660));
        let grid = grid_columns(View::Week, &columns, &stock(), &data);
        assert_eq!(grid[0].title, "Mo 28.12.");
        assert_eq!(grid[0].note, "Heilige Drei Könige");
        assert!(grid[0].label.contains("Montag, 28. Dezember 2026"));
        let closed = Absence {
            resource: None,
            from: MONDAY,
            to: MONDAY,
            time: None,
        };
        let data = with(vec![], hours(), vec![closed], vec![]);
        assert_eq!(day_note(MONDAY, None, &data), "geschlossen");
        let place = free_place(&columns[0], 600, &stock(), &data);
        assert_eq!(
            place,
            "Montag, 28. Dezember 2026, 10:00 Uhr, Eva Beispiel: geschlossen"
        );
    }

    fn block(a: AppointmentView, stock: &Stock) -> GridBlock {
        let data = data(vec![a], hours());
        let columns = day_columns(&data);
        let placed = placed(&columns, &data);
        let p = &placed[0];
        grid_block(p, &columns[p.block.column], None, stock, &data)
    }

    /// REQ-CAL-16: the state is a word or a sign, not only a colour.
    #[test]
    fn req_cal_16_the_state_can_be_read() {
        let mut a = appointment("a", MONDAY, 600, 60, "eva");
        let stock = stock();
        assert_eq!(block(a.clone(), &stock).title, "Müller, Anna");
        a.state = AppointmentState::Done;
        assert_eq!(block(a.clone(), &stock).title, "✓ Müller, Anna");
        a.state = AppointmentState::Arrived;
        assert!(block(a.clone(), &stock).title.starts_with("da · "));
        for (state, word) in [
            (AppointmentState::Missed, "nicht erschienen"),
            (AppointmentState::CancelledByPatient, "abgesagt"),
            (AppointmentState::CancelledByPractice, "von der Praxis"),
        ] {
            a.state = state;
            let b = block(a.clone(), &stock);
            assert!(b.over && b.info.starts_with(word), "{}", b.info);
            assert!(b.label.contains(word));
            // Also when there is room for one line only.
            let mut short = a.clone();
            short.data.time = TimeRange::lasting(600, 15).unwrap();
            let b = block(short, &stock);
            assert!(b.lines == 1 && b.title.contains(word), "{}", b.title);
        }
        a.state = AppointmentState::CancelledByPatient;
        a.late = true;
        assert!(block(a.clone(), &stock).info.starts_with("kurzfristig"));
        assert!(state_line(&a, &stock).1);
    }

    /// Threat T40: nothing that names somebody, also not in what the screen
    /// reader says or in the panel.
    #[test]
    fn t40_hidden_names_are_nowhere() {
        let mut stock = stock();
        stock.hide_names = true;
        let mut a = appointment("a", MONDAY, 600, 60, "eva");
        a.data.note = "Bruder von Herrn Schmidt".into();
        let mut b = a.clone();
        b.id = "b".into();
        b.who = Who::Contact(Contact {
            id: "c".into(),
            data: ContactData {
                name: "Schmidt".into(),
                phone: "030 1234".into(),
            },
        });
        let data = data(vec![a, b], hours());
        let columns = day_columns(&data);
        let mut all = String::new();
        for p in placed(&columns, &data) {
            let block = grid_block(&p, &columns[p.block.column], None, &stock, &data);
            all += format!("{block:?}").as_str();
        }
        for row in rows(View::Day, MONDAY, None, &data) {
            let row = list_row(&row, false, None, false, &stock, &data);
            all += format!("{row:?}").as_str();
        }
        for a in &data.appointments {
            all += &facts(a, &stock).join("\n");
            all += &spoken(a, &stock);
        }
        for secret in ["Müller", "Anna", "Schmidt", "1234", "1980", "Nr. 12"] {
            assert!(!all.contains(secret), "{secret}: {all}");
        }
        assert!(all.contains("M., A."));
    }

    #[test]
    fn a_blocked_time_shows_what_it_is_for() {
        let mut a = appointment("a", MONDAY, 600, 60, "eva");
        a.who = Who::Nobody;
        a.data.title = "Teambesprechung".into();
        let b = block(a.clone(), &stock());
        assert_eq!((b.title.as_str(), b.colour), ("Teambesprechung", GREY));
        assert!(b.info.contains("Sperrzeit"));
        a.data.title.clear();
        let b = block(a, &stock());
        assert_eq!((b.title.as_str(), b.info.as_str()), ("Sperrzeit", "10:00"));
    }

    #[test]
    fn the_type_has_its_colour_and_its_name() {
        let mut a = appointment("a", MONDAY, 600, 60, "tom");
        a.data.room = Some("blau".into());
        assert_eq!(block(a.clone(), &stock()).colour, 2);
        a.data.type_id = Some("first".into());
        a.data.title = "Erstgespräch".into();
        let b = block(a.clone(), &stock());
        assert_eq!(b.colour, 3);
        assert_eq!(b.info, "10:00 · Erstgespräch · Blauer Raum");
        let of_room = columns(
            View::Day,
            MONDAY,
            Some("blau"),
            &stock(),
            &data(vec![a.clone()], hours()),
        );
        let data = data(vec![a], hours());
        let p = placed(&of_room, &data)[0];
        let b = grid_block(&p, &of_room[0], Some("a"), &stock(), &data);
        assert_eq!(b.info, "10:00 · Erstgespräch · Tom Muster");
        assert!(b.selected);
    }

    /// REQ-CAL-1: numbers, holidays and closures.
    #[test]
    fn req_cal_1_the_month_has_numbers() {
        let day = |day, appointments, holiday: Option<&str>, closed| MonthDay {
            day,
            appointments,
            holiday: holiday.map(str::to_owned),
            closed,
        };
        let days = [
            day(date(2026, 12, 31), 1, None, true),
            day(date(2027, 1, 1), 0, Some("Neujahr"), true),
        ];
        let cells = month_cells(&days, date(2027, 1, 1), date(2026, 12, 31));
        assert_eq!(
            cells[0].label,
            "Donnerstag, 31. Dezember 2026, heute, 1 Termin, geschlossen"
        );
        assert!(!cells[0].inside && cells[0].today && !cells[0].selected);
        assert_eq!(cells[1].note, "Neujahr");
        assert!(cells[1].inside && cells[1].selected);
    }

    #[test]
    fn a_title_for_every_view() {
        assert_eq!(title(View::Day, MONDAY), "Montag, 28. Dezember 2026");
        assert_eq!(
            title(View::Week, date(2027, 1, 1)),
            "Woche 53: 28.12. bis 03.01.2027"
        );
        assert_eq!(title(View::Month, MONDAY), "Dezember 2026");
    }

    #[test]
    fn the_panel_says_when_somebody_cancelled() {
        let mut a = appointment("a", MONDAY, 600, 60, "eva");
        a.state = AppointmentState::CancelledByPatient;
        a.cancelled_at = "2026-12-24T08:30:00Z".parse().ok();
        let (text, alert) = state_line(&a, &stock());
        assert_eq!(text, "Abgesagt am 24.12.2026, 09:30 Uhr");
        assert!(!alert);
        a.cancelled_at = None;
        assert!(state_line(&a, &stock()).0.contains("unbekannt"));
        let facts = facts(&a, &stock());
        assert_eq!(facts[1], "10:00 bis 11:00 Uhr (60 Minuten)");
        assert_eq!(facts[3], "geb. 12.03.1980 · Nr. 12");
    }

    #[test]
    fn the_history_says_what_changed_and_who_did_it() {
        let first = appointment("a", MONDAY, 600, 60, "eva");
        let mut moved = first.clone();
        moved.data.day = date(2026, 12, 29);
        moved.author = "Tom Muster".into();
        moved.changed_at = "2026-12-02T09:30:00Z".into();
        let mut cancelled = moved.clone();
        cancelled.state = AppointmentState::CancelledByPractice;
        cancelled.data.note = "Rückruf".into();
        let lines = history(&[first, moved, cancelled], &stock());
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].1, "Von der Praxis abgesagt\nNotiz: Rückruf");
        assert_eq!(lines[1].0, "02.12.2026, 10:30 Uhr, Tom Muster");
        assert_eq!(
            lines[1].1,
            "Geändert auf Dienstag, 29. Dezember 2026, 10:00 bis 11:00 Uhr, Eva Beispiel"
        );
        assert!(lines[2].1.starts_with("Eingetragen: Montag, 28. Dezember"));
    }
}
