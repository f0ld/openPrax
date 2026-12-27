//! „Heute“ on the start page (P5-16): who comes, and the next step for each.
//! Only what the calendar would show, with the same rules for names.

use std::time::Duration;

use jiff::civil::Date;
use openprax_app::{AppointmentRef, AppointmentView, ResourceKind, Who};
use openprax_domain::calendar::AppointmentState as State;
use openprax_domain::typed::long_day;
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::billing_ui::model;
use crate::calendar_ui::{self, attempt, index, now};
use crate::calendar_view::{self as view, Row, count};
use crate::{
    ActionRow, AppWindow, Calendar, StepRow, Today, calendar_paper_ui, follow_up_ui, with_app,
};

/// How often it is read again while the start page is open: what is late
/// changes with the time.
const TICK: Duration = Duration::from_mins(1);

#[derive(Default)]
pub struct TodayState {
    shown: Vec<AppointmentView>,
    /// Also those of other practitioners, and those that are over.
    everybody: bool,
    earlier: bool,
    /// The last step, to take it back: the appointment, and the state before.
    undo: Option<(AppointmentRef, State)>,
    timer: slint::Timer,
}

pub fn wire(ui: &AppWindow) {
    let t = ui.global::<Today>();
    let w = ui.as_weak();
    t.on_key(move |name| key(&w.unwrap(), &name));
    let w = ui.as_weak();
    t.on_pick(move |i| choose(&w.unwrap(), i));
    let w = ui.as_weak();
    t.on_step(move |i, step| {
        let ui = w.unwrap();
        choose(&ui, i);
        set_state(&ui, &step);
    });
    let w = ui.as_weak();
    t.on_toggle_earlier(move || {
        with_app(|app| app.calendar.today.earlier = !app.calendar.today.earlier);
        refresh(&w.unwrap());
    });
    let w = ui.as_weak();
    t.on_toggle_people(move || {
        with_app(|app| app.calendar.today.everybody = !app.calendar.today.everybody);
        refresh(&w.unwrap());
    });
    let w = ui.as_weak();
    t.on_undo(move || undo(&w.unwrap()));
}

/// The start page is shown.
pub fn open(ui: &AppWindow) {
    refresh(ui);
    if !ui.global::<Today>().get_shown() {
        return;
    }
    follow_up_ui::show_due(ui);
    let w = ui.as_weak();
    with_app(|app| {
        let timer = &app.calendar.today.timer;
        timer.start(slint::TimerMode::Repeated, TICK, move || {
            if let Some(ui) = w.upgrade() {
                refresh(&ui);
            }
        });
    });
}

/// Another page is shown, or openPrax is locked: no name waits here.
pub fn clear(ui: &AppWindow) {
    with_app(|app| {
        let state = &mut app.calendar.today;
        state.timer.stop();
        state.shown.clear();
        state.undo = None;
    });
    let t = ui.global::<Today>();
    t.set_shown(false);
    t.set_rows(ModelRc::default());
    t.set_row(-1);
    t.set_can_undo(false);
    for set in [
        Today::set_title,
        Today::set_note,
        Today::set_earlier,
        Today::set_other_people,
        Today::set_message,
        Today::set_spoken,
    ] {
        set(&t, "".into());
    }
}

/// It is over, and nothing is left to do.
fn is_past(a: &AppointmentView, now: (Date, u16)) -> bool {
    let over = (a.data.day, a.data.time.end()) <= now;
    // Nobody ever says that a break is done.
    over && (!a.state.is_open() || a.who == Who::Nobody)
}

/// The steps that make sense now. Others are in the calendar.
fn steps(a: &AppointmentView, now: (Date, u16)) -> Vec<ActionRow> {
    if matches!(a.who, Who::Nobody | Who::Hidden) {
        return Vec::new();
    }
    let begun = (a.data.day, a.data.time.start()) <= now;
    let over = (a.data.day, a.data.time.end()) <= now;
    let wanted: &[&str] = match a.state {
        State::Planned if over => &["done", "missed"],
        State::Planned if begun => &["arrived", "done"],
        State::Planned => &["arrived"],
        State::Arrived => &["done"],
        _ => &[],
    };
    let button = |id: &&str| ActionRow {
        id: (*id).into(),
        text: match *id {
            "arrived" => "Angekommen",
            "done" => "Erledigt",
            _ => "Nicht erschienen",
        }
        .into(),
        primary: false,
    };
    wanted.iter().map(button).collect()
}

struct Read {
    title: String,
    note: String,
    rows: Vec<StepRow>,
    earlier: String,
    other_people: &'static str,
    used: bool,
}

/// Reads today again and draws it. The chosen appointment stays the same one.
pub fn refresh(ui: &AppWindow) {
    let t = ui.global::<Today>();
    let c = ui.global::<Calendar>();
    if !c.get_allowed() || ui.get_page() != "start" {
        return;
    }
    let (hide, write) = (c.get_hide_names(), c.get_can_write());
    let chosen = with_app(|app| {
        let shown = &app.calendar.today.shown;
        shown.get(index(t.get_row())).map(|a| a.id.clone())
    });
    match read(hide, write) {
        Ok(r) => {
            t.set_title(r.title.into());
            t.set_note(r.note.into());
            t.set_rows(model(r.rows));
            t.set_earlier(r.earlier.into());
            t.set_other_people(r.other_people.into());
            t.set_shown(r.used);
        }
        Err(e) => return say(ui, &e, true),
    }
    let row = with_app(|app| {
        let shown = &app.calendar.today.shown;
        let same = shown.iter().position(|a| Some(&a.id) == chosen.as_ref());
        // Otherwise the first one with something left to do.
        same.or_else(|| shown.iter().position(|a| a.state.is_open()))
    });
    t.set_row(row.map_or(-1, count));
    speak(ui);
}

fn read(hide: bool, write: bool) -> Result<Read, String> {
    attempt(|s, state| {
        let stock = calendar_ui::stock(s, hide)?;
        let state = &mut state.today;
        let me = s.user().id;
        let persons: Vec<_> = stock.active(ResourceKind::Person).collect();
        let mine = persons.iter().find(|r| r.data.user == Some(me));
        let only = mine
            .filter(|_| persons.len() > 1 && !state.everybody)
            .map(|r| r.id.clone());
        let day = stock.settings.zone.today(now());
        let data = s.calendar(day, day, now())?;
        let mut rows = Vec::new();
        let mut shown = Vec::new();
        let (mut past, mut left) = (0, 0);
        for row in view::rows(view::View::Day, day, only.as_deref(), &data) {
            let Row::Appointment(i) = row else { continue };
            let a = &data.appointments[i];
            left += usize::from(a.state.is_open() && a.who != Who::Nobody);
            if is_past(a, data.now) {
                past += 1;
                if !state.earlier {
                    continue;
                }
            }
            let mut line = view::list_row(&row, false, only.as_deref(), false, &stock, &data);
            let late = (a.data.day, a.data.time.end()) <= data.now
                && a.state.is_open()
                && a.who != Who::Nobody;
            if late {
                line.info = format!("noch offen · {}", line.info).into();
                line.label = format!("{}, noch offen", line.label).into();
            }
            rows.push(StepRow {
                row: line,
                note: "".into(),
                late,
                steps: model(if write { steps(a, data.now) } else { vec![] }),
            });
            shown.push(a.clone());
        }
        state.shown = shown;
        let closed = view::day_note(day, None, &data);
        let nothing = match (rows.is_empty(), past) {
            _ if stock.without_own() => calendar_ui::NO_OWN,
            (true, 0) if stock.limited() => "In Ihrem Kalender ist heute kein Termin eingetragen.",
            (true, 0) => "Heute ist kein Termin eingetragen.",
            (true, _) => "Für heute ist alles erledigt.",
            _ => "",
        };
        Ok(Read {
            title: match left {
                0 => format!("Heute, {}", long_day(day)),
                1 => format!("Heute, {} · noch 1 Termin", long_day(day)),
                n => format!("Heute, {} · noch {n} Termine", long_day(day)),
            },
            note: [closed.as_str(), nothing]
                .into_iter()
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
            earlier: match (past, state.earlier) {
                (0, _) => String::new(),
                (_, true) => "Vergangene ausblenden".into(),
                (n, false) => format!("Vergangene zeigen ({n})"),
            },
            other_people: match (mine.is_some() && persons.len() > 1, state.everybody) {
                (false, _) => "",
                (true, true) => "Nur meine Termine",
                (true, false) => "Alle Behandler",
            },
            used: !stock.resources.is_empty(),
            rows,
        })
    })
}

/// The last message can name somebody.
pub fn names_toggled(ui: &AppWindow) {
    say(ui, "", false);
    refresh(ui);
}

fn say(ui: &AppWindow, text: &str, is_error: bool) {
    let t = ui.global::<Today>();
    t.set_message(text.into());
    t.set_message_is_error(is_error);
    t.set_can_undo(false);
}

fn chosen(ui: &AppWindow) -> Option<AppointmentView> {
    let i = index(ui.global::<Today>().get_row());
    with_app(|app| app.calendar.today.shown.get(i).cloned())
}

fn choose(ui: &AppWindow, i: i32) {
    let last = with_app(|app| count(app.calendar.today.shown.len())) - 1;
    ui.global::<Today>().set_row(i.clamp(0, last.max(0)));
    speak(ui);
}

/// For the screen reader: which one is chosen.
fn speak(ui: &AppWindow) {
    let hide = ui.global::<Calendar>().get_hide_names();
    let text = chosen(ui).and_then(|a| {
        let stock = attempt(|s, _| calendar_ui::stock(s, hide)).ok()?;
        Some(view::spoken(&a, &stock))
    });
    let text: SharedString = text.unwrap_or_default().into();
    ui.global::<Today>().set_spoken(text);
}

fn key(ui: &AppWindow, name: &str) {
    let row = ui.global::<Today>().get_row();
    match name {
        "up" => choose(ui, row - 1),
        "down" => choose(ui, row + 1),
        "names" => ui.global::<Calendar>().invoke_toggle_names(),
        "open" => {
            if let Some(a) = chosen(ui)
                && !calendar_ui::open_card(ui, &a)
            {
                calendar_ui::show_appointment(ui, &a);
            }
        }
        step => set_state(ui, step),
    }
}

fn next(step: &str) -> State {
    match step {
        "arrived" => State::Arrived,
        "done" => State::Done,
        _ => State::Missed,
    }
}

fn set_state(ui: &AppWindow, step: &str) {
    let Some(a) = chosen(ui) else { return };
    let next = next(step);
    // The keys do what the buttons do.
    let at = attempt(|s, _| Ok(s.calendar_settings()?.zone.wall_clock(now())));
    let offered = at.is_ok_and(|at| {
        let when = (a.data.day, a.data.time.start());
        let someone = !matches!(a.who, Who::Nobody | Who::Hidden);
        someone && a.state.check_step(next, someone, when, at).is_ok()
    });
    if !offered || !ui.global::<Calendar>().get_can_write() {
        return say(ui, "Das passt nicht zum Stand dieses Termins.", true);
    }
    change(ui, &a.reference(), next, Some(a.state));
}

fn undo(ui: &AppWindow) {
    let last = with_app(|app| app.calendar.today.undo.take());
    if let Some((r, before)) = last {
        change(ui, &r, before, None);
    }
}

/// One step, which can be taken back if the state `before` is given. „Erledigt“
/// goes on to the services, for whoever records them.
fn change(ui: &AppWindow, r: &AppointmentRef, next: State, before: Option<State>) {
    let hide = ui.global::<Calendar>().get_hide_names();
    let changed = follow_up_ui::take_step(r, next, hide);
    refresh(ui);
    let further = changed.and_then(|(a, text)| {
        say(ui, &text, false);
        ui.global::<Today>().set_can_undo(before.is_some());
        with_app(|app| {
            app.calendar.today.undo = before.map(|before| (a.reference(), before));
        });
        calendar_paper_ui::keep_up_to_date(ui);
        follow_up_ui::go_on(ui, &a)
    });
    if let Err(e) = further {
        say(ui, &e, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar_view::tests::{MONDAY, appointment};

    fn ids(a: &AppointmentView, minute: u16) -> Vec<String> {
        let steps = steps(a, (MONDAY, minute));
        steps.iter().map(|s| s.id.to_string()).collect()
    }

    #[test]
    fn only_steps_that_make_sense_now() {
        // From ten to eleven.
        let mut a = appointment("a", MONDAY, 600, 60, "eva");
        assert_eq!(ids(&a, 570), ["arrived"], "early");
        assert_eq!(ids(&a, 600), ["arrived", "done"]);
        assert_eq!(ids(&a, 660), ["done", "missed"], "nobody has said a word");
        a.state = State::Arrived;
        assert_eq!(ids(&a, 570), ["done"]);
        for state in [State::Done, State::Missed, State::CancelledByPatient] {
            a.state = state;
            assert!(ids(&a, 660).is_empty(), "{state:?}");
        }
        a.state = State::Planned;
        for who in [Who::Nobody, Who::Hidden] {
            a.who = who;
            assert!(ids(&a, 660).is_empty());
        }
    }

    /// Every step that is offered can be taken.
    #[test]
    fn no_step_that_is_refused() {
        let mut a = appointment("a", MONDAY, 600, 60, "eva");
        for state in [State::Planned, State::Arrived] {
            a.state = state;
            for minute in [0, 599, 600, 630, 660, 1439] {
                for id in ids(&a, minute) {
                    let next = next(&id);
                    let when = (MONDAY, 600);
                    let step = a.state.check_step(next, true, when, (MONDAY, minute));
                    assert!(step.is_ok(), "{state:?} to {next:?} at {minute}");
                }
            }
        }
    }

    #[test]
    fn what_is_forgotten_stays_in_view() {
        let mut a = appointment("a", MONDAY, 600, 60, "eva");
        assert!(!is_past(&a, (MONDAY, 700)), "still open");
        a.state = State::Done;
        assert!(!is_past(&a, (MONDAY, 659)), "its time is not over");
        assert!(is_past(&a, (MONDAY, 660)));
        // A break has no state that anybody would change.
        a.state = State::Planned;
        a.who = Who::Nobody;
        assert!(is_past(&a, (MONDAY, 660)));
    }
}
