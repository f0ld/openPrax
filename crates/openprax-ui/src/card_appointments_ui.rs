//! „Termine“ on the card (P5-16): what comes next, and what is not deleted yet.

use openprax_app::AppointmentView;
use openprax_domain::Permission;
use slint::{ComponentHandle, ModelRc};

use crate::billing_ui::model;
use crate::calendar_ui::{self, attempt, index, now};
use crate::calendar_view as view;
use crate::{AppWindow, CardAppointments, Records, calendar_paper_ui, patients_ui, with_app};

/// Shown without asking for more.
const NEXT: usize = 3;

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<CardAppointments>();
    let w = ui.as_weak();
    c.on_open(move |i| open(&w.unwrap(), i));
    let w = ui.as_weak();
    c.on_book(move || book(&w.unwrap()));
    let w = ui.as_weak();
    c.on_print(move || print(&w.unwrap()));
    let w = ui.as_weak();
    c.on_toggle_all(move || {
        with_app(|app| app.calendar.card.all = !app.calendar.card.all);
        refresh(&w.unwrap());
    });
}

/// The appointments of the open card, those that come next first.
#[derive(Default)]
pub struct OfCard {
    shown: Vec<AppointmentView>,
    all: bool,
}

/// Takes everything off the card.
pub fn clear(ui: &AppWindow) {
    with_app(|app| app.calendar.card = OfCard::default());
    let c = ui.global::<CardAppointments>();
    c.set_allowed(false);
    c.set_can_book(false);
    c.set_can_print(false);
    c.set_rows(ModelRc::default());
    c.set_info("".into());
    c.set_more("".into());
    c.set_message("".into());
}

pub fn card_opened(ui: &AppWindow) {
    clear(ui);
    refresh(ui);
}

pub fn refresh(ui: &AppWindow) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let c = ui.global::<CardAppointments>();
    let blocked = ui.global::<Records>().get_blocked();
    let read = attempt(|s, state| {
        let role = s.user().role;
        if !role.allows(Permission::ReadCalendar) {
            return Ok(None);
        }
        let stock = calendar_ui::stock(s, false)?;
        let here = stock.settings.zone.wall_clock(now());
        let all = s.patient_appointments(patient)?;
        let used = !stock.resources.is_empty();
        let (next, mut others): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|a| a.state.is_open() && (a.data.day, a.data.time.end()) > here);
        // The newest of those that are over comes first.
        others.reverse();
        let (coming, total) = (next.len(), next.len() + others.len());
        let mut shown = next;
        if state.card.all {
            shown.append(&mut others);
        } else {
            shown.truncate(NEXT);
        }
        let rows: Vec<_> = shown.iter().map(|a| view::card_row(a, &stock)).collect();
        state.card.shown = shown;
        let write = role.allows(Permission::WriteAppointments) && !blocked && !stock.without_own();
        let note = card_note(&stock, coming);
        Ok(Some((
            rows,
            coming,
            total,
            state.card.all,
            used,
            write,
            note,
        )))
    });
    match read {
        Ok(Some((rows, coming, total, all, used, write, info))) => {
            // A practice without practitioners does not use the calendar.
            c.set_allowed(used || total > 0);
            c.set_info(info.into());
            let more = if all {
                "Nur die nächsten zeigen".to_owned()
            } else if total > rows.len() {
                format!("Alle anzeigen ({total})")
            } else {
                String::new()
            };
            c.set_more(more.into());
            c.set_rows(model(rows));
            c.set_can_book(write);
            c.set_can_print(coming > 0 && write);
        }
        Ok(None) => c.set_allowed(false),
        Err(e) => {
            c.set_allowed(true);
            c.set_info(e.into());
        }
    }
}

/// What is said above the appointments. Whoever sees only their own is told
/// so, or an empty list would claim that there is nothing (E-18).
fn card_note(stock: &view::Stock, coming: usize) -> &'static str {
    match (stock.limited(), coming) {
        _ if stock.without_own() => calendar_ui::NO_OWN,
        (false, 0) => "Kein kommender Termin eingetragen.",
        (false, _) => "",
        (true, 0) => {
            "Kein kommender Termin in Ihrem Kalender. Termine bei anderen sehen Sie nicht."
        }
        (true, _) => "Nur die Termine in Ihrem Kalender.",
    }
}

fn open(ui: &AppWindow, i: i32) {
    let a = with_app(|app| app.calendar.card.shown.get(index(i)).cloned());
    if let Some(a) = a {
        calendar_ui::show_appointment(ui, &a);
    }
}

/// A new appointment for whose card it is.
fn book(ui: &AppWindow) {
    if ui.global::<Records>().get_blocked() {
        return;
    }
    if let Some((id, data)) = patients_ui::current_data() {
        calendar_ui::book_for(ui, id, &data);
    }
}

fn print(ui: &AppWindow) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let text = match calendar_paper_ui::print_slip_of(patient) {
        Ok(note) => note.to_owned(),
        Err(e) => e,
    };
    ui.global::<CardAppointments>().set_message(text.into());
}
