//! Page „Rezept schreiben“ (Phase 6, `docs/spec/phase-6-prescriptions.md`).

use openprax_app::Session;
use openprax_domain::Permission;
use slint::ComponentHandle;

use crate::{AppWindow, Rx};

/// Shown to users only once the phase is finished; also for „Produkte“.
pub const READY: bool = false;

pub fn wire(ui: &AppWindow) {
    let w = ui.as_weak();
    ui.global::<Rx>()
        .on_start(move || w.unwrap().set_page("rx".into()));
}

/// After unlock. Runs inside the app borrow.
pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    ui.global::<Rx>()
        .set_allowed(READY && s.user().role.allows(Permission::WriteClinical));
}

/// Forgets everything (lock).
pub fn clear(ui: &AppWindow) {
    ui.global::<Rx>().set_allowed(false);
}
