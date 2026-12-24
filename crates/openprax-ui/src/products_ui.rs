//! Page „Produkte“ (Phase 6, `docs/spec/phase-6-prescriptions.md`).

use openprax_app::Session;
use openprax_domain::Permission;
use slint::ComponentHandle;

use crate::{AppWindow, Products};

pub fn wire(ui: &AppWindow) {
    let w = ui.as_weak();
    ui.global::<Products>()
        .on_load(move || w.unwrap().set_page("products".into()));
}

/// After unlock. Runs inside the app borrow.
pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    let role = s.user().role;
    ui.global::<Products>().set_allowed(
        crate::rx_ui::READY
            && (role.allows(Permission::ReadClinical) || role.allows(Permission::Billing)),
    );
}

/// Forgets everything (lock).
pub fn clear(ui: &AppWindow) {
    ui.global::<Products>().set_allowed(false);
}
