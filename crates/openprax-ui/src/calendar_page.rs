//! Where the user is in the calendar (P5-10, P5-11): the view, the cursor, the
//! chosen appointment, and how the keys move. Without a window, so the movement
//! can be tested by itself.

use jiff::ToSpan;
use jiff::civil::Date;
use openprax_app::{AppointmentView, CalendarView, MonthDay, ResourceKind};
use openprax_domain::calendar::{DAY_MINUTES, TimeRange};
use openprax_domain::planning::Agenda;

use crate::calendar_view::{
    Column, Placed, Row, Stock, View, columns, is_over, monday_of, next_day, placed, rows,
    shown_days,
};

/// The place everything else follows from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub day: Date,
    pub minute: u16,
    /// The column, if there is one per practitioner.
    pub resource: Option<String>,
    /// The chosen one of several at the same time; in a list, any.
    pub pick: Option<String>,
}

/// An appointment that is being moved with the arrows.
#[derive(Debug, Clone)]
pub struct Moving {
    pub appointment: AppointmentView,
    /// The place whose conflicts were shown: the second Enter confirms.
    pub warned: Option<(Date, u16, Option<String>)>,
    /// The complete hints that were shown there. If the choice of „dieser und
    /// alle folgenden“ changed them, the second Enter is a first one again.
    pub asked: Vec<String>,
}

/// What a new or moved appointment would take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ghost {
    pub day: Date,
    pub time: TimeRange,
    pub person: Option<String>,
    pub room: Option<String>,
    pub text: String,
}

pub struct Page {
    pub stock: Stock,
    /// The practitioner who is signed in.
    pub me: Option<String>,
    pub view: View,
    /// No room for a grid.
    pub narrow: bool,
    /// Only this practitioner or room.
    pub only: Option<String>,
    pub cursor: Cursor,
    pub moving: Option<Moving>,
    pub ghost: Option<Ghost>,
    pub data: CalendarView,
    pub month: Vec<MonthDay>,
    /// What was read: the first and last day, and whether for the month.
    pub loaded: Option<(Date, Date, bool)>,
    pub columns: Vec<Column>,
    pub placed: Vec<Placed>,
    pub rows: Vec<Row>,
}

impl Page {
    pub fn new(stock: Stock, now: (Date, u16)) -> Self {
        let agenda = Agenda::new(stock.settings.zone.clone(), vec![], vec![], vec![], vec![]);
        let mut page = Self {
            stock,
            me: None,
            view: View::Day,
            narrow: false,
            only: None,
            cursor: Cursor {
                day: now.0,
                minute: 0,
                resource: None,
                pick: None,
            },
            moving: None,
            ghost: None,
            data: CalendarView {
                now,
                appointments: vec![],
                absences: vec![],
                agenda,
            },
            month: vec![],
            loaded: None,
            columns: vec![],
            placed: vec![],
            rows: vec![],
        };
        page.today();
        page
    }

    const fn grid(&self) -> u16 {
        self.stock.settings.grid_minutes
    }

    /// Days with rows instead of a grid.
    pub fn as_list(&self) -> bool {
        self.view == View::List || (self.narrow && self.view != View::Month)
    }

    pub fn as_grid(&self) -> bool {
        !self.as_list() && self.view != View::Month
    }

    /// The week as a grid has a column per day, so it is that of one of them.
    pub fn needs_one(&self) -> bool {
        self.as_grid() && self.view == View::Week
    }

    /// Whom to choose if nobody was chosen.
    pub fn usual_person(&self) -> Option<&str> {
        let active = || self.stock.active(ResourceKind::Person).map(|r| &r.id);
        let me = active().find(|id| Some(*id) == self.me.as_ref());
        me.or_else(|| active().next()).map(String::as_str)
    }

    /// Whose calendar is shown; `None` is everybody's.
    pub fn shown(&self) -> Option<&str> {
        let one = self.needs_one().then(|| self.usual_person()).flatten();
        self.only.as_deref().or(one)
    }

    /// What has to be read for this view, if it is not there yet.
    pub fn to_load(&self) -> Option<(Date, Date, bool)> {
        let (from, to) = shown_days(self.view, self.cursor.day);
        let wanted = (from, to, self.view == View::Month);
        (self.loaded != Some(wanted)).then_some(wanted)
    }

    /// Works out what is where, after reading or after another choice.
    pub fn arrange(&mut self) {
        let shown = self.shown().map(str::to_owned);
        let (view, day, only) = (self.view, self.cursor.day, shown.as_deref());
        self.columns.clear();
        self.placed.clear();
        self.rows.clear();
        if self.as_grid() {
            self.columns = columns(view, day, only, &self.stock, &self.data);
            self.placed = placed(&self.columns, &self.data);
        } else if self.as_list() {
            self.rows = rows(view, day, only, &self.data);
        }
    }

    // --- Where the cursor is -------------------------------------------------

    pub fn column(&self) -> usize {
        let of_day = |c: &Column| c.day == self.cursor.day;
        let wanted = self.cursor.resource.as_deref().or(self.me.as_deref());
        self.columns
            .iter()
            .position(|c| of_day(c) && Some(c.resource.as_str()) == wanted)
            .or_else(|| self.columns.iter().position(of_day))
            .unwrap_or(0)
    }

    /// The slot under the cursor.
    pub fn slot(&self) -> TimeRange {
        let start = self.cursor.minute.min(DAY_MINUTES - self.grid());
        TimeRange::lasting(start, self.grid()).expect("ends with the day")
    }

    /// Appointments in a column that touch a slot, from left to right.
    fn at(&self, column: usize, slot: TimeRange) -> Vec<&AppointmentView> {
        self.placed
            .iter()
            .filter(|p| p.block.column == column)
            .map(|p| &self.data.appointments[p.appointment])
            .filter(|a| a.data.time.overlaps(slot))
            .collect()
    }

    fn here(&self) -> Vec<&AppointmentView> {
        self.at(self.column(), self.slot())
    }

    /// The appointment that the keys and buttons are about.
    pub fn chosen(&self) -> Option<&AppointmentView> {
        let pick = self.cursor.pick.as_deref();
        if self.as_list() {
            let all = &self.data.appointments;
            return all.iter().find(|a| Some(a.id.as_str()) == pick);
        }
        let here = self.here();
        here.iter()
            .find(|a| Some(a.id.as_str()) == pick)
            // One that takes place before one that was cancelled.
            .or_else(|| here.iter().find(|a| !is_over(a.state)))
            .or_else(|| here.first())
            .copied()
    }

    /// The row of the cursor.
    pub fn row(&self) -> usize {
        let is_pick = |i: usize| {
            let a = &self.data.appointments[i];
            Some(a.id.as_str()) == self.cursor.pick.as_deref()
        };
        self.rows
            .iter()
            .position(|r| matches!(r, Row::Appointment(i) if is_pick(*i)))
            .or_else(|| {
                let day = Row::Day(self.cursor.day);
                self.rows.iter().position(|r| *r == day)
            })
            .unwrap_or(0)
    }

    pub fn ghost_column(&self, ghost: &Ghost) -> Option<usize> {
        let of = |c: &Column, id: &Option<String>| Some(&c.resource) == id.as_ref();
        self.columns
            .iter()
            .position(|c| c.day == ghost.day && (of(c, &ghost.person) || of(c, &ghost.room)))
    }

    // --- Moving --------------------------------------------------------------

    pub fn today(&mut self) {
        let (day, minute) = self.data.now;
        self.cursor.day = day;
        self.cursor.minute = minute / self.grid() * self.grid();
        self.cursor.pick = None;
    }

    pub fn go_to(&mut self, day: Date) {
        self.cursor.day = day;
        self.cursor.pick = None;
    }

    fn by_days(&mut self, days: i32) {
        self.go_to(next_day(self.cursor.day, days));
    }

    fn by_months(&mut self, months: i32) {
        self.go_to(self.cursor.day.saturating_add(months.months()));
    }

    /// Another view, with the same appointment chosen.
    pub fn look_at(&mut self, view: View) {
        self.cursor.pick = self.chosen().map(|a| a.id.clone());
        self.view = view;
    }

    /// The buttons „Zurück“ and „Weiter“: as far as the view shows.
    pub fn turn(&mut self, forward: bool) {
        let sign = if forward { 1 } else { -1 };
        match self.view {
            View::Day => self.by_days(sign),
            View::Week | View::List => self.by_days(7 * sign),
            View::Month => self.by_months(sign),
        }
    }

    /// Page up and down: a week, in the month view a month.
    pub fn page(&mut self, forward: bool) {
        let sign = if forward { 1 } else { -1 };
        match self.view {
            View::Month => self.by_months(sign),
            _ => self.by_days(7 * sign),
        }
    }

    pub fn up_down(&mut self, down: bool) {
        let sign = if down { 1 } else { -1 };
        if self.view == View::Month {
            self.by_days(7 * sign);
        } else if self.as_list() {
            let row = self.row();
            let next = if down { row + 1 } else { row.saturating_sub(1) };
            self.choose_row(next);
        } else if self.moving.is_some() {
            self.cursor.minute = self.beside(self.cursor.minute, down);
        } else {
            self.along(down);
        }
    }

    /// The next slot. Also from a time that is not in the grid.
    fn beside(&self, minute: u16, down: bool) -> u16 {
        let grid = self.grid();
        if down {
            ((minute / grid + 1) * grid).min(DAY_MINUTES - grid)
        } else {
            minute.saturating_sub(1) / grid * grid
        }
    }

    /// Slot by slot through free time, but over an appointment in one step:
    /// nobody wants to hear the same name four times.
    fn along(&mut self, down: bool) {
        let ids = |page: &Self| -> Vec<String> {
            let here = page.here();
            here.iter().map(|a| a.id.clone()).collect()
        };
        let before = ids(self);
        loop {
            let from = self.cursor.minute;
            self.cursor.minute = self.beside(from, down);
            let now = ids(self);
            let new = now.iter().find(|id| !before.contains(id));
            if new.is_some() || now.is_empty() || self.cursor.minute == from {
                // At the end of the day the choice stays.
                if self.cursor.minute != from || new.is_some() {
                    self.cursor.pick = new.cloned();
                }
                break;
            }
        }
    }

    pub fn left_right(&mut self, right: bool) {
        let sign = if right { 1 } else { -1 };
        if self.view == View::Month {
            return self.by_days(sign);
        }
        if self.as_list() {
            return self.turn(right);
        }
        if self.moving.is_none() && self.beside_each_other(right) {
            return;
        }
        let column = self.column();
        let next = if right {
            Some(column + 1)
        } else {
            column.checked_sub(1)
        };
        if let Some(c) = next.and_then(|n| self.columns.get(n)) {
            self.cursor.day = c.day;
            self.cursor.resource = Some(c.resource.clone());
            self.cursor.pick = None;
            if !right {
                self.cursor.pick = self.here().last().map(|a| a.id.clone());
            }
        } else if self.view == View::Day {
            if self.shown().is_none() {
                let mut all = self.stock.active(ResourceKind::Person).map(|r| &r.id);
                let end = if right { all.next() } else { all.last() };
                self.cursor.resource = end.cloned();
            }
            self.by_days(sign);
        } else {
            let monday = monday_of(self.cursor.day);
            self.go_to(next_day(monday, if right { 7 } else { -3 }));
        }
    }

    /// From one appointment to another at the same time.
    fn beside_each_other(&mut self, right: bool) -> bool {
        let here = self.here();
        let id = self.chosen().map(|a| a.id.as_str());
        let Some(i) = here.iter().position(|a| Some(a.id.as_str()) == id) else {
            return false;
        };
        let next = if right { Some(i + 1) } else { i.checked_sub(1) };
        let Some(a) = next.and_then(|n| here.get(n)) else {
            return false;
        };
        self.cursor.pick = Some(a.id.clone());
        true
    }

    // --- Mouse ---------------------------------------------------------------

    pub fn choose_slot(&mut self, column: usize, minute: u16) {
        let Some(c) = self.columns.get(column) else {
            return;
        };
        self.cursor = Cursor {
            day: c.day,
            minute: minute.min(DAY_MINUTES - 1) / self.grid() * self.grid(),
            resource: Some(c.resource.clone()),
            pick: None,
        };
    }

    pub fn choose_block(&mut self, i: usize) {
        let Some(p) = self.placed.get(i).copied() else {
            return;
        };
        let id = self.data.appointments[p.appointment].id.clone();
        self.choose_slot(p.block.column, p.block.start);
        self.cursor.pick = Some(id);
    }

    pub fn choose_row(&mut self, i: usize) {
        match self.rows.get(i) {
            Some(Row::Day(day)) => {
                let day = *day;
                self.go_to(day);
            }
            Some(Row::Appointment(a)) => {
                let a = self.data.appointments[*a].clone();
                self.point_at(&a);
            }
            None => {}
        }
    }

    pub fn choose_cell(&mut self, i: usize) {
        if let Some(day) = self.month.get(i).map(|d| d.day) {
            self.go_to(day);
        }
    }

    /// The cursor goes to an appointment, wherever it is.
    pub fn point_at(&mut self, a: &AppointmentView) {
        self.cursor = Cursor {
            day: a.data.day,
            minute: a.data.time.start() / self.grid() * self.grid(),
            resource: Some(a.data.person.clone()),
            pick: Some(a.id.clone()),
        };
    }

    /// The newest state of an appointment that was read.
    pub fn find(&self, id: &str) -> Option<&AppointmentView> {
        self.data.appointments.iter().find(|a| a.id == id)
    }

    // --- Moving an appointment ------------------------------------------------

    /// Day, begin and practitioner under the cursor. `None` if the column does
    /// not say who.
    pub fn target(&self) -> (Date, u16, Option<String>) {
        let person = self
            .columns
            .get(self.column())
            .map(|c| c.resource.clone())
            .filter(|id| !self.stock.is_room(id));
        (self.cursor.day, self.slot().start(), person)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use openprax_domain::calendar::AppointmentState as S;

    use super::*;
    use crate::calendar_view::tests::{MONDAY, appointment, data, hours, stock};

    /// Monday, 28 December 2026, 10:07. Two practitioners and a room.
    fn page(appointments: Vec<AppointmentView>) -> Page {
        let mut page = Page::new(stock(), (MONDAY, 607));
        page.data = data(appointments, hours());
        page.data.now = (MONDAY, 607);
        page.today();
        page.arrange();
        page
    }

    fn chosen(page: &Page) -> &str {
        page.chosen().map_or("", |a| a.id.as_str())
    }

    #[test]
    fn starts_now_with_whoever_is_signed_in() {
        let mut p = page(vec![]);
        assert_eq!((p.cursor.day, p.cursor.minute), (MONDAY, 600));
        assert_eq!(p.column(), 0);
        p.me = Some("tom".into());
        assert_eq!(p.column(), 1);
        assert_eq!(p.usual_person(), Some("tom"));
        // Someone who is no longer offered does not count.
        p.stock.resources[1].data.active = false;
        assert_eq!(p.usual_person(), Some("eva"));
    }

    #[test]
    fn down_goes_by_slot_and_over_an_appointment_in_one_step() {
        let mut p = page(vec![
            appointment("a", MONDAY, 615, 60, "eva"),
            appointment("b", MONDAY, 645, 30, "eva"),
        ]);
        let mut way = vec![];
        for _ in 0..4 {
            p.up_down(true);
            way.push((p.cursor.minute, chosen(&p).to_owned()));
        }
        let expected = [(615, "a"), (645, "b"), (675, ""), (690, "")];
        assert_eq!(way, expected.map(|(m, id)| (m, id.to_owned())));
        p.up_down(false);
        p.up_down(false);
        assert_eq!((p.cursor.minute, chosen(&p)), (660, "a"));
        // Never past the end of the day.
        for _ in 0..200 {
            p.up_down(true);
        }
        assert_eq!(p.cursor.minute, 24 * 60 - 15);
        for _ in 0..200 {
            p.up_down(false);
        }
        assert_eq!(p.cursor.minute, 0);
    }

    #[test]
    fn right_goes_through_what_is_at_the_same_time_first() {
        let mut p = page(vec![
            appointment("a", MONDAY, 600, 60, "eva"),
            appointment("b", MONDAY, 600, 60, "eva"),
            appointment("c", MONDAY, 600, 60, "tom"),
        ]);
        let mut way = vec![chosen(&p).to_owned()];
        for _ in 0..2 {
            p.left_right(true);
            way.push(chosen(&p).to_owned());
        }
        assert_eq!(way, ["a", "b", "c"]);
        // Past the last practitioner comes the next day, with the first one.
        p.left_right(true);
        p.arrange();
        assert_eq!((p.cursor.day, p.column()), (date(2026, 12, 29), 0));
        p.left_right(false);
        p.arrange();
        assert_eq!((p.cursor.day, chosen(&p)), (MONDAY, "c"));
        p.left_right(false);
        assert_eq!(chosen(&p), "b");
    }

    /// What was cancelled does not hide what took its place.
    #[test]
    fn the_one_that_takes_place_is_chosen_first() {
        let mut cancelled = appointment("a", MONDAY, 600, 60, "eva");
        cancelled.state = S::CancelledByPatient;
        let p = page(vec![cancelled, appointment("b", MONDAY, 600, 60, "eva")]);
        assert_eq!(chosen(&p), "b");
    }

    #[test]
    fn the_week_is_that_of_one_practitioner() {
        let mut p = page(vec![appointment("c", date(2026, 12, 30), 600, 60, "tom")]);
        p.look_at(View::Week);
        assert_eq!(p.to_load(), Some((MONDAY, date(2027, 1, 3), false)));
        p.arrange();
        assert_eq!((p.shown(), p.columns.len()), (Some("eva"), 5));
        assert!(p.placed.is_empty());
        p.only = Some("tom".into());
        p.arrange();
        assert_eq!(p.placed.len(), 1);
        // Past Friday comes the next Monday, and back again.
        p.go_to(date(2027, 1, 1));
        p.left_right(true);
        assert_eq!(p.cursor.day, date(2027, 1, 4));
        p.left_right(false);
        assert_eq!(p.cursor.day, date(2027, 1, 1));
        // The day view shows everybody again.
        p.only = None;
        p.view = View::Day;
        assert_eq!(p.shown(), None);
        // Without a grid there is no reason to leave anybody out.
        p.view = View::Week;
        p.narrow = true;
        assert_eq!(p.shown(), None);
    }

    #[test]
    fn a_list_goes_row_by_row_and_keeps_the_choice() {
        let mut p = page(vec![
            appointment("a", MONDAY, 600, 60, "eva"),
            appointment("b", date(2026, 12, 29), 540, 60, "tom"),
        ]);
        p.look_at(View::List);
        p.arrange();
        // Two of the days have an appointment, Saturday and Sunday are left out.
        assert_eq!(p.rows.len(), 7);
        assert_eq!((p.row(), chosen(&p)), (1, "a"));
        p.up_down(true);
        assert_eq!((p.cursor.day, chosen(&p)), (date(2026, 12, 29), ""));
        p.up_down(true);
        assert_eq!((p.row(), chosen(&p)), (3, "b"));
        p.look_at(View::Day);
        p.arrange();
        assert_eq!((p.column(), chosen(&p)), (1, "b"));
    }

    #[test]
    fn the_month_goes_by_day_week_and_month() {
        let mut p = page(vec![]);
        p.look_at(View::Month);
        assert_eq!(
            p.to_load(),
            Some((date(2026, 11, 30), date(2027, 1, 3), true))
        );
        p.up_down(true);
        assert_eq!(p.cursor.day, date(2027, 1, 4));
        p.left_right(false);
        assert_eq!(p.cursor.day, date(2027, 1, 3));
        p.go_to(date(2027, 1, 31));
        p.page(true);
        assert_eq!(p.cursor.day, date(2027, 2, 28));
    }

    /// While an appointment is moved, every slot counts, also a taken one.
    #[test]
    fn moving_stops_at_every_slot() {
        let a = appointment("a", MONDAY, 600, 60, "eva");
        let mut p = page(vec![a.clone(), appointment("c", MONDAY, 600, 60, "eva")]);
        p.moving = Some(Moving {
            appointment: a,
            warned: None,
            asked: Vec::new(),
        });
        p.up_down(true);
        assert_eq!(p.target(), (MONDAY, 615, Some("eva".into())));
        p.left_right(true);
        assert_eq!(p.target(), (MONDAY, 615, Some("tom".into())));
    }

    #[test]
    fn a_click_finds_the_slot_and_the_block() {
        let mut p = page(vec![appointment("a", MONDAY, 610, 60, "tom")]);
        p.choose_slot(1, 559);
        assert_eq!((p.cursor.minute, chosen(&p)), (555, ""));
        p.choose_block(0);
        assert_eq!((p.cursor.minute, p.column(), chosen(&p)), (600, 1, "a"));
        // Neither exists: nothing happens.
        p.choose_block(5);
        p.choose_slot(9, 0);
        assert_eq!(chosen(&p), "a");
    }
}
