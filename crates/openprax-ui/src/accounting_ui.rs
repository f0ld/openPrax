//! The page „Buchhaltung“ (P7-09): navigation and tabs.

use openprax_app::Session;
use openprax_domain::Permission;
use slint::ComponentHandle;

use crate::{AppWindow, Books};

pub fn wire(ui: &AppWindow) {
    let b = ui.global::<Books>();
    let w = ui.as_weak();
    b.on_load(move |tab| load(&w.unwrap(), &tab));
    let w = ui.as_weak();
    b.on_record_expense(move || load(&w.unwrap(), "receipts"));
    let w = ui.as_weak();
    b.on_add_receipt(move || load(&w.unwrap(), "receipts"));
}

pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    let b = ui.global::<Books>();
    let role = s.user().role;
    b.set_allowed(role.allows(Permission::RecordExpenses));
    b.set_owner(role.allows(Permission::Accounting));
}

/// Opens the page on a tab.
fn load(ui: &AppWindow, tab: &str) {
    let b = ui.global::<Books>();
    if !b.get_allowed() || (matches!(tab, "assets" | "year") && !b.get_owner()) {
        return;
    }
    b.set_tab(tab.into());
    ui.set_page("accounting".into());
}

/// On lock.
pub fn clear(ui: &AppWindow) {
    let b = ui.global::<Books>();
    b.set_allowed(false);
    b.set_owner(false);
    b.set_tab("receipts".into());
}
