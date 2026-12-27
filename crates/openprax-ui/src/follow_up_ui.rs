//! „Nachbereitung“: what is left to do after appointments, and what „Erledigt“
//! leads to (P5-17, P5-20). Nothing is recorded or billed by itself
//! (REQ-CAL-11): the services of the type are filled in, the user saves them.

use std::rc::Rc;

use openprax_app::{AppError, AppointmentRef, AppointmentView, OpenEnd, Unfinished, Who};
use openprax_domain::calendar::{AppointmentState as State, claim_until};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::billing_ui::model;
use crate::calendar_ui::{self, attempt, index, now};
use crate::calendar_view::{self as view, Stock, count};
use crate::services_ui::{self, german};
use crate::{
    ActionRow, AppWindow, Calendar, FollowGroup, FollowUp, StepRow, calendar_paper_ui, with_app,
};

const PAGE: &str = "follow-up";
/// Rows per list. Whoever has more starts with these.
const LIMIT: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Nobody has said whether they took place.
    Open,
    /// Done, but not in the record.
    Unrecorded,
    Missed,
}

/// One list: its appointments, in the order of the rows.
struct Group {
    kind: Kind,
    shown: Vec<AppointmentView>,
}

#[derive(Default)]
pub struct FollowUpState {
    groups: Vec<Group>,
    /// Changed in place, so that the focus stays in the list.
    model: Rc<VecModel<FollowGroup>>,
    /// The last step, to take it back: the appointment, and the state before.
    undo: Option<(AppointmentRef, State)>,
}

pub fn wire(ui: &AppWindow) {
    let f = ui.global::<FollowUp>();
    let w = ui.as_weak();
    f.on_load(move || load(&w.unwrap()));
    let w = ui.as_weak();
    ui.global::<Calendar>()
        .on_follow_up(move || load(&w.unwrap()));
    let w = ui.as_weak();
    f.on_key(move |n, name| key(&w.unwrap(), index(n), &name));
    let w = ui.as_weak();
    f.on_pick(move |n, i| choose(&w.unwrap(), index(n), i));
    let w = ui.as_weak();
    f.on_step(move |n, i, step| {
        let ui = w.unwrap();
        choose(&ui, index(n), i);
        act(&ui, index(n), &step);
    });
    let w = ui.as_weak();
    f.on_undo(move || undo(&w.unwrap()));
}

fn load(ui: &AppWindow) {
    if !ui.global::<Calendar>().get_allowed() {
        return;
    }
    say(ui, "", false);
    ui.set_page(PAGE.into());
    refresh(ui);
}

/// Another page is shown, or openPrax is locked: no name waits here.
pub fn clear(ui: &AppWindow) {
    with_app(|app| app.calendar.follow_up = FollowUpState::default());
    let f = ui.global::<FollowUp>();
    f.set_groups(ModelRc::default());
    f.set_due("".into());
    say(ui, "", false);
}

/// The last message can name somebody.
pub fn names_toggled(ui: &AppWindow) {
    if ui.get_page() == PAGE {
        say(ui, "", false);
        refresh(ui);
    }
}

fn say(ui: &AppWindow, text: &str, is_error: bool) {
    let f = ui.global::<FollowUp>();
    f.set_message(text.into());
    f.set_message_is_error(is_error);
    f.set_can_undo(false);
}

// --- The start page ------------------------------------------------------------

/// Counts what is left of earlier days. Not every minute like the rest of the
/// start page: it changes when somebody does something about it.
pub fn show_due(ui: &AppWindow) {
    let due = match attempt(|s, _| s.open_end_counts(now())) {
        Ok((open, unrecorded)) => due_text(open, unrecorded),
        Err(e) => e,
    };
    ui.global::<FollowUp>().set_due(due.into());
}

/// „Von früheren Tagen: 3 Termine noch offen, 1 erledigter ohne Eintrag.“
fn due_text(open: usize, unrecorded: usize) -> String {
    let open_text = match open {
        0 => None,
        1 => Some("1 Termin noch offen".to_owned()),
        n => Some(format!("{n} Termine noch offen")),
    };
    let done_text = match (unrecorded, open) {
        (0, _) => None,
        (1, 0) => Some("1 erledigter Termin ohne Eintrag".to_owned()),
        (n, 0) => Some(format!("{n} erledigte Termine ohne Eintrag")),
        (1, _) => Some("1 erledigter ohne Eintrag".to_owned()),
        (n, _) => Some(format!("{n} erledigte ohne Eintrag")),
    };
    let parts: Vec<String> = open_text.into_iter().chain(done_text).collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!("Von früheren Tagen: {}.", parts.join(", "))
    }
}

// --- The page --------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Rights {
    write: bool,
    write_record: bool,
}

fn button(id: &str, text: &str) -> ActionRow {
    ActionRow {
        id: id.into(),
        text: text.into(),
        primary: false,
    }
}

/// The steps for a row. Enter does more: see [`act`].
fn steps(kind: Kind, a: &AppointmentView, can: Rights) -> Vec<ActionRow> {
    let mut out = Vec::new();
    match kind {
        Kind::Open if can.write => {
            out.push(button("done", "Erledigt"));
            out.push(button("missed", "Nicht erschienen"));
        }
        Kind::Unrecorded => match a.who {
            Who::Patient(_) if can.write_record => out.push(button("open", "Eintragen")),
            Who::Contact(_) if can.write => out.push(button("open", "Akte zuordnen")),
            _ => {}
        },
        Kind::Missed => {
            if can.write && a.held {
                out.push(button("release", "Nicht behalten"));
            } else if can.write {
                out.push(button("hold", "Behalten"));
            }
            if can.write_record && matches!(a.who, Who::Patient(_)) {
                out.push(button("note", "Vermerken"));
            }
        }
        Kind::Open => {}
    }
    out
}

/// `limited`: only the user's own calendar was looked at (E-18).
fn group(kind: Kind, total: usize, rows: Vec<StepRow>, limited: bool) -> FollowGroup {
    let (title, hint, empty) = match kind {
        Kind::Open => (
            "Noch offen",
            "Diese Termine sind vorbei. Haben sie stattgefunden? Enter öffnet den Termin im \
             Kalender, E heißt erledigt.",
            if limited {
                "In Ihrem Kalender ist kein früherer Termin offen."
            } else {
                "Es ist kein früherer Termin offen."
            },
        ),
        Kind::Unrecorded => (
            "Erledigt, aber nicht in der Karteikarte",
            "Von diesem Tag gibt es keinen Eintrag und keine Leistung. Wenn der Termin gelöscht \
             ist, wäre der Tag der Behandlung nicht mehr zu finden. Ein kurzer Eintrag genügt: \
             Was Sie von hier aus schreiben, bekommt das Datum des Termins.",
            if limited {
                "Zu jedem erledigten Termin in Ihrem Kalender gibt es einen Eintrag oder eine \
                 Leistung."
            } else {
                "Zu jedem erledigten Termin gibt es einen Eintrag oder eine Leistung."
            },
        ),
        Kind::Missed => (
            "Nicht erschienen und kurzfristig abgesagt",
            "„Behalten“ bewahrt einen Termin auf, wenn Sie eine Forderung daraus haben. Enter \
             öffnet den Termin im Kalender.",
            if limited {
                "In Ihrem Kalender wurde kein Termin versäumt oder kurzfristig abgesagt."
            } else {
                "Kein Termin wurde versäumt oder kurzfristig abgesagt."
            },
        ),
    };
    let left_out = total - rows.len();
    let more = match (left_out, kind) {
        (0, _) => String::new(),
        (n, Kind::Missed) => format!("{n} ältere sind hier nicht aufgeführt."),
        (n, _) => format!("{n} spätere sind hier nicht aufgeführt."),
    };
    FollowGroup {
        title: title.into(),
        hint: hint.into(),
        empty: if rows.is_empty() { empty } else { "" }.into(),
        rows: model(rows),
        more: more.into(),
        row: -1,
        spoken: "".into(),
    }
}

/// „Eingetragen am 01.03.2027 · wird am 16.09.2027 gelöscht“
fn missed_note(m: &openprax_app::MissedAppointment, stock: &Stock) -> String {
    let booked = german(stock.settings.zone.today(m.booked_at));
    let kept = if m.appointment.held {
        let until = german(claim_until(m.appointment.data.day));
        format!("wird behalten, längstens bis {until}")
    } else {
        format!("wird am {} gelöscht", german(m.deleted_on))
    };
    format!("Eingetragen am {booked} · {kept}")
}

/// Reads everything again and draws it. The chosen rows stay the same ones.
pub fn refresh(ui: &AppWindow) {
    if ui.get_page() != PAGE {
        return;
    }
    let c = ui.global::<Calendar>();
    let hide = c.get_hide_names();
    let can = Rights {
        write: c.get_can_write(),
        write_record: ui.get_can_write_clinical(),
    };
    let read = attempt(|s, state| {
        let stock = calendar_ui::stock(s, hide)?;
        let (open, unrecorded): (Vec<_>, Vec<_>) = s
            .open_ends(now())?
            .into_iter()
            .partition(|e| e.missing == Unfinished::State);
        let of_ends = |kind, ends: Vec<OpenEnd>| {
            let row = |e: OpenEnd| {
                let note = format!("Wird am {} gelöscht", german(e.deleted_on));
                (e.appointment, note)
            };
            (kind, ends.into_iter().map(row).collect::<Vec<_>>())
        };
        let missed = s.missed_appointments(now())?.into_iter();
        let missed = missed.map(|m| (missed_note(&m, &stock), m.appointment));
        let mut lists = vec![of_ends(Kind::Open, open)];
        // Who may not read entries learns nothing about them.
        if ui.global::<crate::Patients>().get_clinical_allowed() {
            lists.push(of_ends(Kind::Unrecorded, unrecorded));
        }
        lists.push((Kind::Missed, missed.map(|(note, a)| (a, note)).collect()));

        let state = &mut state.follow_up;
        let old = std::mem::take(&mut state.groups);
        for (n, (kind, list)) in lists.into_iter().enumerate() {
            let total = list.len();
            let (shown, notes): (Vec<_>, Vec<_>) = list.into_iter().take(LIMIT).unzip();
            let rows = shown.iter().zip(&notes).map(|(a, note)| {
                let steps = model(steps(kind, a, can));
                view::follow_row(a, note, steps, &stock)
            });
            let mut g = group(kind, total, rows.collect(), stock.limited());
            let before = state.model.row_data(n).map_or(0, |g| g.row);
            g.row = same_row(old.get(n), before, &shown);
            g.spoken = shown
                .get(index(g.row))
                .map(|a| view::spoken(a, &stock))
                .unwrap_or_default()
                .into();
            if n < state.model.row_count() {
                state.model.set_row_data(n, g);
            } else {
                state.model.push(g);
            }
            state.groups.push(Group { kind, shown });
        }
        Ok(state.model.clone())
    });
    match read {
        Ok(groups) => ui.global::<FollowUp>().set_groups(groups.into()),
        Err(e) => say(ui, &e, true),
    }
}

/// Where the chosen appointment is now. If it has left the list, the one after
/// it takes its place, so that one key after the other works. -1 only if there
/// are none.
fn same_row(old: Option<&Group>, before: i32, shown: &[AppointmentView]) -> i32 {
    let last = count(shown.len()) - 1;
    let id = old.and_then(|g| g.shown.get(index(before))).map(|a| &a.id);
    let same = shown.iter().position(|a| Some(&a.id) == id);
    same.map_or(before.clamp(last.min(0), last), count)
}

fn chosen(n: usize) -> Option<(Kind, AppointmentView)> {
    with_app(|app| {
        let state = &app.calendar.follow_up;
        let g = state.groups.get(n)?;
        let row = index(state.model.row_data(n)?.row);
        Some((g.kind, g.shown.get(row)?.clone()))
    })
}

fn choose(ui: &AppWindow, n: usize, i: i32) {
    let hide = ui.global::<Calendar>().get_hide_names();
    let stock = attempt(|s, _| calendar_ui::stock(s, hide));
    let changed = with_app(|app| {
        let state = &app.calendar.follow_up;
        let (g, mut row) = (state.groups.get(n)?, state.model.row_data(n)?);
        row.row = i.clamp(0, (count(g.shown.len()) - 1).max(0));
        let a = g.shown.get(index(row.row))?;
        row.spoken = view::spoken(a, stock.as_ref().ok()?).into();
        Some((state.model.clone(), row))
    });
    if let Some((model, row)) = changed {
        model.set_row_data(n, row);
    }
}

fn key(ui: &AppWindow, n: usize, name: &str) {
    let row = ui.global::<FollowUp>().get_groups().row_data(n);
    let row = row.map_or(0, |g| g.row);
    match name {
        "up" => choose(ui, n, row - 1),
        "down" => choose(ui, n, row + 1),
        "names" => ui.global::<Calendar>().invoke_toggle_names(),
        step => act(ui, n, step),
    }
}

fn act(ui: &AppWindow, n: usize, step: &str) {
    let Some((kind, a)) = chosen(n) else { return };
    let write = ui.global::<Calendar>().get_can_write();
    match (step, kind) {
        // For an entry; Strg+G there begins with the services of the type.
        ("open", Kind::Unrecorded) if calendar_ui::open_card(ui, &a) => {}
        ("open", _) => calendar_ui::show_appointment(ui, &a),
        ("done", Kind::Open) if write => change(ui, &a.reference(), State::Done, Some(a.state)),
        ("missed", Kind::Open) if write => change(ui, &a.reference(), State::Missed, Some(a.state)),
        ("hold" | "release", Kind::Missed) if write => hold(ui, &a, step == "hold"),
        ("note", Kind::Missed) => calendar_ui::note_in_record(ui, &a),
        _ => say(ui, "Das passt nicht zum Stand dieses Termins.", true),
    }
}

fn hold(ui: &AppWindow, a: &AppointmentView, held: bool) {
    let changed = attempt(|s, _| s.hold_appointment(&a.reference(), held));
    refresh(ui);
    match changed {
        Ok(()) if held => {
            let until = german(claim_until(a.data.day));
            say(
                ui,
                &format!("Der Termin wird behalten, längstens bis {until}."),
                false,
            );
        }
        Ok(()) => say(
            ui,
            "Der Termin wird wieder wie die anderen gelöscht.",
            false,
        ),
        Err(e) => say(ui, &e, true),
    }
}

fn undo(ui: &AppWindow) {
    let last = with_app(|app| app.calendar.follow_up.undo.take());
    if let Some((r, before)) = last {
        change(ui, &r, before, None);
    }
}

/// One step, which can be taken back if the state `before` is given. The list
/// stays open: whoever catches up has several.
fn change(ui: &AppWindow, r: &AppointmentRef, next: State, before: Option<State>) {
    let hide = ui.global::<Calendar>().get_hide_names();
    let changed = take_step(r, next, hide);
    refresh(ui);
    match changed {
        Ok((a, text)) => {
            say(ui, &text, false);
            ui.global::<FollowUp>().set_can_undo(before.is_some());
            with_app(|app| {
                app.calendar.follow_up.undo = before.map(|before| (a.reference(), before));
            });
            calendar_paper_ui::keep_up_to_date(ui);
        }
        Err(e) => say(ui, &e, true),
    }
}

// --- For „Heute“ and the calendar as well ------------------------------------------

/// One step for one appointment. Returns what it is now, and that in words:
/// „Muster, Max: erledigt.“
pub fn take_step(
    r: &AppointmentRef,
    next: State,
    hide_names: bool,
) -> Result<(AppointmentView, String), String> {
    attempt(|s, _| {
        s.set_appointment_state(std::slice::from_ref(r), next, None, now())?;
        let newest = s.appointment_history(&r.id)?.pop();
        let a = newest.ok_or(AppError::NotFound)?;
        let stock = calendar_ui::stock(s, hide_names)?;
        let mut text = format!("{}: {}.", stock.who(&a), view::state_text(&a));
        if a.state == State::Done && matches!(a.who, Who::Contact(_)) {
            text.push_str(" Nach einer Behandlung bitte im Kalender einer Akte zuordnen.");
        }
        Ok((a, text))
    })
}

/// After „Erledigt“: on to the services of that day, for whoever records them.
/// Returns whether the card was opened. With hidden names it is not: others can
/// see the screen, and nobody asked for a record (threat T40).
pub fn go_on(ui: &AppWindow, a: &AppointmentView) -> Result<bool, String> {
    if a.state != State::Done || ui.global::<Calendar>().get_hide_names() {
        return Ok(false);
    }
    let Some(proposal) = attempt(|s, _| s.services_to_record(a))? else {
        return Ok(false);
    };
    let opened = calendar_ui::open_card(ui, a);
    if opened {
        services_ui::propose(ui, a, &proposal);
    }
    Ok(opened)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar_view::tests::{MONDAY, appointment};

    #[test]
    fn a_count_only_if_there_is_something() {
        assert_eq!(due_text(0, 0), "");
        assert_eq!(due_text(1, 0), "Von früheren Tagen: 1 Termin noch offen.");
        assert_eq!(
            due_text(0, 1),
            "Von früheren Tagen: 1 erledigter Termin ohne Eintrag."
        );
        assert_eq!(
            due_text(3, 2),
            "Von früheren Tagen: 3 Termine noch offen, 2 erledigte ohne Eintrag."
        );
    }

    #[test]
    fn steps_for_those_who_may_take_them() {
        let ids = |kind, a: &AppointmentView, write, write_record| {
            let can = Rights {
                write,
                write_record,
            };
            let steps = steps(kind, a, can);
            steps.iter().map(|s| s.id.to_string()).collect::<Vec<_>>()
        };
        let mut a = appointment("a", MONDAY, 600, 60, "eva");
        assert_eq!(ids(Kind::Open, &a, true, false), ["done", "missed"]);
        assert_eq!(ids(Kind::Unrecorded, &a, true, true), ["open"]);
        assert_eq!(ids(Kind::Missed, &a, true, true), ["hold", "note"]);
        assert_eq!(ids(Kind::Missed, &a, true, false), ["hold"]);
        for kind in [Kind::Open, Kind::Unrecorded, Kind::Missed] {
            assert!(ids(kind, &a, false, false).is_empty(), "{kind:?}");
        }
        a.held = true;
        a.who = Who::Hidden;
        assert_eq!(ids(Kind::Missed, &a, true, true), ["release"]);
    }

    #[test]
    fn the_next_one_moves_up() {
        let list = |ids: &[&str]| -> Vec<AppointmentView> {
            let one = |id: &&str| appointment(id, MONDAY, 600, 60, "eva");
            ids.iter().map(one).collect()
        };
        let old = Group {
            kind: Kind::Open,
            shown: list(&["a", "b", "c"]),
        };
        let row = |before, now: &[&str]| same_row(Some(&old), before, &list(now));
        assert_eq!(row(1, &["b", "c"]), 0, "the same one, further up");
        assert_eq!(row(1, &["a", "c"]), 1, "c is the next one");
        assert_eq!(row(2, &["a", "b"]), 1, "there is none after it");
        assert_eq!(row(0, &[]), -1);
        assert_eq!(same_row(None, 0, &list(&["a"])), 0, "at first");
        assert_eq!(same_row(None, -1, &list(&["a"])), 0, "it was empty before");
    }
}
