//! „Kalender einrichten“ (P5-08): practitioners and rooms, working hours,
//! absences, types of appointments, holidays and rules. Only for the Inhaber;
//! the session checks that again.

use jiff::civil::{Date, Weekday};
use jiff::{Timestamp, ToSpan};
use openprax_app::{
    AbsenceEntry, AppError, AppointmentType, AppointmentTypeData, CalendarSettings, GRID_MINUTES,
    Resource, ResourceData, ResourceKind, Service, Session, TypeService, User, local_holidays,
};
use openprax_domain::Role;
use openprax_domain::calendar::{DELETE_AFTER_MONTHS, MAX_MONTHS_AHEAD, PracticeZone, TimeRange};
use openprax_domain::holiday::State;
use openprax_domain::planning::{Absence, WorkHours, WorkSlot};
use openprax_domain::typed::{
    Towards, WEEKDAYS, format_hours, parse_day, parse_hours, parse_length,
};
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::billing_ui::model;
use crate::calendar_ui::{self, attempt, index, with_session};
use crate::calendar_view::{belongs, count};
use crate::services_ui::{german, rank};
use crate::{AppWindow, Calendar, CalendarSetup, HoursRow, SetupRow, SwitchRow};
use crate::{calendar_link_ui, calendar_paper_ui};

const HIT_LIMIT: usize = 6;

/// What the page shows; only while it is open.
#[derive(Default)]
pub struct Setup {
    today: Date,
    settings: CalendarSettings,
    /// Names in the calendar file, as stored.
    file_names: bool,
    resources: Vec<Resource>,
    users: Vec<User>,
    types: Vec<AppointmentType>,
    prices: Vec<Service>,
    absences: Vec<AbsenceEntry>,
    hours: Vec<WorkHours>,
    /// Whose hours are in the fields (`None`: the practice), and the texts,
    /// Monday first.
    hours_for: Option<String>,
    hour_texts: Vec<String>,
    /// The entry in the open form; `None` is a new one.
    editing: Option<String>,
    /// Services of the type in the form, and those that fit the search.
    services: Vec<TypeService>,
    hits: Vec<String>,
}

fn with_setup<R>(f: impl FnOnce(&mut Setup) -> R) -> Option<R> {
    with_session(|_, state| state.setup.as_mut().map(f)).flatten()
}

/// The same with the session, for what can fail.
fn try_setup<R>(
    f: impl FnOnce(&mut Session, &mut Setup) -> Result<R, AppError>,
) -> Result<R, String> {
    attempt(|s, state| match &mut state.setup {
        Some(setup) => f(s, setup),
        None => Err(AppError::NotFound),
    })
}

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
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
    on!(on_back, |ui: &AppWindow| ui
        .global::<Calendar>()
        .invoke_load());
    on!(on_close_form, close_form);
    on!(on_start_resource, start_resource, i);
    on!(on_save_resource, save_resource);
    on!(on_move_resource, move_resource, i, by);
    on!(on_choose_hours, show_hours);
    on!(on_set_hours, set_hours, i, text);
    on!(on_copy_hours, copy_hours);
    on!(on_save_hours, save_hours);
    on!(on_open_set, open_set, i);
    on!(on_delete_set, delete_set, i);
    on!(on_start_absence, start_absence, i);
    on!(on_save_absence, save_absence);
    on!(on_delete_absence, delete_absence);
    on!(on_start_type, start_type, i);
    on!(on_save_type, save_type);
    on!(on_search_service, search_service);
    on!(on_add_service, add_service, i);
    on!(on_remove_service, remove_service, i);
    on!(on_state_chosen, state_chosen);
    on!(on_set_local, set_local, i, on);
    on!(on_months_chosen, months_chosen);
    on!(on_save_rules, save_rules, confirmed);
    on!(on_set_names, set_names, on);
    calendar_link_ui::wire(ui);
}

fn load(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    let read = attempt(|s, state| {
        state.setup = Some(Setup {
            users: s.users()?,
            prices: s.services(false)?,
            ..Setup::default()
        });
        Ok(())
    });
    if let Err(e) = read {
        c.set_rules_status(e.into());
        c.set_rules_error(true);
        return;
    }
    clear_form(ui);
    c.set_last_form("".into());
    c.set_hours_index(0);
    if let Err(e) = refresh(ui) {
        c.set_rules_status(e.into());
        c.set_rules_error(true);
    }
    show_rules(ui);
    show_names(ui);
    calendar_link_ui::open(ui);
    show_hours(ui);
    ui.set_page("calendar-setup".into());
}

/// Forgets everything (another page, or lock).
pub fn clear(ui: &AppWindow) {
    clear_form(ui);
    calendar_link_ui::clear(ui);
    let c = ui.global::<CalendarSetup>();
    c.set_resources(ModelRc::default());
    c.set_users(ModelRc::default());
    c.set_hours(ModelRc::default());
    c.set_hours_of(ModelRc::default());
    c.set_hours_sets(ModelRc::default());
    c.set_absences(ModelRc::default());
    c.set_absence_of(ModelRc::default());
    c.set_types(ModelRc::default());
    c.set_local_holidays(ModelRc::default());
    c.set_confirm_due(false);
    c.set_file_names(false);
    c.set_names_confirm(false);
    c.set_names_error(false);
    for set in [
        CalendarSetup::set_hours_from,
        CalendarSetup::set_hours_info,
        CalendarSetup::set_hours_status,
        CalendarSetup::set_absence_status,
        CalendarSetup::set_rules_status,
        CalendarSetup::set_names_status,
        CalendarSetup::set_due,
    ] {
        set(&c, "".into());
    }
}

/// Reads the lists again after a change.
fn refresh(ui: &AppWindow) -> Result<(), String> {
    try_setup(|s, setup| {
        setup.settings = s.calendar_settings()?;
        setup.file_names = s.calendar_file_names()?;
        setup.today = setup.settings.zone.today(calendar_ui::now());
        setup.resources = s.calendar_resources()?;
        setup.types = s.appointment_types()?;
        setup.hours = s.work_hours()?;
        let last = setup.today.saturating_add(MAX_MONTHS_AHEAD.months());
        setup.absences = s.absences(setup.today, last)?;
        setup
            .absences
            .sort_by_key(|a| (a.absence.from, a.absence.to));
        Ok(())
    })?;
    show_lists(ui);
    Ok(())
}

fn show_lists(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    with_setup(|p| {
        let resources: Vec<_> = (0..p.resources.len()).map(|i| resource_row(p, i)).collect();
        c.set_resources(model(resources));
        let mut users: Vec<SharedString> = vec!["Niemand mit eigenem Zugang".into()];
        users.extend(p.users.iter().map(|u| u.display_name.clone().into()));
        c.set_users(model(users));
        let of = |first: &str| -> ModelRc<SharedString> {
            let names = p.resources.iter().map(|r| r.data.name.as_str());
            let all = std::iter::once(first).chain(names);
            model(all.map(Into::into).collect())
        };
        c.set_hours_of(of("Öffnungszeiten der Praxis"));
        // The place in the list can have changed; what is typed stays.
        let of_hours = p.hours_for.as_ref();
        let at = p.resources.iter().position(|r| Some(&r.id) == of_hours);
        c.set_hours_index(at.map_or(0, |i| count(i + 1)));
        c.set_absence_of(of("Die ganze Praxis ist geschlossen"));
        c.set_absences(model(
            p.absences.iter().map(|a| absence_row(p, a)).collect(),
        ));
        c.set_types(model(p.types.iter().map(type_row).collect()));
        c.set_without_own(without_own(&p.users, &p.resources).into());
    });
}

/// Names the Therapeuten who would see nothing if limited to their own: a
/// hint, not a refusal. „“ if each has a calendar.
fn without_own(users: &[User], resources: &[Resource]) -> String {
    let has_one = |u: &User| {
        resources.iter().any(|r| {
            r.data.kind == ResourceKind::Person && r.data.active && r.data.user == Some(u.id)
        })
    };
    let names: Vec<_> = users
        .iter()
        .filter(|u| u.role == Role::Therapeut && u.active && !has_one(u))
        .map(|u| u.display_name.as_str())
        .collect();
    if names.is_empty() {
        String::new()
    } else {
        format!("Noch ohne eigenen Kalender: {}.", names.join(", "))
    }
}

fn resource_row(p: &Setup, i: usize) -> SetupRow {
    let r = &p.resources[i];
    let same = |j: Option<usize>| {
        j.and_then(|j| p.resources.get(j))
            .is_some_and(|other| other.data.kind == r.data.kind)
    };
    let user = p.users.iter().find(|u| Some(u.id) == r.data.user);
    let mut info = match (r.data.kind, user) {
        (ResourceKind::Room, _) => "Raum".to_owned(),
        (ResourceKind::Person, None) => "Behandler/in".to_owned(),
        (ResourceKind::Person, Some(u)) => format!("Behandler/in, Benutzer {}", u.login),
    };
    if !r.data.active {
        info += " · wird nicht mehr angeboten";
    }
    SetupRow {
        title: r.data.name.clone().into(),
        info: info.into(),
        colour: r.data.colour.into(),
        up: same(i.checked_sub(1)),
        down: same(Some(i + 1)),
    }
}

fn absence_row(p: &Setup, a: &AbsenceEntry) -> SetupRow {
    let a = &a.absence;
    let who = match &a.resource {
        None => "Praxis geschlossen",
        Some(id) => {
            let of = p.resources.iter().find(|r| r.id == *id);
            of.map_or("", |r| r.data.name.as_str())
        }
    };
    SetupRow {
        title: who.into(),
        info: absence_text(a).into(),
        colour: -1,
        ..SetupRow::default()
    }
}

fn absence_text(a: &Absence) -> String {
    let days = if a.from == a.to {
        german(a.from)
    } else {
        format!("{} bis {}", german(a.from), german(a.to))
    };
    let time = a
        .time
        .map_or_else(|| "ganztägig".to_owned(), |t| format!("{t} Uhr"));
    format!("{days}, {time}")
}

fn type_row(t: &AppointmentType) -> SetupRow {
    let services = match t.data.services.len() {
        0 => String::new(),
        1 => " · 1 Leistung".into(),
        n => format!(" · {n} Leistungen"),
    };
    let mut info = format!("{} Minuten{services}", t.data.minutes);
    if !t.data.active {
        info += " · wird nicht mehr angeboten";
    }
    SetupRow {
        title: t.data.title.clone().into(),
        info: info.into(),
        colour: t.data.colour.into(),
        ..SetupRow::default()
    }
}

// --- Forms --------------------------------------------------------------------

fn open_form(ui: &AppWindow, name: &str) {
    let c = ui.global::<CalendarSetup>();
    c.set_form_error("".into());
    c.set_form(name.into());
}

fn clear_form(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    with_setup(|p| {
        p.editing = None;
        p.services.clear();
        p.hits.clear();
    });
    c.set_type_services(ModelRc::default());
    c.set_service_hits(ModelRc::default());
    for set in [
        CalendarSetup::set_form,
        CalendarSetup::set_form_error,
        CalendarSetup::set_resource_name,
        CalendarSetup::set_absence_from,
        CalendarSetup::set_absence_to,
        CalendarSetup::set_absence_time,
        CalendarSetup::set_type_title,
        CalendarSetup::set_type_minutes,
        CalendarSetup::set_service_query,
    ] {
        set(&c, "".into());
    }
}

/// The button that opened the form gets the focus back.
fn close_form(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    c.set_last_form(c.get_form());
    clear_form(ui);
}

/// After saving: closed and shown in the list, or the error in the form.
fn saved(ui: &AppWindow, result: Result<(), String>) -> bool {
    let c = ui.global::<CalendarSetup>();
    match result.and_then(|()| refresh(ui)) {
        Ok(()) => {
            close_form(ui);
            true
        }
        Err(e) => {
            c.set_form_error(e.into());
            false
        }
    }
}

/// The first colour nobody has yet.
fn free_colour(used: impl Iterator<Item = u8>) -> i32 {
    let used: Vec<u8> = used.collect();
    let free = (0..openprax_app::COLOURS).find(|c| !used.contains(c));
    free.unwrap_or(0).into()
}

fn start_resource(ui: &AppWindow, i: i32) {
    let c = ui.global::<CalendarSetup>();
    clear_form(ui);
    with_setup(|p| {
        let r = p.resources.get(index(i));
        c.set_resource_new(r.is_none());
        let data = r.map(|r| &r.data);
        let is_room = data.is_some_and(|d| d.kind == ResourceKind::Room);
        c.set_resource_kind(i32::from(is_room));
        c.set_resource_name(data.map(|d| d.name.clone()).unwrap_or_default().into());
        let user = data.and_then(|d| d.user);
        let at = p.users.iter().position(|u| Some(u.id) == user);
        c.set_resource_user(at.map_or(0, |i| count(i + 1)));
        let free = free_colour(p.resources.iter().map(|r| r.data.colour));
        c.set_resource_colour(data.map_or(free, |d| d.colour.into()));
        c.set_resource_active(data.is_none_or(|d| d.active));
        p.editing = r.map(|r| r.id.clone());
    });
    open_form(ui, "resource");
}

fn save_resource(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    let result = try_setup(|s, p| {
        let person = c.get_resource_kind() == 0;
        let user = p.users.get(index(c.get_resource_user() - 1));
        let data = ResourceData {
            kind: if person {
                ResourceKind::Person
            } else {
                ResourceKind::Room
            },
            user: user.filter(|_| person).map(|u| u.id),
            name: c.get_resource_name().trim().to_owned(),
            colour: u8::try_from(c.get_resource_colour()).unwrap_or(0),
            active: c.get_resource_active(),
        };
        s.save_calendar_resource(p.editing.as_deref(), &data)?;
        Ok(())
    });
    saved(ui, result);
}

fn move_resource(ui: &AppWindow, i: i32, by: i32) {
    let result = try_setup(|s, p| {
        let mut ids: Vec<String> = p.resources.iter().map(|r| r.id.clone()).collect();
        let (from, to) = (index(i), index(i + by));
        if from < ids.len() && to < ids.len() {
            ids.swap(from, to);
            s.order_calendar_resources(&ids)?;
        }
        Ok(())
    });
    let error = result.and_then(|()| refresh(ui)).err();
    let c = ui.global::<CalendarSetup>();
    c.set_form_error(error.unwrap_or_default().into());
}

// --- Hours ---------------------------------------------------------------------

/// The choices begin with the whole practice, which is `None`.
fn resource_at(p: &Setup, i: i32) -> Option<String> {
    p.resources.get(index(i - 1)).map(|r| r.id.clone())
}

/// Stored sets of one resource, newest first.
fn sets<'a>(p: &'a Setup, resource: Option<&str>) -> Vec<&'a WorkHours> {
    let mut sets: Vec<_> = p
        .hours
        .iter()
        .filter(|h| h.resource.as_deref() == resource)
        .collect();
    sets.sort_by_key(|h| std::cmp::Reverse(h.valid_from));
    sets
}

fn day_texts(set: Option<&WorkHours>) -> Vec<String> {
    let text = |weekday: Weekday| {
        let slots = set.map_or(&[][..], |s| &s.slots);
        let mut hours: Vec<TimeRange> = slots
            .iter()
            .filter(|s| s.weekday == weekday)
            .map(|s| s.time)
            .collect();
        hours.sort_unstable();
        format_hours(&hours)
    };
    WEEKDAYS.iter().map(|(day, _)| text(*day)).collect()
}

/// „ab 01.01.2027“, and below it a line for every working day.
fn set_row(set: &WorkHours) -> SetupRow {
    let days: Vec<String> = WEEKDAYS
        .iter()
        .zip(day_texts(Some(set)))
        .filter(|(_, hours)| !hours.is_empty())
        .map(|((_, name), hours)| {
            let short: String = name.chars().take(2).collect();
            format!("{short} {hours}")
        })
        .collect();
    SetupRow {
        title: format!("ab {}", german(set.valid_from)).into(),
        info: days.join("\n").into(),
        colour: -1,
        ..SetupRow::default()
    }
}

/// The hours in force for whoever is chosen, to be changed from today on.
fn show_hours(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    with_setup(|p| {
        p.hours_for = resource_at(p, c.get_hours_index());
        let who = &p.hours_for;
        let sets = sets(p, who.as_deref());
        let in_force = sets.iter().find(|h| h.valid_from <= p.today).copied();
        let info = match (who, in_force) {
            (_, Some(set)) => format!("Diese Zeiten gelten seit dem {}.", german(set.valid_from)),
            (Some(_), None) => "Noch keine eigenen Zeiten: Es gelten die der Praxis.".into(),
            (None, None) => "Noch keine Öffnungszeiten eingetragen.".into(),
        };
        c.set_hours_info(info.into());
        c.set_hours_sets(model(sets.iter().map(|s| set_row(s)).collect()));
        c.set_hours_from(german(p.today).into());
        p.hour_texts = day_texts(in_force);
    });
    show_hour_texts(ui);
    c.set_hours_status("".into());
    c.set_hours_error(false);
}

fn show_hour_texts(ui: &AppWindow) {
    let rows = with_setup(|p| {
        let row = |((_, day), text): (&(Weekday, &str), &String)| HoursRow {
            day: (*day).into(),
            text: text.into(),
        };
        WEEKDAYS.iter().zip(&p.hour_texts).map(row).collect()
    });
    let c = ui.global::<CalendarSetup>();
    c.set_hours(model(rows.unwrap_or_default()));
}

fn set_hours(_: &AppWindow, i: i32, text: SharedString) {
    with_setup(|p| {
        if let Some(day) = p.hour_texts.get_mut(index(i)) {
            *day = text.into();
        }
    });
}

fn copy_hours(ui: &AppWindow) {
    with_setup(|p| {
        if let Some(monday) = p.hour_texts.first().cloned() {
            p.hour_texts[1..5].fill(monday);
        }
    });
    show_hour_texts(ui);
}

/// What the seven fields say.
fn typed_hours(texts: &[String]) -> Result<Vec<WorkSlot>, String> {
    let mut slots = Vec::new();
    for ((weekday, name), text) in WEEKDAYS.iter().zip(texts) {
        let hours = parse_hours(text).map_err(|e| format!("{name}: {e}"))?;
        slots.extend(hours.into_iter().map(|time| WorkSlot {
            weekday: *weekday,
            time,
        }));
    }
    if slots.is_empty() {
        return Err("Bitte für mindestens einen Tag Zeiten eintragen.".into());
    }
    Ok(slots)
}

fn hours_result(ui: &AppWindow, result: Result<String, String>) {
    let c = ui.global::<CalendarSetup>();
    match result.and_then(|text| refresh(ui).map(|()| text)) {
        Ok(text) => {
            show_hours(ui);
            c.set_hours_status(text.into());
        }
        Err(e) => {
            c.set_hours_status(e.into());
            c.set_hours_error(true);
        }
    }
}

fn save_hours(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    let wanted = with_setup(|p| {
        let from = parse_day(&c.get_hours_from(), p.today, Towards::Future)?;
        Ok(WorkHours {
            resource: p.hours_for.clone(),
            valid_from: from,
            slots: typed_hours(&p.hour_texts)?,
        })
    });
    let result = wanted.unwrap_or_else(|| Err("Bitte die Seite neu öffnen.".into()));
    let result = result.and_then(|hours: WorkHours| {
        try_setup(|s, _| s.set_work_hours(&hours))?;
        let from = german(hours.valid_from);
        Ok(format!("Gespeichert. Die Zeiten gelten ab dem {from}."))
    });
    hours_result(ui, result);
}

fn chosen_set(i: i32) -> Option<WorkHours> {
    with_setup(|p| {
        let sets = sets(p, p.hours_for.as_deref());
        sets.get(index(i)).map(|s| (*s).clone())
    })
    .flatten()
}

fn open_set(ui: &AppWindow, i: i32) {
    let Some(set) = chosen_set(i) else { return };
    let c = ui.global::<CalendarSetup>();
    c.set_hours_from(german(set.valid_from).into());
    with_setup(|p| p.hour_texts = day_texts(Some(&set)));
    show_hour_texts(ui);
    c.set_hours_status("".into());
}

fn delete_set(ui: &AppWindow, i: i32) {
    let Some(set) = chosen_set(i) else { return };
    let result = try_setup(|s, _| s.delete_work_hours(set.resource.as_deref(), set.valid_from));
    let text = format!(
        "Die Zeiten ab dem {} sind gelöscht.",
        german(set.valid_from)
    );
    hours_result(ui, result.map(|()| text));
}

// --- Absences --------------------------------------------------------------------

fn start_absence(ui: &AppWindow, i: i32) {
    let c = ui.global::<CalendarSetup>();
    clear_form(ui);
    c.set_absence_status("".into());
    with_setup(|p| {
        let entry = p.absences.get(index(i));
        c.set_absence_new(entry.is_none());
        let a = entry.map(|e| &e.absence);
        let who = a.and_then(|a| a.resource.as_ref());
        let at = p.resources.iter().position(|r| Some(&r.id) == who);
        c.set_absence_index(at.map_or(0, |i| count(i + 1)));
        c.set_absence_from(a.map_or(String::new(), |a| german(a.from)).into());
        let last = a.filter(|a| a.to != a.from);
        c.set_absence_to(last.map_or(String::new(), |a| german(a.to)).into());
        let time = a.and_then(|a| a.time);
        c.set_absence_time(time.map_or(String::new(), |t| format_hours(&[t])).into());
        p.editing = entry.map(|e| e.id.clone());
    });
    open_form(ui, "absence");
}

fn typed_absence(ui: &AppWindow, p: &Setup) -> Result<Absence, String> {
    let c = ui.global::<CalendarSetup>();
    let from = parse_day(&c.get_absence_from(), p.today, Towards::Future)?;
    let to = c.get_absence_to();
    let to = if to.trim().is_empty() {
        from
    } else {
        // „24.12.“ to „6.1.“ goes over the end of the year.
        parse_day(&to, from, Towards::Future)?
    };
    let time = parse_hours(&c.get_absence_time())?;
    if time.len() > 1 {
        return Err("Bitte nur eine Zeit angeben, zum Beispiel „13-15“.".into());
    }
    Ok(Absence {
        resource: resource_at(p, c.get_absence_index()),
        from,
        to,
        time: time.first().copied(),
    })
}

fn save_absence(ui: &AppWindow) {
    let typed = with_setup(|p| typed_absence(ui, p));
    let absence = match typed {
        Some(Ok(a)) => a,
        Some(Err(e)) => return ui.global::<CalendarSetup>().set_form_error(e.into()),
        None => return,
    };
    let result = try_setup(|s, p| {
        s.save_absence(p.editing.as_deref(), &absence)?;
        booked_during(s, &absence)
    });
    let status = result.as_ref().map_or(String::new(), |n| match n {
        0 => String::new(),
        1 => "In dieser Zeit ist schon ein Termin eingetragen. Er bleibt stehen.".into(),
        n => format!("In dieser Zeit sind schon {n} Termine eingetragen. Sie bleiben stehen."),
    });
    if saved(ui, result.map(|_| ())) {
        ui.global::<CalendarSetup>()
            .set_absence_status(status.into());
    }
}

/// Appointments that somebody has to move.
fn booked_during(s: &Session, a: &Absence) -> Result<usize, AppError> {
    let view = s.calendar(a.from, a.to, calendar_ui::now())?;
    let time = a.time.unwrap_or(TimeRange::WHOLE_DAY);
    let of =
        |b: &openprax_app::AppointmentView| a.resource.as_deref().is_none_or(|id| belongs(b, id));
    Ok(view
        .appointments
        .iter()
        .filter(|b| b.state.takes_time() && b.who != openprax_app::Who::Nobody)
        .filter(|b| of(b) && b.data.time.overlaps(time))
        .count())
}

fn delete_absence(ui: &AppWindow) {
    let result = try_setup(|s, p| match &p.editing {
        Some(id) => s.delete_absence(id),
        None => Ok(()),
    });
    saved(ui, result);
}

// --- Types -----------------------------------------------------------------------

fn start_type(ui: &AppWindow, i: i32) {
    let c = ui.global::<CalendarSetup>();
    clear_form(ui);
    with_setup(|p| {
        let t = p.types.get(index(i)).cloned();
        c.set_type_new(t.is_none());
        let data = t.as_ref().map(|t| &t.data);
        c.set_type_title(data.map(|d| d.title.clone()).unwrap_or_default().into());
        let minutes = data.map_or(String::new(), |d| d.minutes.to_string());
        c.set_type_minutes(minutes.into());
        let free = free_colour(p.types.iter().map(|t| t.data.colour));
        c.set_type_colour(data.map_or(free, |d| d.colour.into()));
        c.set_type_active(data.is_none_or(|d| d.active));
        p.services = data.map(|d| d.services.clone()).unwrap_or_default();
        p.editing = t.map(|t| t.id);
    });
    show_services(ui);
    open_form(ui, "type");
}

fn save_type(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    let minutes = match parse_length(&c.get_type_minutes()) {
        Ok(minutes) => minutes,
        Err(e) => return c.set_form_error(e.into()),
    };
    let result = try_setup(|s, p| {
        let data = AppointmentTypeData {
            title: c.get_type_title().trim().to_owned(),
            minutes,
            colour: u8::try_from(c.get_type_colour()).unwrap_or(0),
            active: c.get_type_active(),
            services: p.services.clone(),
        };
        s.save_appointment_type(p.editing.as_deref(), &data)?;
        Ok(())
    });
    saved(ui, result);
}

fn service_text(s: &Service) -> String {
    format!("{} {}", s.data.number, s.data.title)
        .trim()
        .to_owned()
}

fn show_services(ui: &AppWindow) {
    let rows = with_setup(|p| {
        let row = |s: &TypeService| {
            let of = p.prices.iter().find(|x| x.id == s.service_id);
            let text = of.map_or_else(|| "Nicht mehr in der Preisliste".into(), service_text);
            SetupRow {
                title: format!("{} × {text}", s.quantity).into(),
                ..SetupRow::default()
            }
        };
        p.services.iter().map(row).collect()
    });
    let c = ui.global::<CalendarSetup>();
    c.set_type_services(model(rows.unwrap_or_default()));
}

fn search_service(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    let query = c.get_service_query();
    let rows = with_setup(|p| {
        let mut hits: Vec<(u8, &Service)> = p
            .prices
            .iter()
            .filter(|_| !query.trim().is_empty())
            .filter_map(|s| Some((rank(&query, &s.data.number, &s.data.title)?, s)))
            .collect();
        hits.sort_by_key(|(rank, _)| *rank);
        hits.truncate(HIT_LIMIT);
        p.hits = hits.iter().map(|(_, s)| s.id.clone()).collect();
        hits.iter().map(|(_, s)| service_text(s).into()).collect()
    });
    c.set_service_hits(model(rows.unwrap_or_default()));
}

/// The same service once more means twice.
fn add_service(ui: &AppWindow, i: i32) {
    let added = with_setup(|p| {
        let id = p.hits.get(index(i))?.clone();
        match p.services.iter_mut().find(|s| s.service_id == id) {
            Some(s) => s.quantity += 1,
            None => p.services.push(TypeService {
                service_id: id,
                quantity: 1,
            }),
        }
        p.hits.clear();
        Some(())
    });
    if added.flatten().is_some() {
        let c = ui.global::<CalendarSetup>();
        c.set_service_query("".into());
        c.set_service_hits(ModelRc::default());
        show_services(ui);
    }
}

fn remove_service(ui: &AppWindow, i: i32) {
    with_setup(|p| {
        if index(i) < p.services.len() {
            p.services.remove(index(i));
        }
    });
    show_services(ui);
}

// --- Rules -----------------------------------------------------------------------

fn show_rules(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    with_setup(|p| {
        let s = &p.settings;
        let states = State::ALL.iter().map(|s| s.name());
        let states = std::iter::once("Noch nicht gewählt").chain(states);
        c.set_states(model(states.map(Into::into).collect()));
        let at = State::ALL.iter().position(|x| Some(*x) == s.state);
        c.set_state_index(at.map_or(0, |i| count(i + 1)));
        let minutes = |m: &u16| format!("{m} Minuten").into();
        c.set_grids(model(GRID_MINUTES.iter().map(minutes).collect()));
        let at = GRID_MINUTES.iter().position(|m| *m == s.grid_minutes);
        c.set_grid_index(at.map_or(0, count));
        c.set_notice(s.notice_hours.to_string().into());
        c.set_therapists_see_all(s.therapists_see_all);
        let months = |m: u8| match m {
            1 => "1 Monat".into(),
            m => format!("{m} Monaten").into(),
        };
        c.set_months(model(DELETE_AFTER_MONTHS.map(months).collect()));
        c.set_months_index(
            i32::from(s.delete_after_months) - i32::from(*DELETE_AFTER_MONTHS.start()),
        );
        c.set_zone(s.zone.name().into());
        c.set_local_holidays(model(local_rows(s.state, &s.local_holidays)));
    });
    c.set_due("".into());
    c.set_confirm_due(false);
    c.set_rules_status("".into());
    c.set_rules_error(false);
}

/// What the page says about names in the calendar file. The box that confirms
/// the warning is never left ticked.
fn show_names(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    let on = with_setup(|p| p.file_names).unwrap_or(false);
    c.set_file_names(on);
    c.set_names_confirm(false);
}

/// Switches names in the calendar file on or off. Switching on needs the
/// ticked box; the session decides about the right. Then the file that is
/// kept up to date is written again at once, and the page says what is in it.
fn set_names(ui: &AppWindow, on: bool) {
    let c = ui.global::<CalendarSetup>();
    let say = |text: &str, error: bool| {
        c.set_names_status(text.into());
        c.set_names_error(error);
        // The message makes the page longer, above the button that has the focus.
        crate::scroll::after_key(ui);
    };
    say("", false);
    if on && !c.get_names_confirm() {
        return say(
            "Bitte bestätigen Sie zuerst, dass Sie die Hinweise gelesen haben.",
            true,
        );
    }
    let result = try_setup(|s, _| s.set_calendar_file_names(on)).and_then(|()| refresh(ui));
    // What is shown is what is stored, also after a mistake.
    show_names(ui);
    if let Err(e) = result {
        return say(&e, true);
    }
    let (text, error) = names_result(on, &calendar_paper_ui::write_kept());
    say(&text, error);
}

/// What to tell after switching names on or off, and whether it is bad news.
/// What is said about the file follows what it held (`Kept::NotWritten`), never
/// what is set now.
fn names_result(on: bool, kept: &calendar_paper_ui::Kept) -> (String, bool) {
    use calendar_paper_ui::{Kept, sentence};
    let gone =
        "Kopien, die schon auf Handys oder in einer Cloud liegen, lassen sich nicht zurückholen.";
    let head = if on {
        "Namen sind eingeschaltet."
    } else {
        "Namen sind ausgeschaltet."
    };
    let kept_file = "die Kalenderdatei, die openPrax aktuell hält";
    match (on, kept) {
        (true, Kept::Nothing) => (
            format!("{head} Dateien, die Sie ab jetzt speichern, enthalten sie."),
            false,
        ),
        (true, Kept::Written { .. }) => (
            format!(
                "{head} Die Kalenderdatei, die openPrax aktuell hält, wurde mit Namen neu geschrieben."
            ),
            false,
        ),
        (false, Kept::Nothing) => (
            format!(
                "{head} Dateien, die Sie schon gespeichert haben, enthalten sie weiterhin. {gone}"
            ),
            false,
        ),
        (false, Kept::Written { .. }) => (
            format!(
                "{head} Die Kalenderdatei, die openPrax aktuell hält, wurde ohne Namen neu geschrieben. Dateien, die Sie früher gespeichert haben, enthalten sie weiterhin. {gone}"
            ),
            false,
        ),
        (
            _,
            Kept::NotWritten {
                error,
                holds_names: true,
            },
        ) => (
            format!(
                "{head} Aber {kept_file}, konnte nicht neu geschrieben werden: {} Sie enthält noch Namen{} Bitte schließen Sie den Datenträger wieder an, dann wird sie ersetzt, oder löschen Sie die Datei. {gone}",
                sentence(error),
                if on {
                    ", nicht die aktuellen Termine."
                } else {
                    "."
                }
            ),
            true,
        ),
        (
            true,
            Kept::NotWritten {
                error,
                holds_names: false,
            },
        ) => (
            format!(
                "{head} {} wurde nicht neu geschrieben: {} Sie enthält noch keine Namen, bekommt sie aber bei der nächsten Änderung.",
                capital(kept_file),
                sentence(error)
            ),
            true,
        ),
        (
            false,
            Kept::NotWritten {
                error,
                holds_names: false,
            },
        ) => (
            format!(
                "{head} {} wurde nicht neu geschrieben: {} Sie enthält keine Namen. {gone}",
                capital(kept_file),
                sentence(error)
            ),
            true,
        ),
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn local_rows(state: Option<State>, on: &[String]) -> Vec<SwitchRow> {
    let names = state.map(local_holidays).unwrap_or_default();
    let row = |name: &str| SwitchRow {
        text: name.into(),
        on: on.iter().any(|n| n == name),
    };
    names.into_iter().map(row).collect()
}

fn chosen_state(i: i32) -> Option<State> {
    State::ALL.get(index(i - 1)).copied()
}

fn state_chosen(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    let state = chosen_state(c.get_state_index());
    let stored = with_setup(|p| p.settings.local_holidays.clone());
    c.set_local_holidays(model(local_rows(state, &stored.unwrap_or_default())));
}

fn set_local(ui: &AppWindow, i: i32, on: bool) {
    use slint::Model as _;
    let rows = ui.global::<CalendarSetup>().get_local_holidays();
    if let Some(mut row) = rows.row_data(index(i)) {
        row.on = on;
        rows.set_row_data(index(i), row);
    }
}

fn chosen_months(ui: &AppWindow) -> u8 {
    let i = ui.global::<CalendarSetup>().get_months_index();
    let first = *DELETE_AFTER_MONTHS.start();
    u8::try_from(i).map_or(first, |i| first.saturating_add(i))
}

/// A shorter period deletes more, and nobody can bring it back: says how many
/// before anything is saved.
fn months_chosen(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    let months = chosen_months(ui);
    c.set_confirm_due(false);
    let now: Timestamp = calendar_ui::now();
    let due = try_setup(|s, p| {
        if months >= p.settings.delete_after_months {
            return Ok(0);
        }
        s.appointments_due(months, now)
    });
    match due {
        Ok(0) => c.set_due("".into()),
        Ok(n) => {
            let what = if n == 1 {
                "Damit wird 1 vergangener Termin gelöscht".to_owned()
            } else {
                format!("Damit werden {n} vergangene Termine gelöscht")
            };
            let text = format!(
                "{what}, sobald openPrax das nächste Mal aufräumt. Das lässt sich nicht \
                 rückgängig machen."
            );
            c.set_due(text.into());
            c.set_confirm_due(true);
        }
        Err(e) => c.set_due(e.into()),
    }
}

fn typed_rules(ui: &AppWindow) -> Result<CalendarSettings, String> {
    use slint::Model as _;
    let c = ui.global::<CalendarSetup>();
    let zone = PracticeZone::from_name(c.get_zone().trim())
        .ok_or("Diese Zeitzone gibt es nicht. In Deutschland ist es „Europe/Berlin“.")?;
    let notice = c.get_notice();
    let notice_hours = match notice.trim() {
        "" => 0,
        hours => hours
            .parse()
            .map_err(|_| "Bitte die Absagefrist in ganzen Stunden eingeben, zum Beispiel 24.")?,
    };
    let local = c.get_local_holidays();
    let on = local.iter().filter(|h| h.on);
    Ok(CalendarSettings {
        zone,
        state: chosen_state(c.get_state_index()),
        local_holidays: on.map(|h| h.text.to_string()).collect(),
        grid_minutes: GRID_MINUTES
            .get(index(c.get_grid_index()))
            .copied()
            .unwrap_or(15),
        delete_after_months: chosen_months(ui),
        notice_hours,
        therapists_see_all: c.get_therapists_see_all(),
    })
}

fn save_rules(ui: &AppWindow, confirmed: bool) {
    let c = ui.global::<CalendarSetup>();
    c.set_rules_status("".into());
    if !confirmed {
        months_chosen(ui);
        if c.get_confirm_due() {
            // The button says now what it does.
            return;
        }
    }
    let result = typed_rules(ui)
        .and_then(|settings| try_setup(|s, _| s.set_calendar_settings(&settings)))
        .and_then(|()| refresh(ui));
    match result {
        Ok(()) => {
            show_rules(ui);
            c.set_rules_status("Gespeichert.".into());
        }
        Err(e) => {
            c.set_rules_status(e.into());
            c.set_rules_error(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn set() -> WorkHours {
        let slot = |weekday, a, b| WorkSlot {
            weekday,
            time: TimeRange::new(a, b).unwrap(),
        };
        WorkHours {
            resource: None,
            valid_from: date(2027, 1, 1),
            slots: vec![
                slot(Weekday::Monday, 840, 1080),
                slot(Weekday::Monday, 540, 720),
                slot(Weekday::Friday, 540, 720),
            ],
        }
    }

    #[test]
    fn hours_are_shown_as_they_can_be_typed() {
        let texts = day_texts(Some(&set()));
        assert_eq!(texts.len(), 7);
        assert_eq!(texts[1], "");
        let mut typed = typed_hours(&texts).unwrap();
        let mut stored = set().slots;
        let key = |s: &WorkSlot| (s.weekday.to_monday_zero_offset(), s.time);
        typed.sort_by_key(key);
        stored.sort_by_key(key);
        assert_eq!(typed, stored);
        let row = set_row(&set());
        assert_eq!(row.title, "ab 01.01.2027");
        assert_eq!(row.info, "Mo 09:00–12:00, 14:00–18:00\nFr 09:00–12:00");
    }

    #[test]
    fn a_wrong_time_says_on_which_day() {
        let mut texts = vec![String::new(); 7];
        assert!(typed_hours(&texts).is_err());
        texts[2] = "9 bis abends".into();
        assert!(typed_hours(&texts).unwrap_err().starts_with("Mittwoch: "));
    }

    #[test]
    fn a_new_entry_gets_a_colour_of_its_own() {
        assert_eq!(free_colour([0, 1, 3].into_iter()), 2);
        assert_eq!(free_colour(0..openprax_app::COLOURS), 0);
    }

    #[test]
    fn an_absence_names_its_days() {
        let mut a = Absence {
            resource: None,
            from: date(2027, 5, 7),
            to: date(2027, 5, 7),
            time: None,
        };
        assert_eq!(absence_text(&a), "07.05.2027, ganztägig");
        a.to = date(2027, 5, 9);
        a.time = TimeRange::new(780, 900);
        assert_eq!(
            absence_text(&a),
            "07.05.2027 bis 09.05.2027, 13:00 bis 15:00 Uhr"
        );
    }

    /// What is said about the file follows what it holds, for every way of
    /// switching on or off and every result: never „keine Namen“ about a file
    /// that has them (wrong in the harmful direction), never two full stops,
    /// never the words of the system.
    #[test]
    fn what_is_said_about_the_file_follows_what_it_holds() {
        use crate::calendar_paper_ui::Kept;
        let error = "/stick/praxis.ics: Der Ordner ist nicht erreichbar.".to_owned();
        for on in [true, false] {
            let mut all = vec![
                Kept::Nothing,
                Kept::Written {
                    names: on,
                    before: true,
                },
                Kept::Written {
                    names: on,
                    before: false,
                },
            ];
            for holds_names in [true, false] {
                all.push(Kept::NotWritten {
                    error: error.clone(),
                    holds_names,
                });
            }
            for kept in all {
                let (text, bad) = names_result(on, &kept);
                assert!(!text.contains(".."), "{on} {kept:?}: {text}");
                assert!(!text.contains("os error"), "{text}");
                assert!(text.starts_with(if on {
                    "Namen sind eingeschaltet."
                } else {
                    "Namen sind ausgeschaltet."
                }));
                match &kept {
                    Kept::NotWritten {
                        holds_names: true, ..
                    } => {
                        assert!(bad && text.contains("enthält noch Namen"), "{on}: {text}");
                        assert!(!text.contains("keine Namen"), "{on}: {text}");
                    }
                    Kept::NotWritten {
                        holds_names: false, ..
                    } => {
                        assert!(bad && !text.contains("noch Namen"), "{on}: {text}");
                        assert!(text.contains("keine Namen"), "{on}: {text}");
                    }
                    _ => assert!(!bad, "{text}"),
                }
            }
        }
    }
}
