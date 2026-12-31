//! „Wiederholen“ and „Freie Zeit suchen“ in the form „Termin“ (P5-14, P5-15).
//!
//! The interval and the number of dates are typed by the user and never
//! filled in (REQ-MDR-2). The preview shows every date with what speaks
//! against it; a date can be skipped or moved before saving. What was shown is
//! what is saved: if the fields change, the preview is void, and if something
//! in the calendar changes meanwhile, the session refuses and the user looks
//! again.

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};
use openprax_app::{AppointmentData, NewAttendee, SeriesLine};
use openprax_domain::calendar::{TimeRange, clock};
use openprax_domain::planning::{DayPart, FreeSearch};
use openprax_domain::typed::{Towards, long_day, parse_clock, parse_day, parse_length};
use slint::{ComponentHandle, Model, ModelRc, SharedString};

use crate::appointment_ui::{self, collect, today, with_form};
use crate::billing_ui::model;
use crate::calendar_page::Cursor;
use crate::calendar_ui::{self, attempt, hidden, put};
use crate::calendar_view::place_of;
use crate::services_ui::german;
use crate::{AppWindow, Booking, SeriesRow, with_app};

/// How far ahead the search for a free time looks.
const SEARCH_MONTHS: i32 = 6;
const FREE_TIMES: usize = 10;

/// The preview, with what the user decided about each date.
pub struct Draft {
    who: NewAttendee,
    lines: Vec<Line>,
    selected: usize,
    /// What the preview was made from. If the fields say something else now, it
    /// is void.
    from: String,
    /// What the user was told before „trotzdem“ counts: the dates with their
    /// hints, complete. Any change to the preview takes it back.
    asked: Option<Vec<String>>,
}

struct Line {
    shown: SeriesLine,
    skipped: bool,
}

/// The state of the search, kept with the form.
#[derive(Default)]
pub struct Search {
    days: [bool; 7],
    found: Vec<(Date, u16)>,
    /// What was asked. If the form says something else now, the times shown
    /// are for another question.
    from: Option<String>,
}

pub fn wire(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            b.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $($arg:ident),+) => {{
            let w = ui.as_weak();
            b.$set(move |$($arg),+| $f(&w.unwrap(), $($arg),+));
        }};
    }
    on!(on_series_toggled, toggled, on);
    on!(on_series_preview, preview);
    on!(on_series_pick, pick, i);
    on!(on_series_step, step, by);
    on!(on_series_move, move_selected);
    on!(on_series_skip, skip_selected);
    on!(on_free_toggled, free_toggled, on);
    on!(on_free_day, free_day, i, on);
    on!(on_free_search, free_search);
    on!(on_free_pick, free_pick, i);
}

/// Takes everything of the series and of the search out of the form.
pub fn clear(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    b.set_series_on(false);
    b.set_series_rows(ModelRc::default());
    b.set_series_row(0);
    b.set_series_skipped(false);
    b.set_series_summary("".into());
    b.set_free_on(false);
    b.set_free_part(0);
    b.set_free_rows(ModelRc::default());
    b.set_scope_all(false);
    b.set_scope_count(0);
    for set in [
        Booking::set_series_every,
        Booking::set_series_times,
        Booking::set_series_day,
        Booking::set_series_start,
        Booking::set_free_note,
    ] {
        set(&b, "".into());
    }
}

// --- Series ------------------------------------------------------------------

/// A whole number the user typed; nothing typed is 0, which the session
/// refuses with a question („Bitte angeben …“).
fn number(text: &str) -> Result<usize, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    if !text.chars().all(|c| c.is_ascii_digit()) {
        return Err("Bitte nur ganze Zahlen eingeben.".into());
    }
    // Too many digits are refused by the limits, not by this.
    Ok(text.parse().unwrap_or(usize::MAX))
}

fn signature(ui: &AppWindow, who: &NewAttendee, first: &AppointmentData) -> String {
    let b = ui.global::<Booking>();
    format!(
        "{who:?}|{first:?}|{}|{}",
        b.get_series_every(),
        b.get_series_times()
    )
}

fn toggled(ui: &AppWindow, on: bool) {
    if !on {
        with_form(|f| f.series = None);
        let b = ui.global::<Booking>();
        b.set_series_rows(ModelRc::default());
        b.set_conflicts(ModelRc::default());
    }
    appointment_ui::refresh(ui);
}

/// From the command palette: the open form asks for the dates of a series.
pub fn open_series(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    if b.get_open() && !b.get_editing() {
        b.set_series_on(true);
        toggled(ui, true);
    }
}

/// From the command palette: the open form shows the next free times.
pub fn open_free(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    if b.get_open() && !b.get_only_note() {
        b.set_free_on(true);
        free_toggled(ui, true);
    }
}

/// The fields were changed after the preview: it does not hold any more.
/// Returns whether it was void.
pub fn void_if_changed(ui: &AppWindow) -> bool {
    let Some(from) = with_form(|f| f.series.as_ref().map(|d| d.from.clone())).flatten() else {
        return false;
    };
    let now = collect(ui)
        .ok()
        .map(|(who, first)| signature(ui, &who, &first));
    if now.as_deref() == Some(from.as_str()) {
        return false;
    }
    with_form(|f| f.series = None);
    let b = ui.global::<Booking>();
    b.set_series_rows(ModelRc::default());
    b.set_series_summary("".into());
    b.set_conflicts(ModelRc::default());
    b.set_error("Die Eingaben haben sich geändert. Bitte die Vorschau noch einmal ansehen.".into());
    true
}

/// The times that were found are for the question that was asked.
pub fn void_search_if_changed(ui: &AppWindow) {
    let Some(from) = with_form(|f| f.search.from.clone()).flatten() else {
        return;
    };
    if question(ui) == from {
        return;
    }
    with_form(|f| {
        f.search.found.clear();
        f.search.from = None;
    });
    let b = ui.global::<Booking>();
    b.set_free_rows(ModelRc::default());
    b.set_free_note("Die Eingaben haben sich geändert. Bitte noch einmal suchen.".into());
}

/// What the search is about, to tell whether the result still fits.
fn question(ui: &AppWindow) -> String {
    let b = ui.global::<Booking>();
    let days = with_form(|f| f.search.days).unwrap_or_default();
    format!(
        "{:?}|{}|{}|{days:?}",
        appointment_ui::person_and_room(ui),
        b.get_length().trim(),
        b.get_free_part()
    )
}

/// The chosen date has another day or time typed than it has: that was not
/// taken over (yet).
fn typed_move_pending(ui: &AppWindow) -> bool {
    let b = ui.global::<Booking>();
    let Some(today) = today() else { return false };
    let Some((day, start)) = with_form(|f| {
        let d = f.series.as_ref()?;
        let data = &d.lines.get(d.selected)?.shown.data;
        Some((data.day, data.time.start()))
    })
    .flatten() else {
        return false;
    };
    let typed = (
        parse_day(&b.get_series_day(), today, Towards::Future),
        parse_clock(&b.get_series_start()),
    );
    typed != (Ok(day), Ok(start))
}

const PENDING: &str = "Der eingegebene Tag oder die Uhrzeit ist für diesen Termin noch nicht \
    übernommen. Bitte „Auf diesen Tag und diese Uhrzeit legen“ drücken oder die Eingabe \
    zurücknehmen.";

/// A change to the preview takes back what the user answered to its hints.
fn unask(ui: &AppWindow) {
    let was = with_form(|f| f.series.as_mut().and_then(|d| d.asked.take())).flatten();
    if was.is_some() {
        ui.global::<Booking>().set_conflicts(ModelRc::default());
    }
}

fn preview(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    b.set_error("".into());
    let (who, first) = match collect(ui) {
        Ok(all) => all,
        Err(e) => return b.set_error(e.into()),
    };
    let numbers =
        number(&b.get_series_every()).and_then(|e| Ok((e, number(&b.get_series_times())?)));
    let (every, times) = match numbers {
        Ok(n) => n,
        Err(e) => return b.set_error(e.into()),
    };
    let every = u16::try_from(every).unwrap_or(u16::MAX);
    let lines = attempt(|s, _| s.preview_series(&who, &first, every, times, calendar_ui::now()));
    match lines {
        Ok(lines) => {
            // The first date that needs a look, or the first.
            let selected = lines
                .iter()
                .position(|l| l.refused.is_some() || !l.hints.conflicts.is_empty())
                .unwrap_or(0);
            let deceased = lines.iter().any(|l| l.hints.deceased);
            let from = signature(ui, &who, &first);
            let lines = lines
                .into_iter()
                .map(|shown| Line {
                    shown,
                    skipped: false,
                })
                .collect();
            with_form(|f| {
                f.series = Some(Draft {
                    who,
                    lines,
                    selected,
                    from,
                    asked: None,
                });
            });
            // It holds for every date, so it is said once, below the list.
            let hint = deceased.then(|| calendar_ui::DECEASED_HINT.into());
            b.set_conflicts(model(hint.into_iter().collect()));
            show(ui);
            focus_chosen_later(ui);
        }
        Err(e) => b.set_error(e.into()),
    }
}

/// The rows of a new preview do not exist yet; the chosen one gets the focus
/// as soon as they do.
fn focus_chosen_later(ui: &AppWindow) {
    let ui = ui.as_weak();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ui.upgrade() {
            let b = ui.global::<Booking>();
            b.set_series_focus(b.get_series_focus() + 1);
        }
    });
}

/// What speaks against a date, in words; or nothing.
fn marks(line: &Line, hide: bool) -> String {
    if line.skipped {
        return "Übersprungen.".into();
    }
    let mut parts = Vec::new();
    if let Some(why) = &line.shown.refused {
        parts.push(format!("Nicht möglich: {why}"));
    }
    parts.extend(
        line.shown
            .hints
            .conflicts
            .iter()
            .map(|c| hidden(c.clone(), hide)),
    );
    parts.join(" ")
}

/// Draws the list of dates and the fields for the chosen one.
fn show(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let hide = with_app(|app| {
        app.calendar
            .page
            .as_ref()
            .is_some_and(|p| p.stock.hide_names)
    });
    let shown = with_form(|f| {
        let d = f.series.as_ref()?;
        let rows: Vec<SeriesRow> = d
            .lines
            .iter()
            .map(|l| SeriesRow {
                text: format!("{}, {} Uhr", long_day(l.shown.data.day), l.shown.data.time).into(),
                marks: marks(l, hide).into(),
                skipped: l.skipped,
            })
            .collect();
        let chosen = d.lines.get(d.selected)?;
        Some((rows, d.selected, chosen.shown.data.clone(), chosen.skipped))
    })
    .flatten();
    let Some((rows, selected, data, skipped)) = shown else {
        b.set_series_summary("".into());
        return b.set_series_rows(ModelRc::default());
    };
    let left_out = rows.iter().filter(|r| r.skipped).count();
    let summary = match left_out {
        0 => format!("Vorschau: {} Termine", rows.len()),
        n => format!("Vorschau: {} Termine, davon {n} übersprungen", rows.len()),
    };
    b.set_series_summary(summary.into());
    // In place: the row that has the focus must not be replaced by a new one.
    if let Some(new) = put(&b.get_series_rows(), rows) {
        b.set_series_rows(new);
    }
    b.set_series_row(i32::try_from(selected).unwrap_or(0));
    b.set_series_day(german(data.day).into());
    b.set_series_start(clock(data.time.start()).into());
    b.set_series_skipped(skipped);
}

fn pick(ui: &AppWindow, i: i32) {
    let b = ui.global::<Booking>();
    // What was typed for the chosen date is not thrown away without a word.
    if i != b.get_series_row() && typed_move_pending(ui) {
        return b.set_error(PENDING.into());
    }
    with_form(|f| {
        if let Some(d) = &mut f.series {
            d.selected = calendar_ui::index(i).min(d.lines.len().saturating_sub(1));
        }
    });
    b.set_error("".into());
    show(ui);
}

fn step(ui: &AppWindow, by: i32) {
    let b = ui.global::<Booking>();
    let last = i32::try_from(b.get_series_rows().row_count()).map_or(0, |n| n - 1);
    let next = (b.get_series_row() + by).clamp(0, last.max(0));
    pick(ui, next);
    b.set_series_focus(b.get_series_focus() + 1);
}

/// Looks at the dates again that are going to be booked; those that are
/// skipped keep what they showed.
fn recheck(ui: &AppWindow) {
    let wanted = with_form(|f| {
        let d = f.series.as_ref()?;
        let active = d.lines.iter().filter(|l| !l.skipped);
        Some((
            d.who.clone(),
            active.map(|l| l.shown.data.clone()).collect::<Vec<_>>(),
        ))
    })
    .flatten();
    unask(ui);
    let Some((who, wanted)) = wanted else { return };
    if wanted.is_empty() {
        return;
    }
    let again = attempt(|s, _| s.check_series(&who, &wanted, calendar_ui::now()));
    match again {
        Ok(again) => {
            with_form(|f| {
                if let Some(d) = &mut f.series {
                    let active = d.lines.iter_mut().filter(|l| !l.skipped);
                    for (line, shown) in active.zip(again) {
                        line.shown = shown;
                    }
                }
            });
        }
        Err(e) => ui.global::<Booking>().set_error(e.into()),
    }
}

fn skip_selected(ui: &AppWindow) {
    if typed_move_pending(ui) {
        return ui.global::<Booking>().set_error(PENDING.into());
    }
    unask(ui);
    with_form(|f| {
        if let Some(d) = &mut f.series
            && let Some(line) = d.lines.get_mut(d.selected)
        {
            line.skipped = !line.skipped;
        }
    });
    recheck(ui);
    show(ui);
}

/// Puts the chosen date on another day or time, which is looked at again.
fn move_selected(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    b.set_error("".into());
    let Some(today) = today() else { return };
    let day = parse_day(&b.get_series_day(), today, Towards::Future);
    let start = parse_clock(&b.get_series_start());
    let (day, start) = match (day, start) {
        (Ok(day), Ok(start)) => (day, start),
        (Err(e), _) | (_, Err(e)) => return b.set_error(e.into()),
    };
    let moved = with_form(|f| {
        let d = f.series.as_mut()?;
        let line = d.lines.get_mut(d.selected)?;
        let minutes = line.shown.data.time.minutes();
        let time = TimeRange::lasting(start, minutes)?;
        line.shown.data.day = day;
        line.shown.data.time = time;
        // The list stays in the order of the days.
        let mut line = d.lines.remove(d.selected);
        line.skipped = false;
        let key = (line.shown.data.day, line.shown.data.time);
        let at = d
            .lines
            .partition_point(|l| (l.shown.data.day, l.shown.data.time) <= key);
        d.lines.insert(at, line);
        d.selected = at;
        Some(())
    })
    .flatten();
    if moved.is_none() {
        return b.set_error("Der Termin würde erst nach Mitternacht enden.".into());
    }
    unask(ui);
    recheck(ui);
    show(ui);
    b.set_series_focus(b.get_series_focus() + 1);
}

/// The dates with everything that was said about them, to tell whether an
/// answer to the hints still holds.
fn fingerprint(active: &[SeriesLine]) -> Vec<String> {
    let line = |l: &SeriesLine| {
        let hints: Vec<String> = l.hints.conflicts.iter().map(ToString::to_string).collect();
        format!(
            "{} {} {} {:?}",
            l.data.day,
            l.data.time,
            hints.join("|"),
            l.refused
        )
    };
    active.iter().map(line).collect()
}

/// Enter or „Eintragen“ with „Wiederholen“ on. Returns whether this was about a
/// series; otherwise the form saves a single appointment.
pub fn save(ui: &AppWindow, force: bool) -> bool {
    let b = ui.global::<Booking>();
    if !b.get_series_on() {
        return false;
    }
    let has_preview = with_form(|f| f.series.is_some()).unwrap_or(false);
    if !has_preview {
        // The first Enter shows what would be saved.
        preview(ui);
        return true;
    }
    // What is booked is what the user sees now, not what was shown once.
    if void_if_changed(ui) {
        return true;
    }
    if typed_move_pending(ui) {
        b.set_error(PENDING.into());
        return true;
    }
    let Some((who, active)) = with_form(|f| {
        let d = f.series.as_ref()?;
        let active: Vec<SeriesLine> = d
            .lines
            .iter()
            .filter(|l| !l.skipped)
            .map(|l| l.shown.clone())
            .collect();
        Some((d.who.clone(), active))
    })
    .flatten() else {
        return true;
    };
    if active.is_empty() {
        b.set_error(
            "Alle Termine sind übersprungen. Bitte mindestens einen wieder aufnehmen.".into(),
        );
        return true;
    }
    if needs_an_answer(ui, &active, force) {
        return true;
    }
    let saved = attempt(|s, _| s.book_series(&who, &active, calendar_ui::now()));
    match saved {
        Ok(ids) => saved_series(ui, &ids, &active[0].data),
        Err(e) => {
            // If the calendar changed since the preview, look at it again.
            recheck(ui);
            select_first_refused(ui);
            show(ui);
            b.set_conflicts(ModelRc::default());
            b.set_error(e.into());
        }
    }
    true
}

/// With hints on some dates the first press only says so; „trotzdem“ counts
/// only for the hints it was shown with.
fn needs_an_answer(ui: &AppWindow, active: &[SeriesLine], force: bool) -> bool {
    let b = ui.global::<Booking>();
    let with_hints = active
        .iter()
        .filter(|l| !l.hints.conflicts.is_empty())
        .count();
    if with_hints == 0 {
        return false;
    }
    let now = fingerprint(active);
    let decided = force
        && with_form(|f| {
            f.series
                .as_ref()
                .is_some_and(|d| d.asked.as_ref() == Some(&now))
        })
        .unwrap_or(false);
    if decided {
        return false;
    }
    let summary = format!(
        "Bei {with_hints} von {} Terminen gibt es Hinweise. Sie stehen in der Liste.",
        active.len()
    );
    with_form(|f| {
        if let Some(d) = &mut f.series {
            d.asked = Some(now);
        }
    });
    b.set_conflicts(model(vec![summary.into()]));
    b.set_confirm_request(b.get_confirm_request() + 1);
    true
}

fn select_first_refused(ui: &AppWindow) {
    let _ = ui;
    with_form(|f| {
        if let Some(d) = &mut f.series
            && let Some(i) = d
                .lines
                .iter()
                .position(|l| !l.skipped && l.shown.refused.is_some())
        {
            d.selected = i;
        }
    });
}

fn saved_series(ui: &AppWindow, ids: &[String], first: &AppointmentData) {
    appointment_ui::clear(ui);
    with_app(|app| {
        if let Some(p) = &mut app.calendar.page {
            p.cursor = Cursor {
                day: first.day,
                minute: first.time.start(),
                resource: Some(first.person.clone()),
                pick: ids.first().cloned(),
            };
        }
    });
    calendar_ui::reload(ui);
    let text = with_app(|app| {
        let page = app.calendar.page.as_ref()?;
        let a = page.find(ids.first()?)?;
        Some(format!(
            "Serie eingetragen: {}, {} Termine, der erste: {}.",
            page.stock.who(a),
            ids.len(),
            place_of(a, &page.stock)
        ))
    });
    calendar_ui::say(ui, &text.unwrap_or_default(), false);
    calendar_ui::focus(ui);
}

// --- The next free time --------------------------------------------------------

fn free_toggled(ui: &AppWindow, on: bool) {
    let b = ui.global::<Booking>();
    if on {
        free_search(ui);
    } else {
        // The boxes are made anew without a tick when it is switched on again.
        with_form(|f| f.search = Search::default());
        b.set_free_rows(ModelRc::default());
        b.set_free_note("".into());
    }
}

fn free_day(ui: &AppWindow, i: i32, on: bool) {
    with_form(|f| {
        if let Some(day) = f.search.days.get_mut(calendar_ui::index(i)) {
            *day = on;
        }
    });
    void_search_if_changed(ui);
}

fn free_search(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    b.set_error("".into());
    let Some(today) = today() else { return };
    let (person, room) = match appointment_ui::person_and_room(ui) {
        Ok(found) => found,
        Err(e) => return b.set_error(e.into()),
    };
    let minutes = match parse_length(&b.get_length()) {
        Ok(minutes) => minutes,
        Err(e) => return b.set_error(e.into()),
    };
    let part = match b.get_free_part() {
        1 => DayPart::Morning,
        2 => DayPart::Afternoon,
        _ => DayPart::Any,
    };
    let days = with_form(|f| f.search.days).unwrap_or_default();
    let weekdays: Vec<Weekday> = (0i8..7)
        .filter(|i| days[usize::try_from(*i).unwrap_or(0)])
        .filter_map(|i| Weekday::from_monday_zero_offset(i).ok())
        .collect();
    let grid = with_app(|app| {
        app.calendar
            .page
            .as_ref()
            .map(|p| p.stock.settings.grid_minutes)
    });
    let search = FreeSearch {
        person,
        room,
        minutes,
        weekdays,
        part,
        from: (today, 0),
        until: today.saturating_add(SEARCH_MONTHS.months()),
        grid: grid.unwrap_or(15),
        limit: FREE_TIMES,
    };
    match attempt(|s, _| s.free_times(&search, calendar_ui::now())) {
        Ok(found) => {
            let rows: Vec<SharedString> = found
                .iter()
                .filter_map(|(day, start)| {
                    let time = TimeRange::lasting(*start, minutes)?;
                    Some(format!("{}, {time} Uhr", long_day(*day)).into())
                })
                .collect();
            let note = if rows.is_empty() {
                "In den nächsten sechs Monaten ist nichts frei."
            } else {
                "Die nächsten freien Zeiten:"
            };
            b.set_free_note(note.into());
            b.set_free_rows(model(rows));
            let asked = question(ui);
            with_form(|f| {
                f.search.found = found;
                f.search.from = Some(asked);
            });
        }
        Err(e) => {
            b.set_free_rows(ModelRc::default());
            b.set_error(e.into());
        }
    }
}

/// Takes the chosen time into the form, as if it had been picked in the
/// calendar.
fn free_pick(ui: &AppWindow, i: i32) {
    let b = ui.global::<Booking>();
    let Some((day, start)) =
        with_form(|f| f.search.found.get(calendar_ui::index(i)).copied()).flatten()
    else {
        return;
    };
    with_form(|f| {
        f.by_hand.extend([
            openprax_domain::quick_line::Part::Day,
            openprax_domain::quick_line::Part::Start,
        ]);
        f.line.questions.retain(|(p, _)| {
            !matches!(
                p,
                openprax_domain::quick_line::Part::Day | openprax_domain::quick_line::Part::Start
            )
        });
    });
    b.set_day(german(day).into());
    b.set_start(clock(start).into());
    let questions = with_form(|f| {
        f.line
            .questions
            .iter()
            .map(|(_, q)| q.into())
            .collect::<Vec<SharedString>>()
    });
    b.set_questions(model(questions.unwrap_or_default()));
    b.set_error("".into());
    appointment_ui::refresh(ui);
    b.set_free_note(format!("Übernommen: {}, {} Uhr.", long_day(day), clock(start)).into());
    // Typing goes on where it was.
    b.set_focus_request(b.get_focus_request() + 1);
}
