//! Calendar page (Phase 5, `docs/spec/phase-5-calendar.md`).

use openprax_app::Session;
use openprax_domain::Permission;
use slint::ComponentHandle;

use crate::{AppWindow, Calendar};

/// Shown to users only once the phase is finished.
pub const READY: bool = false;

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    let w = ui.as_weak();
    c.on_load(move || w.unwrap().set_page("calendar".into()));
    let w = ui.as_weak();
    c.on_new_appointment(move || w.unwrap().set_page("calendar".into()));
}

/// After unlock. Runs inside the app borrow.
pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    let c = ui.global::<Calendar>();
    let role = s.user().role;
    c.set_allowed(READY && role.allows(Permission::ReadCalendar));
    c.set_can_write(READY && role.allows(Permission::WriteAppointments));
}

/// Forgets everything (lock).
pub fn clear(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    c.set_allowed(false);
    c.set_can_write(false);
}
