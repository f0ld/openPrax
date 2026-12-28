//! User management for the Inhaber (P3-07).
//!
//! Creating a user and setting a password wrap the master key with Argon2id,
//! which takes about a second, so both run with the session on a worker thread.

use openprax_app::{AppError, Session, User};
use openprax_domain::{Permission, Role, UserId};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{AppWindow, Phase, UserRow, Users, with_app};

#[derive(Default)]
pub struct UsersState {
    users: Vec<User>,
    /// Whose name and profession are being changed.
    editing: Option<UserId>,
}

/// With the own password if it was typed. Without one, whatever needs it is
/// refused with a text that says so.
fn confirmed<R>(
    s: &mut Session,
    own: &str,
    act: impl FnOnce(&mut Session) -> Result<R, AppError>,
) -> Result<R, String> {
    if own.is_empty() {
        act(s)
    } else {
        s.with_password(own, act)
    }
    .map_err(|e| e.to_string())
}

/// What was typed, taken out of the form.
fn own_password(ui: &AppWindow) -> SharedString {
    let u = ui.global::<Users>();
    let own = u.get_own_password();
    u.set_own_password("".into());
    own
}

pub fn wire(ui: &AppWindow) {
    let u = ui.global::<Users>();
    u.set_role_labels(ModelRc::new(VecModel::from(
        Role::ALL
            .iter()
            .map(|r| SharedString::from(r.as_str()))
            .collect::<Vec<_>>(),
    )));
    u.set_inhaber(role_index(Role::Inhaber));
    let w = ui.as_weak();
    u.on_promote_now(move || promote(&w.unwrap()));
    let w = ui.as_weak();
    u.on_load(move || load(&w.unwrap()));
    let w = ui.as_weak();
    u.on_create(move || create(&w.unwrap()));
    let w = ui.as_weak();
    u.on_set_role(move |row, role| set_role(&w.unwrap(), row, role));
    let w = ui.as_weak();
    u.on_set_password(move || set_password(&w.unwrap()));
    let w = ui.as_weak();
    u.on_deactivate(move |row| deactivate(&w.unwrap(), row));
    let w = ui.as_weak();
    u.on_edit(move |row| edit(&w.unwrap(), row));
    let w = ui.as_weak();
    u.on_save_edit(move || save_edit(&w.unwrap()));
}

pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    ui.global::<Users>()
        .set_can_manage(s.user().role.allows(Permission::ManageUsers));
}

pub fn clear(ui: &AppWindow) {
    with_app(|app| app.users = UsersState::default());
    let u = ui.global::<Users>();
    u.set_can_manage(false);
    u.set_rows(ModelRc::default());
    clear_forms(&u);
    u.set_status("".into());
}

fn clear_forms(u: &Users<'_>) {
    u.set_new_login("".into());
    u.set_new_name("".into());
    u.set_new_role(1);
    u.set_new_password("".into());
    u.set_new_password2("".into());
    clear_open(u);
}

/// Closes what is open below a row.
fn clear_open(u: &Users<'_>) {
    u.set_pw_user(-1);
    u.set_pw1("".into());
    u.set_pw2("".into());
    u.set_own_password("".into());
    u.set_promote(-1);
    u.set_confirm_deactivate(-1);
    close_edit(u);
}

fn close_edit(u: &Users<'_>) {
    u.set_edit_user(-1);
    u.set_edit_name("".into());
    u.set_edit_profession("".into());
    u.set_former_names("".into());
}

fn status(ui: &AppWindow, text: impl Into<SharedString>, error: bool) {
    let u = ui.global::<Users>();
    u.set_status(text.into());
    u.set_status_is_error(error);
}

/// Reloads the list. Keeps the status line.
fn load(ui: &AppWindow) {
    let result = with_app(|app| match &app.phase {
        Phase::Unlocked(s) => {
            let me = s.user().id;
            Some(s.users().and_then(|users| {
                app.users.users.clone_from(&users);
                let professions = users.iter().map(|u| s.user_profession(u.id));
                Ok((professions.collect::<Result<Vec<_>, _>>()?, users, me))
            }))
        }
        _ => None,
    });
    match result {
        Some(Ok((professions, users, me))) => {
            let rows: Vec<UserRow> = users
                .iter()
                .zip(professions)
                .map(|(u, profession)| UserRow {
                    name: u.display_name.as_str().into(),
                    login: u.login.as_str().into(),
                    profession: profession.into(),
                    role_index: role_index(u.role),
                    active: u.active,
                    is_me: u.id == me,
                })
                .collect();
            ui.global::<Users>()
                .set_rows(ModelRc::new(VecModel::from(rows)));
        }
        Some(Err(e)) => status(ui, e.to_string(), true),
        None => {}
    }
}

fn role_index(role: Role) -> i32 {
    Role::ALL
        .iter()
        .position(|r| *r == role)
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(0)
}

fn role_at(index: i32) -> Option<Role> {
    usize::try_from(index)
        .ok()
        .and_then(|i| Role::ALL.get(i).copied())
}

fn user_at(row: i32) -> Option<User> {
    with_app(|app| {
        usize::try_from(row)
            .ok()
            .and_then(|i| app.users.users.get(i).cloned())
    })
}

/// The two password fields must match; length is checked by the store.
fn matching(a: &str, b: &str) -> Result<String, &'static str> {
    if a.is_empty() {
        Err("Bitte ein Passwort eingeben.")
    } else if a == b {
        Ok(a.to_owned())
    } else {
        Err("Die Passwörter stimmen nicht überein.")
    }
}

fn create(ui: &AppWindow) {
    let u = ui.global::<Users>();
    let password = match matching(&u.get_new_password(), &u.get_new_password2()) {
        Ok(p) => p,
        Err(e) => return status(ui, e, true),
    };
    let login = u.get_new_login().trim().to_owned();
    let name = u.get_new_name().trim().to_owned();
    let Some(role) = role_at(u.get_new_role()) else {
        return;
    };
    let own = own_password(ui);
    let own = if role == Role::Inhaber {
        own
    } else {
        "".into()
    };
    crate::with_session_in_background(
        ui,
        move |s| {
            confirmed(s, &own, |s| s.create_user(&login, &name, role, &password))
                .map(|u| u.display_name)
        },
        |ui, r| {
            match r {
                Ok(name) => {
                    clear_forms(&ui.global::<Users>());
                    status(ui, format!("„{name}“ wurde angelegt."), false);
                }
                Err(e) => status(ui, e, true),
            }
            load(ui);
        },
    );
}

fn set_role(ui: &AppWindow, row: i32, role: i32) {
    let (Some(user), Some(role)) = (user_at(row), role_at(role)) else {
        return;
    };
    if user.role == role {
        return;
    }
    let u = ui.global::<Users>();
    if role == Role::Inhaber {
        // The list shows the present role until it is confirmed.
        load(ui);
        clear_open(&u);
        status(ui, "", false);
        return u.set_promote(row);
    }
    u.set_promote(-1);
    let result = with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(s.set_role(user.id, role)),
        _ => None,
    });
    match result {
        Some(Ok(())) => status(ui, new_role(&user, role), false),
        Some(Err(e)) => status(ui, e.to_string(), true),
        None => {}
    }
    // Also resets the combo box when the change was refused.
    load(ui);
}

fn new_role(user: &User, role: Role) -> String {
    format!(
        "{} hat jetzt die Rolle {}. Die Änderung gilt ab der nächsten Anmeldung.",
        user.display_name,
        role.as_str()
    )
}

fn promote(ui: &AppWindow) {
    let Some(user) = user_at(ui.global::<Users>().get_promote()) else {
        return;
    };
    let own = own_password(ui);
    let id = user.id;
    crate::with_session_in_background(
        ui,
        move |s| confirmed(s, &own, |s| s.set_role(id, Role::Inhaber)),
        move |ui, r| {
            match r {
                Ok(()) => {
                    ui.global::<Users>().set_promote(-1);
                    status(ui, new_role(&user, Role::Inhaber), false);
                }
                Err(e) => status(ui, e, true),
            }
            load(ui);
        },
    );
}

fn set_password(ui: &AppWindow) {
    let u = ui.global::<Users>();
    let Some(user) = user_at(u.get_pw_user()) else {
        return;
    };
    let password = match matching(&u.get_pw1(), &u.get_pw2()) {
        Ok(p) => p,
        Err(e) => return status(ui, e, true),
    };
    let reactivate = !user.active;
    let name = user.display_name.clone();
    let own = own_password(ui);
    crate::with_session_in_background(
        ui,
        move |s| {
            confirmed(s, &own, |s| {
                if reactivate {
                    s.reactivate_user(user.id, &password)
                } else {
                    s.change_password(user.id, &password)
                }
            })
        },
        move |ui, r| {
            match r {
                Ok(()) => {
                    let u = ui.global::<Users>();
                    u.set_pw_user(-1);
                    u.set_pw1("".into());
                    u.set_pw2("".into());
                    let what = if reactivate {
                        "ist wieder aktiv"
                    } else {
                        "hat ein neues Passwort"
                    };
                    status(ui, format!("{name} {what}."), false);
                }
                Err(e) => status(ui, e, true),
            }
            load(ui);
        },
    );
}

fn deactivate(ui: &AppWindow, row: i32) {
    let Some(user) = user_at(row) else { return };
    ui.global::<Users>().set_confirm_deactivate(-1);
    let result = with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(s.deactivate_user(user.id)),
        _ => None,
    });
    match result {
        Some(Ok(())) => status(ui, format!("{} ist deaktiviert.", user.display_name), false),
        Some(Err(e)) => status(ui, e.to_string(), true),
        None => {}
    }
    load(ui);
}

/// Opens the form for the name and the profession of one account.
fn edit(ui: &AppWindow, row: i32) {
    let Some(user) = user_at(row) else { return };
    let result = with_app(|app| match &app.phase {
        Phase::Unlocked(s) => Some(
            s.user_profession(user.id)
                .and_then(|p| Ok((p, s.former_names(user.id)?))),
        ),
        _ => None,
    });
    match result {
        Some(Ok((profession, former))) => {
            with_app(|app| app.users.editing = Some(user.id));
            let u = ui.global::<Users>();
            clear_open(&u);
            u.set_edit_name(user.display_name.into());
            u.set_edit_profession(profession.into());
            u.set_former_names(former.into());
            u.set_edit_user(row);
            status(ui, "", false);
        }
        Some(Err(e)) => status(ui, e.to_string(), true),
        None => {}
    }
}

fn save_edit(ui: &AppWindow) {
    let u = ui.global::<Users>();
    let (name, profession) = (u.get_edit_name(), u.get_edit_profession());
    let result = with_app(|app| match (&mut app.phase, app.users.editing) {
        (Phase::Unlocked(s), Some(user)) => Some(
            // Whatever is refused, the input stays in the form.
            s.set_name_and_profession(user, &name, &profession)
                .map(|()| (user == s.user().id).then(|| s.user().display_name.clone())),
        ),
        _ => None,
    });
    match result {
        Some(Ok(me)) => {
            if let Some(name) = me {
                ui.set_user_name(name.into());
            }
            close_edit(&u);
            status(ui, "Name und Berufsbezeichnung sind gespeichert.", false);
        }
        Some(Err(e)) => return status(ui, e.to_string(), true),
        None => {}
    }
    load(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_round_trip_through_combo_index() {
        for role in Role::ALL {
            assert_eq!(role_at(role_index(role)), Some(role));
        }
        assert_eq!(role_at(-1), None);
        assert_eq!(role_at(9), None);
    }

    #[test]
    fn passwords_must_match() {
        assert_eq!(
            matching("geheim-123", "geheim-123"),
            Ok("geheim-123".into())
        );
        assert!(matching("geheim-123", "geheim-124").is_err());
        assert!(matching("", "").is_err());
    }
}
