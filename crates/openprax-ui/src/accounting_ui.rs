//! The page „Buchhaltung“ (P7-09): tabs, focus, keys, and what happens to it
//! on lock. Its contents are in `receipts_ui`, `form_ui`, `journal_ui`,
//! `assets_ui` and `year_ui`.
//!
//! Nothing of the page is kept while it is closed (memory budget), and no name
//! of a file, payee or amount goes into a log.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use openprax_app::{BookingView, Receipt, Session};
use openprax_domain::Permission;
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::assets_ui::AssetsState;
use crate::booking_input::FormInput;
use crate::form_ui::{self, FormState, Payment};
use crate::year_ui::YearState;
use crate::{
    AppWindow, Assets, Books, Journal, Phase, Receipts, Year, assets_ui, bank_debits_ui,
    journal_ui, receipts_ui, with_app, year_ui,
};

/// Until the element that takes the focus is there to be scrolled to.
const SCROLL_DELAY: Duration = Duration::from_millis(30);

#[derive(Default)]
pub struct AccountingState {
    // Tab „Belege“
    pub receipts: Vec<Receipt>,
    pub receipt_years: Vec<i16>,
    pub selected: Option<String>,
    pub preview_pdf: Option<Arc<Vec<u8>>>,
    pub preview_gen: u64,
    pub waiting: Vec<PathBuf>,
    pub snapshot: crate::scan_inbox::Snapshot,
    /// Stored, but the original could not be deleted: not offered again.
    pub taken: HashSet<PathBuf>,
    pub folder_timer: slint::Timer,
    // The form
    pub form: Option<FormState>,
    pub draft_timer: slint::Timer,
    /// The payment of a bank statement that is being booked. Receipts opened
    /// meanwhile are for it, and the way back leads to the statement.
    pub payment: Option<Payment>,
    /// What was typed for it before a receipt was opened.
    pub typed_before: Option<FormInput>,
    // Tab „Buchungen“
    pub journal: Vec<BookingView>,
    pub journal_years: Vec<i16>,
    pub shown: Vec<usize>,
    pub opened: Option<String>,
    // Tabs „Anlagen“ and „Jahr“
    pub assets: AssetsState,
    pub year: YearState,
}

pub fn with_session<R>(f: impl FnOnce(&mut Session, &mut AccountingState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.accounting)),
        _ => None,
    })
}

pub fn with_state<R>(f: impl FnOnce(&mut AccountingState) -> R) -> R {
    with_app(|app| f(&mut app.accounting))
}

pub fn wire(ui: &AppWindow) {
    let b = ui.global::<Books>();
    let w = ui.as_weak();
    b.on_load(move |tab| load(&w.unwrap(), &tab));
    let w = ui.as_weak();
    b.on_record_expense(move || record_expense(&w.unwrap()));
    let w = ui.as_weak();
    b.on_add_receipt(move || {
        let ui = w.unwrap();
        load(&ui, "receipts");
        focus(&ui, "path");
    });
    let w = ui.as_weak();
    b.on_back(move || back(&w.unwrap()));
    let w = ui.as_weak();
    b.on_submit(move || submit(&w.unwrap()));
    receipts_ui::wire(ui);
    form_ui::wire(ui);
    journal_ui::wire(ui);
    assets_ui::wire(ui);
    year_ui::wire(ui);
}

pub fn on_unlocked(ui: &AppWindow, s: &Session, folder: Option<&std::path::Path>) {
    let b = ui.global::<Books>();
    let role = s.user().role;
    b.set_allowed(role.allows(Permission::RecordExpenses));
    b.set_owner(role.allows(Permission::Accounting));
    ui.global::<Receipts>().set_folder(
        folder
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
    );
}

pub fn focus(ui: &AppWindow, key: &str) {
    let b = ui.global::<Books>();
    b.set_focus(key.into());
    b.set_focus_tick(b.get_focus_tick().wrapping_add(1));
    // Only keys scroll to the focus by themselves, and the element may only
    // exist after the next frame.
    let weak = ui.as_weak();
    slint::Timer::single_shot(SCROLL_DELAY, move || {
        if let Some(ui) = weak.upgrade() {
            crate::scroll::to_focus(&ui);
        }
    });
}

pub fn message(ui: &AppWindow, text: impl Into<SharedString>, error: bool) {
    let b = ui.global::<Books>();
    b.set_message(text.into());
    b.set_message_is_error(error);
}

/// Opens the page on a tab, with nothing open.
pub fn load(ui: &AppWindow, tab: &str) {
    let b = ui.global::<Books>();
    if !b.get_allowed() || (matches!(tab, "assets" | "year") && !b.get_owner()) {
        return;
    }
    leave(ui);
    message(ui, "", false);
    b.set_tab(tab.into());
    ui.set_page("accounting".into());
    match tab {
        "receipts" => {
            receipts_ui::load(ui);
            receipts_ui::watch(ui);
            focus(ui, "list");
        }
        "bookings" => {
            journal_ui::load(ui);
            focus(ui, "journal");
        }
        "assets" => {
            assets_ui::list(ui);
            focus(ui, "assets");
        }
        "year" => {
            year_ui::load(ui);
            focus(ui, "year");
        }
        _ => {}
    }
}

fn record_expense(ui: &AppWindow) {
    if !ui.global::<Books>().get_allowed() {
        return;
    }
    load(ui, "receipts");
    form_ui::open_blank(ui, false, form_ui::Origin::Receipts);
}

fn back(ui: &AppWindow) -> bool {
    if ui.get_page() != "accounting" {
        return false;
    }
    let tab = ui.global::<Books>().get_tab();
    let r = ui.global::<Receipts>();
    let j = ui.global::<Journal>();
    let form = with_state(|a| a.form.is_some());
    if with_state(|a| a.payment.is_some()) {
        form_ui::put_away(ui);
        bank_debits_ui::back(ui, "");
        return true;
    }
    match tab.as_str() {
        "receipts" if form || r.get_own_open() || r.get_selected() => {
            form_ui::put_away(ui);
            receipts_ui::close(ui);
            focus(ui, "list");
        }
        "bookings" if form => {
            form_ui::put_away(ui);
            focus(ui, "journal");
        }
        "bookings" if j.get_selected() => {
            journal_ui::close(ui);
            focus(ui, "journal");
        }
        "assets" if !ui.global::<Assets>().get_action().is_empty() => assets_ui::cancel(ui),
        "assets" if ui.global::<Assets>().get_selected() => {
            assets_ui::close(ui);
            focus(ui, "assets");
        }
        "year" if !ui.global::<Year>().get_confirm().is_empty() => year_ui::cancel(ui),
        _ => return false,
    }
    true
}

fn submit(ui: &AppWindow) -> bool {
    if ui.get_page() != "accounting" {
        return false;
    }
    // Never anything that cannot be undone.
    if ui.global::<Books>().get_tab() == "assets" && ui.global::<Assets>().get_action() == "form" {
        ui.global::<Assets>().invoke_save();
        true
    } else if with_state(|a| a.form.is_some()) {
        form_ui::book(ui);
        true
    } else if ui.global::<Receipts>().get_own_open() {
        ui.global::<Receipts>().invoke_own_save();
        true
    } else {
        false
    }
}

/// The number goes on: a picture that is still being made must not be taken
/// for that of another receipt.
fn forget() {
    with_state(|a| {
        *a = AccountingState {
            preview_gen: a.preview_gen + 1,
            ..AccountingState::default()
        }
    });
}

/// Saves what is typed and drops everything of the page.
fn leave(ui: &AppWindow) {
    form_ui::put_away(ui);
    receipts_ui::clear(ui);
    journal_ui::clear(ui);
    assets_ui::clear(ui);
    year_ui::clear(ui);
    forget();
}

/// Another page is shown.
pub fn page_changed(ui: &AppWindow) {
    if ui.get_page() != "accounting" {
        leave(ui);
    }
}

/// Before the session is locked.
pub fn flush(ui: &AppWindow) {
    form_ui::save_draft(ui);
}

/// Forgets everything (lock); the draft is in the database.
pub fn clear(ui: &AppWindow) {
    receipts_ui::clear(ui);
    journal_ui::clear(ui);
    form_ui::clear(ui);
    assets_ui::clear(ui);
    year_ui::clear(ui);
    let y = ui.global::<Year>();
    y.set_year_index(0);
    y.set_section("figures".into());
    forget();
    let b = ui.global::<Books>();
    b.set_allowed(false);
    b.set_owner(false);
    b.set_tab("receipts".into());
    b.set_focus("".into());
    message(ui, "", false);
    let r = ui.global::<Receipts>();
    r.set_folder("".into());
    r.set_folder_status("".into());
    r.set_years(ModelRc::default());
}
