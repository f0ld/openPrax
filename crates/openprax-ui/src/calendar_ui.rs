//! Calendar page (P5-10, P5-11, P5-13): loading, drawing, keys, and what can be
//! done with an appointment. Where things are is worked out in
//! `calendar_page.rs` and `calendar_view.rs`; the form is in `appointment_ui.rs`.

use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::civil::Date;
use openprax_app::{
    AppError, AppointmentData, AppointmentRef, AppointmentView, ConflictHint, ContactData, Hints,
    NewAttendee, Resource, ResourceKind, Scope, Session, Sight, Who, initials,
};
use openprax_domain::calendar::{AppointmentState, TimeRange};
use openprax_domain::patient::{MasterData, born};
use openprax_domain::typed::{Towards, long_day, parse_clock, parse_day};
use openprax_domain::{PatientId, Permission};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::appointment_ui::{self, Form};
use crate::billing_ui::model;
use crate::calendar_page::{Cursor, Ghost, Moving, Page};
use crate::calendar_setup_ui::{self, Setup};
use crate::calendar_view::{self as view, View, count};
use crate::card_appointments_ui::{self, OfCard};
use crate::follow_up_ui::{self, FollowUpState};
use crate::services_ui::german;
use crate::today_ui::{self, TodayState};
use crate::{
    ActionRow, AppWindow, Calendar, HistoryLine, Phase, Screen, calendar_paper_ui, clean_up_ui,
    patients_ui, with_app,
};

/// Coming back to the calendar after this time starts with today again.
const REMEMBER: Duration = Duration::from_mins(30);
/// How often the line for „now“ is checked.
const TICK: Duration = Duration::from_secs(15);
/// Records offered for a person without one.
const ASSIGN_LIMIT: usize = 6;
const BUSY: &str = "openPrax ist gerade beschäftigt. Bitte gleich noch einmal versuchen.";

/// For what a record is being created on the page of the patients.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    /// The appointment in the form.
    Booking,
    /// The appointments of this person without a record.
    Contact(String),
}

#[derive(Default)]
pub struct CalendarState {
    /// Only while the page is open.
    pub page: Option<Page>,
    pub booking: Option<Form>,
    /// Only while „Kalender einrichten“ is open.
    pub setup: Option<Setup>,
    pub waiting: Option<Waiting>,
    /// Where the user was last, and when.
    last: Option<(Instant, View, Option<String>, Cursor)>,
    /// The appointment that the open question in the panel is about, whatever
    /// the cursor does.
    about: Option<AppointmentView>,
    hits: Vec<PatientId>,
    timer: slint::Timer,
    /// The day the open question about the computer's date is about.
    pub asked: Option<Date>,
    /// Those of the open card.
    pub card: OfCard,
    /// Those on the start page.
    pub today: TodayState,
    /// Those of earlier days with something left to do.
    pub follow_up: FollowUpState,
}

#[cfg(any(test, feature = "demo"))]
thread_local! {
    static CLOCK: std::cell::Cell<Option<Timestamp>> = const { std::cell::Cell::new(None) };
}

/// Another time for the calendar: tests and pictures must not depend on when
/// they are made.
#[cfg(any(test, feature = "demo"))]
pub fn set_clock(at: Option<Timestamp>) {
    CLOCK.set(at);
}

/// The next visit starts with today: the day shown last can belong to another
/// time.
#[cfg(test)]
pub fn forget_last() {
    with_app(|app| app.calendar.last = None);
}

pub fn now() -> Timestamp {
    #[cfg(any(test, feature = "demo"))]
    if let Some(at) = CLOCK.get() {
        return at;
    }
    Timestamp::now()
}

pub fn with_session<R>(f: impl FnOnce(&mut Session, &mut CalendarState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.calendar)),
        _ => None,
    })
}

/// The same for what can fail; the error is a text for the user.
pub fn attempt<R>(
    f: impl FnOnce(&mut Session, &mut CalendarState) -> Result<R, AppError>,
) -> Result<R, String> {
    match with_session(f) {
        Some(result) => result.map_err(|e| e.to_string()),
        None => Err(BUSY.into()),
    }
}

/// Changes where the user is; nothing if the page is not open.
fn with_page(f: impl FnOnce(&mut Page)) {
    with_app(|app| {
        if let Some(page) = &mut app.calendar.page {
            f(page);
        }
    });
}

fn is_open() -> bool {
    with_app(|app| app.calendar.page.is_some())
}

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            c.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $($arg:ident),+) => {{
            let w = ui.as_weak();
            c.$set(move |$($arg),+| $f(&w.unwrap(), $($arg),+));
        }};
    }
    on!(on_load, load);
    on!(on_new_appointment, |ui: &AppWindow| {
        if !is_open() {
            load(ui);
        }
        appointment_ui::open(ui, false);
    });
    on!(on_start_with_me, start_with_me);
    on!(on_setup, |ui: &AppWindow| {
        ui.global::<crate::CalendarSetup>().invoke_load();
    });
    on!(
        on_page_changed,
        |ui: &AppWindow, page: SharedString| page_changed(ui, &page),
        page
    );
    on!(on_layout_changed, |ui: &AppWindow| {
        let narrow = ui.global::<Screen>().get_narrow();
        with_page(|p| {
            p.cursor.pick = p.chosen().map(|a| a.id.clone());
            p.narrow = narrow;
        });
        show(ui);
    });
    on!(on_go, |ui: &AppWindow, to: SharedString| go(ui, &to), to);
    on!(on_choose_who, choose_who, i);
    on!(on_toggle_names, toggle_names);
    on!(
        on_key,
        |ui: &AppWindow, name: SharedString| key(ui, &name),
        name
    );
    on!(on_pick_slot, pick_slot, column, minute);
    on!(
        on_pick_block,
        |ui: &AppWindow, i: i32| choose(ui, |p| p.choose_block(index(i))),
        i
    );
    on!(
        on_pick_row,
        |ui: &AppWindow, i: i32| choose(ui, |p| p.choose_row(index(i))),
        i
    );
    on!(
        on_pick_cell,
        |ui: &AppWindow, i: i32| choose(ui, |p| p.choose_cell(index(i))),
        i
    );
    on!(on_act, |ui: &AppWindow, id: SharedString| act(ui, &id), id);
    on!(on_back, back);
    on!(on_assign_search, assign_search);
    on!(on_assign, assign, i);
    on!(on_assign_new, assign_new);
    appointment_ui::wire(ui);
    calendar_paper_ui::wire(ui);
    card_appointments_ui::wire(ui);
    today_ui::wire(ui);
    follow_up_ui::wire(ui);
    calendar_setup_ui::wire(ui);
    clean_up_ui::wire(ui);
}

/// Never past the end of anything: a click can only be on what is shown.
pub fn index(i: i32) -> usize {
    usize::try_from(i).unwrap_or(usize::MAX)
}

/// After unlock. Runs inside the app borrow.
pub fn on_unlocked(ui: &AppWindow, s: &Session, hide_names: bool) {
    let c = ui.global::<Calendar>();
    let role = s.user().role;
    c.set_allowed(role.allows(Permission::ReadCalendar));
    c.set_can_write(role.allows(Permission::WriteAppointments));
    c.set_can_manage(role.allows(Permission::ManagePractice));
    c.set_first_person(s.user().display_name.clone().into());
    c.set_hide_names(hide_names);
}

/// Forgets everything (lock).
pub fn clear(ui: &AppWindow) {
    with_app(|app| app.calendar = CalendarState::default());
    appointment_ui::clear(ui);
    calendar_setup_ui::clear(ui);
    card_appointments_ui::clear(ui);
    today_ui::clear(ui);
    follow_up_ui::clear(ui);
    clean_up_ui::clear(ui);
    forget_page(ui);
    let c = ui.global::<Calendar>();
    c.set_allowed(false);
    c.set_can_write(false);
    c.set_can_manage(false);
    c.set_first_person("".into());
}

/// Takes everything off the page.
fn forget_page(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    close_question(ui);
    c.set_columns(ModelRc::default());
    c.set_shades(ModelRc::default());
    c.set_blocks(ModelRc::default());
    c.set_rows(ModelRc::default());
    c.set_cells(ModelRc::default());
    c.set_who_names(ModelRc::default());
    c.set_facts(ModelRc::default());
    c.set_actions(ModelRc::default());
    c.set_hatch(slint::Image::default());
    c.set_ghost(false);
    c.set_ghost_text("".into());
    c.set_move_text("".into());
    c.set_move_hints(ModelRc::default());
    for set in [
        Calendar::set_title,
        Calendar::set_note,
        Calendar::set_day_text,
        Calendar::set_day_error,
        Calendar::set_spoken,
        Calendar::set_place,
        Calendar::set_who,
        Calendar::set_state,
        Calendar::set_message,
    ] {
        set(&c, "".into());
    }
    c.set_chosen(false);
    c.set_panel_open(false);
    c.set_show_more(false);
}

// --- Opening and leaving -----------------------------------------------------

/// For whoever is limited to their own calendar and has none (E-18). The
/// calendar page has the same words.
pub const NO_OWN: &str = "Sie haben noch keinen eigenen Kalender und sehen deshalb keine \
                          Termine. Bitten Sie die Praxisinhaberin oder den Praxisinhaber, unter \
                          „Kalender einrichten“ Ihren Kalender mit Ihrem Zugang zu verbinden.";

/// What the practice has set, for texts about appointments anywhere.
pub fn stock(s: &Session, hide_names: bool) -> Result<view::Stock, AppError> {
    Ok(view::Stock {
        settings: s.calendar_settings()?,
        resources: s.calendar_resources()?,
        types: s.appointment_types()?,
        hide_names,
        own: match s.calendar_sight()? {
            Sight::Everybody => None,
            Sight::Own(own) => Some(own),
        },
    })
}

/// „Kalender“ in the navigation, Strg+T. A second time it goes to today.
fn load(ui: &AppWindow) {
    if is_open() && ui.get_page() == "calendar" {
        appointment_ui::close(ui);
        close_question(ui);
        go(ui, "today");
        return focus(ui);
    }
    let narrow = ui.global::<Screen>().get_narrow();
    let hide_names = ui.global::<Calendar>().get_hide_names();
    let opened = attempt(|s, state| {
        let stock = stock(s, hide_names)?;
        let me = s.user().id;
        let mut page = Page::new(stock, (Date::default(), 0));
        page.data.now = page.stock.settings.zone.wall_clock(now());
        page.today();
        let mine = |r: &&Resource| r.data.user == Some(me);
        page.me = page.stock.resources.iter().find(mine).map(|r| r.id.clone());
        page.narrow = narrow;
        if let Some((at, view, only, cursor)) = state.last.take()
            && at.elapsed() < REMEMBER
        {
            page.view = view;
            page.only = only.filter(|id| page.stock.resource(id).is_some());
            page.cursor = cursor;
        }
        state.page = Some(page);
        Ok(())
    });
    let c = ui.global::<Calendar>();
    if let Err(e) = opened {
        ui.set_page("calendar".into());
        return say(ui, &e, true);
    }
    c.set_message("".into());
    c.set_hatch(hatch());
    show(ui);
    start_timer(ui);
    ui.set_page("calendar".into());
    focus(ui);
    calendar_paper_ui::catch_up(ui);
}

/// The day on the clock of the practice.
pub fn practice_day(at: Timestamp) -> Option<Date> {
    attempt(|s, _| Ok(s.calendar_settings()?.zone.today(at))).ok()
}

/// Opens the calendar where this appointment is.
pub fn show_appointment(ui: &AppWindow, a: &AppointmentView) {
    load(ui);
    with_page(|p| {
        if p.view == View::Month {
            p.view = View::Day;
        }
        if p.only.as_ref().is_some_and(|r| !view::belongs(a, r)) {
            p.only = None;
        }
        p.point_at(a);
        // The week as a grid is that of one of them.
        if p.needs_one() && !p.shown().is_some_and(|r| view::belongs(a, r)) {
            p.only = Some(a.data.person.clone());
        }
    });
    show(ui);
    if ui.global::<Screen>().get_narrow() {
        ui.global::<Calendar>().set_panel_open(true);
    }
}

/// Opens the form for a new appointment of this patient.
pub fn book_for(ui: &AppWindow, id: PatientId, data: &MasterData) {
    load(ui);
    appointment_ui::open(ui, false);
    appointment_ui::choose_patient(ui, id, data);
}

/// The grid or list gets the focus back.
pub fn focus(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    c.set_focus_request(c.get_focus_request() + 1);
}

/// Another page is shown now. What the calendar showed must not wait there for
/// the next one who looks.
fn page_changed(ui: &AppWindow, page: &str) {
    if page != "calendar-setup" && with_app(|app| app.calendar.setup.take().is_some()) {
        calendar_setup_ui::clear(ui);
    }
    if page != "follow-up" {
        follow_up_ui::clear(ui);
    }
    if page == "start" {
        today_ui::open(ui);
    } else {
        today_ui::clear(ui);
    }
    if page == "calendar" {
        return;
    }
    let keep = page == "patient-form" && with_app(|app| app.calendar.waiting.is_some());
    with_app(|app| {
        let state = &mut app.calendar;
        if let Some(p) = state.page.take() {
            state.last = Some((Instant::now(), p.view, p.only, p.cursor));
        }
        state.timer.stop();
        if !keep {
            state.waiting = None;
        }
    });
    if !keep {
        appointment_ui::clear(ui);
    }
    forget_page(ui);
}

/// The first practitioner is whoever sets up the calendar.
fn start_with_me(ui: &AppWindow) {
    let created = attempt(|s, state| {
        let me = s.user().clone();
        let data = openprax_app::ResourceData {
            kind: ResourceKind::Person,
            user: Some(me.id),
            name: me.display_name,
            colour: 0,
            active: true,
        };
        s.save_calendar_resource(None, &data)?;
        state.page = None;
        Ok(())
    });
    match created {
        Ok(()) => load(ui),
        Err(e) => say(ui, &e, true),
    }
}

/// Diagonal lines, for time without work. Drawn once instead of as many
/// elements.
fn hatch() -> slint::Image {
    const SIZE: u32 = 8;
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(SIZE, SIZE);
    for (i, p) in (0u32..).zip(pixels.make_mut_slice()) {
        let (x, y) = (i % SIZE, i / SIZE);
        let line = (x + y) % SIZE == 0;
        *p = slint::Rgba8Pixel::new(0, 0, 0, if line { 255 } else { 0 });
    }
    slint::Image::from_rgba8(pixels)
}

fn start_timer(ui: &AppWindow) {
    let w = ui.as_weak();
    with_app(|app| {
        let timer = &app.calendar.timer;
        timer.start(slint::TimerMode::Repeated, TICK, move || {
            if let Some(ui) = w.upgrade() {
                tick(&ui);
            }
        });
    });
}

/// Moves the line for „now“; on a new day everything is read again.
fn tick(ui: &AppWindow) {
    let mut new_day = false;
    with_page(|p| {
        let now = p.stock.settings.zone.wall_clock(now());
        new_day = now.0 != p.data.now.0;
        p.data.now = now;
    });
    if new_day {
        reload(ui);
    }
    with_app(|app| {
        if let Some(p) = &app.calendar.page {
            show_now(ui, p);
        }
    });
}

// --- Drawing -----------------------------------------------------------------

/// Reads everything again and draws it.
pub fn reload(ui: &AppWindow) {
    with_page(|p| p.loaded = None);
    show(ui);
    calendar_paper_ui::keep_up_to_date(ui);
}

/// The same after something else changed appointments.
pub fn refresh_if_open(ui: &AppWindow) {
    if is_open() {
        reload(ui);
    }
}

/// Reads what is missing and draws the page.
pub fn show(ui: &AppWindow) {
    let read = attempt(|s, state| {
        let Some(page) = &mut state.page else {
            return Ok(());
        };
        if let Some(wanted) = page.to_load() {
            let (from, to, month) = wanted;
            if month {
                page.month = s.calendar_overview(from, to)?;
                page.data.appointments.clear();
            } else {
                page.data = s.calendar(from, to, now())?;
                page.month.clear();
            }
            page.loaded = Some(wanted);
        }
        page.arrange();
        Ok(())
    });
    if let Err(e) = read {
        return say(ui, &e, true);
    }
    with_app(|app| {
        if let Some(page) = &app.calendar.page {
            draw_head(ui, page);
            draw_days(ui, page);
            show_now(ui, page);
        }
    });
    draw_panel(ui);
}

/// Puts rows into a model. Rows that stay keep their elements: a click that
/// chooses an appointment must not take it away before the second one comes.
pub(crate) fn put<T: Clone + PartialEq + 'static>(
    old: &ModelRc<T>,
    rows: Vec<T>,
) -> Option<ModelRc<T>> {
    let Some(known) = old.as_any().downcast_ref::<VecModel<T>>() else {
        return Some(model(rows));
    };
    if known.row_count() == rows.len() {
        for (i, row) in rows.into_iter().enumerate() {
            if known.row_data(i).as_ref() != Some(&row) {
                known.set_row_data(i, row);
            }
        }
    } else {
        known.set_vec(rows);
    }
    None
}

macro_rules! put {
    ($c:expr, $get:ident, $set:ident, $rows:expr) => {
        if let Some(new) = put(&$c.$get(), $rows) {
            $c.$set(new);
        }
    };
}

fn draw_head(ui: &AppWindow, p: &Page) {
    let c = ui.global::<Calendar>();
    c.set_view(p.view.name().into());
    c.set_title(view::title(p.view, p.cursor.day).into());
    let note = if p.view == View::Day {
        view::day_note(p.cursor.day, None, &p.data)
    } else {
        String::new()
    };
    c.set_note(note.into());
    c.set_day_text(german(p.cursor.day).into());
    c.set_day_error("".into());
    let persons = p.stock.active(ResourceKind::Person).count();
    let without_own = p.stock.without_own();
    c.set_no_own(without_own);
    c.set_empty(without_own || (persons == 0 && p.stock.resources.is_empty()));
    let who = choices(p);
    let shown = p.shown().map(str::to_owned);
    let at = who.iter().position(|(id, _)| *id == shown);
    let names: Vec<SharedString> = who.into_iter().map(|(_, name)| name.into()).collect();
    put!(c, get_who_names, set_who_names, names);
    c.set_who_index(at.map_or(0, count));
}

/// Whose calendar can be chosen.
fn choices(p: &Page) -> Vec<(Option<String>, String)> {
    let one = |r: &Resource| (Some(r.id.clone()), r.data.name.clone());
    let persons: Vec<_> = p.stock.active(ResourceKind::Person).map(one).collect();
    // A limited user would see their own appointments only in a room's column,
    // and take it for free.
    let limited = p.stock.limited();
    let rooms = p
        .stock
        .active(ResourceKind::Room)
        .filter(|_| !limited)
        .map(one);
    let all = if limited {
        (persons.len() > 1).then_some("Meine Termine")
    } else {
        Some("Alle Behandler")
    };
    let all = all
        .filter(|_| !p.needs_one())
        .map(|name| (None, name.to_owned()));
    all.into_iter().chain(persons).chain(rooms).collect()
}

fn draw_days(ui: &AppWindow, p: &Page) {
    let c = ui.global::<Calendar>();
    let chosen = p.chosen().map(|a| a.id.as_str());
    let columns = view::grid_columns(p.view, &p.columns, &p.stock, &p.data);
    put!(c, get_columns, set_columns, columns);
    if p.as_grid() {
        let ghost = p.ghost.as_ref().filter(|g| p.ghost_column(g).is_some());
        let hours = view::hours_shown(&p.columns, p.slot(), ghost.map(|g| g.time), &p.data);
        c.set_from(hours.0.into());
        c.set_to(hours.1.into());
        c.set_per_minute(view::minute_height(p.stock.settings.grid_minutes));
        let shades = view::shades(&p.columns, hours, &p.data);
        put!(c, get_shades, set_shades, shades);
    }
    let block = |b| view::grid_block(b, &p.columns[b.block.column], chosen, &p.stock, &p.data);
    let blocks = p.placed.iter().map(block).collect();
    put!(c, get_blocks, set_blocks, blocks);
    c.set_cursor_column(count(p.column()));
    c.set_cursor_start(p.slot().start().into());
    c.set_cursor_minutes(p.slot().minutes().into());
    let (start, end) = (p.slot().start(), p.slot().end());
    let of_chosen = p.chosen().map_or(start, |a| a.data.time.start());
    c.set_cursor_from(start.min(of_chosen).into());
    let of_chosen = p.chosen().map_or(end, |a| a.data.time.end());
    let of_ghost = p.ghost.as_ref().map_or(end, |g| g.time.end());
    c.set_cursor_until(end.max(of_chosen).max(of_ghost).into());
    draw_ghost(&c, p);

    let row = p.row();
    let list = p.rows.iter().enumerate().map(|(i, r)| {
        let empty = matches!(r, view::Row::Day(_))
            && !matches!(p.rows.get(i + 1), Some(view::Row::Appointment(_)));
        view::list_row(r, i == row, p.shown(), empty, &p.stock, &p.data)
    });
    put!(c, get_rows, set_rows, list.collect());
    c.set_row(count(row));
    let cells = view::month_cells(&p.month, p.cursor.day, p.data.now.0);
    put!(c, get_cells, set_cells, cells);
}

fn draw_ghost(c: &Calendar, p: &Page) {
    let place = p.ghost.as_ref().and_then(|g| Some((g, p.ghost_column(g)?)));
    c.set_ghost(place.is_some());
    if let Some((ghost, column)) = place {
        c.set_ghost_column(count(column));
        c.set_ghost_start(ghost.time.start().into());
        c.set_ghost_minutes(ghost.time.minutes().into());
        c.set_ghost_text(ghost.text.clone().into());
    }
}

fn show_now(ui: &AppWindow, p: &Page) {
    let c = ui.global::<Calendar>();
    let (today, minute) = p.data.now;
    let column = p.columns.iter().position(|c| c.day == today);
    let shown = p.as_grid() && column.is_some();
    c.set_now_minute(if shown { minute.into() } else { -1 });
    c.set_now_column(match (p.view, column) {
        (View::Week, Some(column)) => count(column),
        _ => -1,
    });
}

// --- The panel ---------------------------------------------------------------

fn action(id: &str, text: &str) -> ActionRow {
    ActionRow {
        id: id.into(),
        text: text.into(),
        primary: false,
    }
}

/// What the user may do with an appointment.
#[derive(Clone, Copy)]
struct Rights {
    write: bool,
    /// Open the record behind „Gesperrte Akte“.
    open_blocked: bool,
    write_record: bool,
}

/// What can be done with an appointment. A step that the rules do not allow is
/// not offered.
fn actions(a: &AppointmentView, now: (Date, u16), can: Rights) -> Vec<ActionRow> {
    use AppointmentState as S;
    let mut out = Vec::new();
    // What Enter does comes first.
    let change = if a.state.is_open() {
        "Ändern"
    } else {
        "Notiz ändern"
    };
    match a.who {
        Who::Patient(_) => out.push(action("open", "Karteikarte öffnen (Enter)")),
        Who::Hidden if can.open_blocked => out.push(action("blocked", "Akte öffnen … (Enter)")),
        Who::Hidden => {}
        _ if can.write => out.push(action("edit", &format!("{change} … (Enter)"))),
        _ => {}
    }
    if let Some(first) = out.first_mut() {
        first.primary = true;
    }
    if can.write {
        let when = (a.data.day, a.data.time.start());
        let someone = a.who != Who::Nobody;
        let hidden = a.who == Who::Hidden;
        let mut step = |next: S, id, text| {
            if a.state.check_step(next, someone, when, now).is_ok() {
                out.push(action(id, text));
            }
        };
        if !hidden {
            step(S::Arrived, "arrived", "Angekommen (A)");
            step(S::Done, "done", "Erledigt (E)");
            step(S::Missed, "missed", "Nicht erschienen");
        }
        if a.state != S::CancelledByPatient {
            step(S::CancelledByPatient, "cancel", "Absagen (Entf)");
        }
        if !hidden && a.state != S::Planned {
            step(S::Planned, "planned", "Wieder auf „Geplant“ setzen");
        }
        if !hidden && a.state.is_open() {
            out.push(action("move", "Verschieben (V)"));
        }
        if matches!(a.who, Who::Patient(_)) {
            out.push(action("edit", &format!("{change} …")));
        }
        if matches!(a.who, Who::Patient(_)) && a.state.is_open() {
            out.push(action("slip", "Terminzettel drucken"));
        }
        if matches!(a.who, Who::Contact(_)) {
            out.push(action("assign", "Zu einer Akte zuordnen …"));
            out.push(action("contact", "Name und Telefon ändern …"));
        }
        if view::is_over(a.state) {
            out.push(action("new", "Neuer Termin zu dieser Zeit"));
        }
        if can.write_record && matches!(a.who, Who::Patient(_)) && view::is_over(a.state) {
            out.push(action("note", "In Karteikarte vermerken …"));
        }
        let remove = if someone {
            "Fehleingabe entfernen …"
        } else {
            "Entfernen … (Entf)"
        };
        out.push(action("withdraw", remove));
    }
    if a.who != Who::Hidden {
        out.push(action("history", "Verlauf"));
    }
    out
}

fn draw_panel(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    let write = c.get_can_write();
    let drawn = with_session(|s, state| {
        let p = state.page.as_ref()?;
        let role = s.user().role;
        let rights = Rights {
            write,
            open_blocked: role.allows(Permission::ReadBlocked),
            write_record: role.allows(Permission::WriteClinical),
        };
        let c = ui.global::<Calendar>();
        // The panel is about the appointment of the open question.
        let a = state.about.as_ref().or_else(|| p.chosen());
        c.set_chosen(a.is_some());
        let mut rows = Vec::new();
        let place = if let Some(a) = a {
            c.set_who(p.stock.who(a).into());
            let facts = view::facts(a, &p.stock);
            put!(
                c,
                get_facts,
                set_facts,
                facts.into_iter().map(Into::into).collect()
            );
            let (text, alert) = view::state_line(a, &p.stock);
            c.set_state(text.into());
            c.set_state_alert(alert);
            rows = actions(a, p.data.now, rights);
            view::spoken(a, &p.stock)
        } else {
            // Not shown, but nobody's name stays behind.
            c.set_who("".into());
            c.set_facts(ModelRc::default());
            c.set_state("".into());
            if write {
                rows.push(action("new", "Neuer Termin (Enter)"));
                rows[0].primary = true;
            }
            free_place(p)
        };
        c.set_actions(model(rows));
        c.set_place(place.clone().into());
        c.set_spoken(place.into());
        Some(())
    });
    if drawn.flatten().is_none() {
        c.set_chosen(false);
        c.set_actions(ModelRc::default());
    }
}

/// The free time under the cursor in words.
fn free_place(p: &Page) -> String {
    let day = long_day(p.cursor.day);
    match p.columns.get(p.column()) {
        Some(column) => view::free_place(column, p.slot().start(), &p.stock, &p.data),
        None if p.view == View::Month => {
            let of_day = p.month.iter().find(|d| d.day == p.cursor.day).cloned();
            let cells = view::month_cells(of_day.as_slice(), p.cursor.day, p.data.now.0);
            cells.first().map_or(day, |c| c.label.to_string())
        }
        None => day,
    }
}

/// A message above the panel, and what the screen reader says.
pub fn say(ui: &AppWindow, text: &str, is_error: bool) {
    let c = ui.global::<Calendar>();
    c.set_message(text.into());
    c.set_message_is_error(is_error);
    if !text.is_empty() {
        c.set_spoken(text.into());
    }
}

// --- Going somewhere else ----------------------------------------------------

/// The cursor goes somewhere: a question about another appointment is closed.
fn choose(ui: &AppWindow, f: impl FnOnce(&mut Page)) {
    if ui.global::<Calendar>().get_action() != "move" {
        close_question(ui);
    }
    say(ui, "", false);
    with_page(|p| {
        f(p);
        follow(p);
    });
    show(ui);
    show_moving(ui);
}

/// What is being moved goes with the cursor.
fn follow(p: &mut Page) {
    let Some(moving) = &p.moving else { return };
    let time = moved_time(p, &moving.appointment);
    let (day, _, person) = p.target();
    p.ghost = time.map(|time| Ghost {
        day,
        time,
        person: person.or_else(|| Some(moving.appointment.data.person.clone())),
        room: moving.appointment.data.room.clone(),
        text: p.stock.who(&moving.appointment),
    });
}

fn go(ui: &AppWindow, to: &str) {
    if to == "typed" {
        return go_typed(ui);
    }
    if let Some(view) = View::from_name(to) {
        if !matches!(view, View::Day | View::Week) {
            stop_moving(ui);
        }
        return choose(ui, |p| p.look_at(view));
    }
    choose(ui, |p| match to {
        "today" => {
            p.data.now = p.stock.settings.zone.wall_clock(now());
            p.today();
        }
        "back" => p.turn(false),
        _ => p.turn(true),
    });
}

fn go_typed(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    let text = c.get_day_text();
    let today = with_app(|app| app.calendar.page.as_ref().map(|p| p.data.now.0));
    let Some(today) = today else { return };
    match parse_day(&text, today, Towards::Future) {
        Ok(day) => {
            choose(ui, |p| p.go_to(day));
            focus(ui);
        }
        Err(e) => c.set_day_error(e.into()),
    }
}

fn choose_who(ui: &AppWindow, i: i32) {
    let id = with_app(|app| {
        let page = app.calendar.page.as_ref()?;
        choices(page).into_iter().nth(index(i)).map(|(id, _)| id)
    });
    let Some(id) = id else { return };
    choose(ui, |p| {
        p.only.clone_from(&id);
        p.cursor.pick = None;
        if id.is_some() {
            p.cursor.resource = id;
        }
    });
}

fn toggle_names(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    let hide = !c.get_hide_names();
    c.set_hide_names(hide);
    with_app(|app| {
        app.config.hide_names = hide;
        let _ = app.config.save(&app.config_path);
        if let Some(p) = &mut app.calendar.page {
            p.stock.hide_names = hide;
            follow(p);
        }
    });
    say(ui, "", false);
    if c.get_action() == "history" {
        close_question(ui);
    }
    show(ui);
    show_moving(ui);
    appointment_ui::refresh(ui);
    today_ui::names_toggled(ui);
    follow_up_ui::names_toggled(ui);
}

fn pick_slot(ui: &AppWindow, column: i32, minute: i32) {
    let minute = u16::try_from(minute).unwrap_or(0);
    choose(ui, |p| p.choose_slot(index(column), minute));
    appointment_ui::slot_picked(ui);
}

/// The keys of the grid, the list and the month.
fn key(ui: &AppWindow, name: &str) {
    let c = ui.global::<Calendar>();
    let moving = c.get_action() == "move";
    let form_open = ui.global::<crate::Booking>().get_open();
    match name {
        "escape" if form_open => appointment_ui::cancel(ui),
        // Enter takes the time under the cursor into the open form.
        "enter" | "new" if form_open => appointment_ui::slot_picked(ui),
        "up" => choose(ui, |p| p.up_down(false)),
        "down" => choose(ui, |p| p.up_down(true)),
        "left" => choose(ui, |p| p.left_right(false)),
        "right" => choose(ui, |p| p.left_right(true)),
        "page-up" => choose(ui, |p| p.page(false)),
        "page-down" => choose(ui, |p| p.page(true)),
        "today" | "day" | "week" | "month" | "list" => go(ui, name),
        "names" => toggle_names(ui),
        "escape" => back(ui),
        "enter" if moving => act(ui, "move-save"),
        "enter" => enter(ui),
        // Nothing else happens to an appointment while one is being moved or
        // entered.
        _ if moving || form_open => {}
        "new" => {
            if c.get_can_write() {
                appointment_ui::open(ui, true);
            }
        }
        // „A“, „E“, „V“ and „Entf“ do what the buttons do.
        _ => {
            if offered(ui, name) {
                act(ui, name);
            } else if name == "cancel" && offered(ui, "withdraw") {
                act(ui, "withdraw");
            } else if c.get_chosen() {
                say(ui, "Das passt nicht zum Stand dieses Termins.", true);
            }
        }
    }
}

/// Opens what is under the cursor, or books there.
fn enter(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    let month = with_app(|app| {
        let page = app.calendar.page.as_ref();
        page.is_some_and(|p| p.view == View::Month)
    });
    if month {
        return go(ui, "day");
    }
    if !c.get_chosen() {
        if c.get_can_write() {
            appointment_ui::open(ui, true);
        }
        return;
    }
    if ui.global::<Screen>().get_narrow() {
        return c.set_panel_open(true);
    }
    match chosen().map(|a| a.who) {
        Some(Who::Patient(_)) => act(ui, "open"),
        Some(Who::Hidden) if offered(ui, "blocked") => act(ui, "blocked"),
        Some(Who::Hidden) => say(ui, "Diese Akte ist gesperrt.", false),
        Some(_) if offered(ui, "edit") => act(ui, "edit"),
        _ => {}
    }
}

fn offered(ui: &AppWindow, id: &str) -> bool {
    ui.global::<Calendar>()
        .get_actions()
        .iter()
        .any(|a| a.id == id)
}

/// The appointment of the open question, or else the one under the cursor.
fn chosen() -> Option<AppointmentView> {
    with_app(|app| {
        let state = &app.calendar;
        let page = state.page.as_ref()?;
        state.about.clone().or_else(|| page.chosen().cloned())
    })
}

// --- What can be done with an appointment --------------------------------------

fn act(ui: &AppWindow, id: &str) {
    if id == "new" {
        close_question(ui);
        return appointment_ui::open(ui, true);
    }
    // What is being moved is not under the cursor any more: the place it goes to
    // is.
    if id == "move-save" {
        say(ui, "", false);
        return finish_moving(ui);
    }
    let Some(a) = chosen() else { return };
    say(ui, "", false);
    match id {
        "open" => {
            let _ = open_card(ui, &a);
        }
        "note" => note_in_record(ui, &a),
        "arrived" => set_state(ui, &a, AppointmentState::Arrived, None),
        "done" => set_state(ui, &a, AppointmentState::Done, None),
        "missed" => set_state(ui, &a, AppointmentState::Missed, None),
        "planned" => set_state(ui, &a, AppointmentState::Planned, None),
        "withdraw-save" => set_state(ui, &a, AppointmentState::Withdrawn, None),
        "cancel-save" => cancel(ui, &a),
        "move" => start_moving(ui, a),
        "edit" => {
            close_question(ui);
            appointment_ui::edit(ui, &a);
        }
        "contact-save" => save_contact(ui, &a),
        "blocked-open" => open_blocked(ui, &a),
        "history" => show_history(ui, a),
        "slip" => calendar_paper_ui::print_slip(ui, &a),
        "cancel" | "withdraw" | "assign" | "contact" | "blocked" => ask(ui, a, id),
        _ => {}
    }
}

/// Opens the card. What is written there about an appointment of an earlier day
/// gets that day as its date. Returns whether there is a card.
pub fn open_card(ui: &AppWindow, a: &AppointmentView) -> bool {
    let Who::Patient(p) = &a.who else {
        return false;
    };
    let Ok(zone) = attempt(|s, _| Ok(s.calendar_settings()?.zone)) else {
        return false;
    };
    let today = zone.today(now());
    let about = (a.data.day < today).then(|| {
        let at = zone.instant(a.data.day, a.data.time.start());
        (at, format!("Termin am {}", long_day(a.data.day)))
    });
    patients_ui::open_for_appointment(ui, p.id, a, about, today)
}

/// A draft for the record of the patient, who did not come or cancelled.
pub fn note_in_record(ui: &AppWindow, a: &AppointmentView) {
    let note = attempt(|s, _| Ok(view::record_note(a, &stock(s, false)?)));
    match note {
        Ok(Some(note)) => {
            if open_card(ui, a) {
                patients_ui::add_to_draft(ui, &note);
            }
        }
        Ok(None) => {}
        Err(e) => say(ui, &e, true),
    }
}

/// Opens one of the small forms in the panel.
fn ask(ui: &AppWindow, a: AppointmentView, question: &str) {
    let c = ui.global::<Calendar>();
    // The choice for a series belongs to the form „Absagen“ and to nothing else.
    if question != "cancel" {
        c.set_series_all(false);
        c.set_series_count(0);
    }
    match (question, &a.who) {
        ("cancel", _) => {
            offer_scope(ui, &a);
            let (day, minute) = with_app(|app| {
                let page = app.calendar.page.as_ref();
                page.map_or((a.data.day, 0), |p| p.stock.settings.zone.wall_clock(now()))
            });
            c.set_cancel_by_patient(true);
            c.set_cancel_known(true);
            c.set_cancel_day(german(day).into());
            c.set_cancel_time(openprax_domain::calendar::clock(minute).into());
        }
        ("contact", Who::Contact(contact)) => {
            c.set_contact_name(contact.data.name.clone().into());
            c.set_contact_phone(contact.data.phone.clone().into());
        }
        ("assign", Who::Contact(contact)) => {
            c.set_assign_query(contact.data.name.clone().into());
        }
        ("blocked", _) => c.set_reason("".into()),
        _ => {}
    }
    with_app(|app| app.calendar.about = Some(a));
    if question == "assign" {
        assign_search(ui);
    }
    c.set_action(question.into());
}

/// Closes the form in the panel and forgets what was typed there.
pub fn close_question(ui: &AppWindow) {
    calendar_paper_ui::clear(ui);
    with_app(|app| {
        app.calendar.about = None;
        app.calendar.hits.clear();
        if let Some(p) = &mut app.calendar.page
            && p.moving.take().is_some()
        {
            p.ghost = None;
        }
    });
    let c = ui.global::<Calendar>();
    c.set_action("".into());
    c.set_series_all(false);
    c.set_series_count(0);
    c.set_history(ModelRc::default());
    c.set_assign_hits(ModelRc::default());
    for set in [
        Calendar::set_cancel_day,
        Calendar::set_cancel_time,
        Calendar::set_contact_name,
        Calendar::set_contact_phone,
        Calendar::set_assign_query,
        Calendar::set_reason,
    ] {
        set(&c, "".into());
    }
}

/// Esc and „Zurück“: the form first, then the panel.
pub fn back(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    say(ui, "", false);
    if c.get_action().is_empty() {
        c.set_panel_open(false);
        focus(ui);
    } else {
        // These two are not about the appointment in the panel.
        let was_moving = matches!(c.get_action().as_str(), "move" | "paper");
        if was_moving {
            c.set_panel_open(false);
        }
        stop_moving(ui);
        close_question(ui);
        if !was_moving && ui.global::<Screen>().get_narrow() {
            return draw_panel(ui);
        }
        focus(ui);
    }
    show(ui);
}

/// After a change: the question is answered, the result is shown.
fn done(ui: &AppWindow, message: &str) {
    close_question(ui);
    reload(ui);
    say(ui, message, false);
    focus(ui);
}

/// A change was refused. The form stays; if somebody else was faster, it is
/// about the new state from now on.
fn refused(ui: &AppWindow, a: &AppointmentView, error: &str) {
    let newest = attempt(|s, _| s.appointment_history(&a.id));
    let newest = newest.ok().and_then(|mut all| all.pop());
    let changed = newest.filter(|n| n.version != a.version);
    let text = match &changed {
        Some(n) => format!("{error} Geändert von {}.", n.author),
        None => error.to_owned(),
    };
    with_app(|app| {
        if let (Some(about), Some(n)) = (&mut app.calendar.about, changed) {
            *about = n;
        }
    });
    reload(ui);
    say(ui, &text, true);
}

/// The appointments a change reaches: this one, or with „dieser und alle
/// folgenden“ also the later ones of its series that are still planned.
fn reach(a: &AppointmentView, all: bool) -> Result<Vec<AppointmentRef>, String> {
    if !all {
        return Ok(vec![a.reference()]);
    }
    attempt(|s, _| {
        let all = s.series_reach(&a.reference(), Scope::ThisAndFollowing)?;
        Ok(all.iter().map(AppointmentView::reference).collect())
    })
}

/// Whether the choice „dieser und alle folgenden“ of the open form „Absagen“
/// is for `a`: only the form for this very appointment has a say.
fn cancel_for_all(ui: &AppWindow, a: &AppointmentView) -> bool {
    let c = ui.global::<Calendar>();
    let asked_about = with_app(|app| app.calendar.about.as_ref().map(|x| x.id.clone()));
    c.get_action() == "cancel"
        && asked_about.as_deref() == Some(a.id.as_str())
        && c.get_series_all()
        && c.get_series_count() > 1
}

/// Tells the panel how many appointments „dieser und alle folgenden“ would
/// reach. Nothing to choose if there is only this one.
fn offer_scope(ui: &AppWindow, a: &AppointmentView) {
    let c = ui.global::<Calendar>();
    c.set_series_all(false);
    let count = match a.series {
        Some(_) => {
            let all = attempt(|s, _| s.series_reach(&a.reference(), Scope::ThisAndFollowing));
            all.map_or(0, |all| all.len())
        }
        None => 0,
    };
    c.set_series_count(count.try_into().unwrap_or(0));
}

/// A change of state for this appointment alone.
fn set_state(
    ui: &AppWindow,
    a: &AppointmentView,
    next: AppointmentState,
    cancelled_at: Option<Timestamp>,
) {
    set_state_of(ui, a, next, cancelled_at, false);
}

fn set_state_of(
    ui: &AppWindow,
    a: &AppointmentView,
    next: AppointmentState,
    cancelled_at: Option<Timestamp>,
    all: bool,
) {
    let refs = match reach(a, all) {
        Ok(refs) => refs,
        Err(e) => return say(ui, &e, true),
    };
    let changed = attempt(|s, _| s.set_appointment_state(&refs, next, cancelled_at, now()));
    if let Err(e) = changed {
        return refused(ui, a, &e);
    }
    let who = with_app(|app| {
        let page = app.calendar.page.as_ref();
        page.map(|p| p.stock.who(a)).unwrap_or_default()
    });
    let what = match next {
        AppointmentState::Planned => "wieder geplant",
        AppointmentState::Arrived => "angekommen",
        AppointmentState::Done => "erledigt",
        AppointmentState::Missed => "nicht erschienen",
        AppointmentState::CancelledByPatient | AppointmentState::CancelledByPractice => "abgesagt",
        AppointmentState::Withdrawn => "entfernt",
    };
    let more = match refs.len() {
        0 | 1 => String::new(),
        n => format!(" Dazu {} spätere Termine der Serie.", n - 1),
    };
    done(ui, &format!("{who}: {what}.{more}"));
    if next == AppointmentState::Done {
        let newest = attempt(|s, _| Ok(s.appointment_history(&a.id)?.pop()));
        let further = newest.and_then(|a| a.map_or(Ok(false), |a| follow_up_ui::go_on(ui, &a)));
        if let Err(e) = further {
            say(ui, &e, true);
        }
    }
}

fn cancel(ui: &AppWindow, a: &AppointmentView) {
    let c = ui.global::<Calendar>();
    if !c.get_cancel_by_patient() {
        let all = cancel_for_all(ui, a);
        return set_state_of(ui, a, AppointmentState::CancelledByPractice, None, all);
    }
    let at = if c.get_cancel_known() {
        match message_time(&c.get_cancel_day(), &c.get_cancel_time()) {
            Ok(at) => at,
            Err(e) => return say(ui, &e, true),
        }
    } else {
        None
    };
    let all = cancel_for_all(ui, a);
    set_state_of(ui, a, AppointmentState::CancelledByPatient, at, all);
}

/// When a message came, from two fields.
fn message_time(day: &str, time: &str) -> Result<Option<Timestamp>, String> {
    let zone = with_app(|app| {
        let page = app.calendar.page.as_ref();
        page.map(|p| p.stock.settings.zone.clone())
    });
    let Some(zone) = zone else { return Ok(None) };
    let day = parse_day(day, zone.today(now()), Towards::Past)?;
    Ok(Some(zone.instant(day, parse_clock(time)?)))
}

fn save_contact(ui: &AppWindow, a: &AppointmentView) {
    let Who::Contact(contact) = &a.who else {
        return;
    };
    let c = ui.global::<Calendar>();
    let data = ContactData {
        name: c.get_contact_name().trim().to_owned(),
        phone: c.get_contact_phone().trim().to_owned(),
    };
    match attempt(|s, _| s.save_contact(&contact.id, &data)) {
        Ok(()) => done(ui, "Name und Telefon sind gespeichert."),
        Err(e) => say(ui, &e, true),
    }
}

/// „Gesperrte Akte“: with a reason, which is logged.
fn open_blocked(ui: &AppWindow, a: &AppointmentView) {
    let reason = ui.global::<Calendar>().get_reason().trim().to_owned();
    if reason.is_empty() {
        return say(ui, "Bitte einen Grund angeben.", true);
    }
    if let Some(e) = patients_ui::open_blocked_appointment(ui, &a.id, &reason) {
        say(ui, &e, true);
    }
}

fn show_history(ui: &AppWindow, a: AppointmentView) {
    let lines = attempt(|s, state| {
        let versions = s.appointment_history(&a.id)?;
        let stock = state.page.as_ref().map(|p| &p.stock);
        Ok(stock.map_or_else(Vec::new, |stock| view::history(&versions, stock)))
    });
    match lines {
        Ok(lines) => {
            let line = |(title, text): (String, String)| HistoryLine {
                title: title.into(),
                text: text.into(),
            };
            let c = ui.global::<Calendar>();
            c.set_history(model(lines.into_iter().map(line).collect()));
            ask(ui, a, "history");
        }
        Err(e) => say(ui, &e, true),
    }
}

// --- Moving ------------------------------------------------------------------

/// Where the appointment would be: under the cursor, but at its own minute if
/// that is not in the grid.
fn moved_time(p: &Page, a: &AppointmentView) -> Option<TimeRange> {
    let (day, start, _) = p.target();
    let old = a.data.time;
    let unmoved =
        day == a.data.day && p.slot().start() <= old.start() && old.start() < p.slot().end();
    TimeRange::lasting(if unmoved { old.start() } else { start }, old.minutes())
}

fn start_moving(ui: &AppWindow, a: AppointmentView) {
    let c = ui.global::<Calendar>();
    let grid = with_app(|app| {
        let page = app.calendar.page.as_ref();
        page.is_some_and(Page::as_grid)
    });
    close_question(ui);
    if !grid {
        // Without a grid there is no place to choose with the arrows.
        return appointment_ui::edit(ui, &a);
    }
    offer_scope(ui, &a);
    with_page(|p| {
        p.point_at(&a);
        p.moving = Some(Moving {
            appointment: a,
            warned: None,
            asked: Vec::new(),
        });
        follow(p);
    });
    c.set_action("move".into());
    show(ui);
    show_moving(ui);
    focus(ui);
}

fn stop_moving(ui: &AppWindow) {
    let was = with_app(|app| {
        let page = app.calendar.page.as_mut()?;
        page.ghost = page.ghost.take().filter(|_| page.moving.is_none());
        let moving = page.moving.take()?;
        page.point_at(&moving.appointment);
        Some(())
    });
    if was.is_some() {
        ui.global::<Calendar>().set_action("".into());
    }
}

fn show_moving(ui: &AppWindow) {
    let text = with_app(|app| {
        let page = app.calendar.page.as_mut()?;
        let target = page.target();
        let ghost = page.ghost.clone();
        let who = page.stock.who(&page.moving.as_ref()?.appointment);
        let moving = page.moving.as_mut()?;
        // The hints were about another place.
        let same = moving.warned.as_ref() == Some(&target);
        if !same {
            moving.warned = None;
        }
        let place = ghost.map_or_else(
            || "Hier endet der Termin erst nach Mitternacht.".to_owned(),
            |g| {
                let person = g.person.as_deref().map_or("", |id| page.stock.name(id));
                format!("{}, {} Uhr, {person}", long_day(g.day), g.time)
            },
        );
        Some((format!("{who} verschieben: {place}"), same))
    });
    if let Some((text, same)) = text {
        let c = ui.global::<Calendar>();
        c.set_spoken(text.clone().into());
        c.set_move_text(text.into());
        if !same {
            c.set_move_hints(ModelRc::default());
        }
    }
}

/// The first Enter shows what speaks against the place, the second one moves.
fn finish_moving(ui: &AppWindow) {
    let wanted = with_app(|app| {
        let page = app.calendar.page.as_ref()?;
        let moving = page.moving.clone()?;
        let ghost = page.ghost.clone()?;
        Some((moving, ghost, page.target()))
    });
    let Some((moving, ghost, target)) = wanted else {
        return;
    };
    let a = moving.appointment;
    let mut data = a.data.clone();
    data.day = ghost.day;
    data.time = ghost.time;
    if let Some(person) = ghost.person {
        data.person = person;
    }
    if data == a.data {
        return back(ui);
    }
    let c = ui.global::<Calendar>();
    let all = c.get_series_all() && c.get_series_count() > 1;
    let plan = match plan(&a, &data, all) {
        Ok(plan) => plan,
        Err(e) => return say(ui, &e, true),
    };
    let (datas, refs): (Vec<_>, Vec<_>) = plan.iter().cloned().map(|(r, d)| (d, r)).unzip();
    let against = match hints_for(&attendee(&a.who), &datas, &refs) {
        Ok(against) => against,
        Err(e) => return say(ui, &e, true),
    };
    let confirmed = moving.warned.as_ref() == Some(&target) && moving.asked == against.texts;
    if !against.texts.is_empty() && !confirmed {
        with_page(|p| {
            if let Some(moving) = &mut p.moving {
                moving.warned = Some(target);
                moving.asked.clone_from(&against.texts);
            }
        });
        let c = ui.global::<Calendar>();
        let shown = against.shown();
        c.set_spoken(format!("{} Enter verschiebt trotzdem.", shown.join(" ")).into());
        return c.set_move_hints(model(shown.into_iter().map(Into::into).collect()));
    }
    let moved = attempt(|s, _| s.change_appointments(&plan, now()));
    match moved {
        Ok(()) => {
            let mut new = a;
            new.data = data;
            let text = with_app(|app| {
                let page = app.calendar.page.as_ref()?;
                let place = view::place_of(&new, &page.stock);
                let more = match plan.len() {
                    0 | 1 => String::new(),
                    n => format!(" Dazu {} spätere Termine der Serie.", n - 1),
                };
                Some(format!(
                    "Verschoben: {}, {place}.{more}",
                    page.stock.who(&new)
                ))
            });
            close_question(ui);
            with_page(|p| p.point_at(&new));
            done(ui, &text.unwrap_or_default());
        }
        Err(e) => {
            stop_moving(ui);
            refused(ui, &a, &e);
        }
    }
}

/// What a change to `a` makes of the appointments it reaches: `data` for `a`,
/// and for the later ones of its series what the session carries over.
pub fn plan(
    a: &AppointmentView,
    data: &AppointmentData,
    all: bool,
) -> Result<Vec<(AppointmentRef, AppointmentData)>, String> {
    if !all {
        return Ok(vec![(a.reference(), data.clone())]);
    }
    attempt(|s, _| s.series_changes(&a.reference(), data, Scope::ThisAndFollowing))
}

/// Whom an appointment is for, as the session wants to know it.
pub fn attendee(who: &Who) -> NewAttendee {
    match who {
        Who::Patient(p) => NewAttendee::Patient(p.id),
        Who::Contact(c) => NewAttendee::Contact(c.id.clone()),
        Who::Nobody | Who::Hidden => NewAttendee::Nobody,
    }
}

/// What speaks against an appointment, as sentences.
#[derive(Default)]
pub struct Against {
    /// All of them.
    pub texts: Vec<String>,
    /// For each text, the number of the date it is about; none for what holds
    /// for all of them.
    dates: Vec<Option<usize>>,
    pub treatment_ended: bool,
}

/// How many dates of a change to a series are shown with their hints.
const SHOWN_DATES: usize = 3;

impl Against {
    /// What fits on the screen: the hints of the first dates, and how many
    /// further dates have some. A line that holds for all is always there.
    pub fn shown(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut more = std::collections::BTreeSet::new();
        for (text, date) in self.texts.iter().zip(&self.dates) {
            match date {
                Some(i) if seen.len() >= SHOWN_DATES && !seen.contains(i) => {
                    more.insert(*i);
                }
                Some(i) => {
                    seen.insert(*i);
                    out.push(text.clone());
                }
                None => out.push(text.clone()),
            }
        }
        match more.len() {
            0 => {}
            1 => out.push("Dazu Hinweise bei 1 weiteren Termin.".to_owned()),
            n => out.push(format!("Dazu Hinweise bei {n} weiteren Terminen.")),
        }
        out
    }
}

/// Checks a place in the calendar that nothing was written to yet.
pub fn hints(
    who: &NewAttendee,
    data: &AppointmentData,
    moved: &[AppointmentRef],
) -> Result<Against, String> {
    hints_for(who, std::slice::from_ref(data), moved)
}

/// Said before an appointment for somebody marked as deceased is saved.
pub const DECEASED_HINT: &str = "Diese Person ist als verstorben markiert.";

/// The same for several at once, such as a change to „dieser und alle
/// folgenden“. With more than one every sentence says for which day it is.
pub fn hints_for(
    who: &NewAttendee,
    wanted: &[AppointmentData],
    moved: &[AppointmentRef],
) -> Result<Against, String> {
    attempt(|s, state| {
        let found = s.check_appointments(who, wanted, moved)?;
        let page = state.page.as_ref();
        let hide = page.is_some_and(|p| p.stock.hide_names);
        let mut out = Against::default();
        let zone = s.calendar_settings()?.zone;
        let many = wanted.len() > 1;
        let mut ended = None;
        let mut deceased = false;
        for (i, (data, found)) in wanted.iter().zip(found).enumerate() {
            let Hints {
                conflicts,
                treatment_ended,
                deceased: dead,
            } = found;
            deceased |= dead;
            let mut texts = Vec::new();
            if (data.day, data.time.end()) <= zone.wall_clock(now()) {
                texts.push("Diese Zeit ist schon vorbei.".to_owned());
            }
            texts.extend(conflicts.into_iter().map(|c| hidden(c, hide)));
            ended = ended.or(treatment_ended);
            let day = german(data.day);
            let prefix = |t: String| if many { format!("{day}: {t}") } else { t };
            out.dates.extend(texts.iter().map(|_| Some(i)));
            out.texts.extend(texts.into_iter().map(prefix));
        }
        // Once, however many dates there are: it holds for all of them.
        if deceased {
            out.dates.insert(0, None);
            out.texts.insert(0, DECEASED_HINT.to_owned());
        }
        if let Some(day) = ended {
            out.treatment_ended = true;
            out.dates.insert(0, None);
            out.texts.insert(
                0,
                format!("Die Behandlung wurde am {} beendet.", german(day)),
            );
        }
        Ok(out)
    })
}

/// Threat T40: also a warning can name somebody.
pub(crate) fn hidden(mut c: ConflictHint, hide: bool) -> String {
    if hide {
        c.who = c.who.map(|who| {
            let plain = who == Who::Hidden.label() || who == Who::Nobody.label();
            if plain { who } else { initials(&who) }
        });
    }
    c.to_string()
}

// --- Persons without a record --------------------------------------------------

fn assign_search(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    let query = c.get_assign_query().trim().to_owned();
    let found = attempt(|s, state| {
        state.hits.clear();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let hits = s.search_patients(&query, ASSIGN_LIMIT)?.hits;
        let today = patients_ui::today();
        state.hits = hits.iter().map(|h| h.id).collect();
        let row = |h: &openprax_app::PatientHit| -> SharedString {
            let status = h.status(today).note();
            let status = status.map_or_else(String::new, |w| format!(", {w}"));
            format!(
                "{}, {}{status}, Nr. {}",
                h.display_name,
                born(h.birth_date),
                h.patient_no
            )
            .into()
        };
        Ok(hits.iter().map(row).collect())
    });
    match found {
        Ok(rows) => c.set_assign_hits(model(rows)),
        Err(e) => say(ui, &e, true),
    }
}

fn assign(ui: &AppWindow, i: i32) {
    let wanted = with_app(|app| {
        let state = &app.calendar;
        let Who::Contact(contact) = &state.about.as_ref()?.who else {
            return None;
        };
        Some((contact.id.clone(), *state.hits.get(index(i))?))
    });
    if let Some((contact, patient)) = wanted {
        assign_to(ui, &contact, patient);
    }
}

fn assign_to(ui: &AppWindow, contact: &str, patient: PatientId) {
    match attempt(|s, _| s.contact_to_patient(contact, patient)) {
        Ok(1) => done(ui, "Der Termin gehört jetzt zur Akte."),
        Ok(n) => done(ui, &format!("{n} Termine gehören jetzt zur Akte.")),
        Err(e) => say(ui, &e, true),
    }
}

/// A new record for someone who had none, filled in as far as it is known.
fn assign_new(ui: &AppWindow) {
    let contact = with_app(|app| match &app.calendar.about.as_ref()?.who {
        Who::Contact(c) => Some(c.clone()),
        _ => None,
    });
    if let Some(c) = contact {
        create_record(ui, Waiting::Contact(c.id), &c.data);
    }
}

/// Goes to the form for a new patient, and comes back afterwards.
pub fn create_record(ui: &AppWindow, waiting: Waiting, data: &ContactData) {
    ui.invoke_new_patient();
    let p = ui.global::<crate::Patients>();
    let mut form = p.get_form();
    let (surname, given) = appointment_ui::split_name(&data.name);
    form.surname = surname.into();
    form.given = given.into();
    form.phone = data.phone.clone().into();
    p.set_form(form);
    with_app(|app| app.calendar.waiting = Some(waiting));
}

/// The form for a new patient was saved. Returns whether the calendar goes on
/// with it, so that the card is not opened.
pub fn patient_ready(ui: &AppWindow, id: PatientId, data: &MasterData) -> bool {
    let Some(waiting) = with_app(|app| app.calendar.waiting.take()) else {
        return false;
    };
    load(ui);
    match waiting {
        Waiting::Booking => appointment_ui::choose_patient(ui, id, data),
        Waiting::Contact(contact) => assign_to(ui, &contact, id),
    }
    true
}

/// The form for a new patient was left without saving.
pub fn patient_given_up(ui: &AppWindow) -> bool {
    let waited = with_app(|app| app.calendar.waiting.take()).is_some();
    if waited {
        load(ui);
        appointment_ui::refresh(ui);
    }
    waited
}
