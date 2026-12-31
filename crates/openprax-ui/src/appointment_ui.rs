//! The form „Termin“ (P5-12): one line that is understood while typing, and
//! the same as fields below it. What the line does not make clear is asked,
//! never guessed; every value can be seen before it is saved.

use std::collections::HashSet;

use jiff::civil::Date;
use openprax_app::{
    AppointmentData, AppointmentView, Contact, ContactData, NewAttendee, Resource, ResourceKind,
    Who,
};
use openprax_domain::PatientId;
use openprax_domain::calendar::{TimeRange, clock};
use openprax_domain::patient::{MasterData, born, search_key};
use openprax_domain::quick_line::{self, Names, Part, QuickLine};
use openprax_domain::typed::{Towards, long_day, parse_clock, parse_day, parse_length};
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::appointment_series_ui::{self, Draft, Search};
use crate::billing_ui::model;
use crate::calendar_page::{Cursor, Ghost, Page};
use crate::calendar_ui::{self, Against, Waiting, attempt, index};
use crate::calendar_view::{count, place_of};
use crate::patients_ui;
use crate::services_ui::german;
use crate::{AppWindow, Booking, Calendar, PersonHit, records_ui, with_app};

const PATIENT_LIMIT: usize = 6;
const CONTACT_LIMIT: usize = 3;
/// Until a type says something else.
const USUAL_MINUTES: u16 = 60;

#[derive(Debug, Clone)]
struct Hit {
    who: NewAttendee,
    name: String,
    info: String,
}

/// What applies as long as nobody says something else: the place in the
/// calendar from which the form was opened.
#[derive(Debug, Clone, Default)]
struct Base {
    day: Date,
    start: Option<u16>,
    person: usize,
    /// With „ohne Raum“ in front.
    room: usize,
}

pub struct Form {
    /// The appointment being changed, as it was when it was read.
    change: Option<AppointmentView>,
    /// IDs in the order of the choices, without „ohne …“ in front.
    persons: Vec<String>,
    rooms: Vec<String>,
    types: Vec<(String, u16)>,
    names: Names,
    base: Base,
    /// The line as it was understood last.
    pub(crate) line: QuickLine,
    /// Entered in a field and not in the line.
    pub(crate) by_hand: HashSet<Part>,
    who: Option<NewAttendee>,
    /// Chosen otherwise than by the line, such as on the card. Holds as long as
    /// the line names nobody.
    given: Option<Hit>,
    hits: Vec<Hit>,
    /// Where the calendar was before it followed the form.
    before: Cursor,
    /// „Wiederholen“, once the preview was made.
    pub(crate) series: Option<Draft>,
    /// „Freie Zeit suchen“.
    pub(crate) search: Search,
    /// The hints that were on the screen last, complete. A second press only
    /// counts if they are still the same.
    seen_hints: Vec<String>,
}

impl Form {
    /// Neither the time nor with whom changes, only the type or the note.
    fn stays(&self, data: &AppointmentData) -> bool {
        self.change.as_ref().is_some_and(|a| {
            let old = &a.data;
            (old.day, old.time, &old.person, &old.room)
                == (data.day, data.time, &data.person, &data.room)
        })
    }
}

pub fn wire(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            b.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $arg:ident) => {{
            let w = ui.as_weak();
            b.$set(move |$arg| $f(&w.unwrap(), $arg));
        }};
    }
    on!(on_line_edited, line_edited);
    on!(
        on_field_edited,
        |ui: &AppWindow, field: SharedString| field_edited(ui, &field),
        field
    );
    on!(on_other_edited, refresh);
    on!(on_query_edited, |ui: &AppWindow| {
        let query = ui.global::<Booking>().get_query();
        search(ui, &query);
        refresh(ui);
    });
    on!(on_move_hit, move_hit, by);
    on!(on_pick, pick, i);
    on!(on_other_person, other_person);
    on!(on_without_record, without_record);
    on!(on_new_patient, new_patient);
    on!(on_set_blocked, set_blocked, blocked);
    on!(on_reopen, reopen);
    on!(on_save, save, force);
    on!(on_cancel, cancel);
    appointment_series_ui::wire(ui);
}

pub(crate) fn with_form<R>(f: impl FnOnce(&mut Form) -> R) -> Option<R> {
    with_app(|app| app.calendar.booking.as_mut().map(f))
}

// --- Opening and closing -----------------------------------------------------

/// Practitioners, rooms and types that can be chosen, also those of the
/// appointment that are no longer offered otherwise.
fn form(page: &Page, change: Option<AppointmentView>) -> Form {
    let stock = &page.stock;
    let old = change.as_ref().map(|a| &a.data);
    let of_kind = |kind, id: Option<&str>| -> Vec<Resource> {
        let used = |r: &&Resource| {
            let offered = r.data.active && stock.sees(r);
            r.data.kind == kind && (offered || Some(r.id.as_str()) == id)
        };
        stock.resources.iter().filter(used).cloned().collect()
    };
    let persons = of_kind(ResourceKind::Person, old.map(|d| d.person.as_str()));
    let rooms = of_kind(ResourceKind::Room, old.and_then(|d| d.room.as_deref()));
    let type_id = old.and_then(|d| d.type_id.as_ref());
    let used = |t: &&openprax_app::AppointmentType| t.data.active || Some(&t.id) == type_id;
    let types: Vec<_> = stock.types.iter().filter(used).collect();
    let names = |all: &[Resource]| all.iter().map(|r| r.data.name.clone()).collect();
    Form {
        names: Names {
            types: types.iter().map(|t| t.data.title.clone()).collect(),
            persons: names(&persons),
            rooms: names(&rooms),
        },
        types: types
            .iter()
            .map(|t| (t.id.clone(), t.data.minutes))
            .collect(),
        persons: persons.into_iter().map(|r| r.id).collect(),
        rooms: rooms.into_iter().map(|r| r.id).collect(),
        base: Base::default(),
        line: QuickLine::default(),
        by_hand: HashSet::new(),
        who: None,
        given: None,
        hits: Vec::new(),
        before: page.cursor.clone(),
        series: None,
        search: Search::default(),
        seen_hints: Vec::new(),
        change,
    }
}

/// The place under the cursor. The time only if the user chose it: nobody
/// wants an appointment to begin when „Neuer Termin“ happened to be clicked.
fn base(page: &Page, form: &Form, with_time: bool) -> Base {
    let (day, start, person) = page.target();
    let position = |all: &[String], id: &str| all.iter().position(|x| x == id);
    let usual = || page.usual_person().map(str::to_owned);
    let only = page.shown().filter(|id| !page.stock.is_room(id));
    let person = person
        .filter(|_| page.as_grid())
        .or_else(|| only.map(str::to_owned));
    let room = page.shown().and_then(|id| position(&form.rooms, id));
    Base {
        day,
        start: (with_time && page.as_grid()).then_some(start),
        person: person
            .or_else(usual)
            .and_then(|id| position(&form.persons, &id))
            .unwrap_or(0),
        room: room.map_or(0, |i| i + 1),
    }
}

/// A new appointment. `here`: at the time under the cursor.
pub fn open(ui: &AppWindow, here: bool) {
    let b = ui.global::<Booking>();
    if b.get_open() && !b.get_editing() {
        return slot_picked(ui);
    }
    close(ui);
    let opened = with_app(|app| {
        let page = app.calendar.page.as_ref()?;
        let mut form = form(page, None);
        if form.persons.is_empty() {
            return None;
        }
        form.base = base(page, &form, here);
        app.calendar.booking = Some(form);
        Some(())
    });
    if opened.is_none() {
        // Without any calendar of their own the page says why it is empty.
        if with_app(|app| {
            let page = app.calendar.page.as_ref();
            page.is_some_and(|p| p.stock.limited() && !p.stock.without_own())
        }) {
            let why = "Ihr Kalender wird nicht mehr angeboten. Bitte fragen Sie die Praxisinhaberin \
                       oder den Praxisinhaber.";
            calendar_ui::say(ui, why, true);
        }
        return;
    }
    calendar_ui::say(ui, "", false);
    ui.global::<Calendar>().set_panel_open(false);
    b.set_title("Neuer Termin".into());
    b.set_editing(false);
    b.set_only_note(false);
    b.set_can_create(ui.get_can_create());
    show_choices(ui);
    fill_from_base(ui);
    refresh(ui);
    b.set_open(true);
}

/// Changes an appointment. Once it is over, only the note.
pub fn edit(ui: &AppWindow, a: &AppointmentView) {
    if a.who == Who::Hidden {
        return;
    }
    close(ui);
    let b = ui.global::<Booking>();
    let opened = with_app(|app| {
        let page = app.calendar.page.as_ref()?;
        let mut form = form(page, Some(a.clone()));
        form.who = Some(calendar_ui::attendee(&a.who));
        let info = match &a.who {
            Who::Patient(p) => p
                .birth_date
                .map_or(String::new(), |d| format!("geb. {}", german(d))),
            Who::Contact(_) => "Ohne Akte".into(),
            _ => String::new(),
        };
        app.calendar.booking = Some(form);
        Some(info)
    });
    let Some(info) = opened else { return };
    let only_note = !a.state.is_open();
    // A series: the change can reach the later dates as well.
    let reach = a.series.as_ref().and_then(|_| {
        let all =
            attempt(|s, _| s.series_reach(&a.reference(), openprax_app::Scope::ThisAndFollowing));
        all.ok().map(|all| all.len())
    });
    b.set_scope_all(false);
    b.set_scope_count(reach.map_or(0, |n| i32::try_from(n).unwrap_or(0)));
    b.set_editing(true);
    b.set_only_note(only_note);
    b.set_title(
        if only_note {
            "Notiz ändern"
        } else {
            "Termin ändern"
        }
        .into(),
    );
    if a.who == Who::Nobody {
        b.set_mode("blocked".into());
        b.set_blocked_title(a.data.title.clone().into());
    } else {
        b.set_mode("chosen".into());
        b.set_person(a.who.label().into());
        b.set_person_info(info.into());
    }
    show_choices(ui);
    fill_from(ui, &a.data);
    refresh(ui);
    ui.global::<Calendar>().set_panel_open(false);
    b.set_open(true);
}

fn show_choices(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let lists = with_form(|f| {
        let list = |none: Option<&str>, names: &[String]| -> ModelRc<SharedString> {
            let names = names.iter().map(String::as_str);
            model(none.into_iter().chain(names).map(Into::into).collect())
        };
        (
            list(Some("Ohne Art"), &f.names.types),
            list(None, &f.names.persons),
            list(Some("Ohne Raum"), &f.names.rooms),
        )
    });
    if let Some((types, persons, rooms)) = lists {
        b.set_types(types);
        b.set_persons(persons);
        b.set_rooms(rooms);
    }
}

fn fill_from_base(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let Some(base) = with_form(|f| f.base.clone()) else {
        return;
    };
    b.set_day(german(base.day).into());
    b.set_start(base.start.map_or(String::new(), clock).into());
    b.set_length(USUAL_MINUTES.to_string().into());
    b.set_type_index(0);
    b.set_person_index(count(base.person));
    b.set_room_index(count(base.room));
}

fn fill_from(ui: &AppWindow, data: &AppointmentData) {
    let b = ui.global::<Booking>();
    let places = with_form(|f| {
        let room = data.room.as_ref();
        let kind = data.type_id.as_ref();
        (
            f.persons.iter().position(|id| *id == data.person),
            room.and_then(|r| f.rooms.iter().position(|id| id == r)),
            kind.and_then(|t| f.types.iter().position(|(id, _)| id == t)),
        )
    });
    let (person, room, kind) = places.unwrap_or_default();
    b.set_day(german(data.day).into());
    b.set_start(clock(data.time.start()).into());
    b.set_length(data.time.minutes().to_string().into());
    b.set_type_index(kind.map_or(0, |i| count(i + 1)));
    b.set_person_index(person.map_or(0, count));
    b.set_room_index(room.map_or(0, |i| count(i + 1)));
    b.set_note(data.note.clone().into());
}

/// Closes the form and takes everything out of it.
pub fn clear(ui: &AppWindow) {
    with_app(|app| {
        app.calendar.booking = None;
        if let Some(p) = &mut app.calendar.page
            && p.moving.is_none()
        {
            p.ghost = None;
        }
    });
    let b = ui.global::<Booking>();
    b.set_open(false);
    b.set_editing(false);
    b.set_only_note(false);
    b.set_mode("search".into());
    b.set_hits(ModelRc::default());
    b.set_hit(-1);
    b.set_questions(ModelRc::default());
    b.set_conflicts(ModelRc::default());
    b.set_can_reopen(false);
    appointment_series_ui::clear(ui);
    b.set_types(ModelRc::default());
    b.set_persons(ModelRc::default());
    b.set_rooms(ModelRc::default());
    for set in [
        Booking::set_line,
        Booking::set_query,
        Booking::set_person,
        Booking::set_person_info,
        Booking::set_contact_name,
        Booking::set_contact_phone,
        Booking::set_blocked_title,
        Booking::set_day,
        Booking::set_day_name,
        Booking::set_start,
        Booking::set_length,
        Booking::set_end_text,
        Booking::set_note,
        Booking::set_error,
    ] {
        set(&b, "".into());
    }
}

pub fn close(ui: &AppWindow) {
    if with_form(|_| ()).is_some() {
        clear(ui);
        calendar_ui::show(ui);
    }
}

/// Esc: the calendar goes back to where it was.
pub fn cancel(ui: &AppWindow) {
    with_app(|app| {
        let state = &mut app.calendar;
        if let (Some(page), Some(form)) = (&mut state.page, &state.booking) {
            page.cursor = form.before.clone();
        }
    });
    clear(ui);
    calendar_ui::show(ui);
    calendar_ui::focus(ui);
}

// --- The line ----------------------------------------------------------------

pub(crate) fn today() -> Option<Date> {
    with_app(|app| app.calendar.page.as_ref().map(|p| p.data.now.0))
}

/// The line fills the fields. A field that was changed by hand keeps its value
/// until the line says something new about it.
fn line_edited(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let Some(today) = today() else { return };
    let text = b.get_line();
    let Some((old, new, base)) = with_form(|f| {
        let new = quick_line::read(&text, &f.names, today);
        let old = std::mem::replace(&mut f.line, new.clone());
        for (part, changed) in [
            (Part::Day, old.day != new.day),
            (Part::Start, old.start != new.start),
            (Part::Length, old.minutes != new.minutes),
            (Part::Type, old.type_index != new.type_index),
            (Part::Person, old.person != new.person),
            (Part::Room, old.room != new.room),
        ] {
            if changed {
                f.by_hand.remove(&part);
            }
        }
        (old, new, f.base.clone())
    }) else {
        return;
    };
    let questions = new.questions.iter().map(|(_, q)| q.into()).collect();
    b.set_questions(model(questions));
    if old.day != new.day {
        b.set_day(german(new.day.unwrap_or(base.day)).into());
    }
    if old.start != new.start {
        let start = new.start.or(base.start);
        b.set_start(start.map_or(String::new(), clock).into());
    }
    if old.type_index != new.type_index {
        b.set_type_index(new.type_index.map_or(0, |i| count(i + 1)));
    }
    if old.person != new.person {
        b.set_person_index(count(new.person.unwrap_or(base.person)));
    }
    if old.room != new.room {
        b.set_room_index(new.room.map_or(count(base.room), |i| count(i + 1)));
    }
    show_length(ui);
    if old.who != new.who {
        who_typed(ui, &new.who);
    }
    refresh(ui);
}

/// What the line says, or else the type; not if a number was typed below.
fn show_length(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let minutes = with_form(|f| {
        if f.by_hand.contains(&Part::Length) {
            return None;
        }
        let of_type = usize::try_from(b.get_type_index() - 1)
            .ok()
            .and_then(|i| f.types.get(i))
            .map(|(_, minutes)| *minutes);
        Some(f.line.minutes.or(of_type).unwrap_or(USUAL_MINUTES))
    });
    if let Some(minutes) = minutes.flatten() {
        b.set_length(minutes.to_string().into());
    }
}

fn field_edited(ui: &AppWindow, field: &str) {
    let part = match field {
        "day" => Part::Day,
        "start" => Part::Start,
        "length" => Part::Length,
        "type" => Part::Type,
        "person" => Part::Person,
        _ => Part::Room,
    };
    let answered = with_form(|f| {
        f.by_hand.insert(part);
        // The field answers what the line left open.
        f.line.questions.retain(|(p, _)| *p != part);
        let left = f.line.questions.iter().map(|(_, q)| q.into()).collect();
        (left, f.change.is_none())
    });
    let Some((questions, new)) = answered else {
        return;
    };
    let b = ui.global::<Booking>();
    b.set_questions(model(questions));
    if part == Part::Type && new {
        show_length(ui);
    }
    refresh(ui);
}

/// A slot of the calendar was chosen while the form is open.
pub fn slot_picked(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    if !b.get_open() || b.get_only_note() {
        return;
    }
    let place = with_app(|app| {
        let state = &mut app.calendar;
        let (page, form) = (state.page.as_ref()?, state.booking.as_mut()?);
        let (day, start, person) = page.target();
        form.by_hand.extend([Part::Day, Part::Start]);
        let answered = |p: Part| matches!(p, Part::Day | Part::Start);
        form.line.questions.retain(|(p, _)| !answered(*p));
        let person = person.and_then(|id| form.persons.iter().position(|p| *p == id));
        if person.is_some() {
            form.by_hand.insert(Part::Person);
        }
        let questions: Vec<SharedString> =
            form.line.questions.iter().map(|(_, q)| q.into()).collect();
        Some((day, start, person, questions))
    });
    let Some((day, start, person, questions)) = place else {
        return;
    };
    b.set_day(german(day).into());
    b.set_start(clock(start).into());
    if let Some(person) = person {
        b.set_person_index(count(person));
    }
    b.set_questions(model(questions));
    refresh(ui);
    // Typing goes on where it was.
    b.set_focus_request(b.get_focus_request() + 1);
}

// --- For whom ----------------------------------------------------------------

/// The name in the line. One patient who fits is chosen: name and birth date
/// can be seen before Enter.
fn who_typed(ui: &AppWindow, who: &str) {
    let b = ui.global::<Booking>();
    if b.get_mode() == "blocked" {
        return b.set_blocked_title(who.into());
    }
    if who.is_empty()
        && let Some(given) = with_form(|f| f.given.clone()).flatten()
    {
        return take(ui, given);
    }
    b.set_mode("search".into());
    b.set_query(who.into());
    if search(ui, who) == Some(true) {
        pick(ui, 0);
    }
}

/// Fills the list of persons. Returns whether exactly one patient fits.
fn search(ui: &AppWindow, query: &str) -> Option<bool> {
    let b = ui.global::<Booking>();
    b.set_error("".into());
    let query = query.trim().to_owned();
    let found = attempt(|s, state| {
        let mut hits = Vec::new();
        let mut total = 0;
        if !query.is_empty() {
            let patients = s.search_patients(&query, PATIENT_LIMIT)?;
            total = patients.total;
            let today = patients_ui::today();
            hits.extend(patients.hits.into_iter().map(|h| Hit {
                who: NewAttendee::Patient(h.id),
                info: format!(
                    "{} · Nr. {}",
                    patients_ui::born_and_status(&h, today),
                    h.patient_no
                ),
                name: h.display_name,
            }));
            let contacts = s.contacts()?;
            let known = contacts.into_iter().filter(|c| fits(c, &query));
            hits.extend(known.take(CONTACT_LIMIT).map(|c| Hit {
                who: NewAttendee::Contact(c.id),
                info: joined_phone(&c.data.phone),
                name: c.data.name,
            }));
        }
        if let Some(form) = &mut state.booking {
            form.who = None;
            form.hits.clone_from(&hits);
        }
        Ok((hits, total))
    });
    match found {
        Ok((hits, total)) => {
            // More than are shown: say so instead of hiding them.
            let one = total == 1 && hits.len() == 1;
            b.set_hit(if hits.len() == 1 { 0 } else { -1 });
            let more = total.saturating_sub(PATIENT_LIMIT);
            b.set_more_hits(count(more));
            let row = |h: Hit| PersonHit {
                name: h.name.into(),
                info: h.info.into(),
            };
            b.set_hits(model(hits.into_iter().map(row).collect()));
            Some(one)
        }
        Err(e) => {
            b.set_error(e.into());
            None
        }
    }
}

fn joined_phone(phone: &str) -> String {
    if phone.is_empty() {
        "Ohne Akte".into()
    } else {
        format!("Ohne Akte · Telefon {phone}")
    }
}

/// Every word begins a word of the name, or is a part of the phone number.
fn fits(contact: &Contact, query: &str) -> bool {
    let name = search_key(&contact.data.name);
    let digits = |text: &str| -> String { text.chars().filter(char::is_ascii_digit).collect() };
    let phone = digits(&contact.data.phone);
    search_key(query).split_whitespace().all(|word| {
        let number = digits(word);
        name.split_whitespace().any(|part| part.starts_with(word))
            || (number.len() >= 4 && phone.contains(&number))
    })
}

fn move_hit(ui: &AppWindow, by: i32) {
    let b = ui.global::<Booking>();
    let hits = with_form(|f| count(f.hits.len())).unwrap_or(0);
    b.set_hit((b.get_hit() + by).clamp(0, (hits - 1).max(0)));
}

fn pick(ui: &AppWindow, i: i32) {
    let hit = with_form(|f| {
        let hit = f.hits.get(index(i))?.clone();
        if f.line.who.is_empty() {
            f.given = Some(hit.clone());
        }
        Some(hit)
    });
    if let Some(hit) = hit.flatten() {
        take(ui, hit);
        refresh(ui);
    }
}

/// The appointment is for this one.
fn take(ui: &AppWindow, hit: Hit) {
    let b = ui.global::<Booking>();
    with_form(|f| f.who = Some(hit.who));
    b.set_person(hit.name.into());
    b.set_person_info(hit.info.into());
    b.set_mode("chosen".into());
    b.set_error("".into());
    b.set_hits(ModelRc::default());
}

fn other_person(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    with_form(|f| f.given = None);
    if b.get_mode() == "contact" && b.get_query().is_empty() {
        b.set_query(b.get_contact_name());
    }
    b.set_mode("search".into());
    let query = b.get_query();
    search(ui, &query);
    refresh(ui);
    b.set_query_request(b.get_query_request() + 1);
}

/// What was typed goes into the two fields: digits are the phone number.
fn without_record(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let data = typed_contact(&b.get_query());
    b.set_contact_name(data.name.into());
    b.set_contact_phone(data.phone.into());
    b.set_mode("contact".into());
    with_form(|f| (f.who, f.given) = (None, None));
    b.set_error("".into());
    refresh(ui);
}

fn typed_contact(text: &str) -> ContactData {
    let is_phone = |word: &&str| {
        let digits = word.chars().filter(char::is_ascii_digit).count();
        digits > 0
            && word
                .chars()
                .all(|c| c.is_ascii_digit() || "+/-()".contains(c))
    };
    let (phone, name): (Vec<&str>, Vec<&str>) = text.split_whitespace().partition(is_phone);
    ContactData {
        name: name
            .iter()
            .map(|w| capital(w))
            .collect::<Vec<_>>()
            .join(" "),
        phone: phone.join(" "),
    }
}

/// Words that belong to the surname after them.
const SMALL: [&str; 9] = ["von", "van", "vom", "zu", "zur", "de", "der", "den", "di"];

/// „müller“ typed in a hurry becomes „Müller“; „von“ stays small.
fn capital(word: &str) -> String {
    let mut letters = word.chars();
    match letters.next() {
        Some(first) if !SMALL.contains(&word) => first.to_uppercase().chain(letters).collect(),
        _ => word.to_owned(),
    }
}

/// Surname and given names: „Müller, Anna“, or „Anna Müller“.
pub fn split_name(name: &str) -> (String, String) {
    let name = name.trim();
    if let Some((surname, given)) = name.split_once(',') {
        return (surname.trim().to_owned(), given.trim().to_owned());
    }
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut first = words.len().saturating_sub(1);
    while first > 0 && SMALL.contains(&words[first - 1]) {
        first -= 1;
    }
    (words[first..].join(" "), words[..first].join(" "))
}

/// To the form for a new patient. The appointment waits.
fn new_patient(ui: &AppWindow) {
    let data = typed_contact(&ui.global::<Booking>().get_query());
    calendar_ui::create_record(ui, Waiting::Booking, &data);
}

fn status_of(id: PatientId) -> Option<openprax_app::PatientStatus> {
    let today = patients_ui::today();
    attempt(|s, _| s.patient_status(id, today))
        .ok()
        .map(|(status, _)| status)
}

/// The appointment is for this patient: back from there, or from the card.
pub fn choose_patient(ui: &AppWindow, id: PatientId, data: &MasterData) {
    let hit = Hit {
        who: NewAttendee::Patient(id),
        name: format!("{}, {}", data.surname, data.given_names),
        info: patients_ui::with_status(born(data.birth_date), status_of(id)),
    };
    if with_form(|f| f.given = Some(hit.clone())).is_none() {
        return; // nobody to make appointments with yet
    }
    take(ui, hit);
    refresh(ui);
}

fn set_blocked(ui: &AppWindow, blocked: bool) {
    let b = ui.global::<Booking>();
    if blocked {
        let who = with_form(|f| f.line.who.clone()).unwrap_or_default();
        b.set_blocked_title(typed_contact(&who).name.into());
        b.set_mode("blocked".into());
        with_form(|f| (f.who, f.given) = (None, None));
        refresh(ui);
    } else {
        other_person(ui);
    }
}

// --- Checking and saving ------------------------------------------------------

/// Whom and what the fields say, or what is missing.
pub(crate) fn collect(ui: &AppWindow) -> Result<(NewAttendee, AppointmentData), String> {
    let b = ui.global::<Booking>();
    let today = today().ok_or("Der Kalender ist nicht geöffnet.")?;
    let open = with_form(|f| f.line.questions.first().map(|(_, q)| q.clone()));
    if let Some(question) = open.flatten() {
        return Err(question);
    }
    let data = data(ui, today)?;
    let who = with_form(|f| f.who.clone()).flatten();
    let who = match b.get_mode().as_str() {
        "blocked" => NewAttendee::Nobody,
        "contact" => {
            let name = b.get_contact_name().trim().to_owned();
            if name.is_empty() {
                return Err("Bitte den Namen eingeben.".into());
            }
            let phone = b.get_contact_phone().trim().to_owned();
            NewAttendee::NewContact(ContactData { name, phone })
        }
        _ => who.ok_or_else(|| missing_person(ui))?,
    };
    Ok((who, data))
}

fn missing_person(ui: &AppWindow) -> String {
    let b = ui.global::<Booking>();
    let hits = with_form(|f| f.hits.len()).unwrap_or(0);
    if b.get_query().trim().is_empty() {
        "Für wen ist der Termin? Bitte den Namen eingeben."
    } else if hits == 0 {
        "Niemand gefunden. Bitte neu anlegen oder nur Name und Telefon eintragen."
    } else {
        "Mehrere Personen passen. Bitte mit ↓ und Enter auswählen."
    }
    .into()
}

/// The practitioner and the room that the fields say, for a search that does not
/// care about the day yet.
pub(crate) fn person_and_room(ui: &AppWindow) -> Result<(String, Option<String>), String> {
    let b = ui.global::<Booking>();
    let (person, room) = (index(b.get_person_index()), index(b.get_room_index() - 1));
    with_form(|f| {
        let person = f.persons.get(person).cloned();
        Ok((
            person.ok_or("Bitte auswählen, bei wem der Termin ist.")?,
            f.rooms.get(room).cloned(),
        ))
    })
    .unwrap_or_else(|| Err("Das Formular ist nicht mehr geöffnet.".into()))
}

/// Day, time and place, whoever it is for.
fn data(ui: &AppWindow, today: Date) -> Result<AppointmentData, String> {
    let b = ui.global::<Booking>();
    let day = parse_day(&b.get_day(), today, Towards::Future)?;
    let start = parse_clock(&b.get_start())?;
    let minutes = parse_length(&b.get_length())?;
    let time = TimeRange::lasting(start, minutes)
        .ok_or("Der Termin würde erst nach Mitternacht enden.")?;
    let (kind, person, room) = (
        index(b.get_type_index() - 1),
        index(b.get_person_index()),
        index(b.get_room_index() - 1),
    );
    let blocked = b.get_mode() == "blocked";
    with_form(|f| {
        let person = f.persons.get(person).cloned();
        Ok(AppointmentData {
            person: person.ok_or("Bitte auswählen, bei wem der Termin ist.")?,
            room: f.rooms.get(room).cloned(),
            day,
            time,
            type_id: f.types.get(kind).map(|(id, _)| id.clone()),
            title: if blocked {
                b.get_blocked_title().trim().to_owned()
            } else {
                String::new()
            },
            note: b.get_note().trim().to_owned(),
        })
    })
    .unwrap_or_else(|| Err("Das Formular ist nicht mehr geöffnet.".into()))
}

/// Shows what the fields mean: the day in words, the end, conflicts, and the
/// place in the calendar.
pub fn refresh(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let Some(today) = today().filter(|_| with_form(|_| ()).is_some()) else {
        return;
    };
    appointment_series_ui::void_if_changed(ui);
    appointment_series_ui::void_search_if_changed(ui);
    let day = parse_day(&b.get_day(), today, Towards::Future);
    let name = day.as_ref().map_or(String::new(), |d| long_day(*d));
    b.set_day_name(name.into());
    let data = data(ui, today);
    let end = data.as_ref().map_or(String::new(), |d| {
        format!("bis {} Uhr", clock(d.time.end()))
    });
    b.set_end_text(end.into());
    // A series has the hints of every date in its preview.
    let against = match &data {
        Ok(d) if !b.get_series_on() => hints(ui, d),
        _ => Against::default(),
    };
    b.set_can_reopen(against.treatment_ended && ui.get_can_write_clinical());
    b.set_conflicts(model(against.shown().into_iter().map(Into::into).collect()));
    with_form(|f| f.seen_hints = against.texts);
    with_app(|app| {
        let form = app.calendar.booking.as_ref();
        let Some(page) = &mut app.calendar.page else {
            return;
        };
        let title = b.get_person();
        let (blocked, contact) = (b.get_blocked_title(), b.get_contact_name());
        // An appointment that stays where it is has its block already.
        let stays = |d: &&AppointmentData| form.is_some_and(|f| f.stays(d));
        page.ghost = data.as_ref().ok().filter(|d| !stays(d)).map(|d| Ghost {
            day: d.day,
            time: d.time,
            person: Some(d.person.clone()),
            room: d.room.clone(),
            text: match b.get_mode().as_str() {
                "blocked" if blocked.is_empty() => "Sperrzeit".into(),
                "blocked" => blocked.into(),
                "chosen" if page.stock.hide_names => openprax_app::initials(&title),
                "chosen" => title.into(),
                "contact" if !contact.is_empty() && page.stock.hide_names => {
                    openprax_app::initials(&contact)
                }
                "contact" if !contact.is_empty() => contact.into(),
                _ => "Neuer Termin".into(),
            },
        });
        // The calendar shows the day that is being talked about.
        if let Ok(day) = day {
            page.cursor.day = day;
        }
        if let Ok(d) = &data {
            page.cursor.minute = d.time.start();
            page.cursor.resource = Some(d.person.clone());
        }
    });
    calendar_ui::show(ui);
}

/// Whether a change reaches the later appointments of the series as well.
fn scope_all(ui: &AppWindow) -> bool {
    let b = ui.global::<Booking>();
    b.get_scope_all() && b.get_scope_count() > 1
}

/// What speaks against it. Nothing if an appointment stays where it is. If the
/// change reaches the later ones of a series, theirs are looked at too.
fn hints(ui: &AppWindow, data: &AppointmentData) -> Against {
    if with_form(|f| f.stays(data)) != Some(false) {
        return Against::default();
    }
    let (old, who) = with_form(|f| (f.change.clone(), f.who.clone())).unwrap_or_default();
    let who = who.unwrap_or(NewAttendee::Nobody);
    let plan = match &old {
        Some(a) => calendar_ui::plan(a, data, scope_all(ui)),
        None => Ok(Vec::new()),
    };
    let found = match plan {
        Ok(plan) if !plan.is_empty() => {
            let (datas, refs): (Vec<_>, Vec<_>) = plan.into_iter().map(|(r, d)| (d, r)).unzip();
            calendar_ui::hints_for(&who, &datas, &refs)
        }
        Ok(_) => calendar_ui::hints(&who, data, &[]),
        Err(e) => Err(e),
    };
    match found {
        Ok(hints) => hints,
        Err(e) => {
            ui.global::<Booking>().set_error(e.into());
            Against::default()
        }
    }
}

/// The patient comes again after the end of the treatment: the end is taken
/// back, which also stops the retention period. The appointment is not saved yet.
fn reopen(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let Some(NewAttendee::Patient(patient)) = with_form(|f| f.who.clone()).flatten() else {
        return;
    };
    match attempt(|s, _| s.set_treatment_end(patient, None)) {
        Ok(_) => {
            b.set_error("".into());
            records_ui::refresh_due(ui);
            refresh(ui);
            b.set_confirm_request(b.get_confirm_request() + 1);
        }
        Err(e) => b.set_error(e.into()),
    }
}

/// Enter saves if nothing speaks against it. Otherwise the button that says so
/// gets the focus, and the next Enter is a decision (`force`).
fn save(ui: &AppWindow, force: bool) {
    let b = ui.global::<Booking>();
    b.set_error("".into());
    if b.get_mode() == "search" && b.get_hit() >= 0 {
        return pick(ui, b.get_hit());
    }
    if appointment_series_ui::save(ui, force) {
        return;
    }
    let (who, data) = match collect(ui) {
        Ok(all) => all,
        Err(e) => return b.set_error(e.into()),
    };
    // The comparison is with the complete hints, not with what is shown of them.
    let now = hints(ui, &data);
    let seen = with_form(|f| std::mem::replace(&mut f.seen_hints, now.texts.clone()));
    let same = seen.as_ref() == Some(&now.texts);
    let none = now.texts.is_empty();
    b.set_conflicts(model(now.shown().into_iter().map(Into::into).collect()));
    let decided = force && same;
    if !(none || decided) {
        return b.set_confirm_request(b.get_confirm_request() + 1);
    }
    let change = with_form(|f| f.change.clone()).flatten();
    let plan = match &change {
        Some(a) => calendar_ui::plan(a, &data, scope_all(ui)),
        None => Ok(Vec::new()),
    };
    let saved = plan.and_then(|plan| {
        attempt(|s, _| {
            if let Some(a) = &change {
                s.change_appointments(&plan, calendar_ui::now())?;
                return Ok((a.id.clone(), plan.len().saturating_sub(1)));
            }
            let ids = s.book_appointments(&who, std::slice::from_ref(&data), calendar_ui::now())?;
            Ok((ids.into_iter().next().unwrap_or_default(), 0))
        })
    });
    match saved {
        Ok((id, also)) => saved_as(ui, &id, &data, change.is_some(), also),
        Err(e) => refused(ui, &e),
    }
}

/// Shows the appointment in the calendar, and says it as it can be repeated on
/// the phone.
fn saved_as(ui: &AppWindow, id: &str, data: &AppointmentData, changed: bool, also: usize) {
    clear(ui);
    with_app(|app| {
        if let Some(p) = &mut app.calendar.page {
            p.cursor = Cursor {
                day: data.day,
                minute: data.time.start(),
                resource: Some(data.person.clone()),
                pick: Some(id.to_owned()),
            };
        }
    });
    calendar_ui::reload(ui);
    let text = with_app(|app| {
        let page = app.calendar.page.as_ref()?;
        let a = page.find(id)?;
        let what = if changed { "Geändert" } else { "Eingetragen" };
        let place = place_of(a, &page.stock);
        let more = match also {
            0 => String::new(),
            n => format!(" Dazu {n} spätere Termine der Serie."),
        };
        Some(format!("{what}: {}, {place}.{more}", page.stock.who(a)))
    });
    calendar_ui::say(ui, &text.unwrap_or_default(), false);
    calendar_ui::focus(ui);
}

/// The input stays. If somebody else was faster, the form says what holds now,
/// and saving again replaces it knowingly.
fn refused(ui: &AppWindow, error: &str) {
    let b = ui.global::<Booking>();
    let change = with_form(|f| f.change.clone()).flatten();
    let newest = change.as_ref().and_then(|a| {
        let all = attempt(|s, _| s.appointment_history(&a.id)).ok()?;
        all.into_iter().last().filter(|n| n.version != a.version)
    });
    let Some(newest) = newest else {
        return b.set_error(error.into());
    };
    let text = with_app(|app| {
        let page = app.calendar.page.as_mut()?;
        page.loaded = None;
        Some(format!(
            "{} hat diesen Termin inzwischen geändert. Jetzt gilt: {} ({}). Ihre Eingaben \
             stehen noch hier; „Speichern“ ersetzt den neuen Stand.",
            newest.author,
            place_of(&newest, &page.stock),
            crate::calendar_view::state_text(&newest),
        ))
    });
    b.set_only_note(!newest.state.is_open());
    with_form(|f| f.change = Some(newest));
    refresh(ui);
    b.set_error(text.unwrap_or_default().into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_typed_in_a_hurry_is_written_properly() {
        let c = typed_contact("weber 0171 5550142");
        assert_eq!(
            (c.name.as_str(), c.phone.as_str()),
            ("Weber", "0171 5550142")
        );
        let c = typed_contact("anna von der heide +49/171-55501");
        assert_eq!(
            (c.name.as_str(), c.phone.as_str()),
            ("Anna von der Heide", "+49/171-55501")
        );
        assert_eq!(typed_contact("özdemir").name, "Özdemir");
    }

    #[test]
    fn surname_and_given_names_are_told_apart() {
        let split = |name| split_name(name);
        let is = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(split("Weber"), is("Weber", ""));
        assert_eq!(split("Anna Maria Weber"), is("Weber", "Anna Maria"));
        assert_eq!(split("Weber, Anna Maria"), is("Weber", "Anna Maria"));
        assert_eq!(split("Anna von der Heide"), is("von der Heide", "Anna"));
        assert_eq!(split("von der Heide"), is("von der Heide", ""));
        assert_eq!(split(""), is("", ""));
    }

    #[test]
    fn a_person_without_a_record_is_found_by_name_or_number() {
        let contact = Contact {
            id: "1".into(),
            data: ContactData {
                name: "Anna Müller".into(),
                phone: "0171 / 555-0142".into(),
            },
        };
        for found in ["müll", "muller", "anna mü", "5550142", "müller 0171"] {
            assert!(fits(&contact, found), "{found}");
        }
        // Three digits fit half of all numbers.
        for not in ["üller", "berta", "müller 0172", "014"] {
            assert!(!fits(&contact, not), "{not}");
        }
    }
}
