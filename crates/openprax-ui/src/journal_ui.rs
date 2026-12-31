//! Tab „Buchungen“ (P7-11): the journal of a tax year, one booking, undoing it
//! and entering it again.

use std::fmt::Write as _;

use openprax_app::{AppError, BookingView, Session, StoredAsset, StoredBooking, today};
use openprax_catalogs::euer;
use openprax_domain::Cents;
use openprax_domain::accounting::Side;
use openprax_domain::patient::search_key;
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::accounting_ui::{focus, message, with_session, with_state};
use crate::billing_ui::model;
use crate::services_ui::german;
use crate::{AppWindow, Journal, JournalRow, form_ui};

pub fn wire(ui: &AppWindow) {
    let j = ui.global::<Journal>();
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            j.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $arg:ident) => {{
            let w = ui.as_weak();
            j.$set(move |$arg| $f(&w.unwrap(), $arg));
        }};
    }
    on!(on_refresh, load);
    on!(on_open, open_row, i);
    on!(on_record_income, |ui: &AppWindow| {
        close(ui);
        form_ui::open_blank(ui, true, form_ui::Origin::Journal);
    });
    on!(on_show_receipt, show_receipt, i);
    on!(on_show_asset, show_asset, i);
    on!(on_start_undo, |ui: &AppWindow| {
        ui.global::<Journal>().set_undoing(true);
        focus(ui, "undo-reason");
    });
    on!(on_cancel_undo, |ui: &AppWindow| {
        let j = ui.global::<Journal>();
        j.set_undoing(false);
        j.set_reason("".into());
        j.set_e_undo("".into());
        focus(ui, "booking");
    });
    on!(on_undo, undo);
    on!(on_enter_again, enter_again);
}

fn count_of(n: usize) -> String {
    match n {
        0 => "Keine Buchungen.".to_owned(),
        1 => "Eine Buchung.".to_owned(),
        n => format!("{n} Buchungen."),
    }
}

/// Without a sign: which way the money went is said in words.
fn magnitude(c: Cents) -> Cents {
    Cents(c.0.saturating_abs())
}

fn direction(b: &StoredBooking) -> String {
    if let Some(n) = b.reverses {
        return format!("Rücknahme zu {n}");
    }
    let neutral = b
        .data
        .lines
        .iter()
        .all(|l| euer::category(&l.category).is_some_and(|c| c.side == Side::Neutral));
    match (neutral, b.gross > Cents::ZERO) {
        (true, true) => "Privatentnahme",
        (true, false) => "Privateinlage",
        (false, true) => "Ausgabe",
        (false, false) => "Einnahme",
    }
    .to_owned()
}

fn categories(b: &StoredBooking) -> String {
    let mut all: Vec<&str> = Vec::new();
    for l in &b.data.lines {
        let label = euer::category(&l.category).map_or("Unbekannte Kategorie", |c| &c.label);
        if !all.contains(&label) {
            all.push(label);
        }
    }
    all.join(", ")
}

fn row(view: &BookingView) -> (JournalRow, String) {
    match view {
        BookingView::Hidden { number, day } => {
            let head = format!("{number} · {}", german(*day));
            let hay = head.clone();
            (
                JournalRow {
                    head: head.into(),
                    party: SharedString::new(),
                    info: SharedString::new(),
                    amount: SharedString::new(),
                    hidden: true,
                },
                hay,
            )
        }
        BookingView::Visible(b) => {
            let head = format!("{} · {}", b.number, german(b.data.day));
            let amount = magnitude(b.gross);
            let mut info = direction(b);
            if let Some(n) = b.reversed_by {
                let _ = write!(info, " · zurückgenommen mit {n}");
            }
            info.push_str(" · ");
            info.push_str(&categories(b));
            let hay = format!(
                "{head} {} {} {info} {amount} {}",
                b.data.party,
                b.data.text,
                amount.plain()
            );
            (
                JournalRow {
                    head: head.into(),
                    party: b.data.party.clone().into(),
                    info: info.into(),
                    amount: amount.to_string().into(),
                    hidden: false,
                },
                hay,
            )
        }
    }
}

/// Fills the list for the chosen year and search.
pub fn load(ui: &AppWindow) {
    let j = ui.global::<Journal>();
    let index = usize::try_from(j.get_year_index()).unwrap_or(0);
    let words = search_key(&j.get_query());
    let result = with_session(|s, a| {
        let now = today().year();
        a.journal_years = s.booking_years()?;
        if !a.journal_years.contains(&now) {
            a.journal_years.insert(0, now);
            a.journal_years.sort_unstable_by(|x, y| y.cmp(x));
        }
        let year = a.journal_years.get(index).copied().unwrap_or(now);
        a.journal = s.year_bookings(year)?;
        a.shown.clear();
        let mut rows = Vec::new();
        for (i, view) in a.journal.iter().enumerate() {
            let (row, hay) = row(view);
            let hay = search_key(&hay);
            if words.split(' ').all(|w| hay.contains(w)) {
                a.shown.push(i);
                rows.push(row);
            }
        }
        let years: Vec<SharedString> = a
            .journal_years
            .iter()
            .map(|y| y.to_string().into())
            .collect();
        Ok::<_, AppError>((rows, years))
    });
    match result {
        Some(Ok((rows, years))) => {
            j.set_years(model(years));
            j.set_summary(count_of(rows.len()).into());
            j.set_rows(model(rows));
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn open_row(ui: &AppWindow, i: i32) {
    let found = with_state(|a| {
        let at = usize::try_from(i)
            .ok()
            .and_then(|i| a.shown.get(i).copied())?;
        Some(match a.journal.get(at)? {
            BookingView::Visible(b) => Ok(b.id.clone()),
            BookingView::Hidden { number, day } => Err(format!("{number} · {}", german(*day))),
        })
    });
    message(ui, "", false);
    match found {
        Some(Ok(id)) => {
            form_ui::put_away(ui);
            show(ui, &id);
            focus(ui, "booking");
        }
        Some(Err(head)) => {
            close(ui);
            let j = ui.global::<Journal>();
            j.set_title(head.into());
            j.set_facts("Diese Buchung sieht nur der Inhaber.".into());
            j.set_selected(true);
            focus(ui, "booking");
        }
        None => {}
    }
}

fn line_text(b: &StoredBooking, i: usize) -> String {
    let l = &b.data.lines[i];
    let label = euer::category(&l.category).map_or("Unbekannte Kategorie", |c| &c.label);
    let mut text = format!("{label}: {}", magnitude(l.gross));
    if l.vat != Cents::ZERO {
        let _ = write!(
            text,
            ", darin {} % Umsatzsteuer {}",
            l.vat_percent,
            magnitude(l.vat)
        );
    }
    if l.private != Cents::ZERO {
        let _ = write!(text, ", privat {}", magnitude(l.private));
    }
    if let Some(e) = &l.details.entertainment {
        let _ = write!(text, ", Bewirtung: {} ({})", e.participants, e.occasion);
    }
    for g in &l.details.gifts {
        let _ = write!(text, ", Geschenk für {}", g.recipient);
    }
    if !l.text.is_empty() {
        let _ = write!(text, ", {}", l.text);
    }
    text
}

fn facts(b: &StoredBooking) -> String {
    let mut text = format!(
        "{}. {}: {}. {}. Zahlung am {}. Erfasst von {}.",
        direction(b),
        if b.gross > Cents::ZERO { "An" } else { "Von" },
        b.data.party,
        b.data.way.label(),
        german(b.data.day),
        b.author_name
    );
    if let Some(r) = b.data.recurrence {
        let _ = write!(
            text,
            " Wiederkehrend, fällig am {}, zählt {}.",
            german(r.due_on),
            r.belongs_to
        );
    }
    if let Some(n) = b.reversed_by {
        let _ = write!(text, " Zurückgenommen mit {n}.");
    }
    if b.reverses.is_some() {
        let _ = write!(text, " Grund: {}", b.data.text);
    }
    if !b.assets.is_empty() {
        text.push_str(" Mit dieser Buchung wurde eine Anlage erfasst.");
    }
    text
}

/// Whether the form can hold it: all lines went the same way.
fn one_way(b: &StoredBooking) -> bool {
    let out = b.gross > Cents::ZERO;
    b.data.lines.iter().all(|l| (l.gross > Cents::ZERO) == out)
}

pub fn show(ui: &AppWindow, id: &str) {
    close(ui);
    let j = ui.global::<Journal>();
    let found = with_session(|s: &mut Session, a| {
        let b = s.booking(id)?;
        a.opened = Some(b.id.clone());
        Ok::<_, AppError>(b)
    });
    let b = match found {
        Some(Ok(b)) => b,
        Some(Err(e)) => return message(ui, e.to_string(), true),
        None => return,
    };
    j.set_title(format!("Buchung {} · {}", b.number, magnitude(b.gross)).into());
    j.set_facts(facts(&b).into());
    let lines: Vec<SharedString> = (0..b.data.lines.len())
        .map(|i| line_text(&b, i).into())
        .collect();
    j.set_lines(model(lines));
    let receipts: Vec<SharedString> = b
        .receipts
        .iter()
        .map(|(_, n)| format!("Beleg {n} ansehen").into())
        .collect();
    j.set_receipts(model(receipts));
    j.set_can_undo(b.reverses.is_none() && b.reversed_by.is_none());
    j.set_can_enter_again(b.reversed_by.is_some() && one_way(&b));
    j.set_has_asset(!b.assets.is_empty());
    j.set_assets(model(asset_buttons(&b)));
    j.set_asset_choice(0);
    j.set_selected(true);
}

pub fn close(ui: &AppWindow) {
    with_state(|a| a.opened = None);
    let j = ui.global::<Journal>();
    j.set_selected(false);
    j.set_undoing(false);
    j.set_can_undo(false);
    j.set_can_enter_again(false);
    j.set_has_asset(false);
    for set in [
        Journal::set_title,
        Journal::set_facts,
        Journal::set_reason,
        Journal::set_e_undo,
    ] {
        set(&j, SharedString::new());
    }
    j.set_lines(ModelRc::default());
    j.set_receipts(ModelRc::default());
    j.set_assets(ModelRc::default());
}

pub fn clear(ui: &AppWindow) {
    close(ui);
    let j = ui.global::<Journal>();
    j.set_rows(ModelRc::default());
    j.set_years(ModelRc::default());
    j.set_query("".into());
    j.set_summary("".into());
    j.set_year_index(0);
}

/// For the Inhaber, who has the register: the assets of a booking.
fn assets_of(s: &Session, b: &StoredBooking) -> Vec<StoredAsset> {
    let ids = b.assets.iter().map(|(_, id)| id);
    ids.filter_map(|id| s.asset(id).ok()).collect()
}

fn asset_buttons(b: &StoredBooking) -> Vec<SharedString> {
    let assets = with_session(|s, _| assets_of(s, b)).unwrap_or_default();
    assets
        .iter()
        .map(|a| format!("Anlage „{}“ ansehen", a.data.name).into())
        .collect()
}

fn show_asset(ui: &AppWindow, i: i32) {
    let id = with_session(|s, a| {
        let booking = s.booking(a.opened.as_deref()?).ok()?;
        // Counted like the buttons.
        let i = usize::try_from(i).ok()?;
        assets_of(s, &booking).get(i).map(|a| a.id.clone())
    });
    if let Some(Some(id)) = id {
        crate::assets_ui::open_by_id(ui, &id);
    }
}

/// The journal of a tax year.
pub fn open_year(ui: &AppWindow, year: i16) {
    crate::accounting_ui::load(ui, "bookings");
    let at = with_state(|a| a.journal_years.iter().position(|y| *y == year));
    if let Some(at) = at.and_then(|i| i32::try_from(i).ok()) {
        ui.global::<Journal>().set_year_index(at);
        load(ui);
    }
    focus(ui, "journal");
}

/// Opens a booking from elsewhere: an asset, or a row of the year.
pub fn open_booking(ui: &AppWindow, id: &str) {
    let found = with_session(|s, _| s.booking(id));
    match found {
        Some(Ok(b)) => {
            open_year(ui, b.number.year);
            show(ui, id);
            focus(ui, "booking");
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn show_receipt(ui: &AppWindow, i: i32) {
    let id = with_session(|s, a| {
        let booking = s.booking(a.opened.as_deref()?).ok()?;
        let i = usize::try_from(i).ok()?;
        booking.receipts.get(i).map(|(id, _)| id.clone())
    });
    if let Some(Some(id)) = id {
        crate::accounting_ui::load(ui, "receipts");
        crate::receipts_ui::select(ui, &id);
    }
}

fn undo(ui: &AppWindow) {
    let j = ui.global::<Journal>();
    let reason = j.get_reason();
    if reason.trim().is_empty() {
        j.set_e_undo("Bitte den Grund angeben.".into());
        return focus(ui, "undo-reason");
    }
    let void = j.get_has_asset() && j.get_asset_choice() == 1;
    let done = with_session(|s, a| {
        let id = a.opened.clone().ok_or(AppError::NotFound)?;
        let undone = s.reverse_booking(&id, &reason, void)?;
        Ok::<_, AppError>((id, undone.number))
    });
    match done {
        Some(Ok((id, number))) => {
            load(ui);
            show(ui, &id);
            message(ui, format!("Zurückgenommen mit {number}."), false);
            focus(ui, "again");
        }
        Some(Err(e)) => {
            j.set_e_undo(e.to_string().into());
            focus(ui, "undo-reason");
        }
        None => {}
    }
}

fn enter_again(ui: &AppWindow) {
    let old = with_session(|s, a| {
        let id = a.opened.as_deref()?;
        s.booking(id).ok()
    });
    if let Some(Some(old)) = old {
        close(ui);
        form_ui::open_again(ui, &old);
    }
}
