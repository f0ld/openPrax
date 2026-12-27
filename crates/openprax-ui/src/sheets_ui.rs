//! Block „Rezepte“ on the card (P6-12): the sheets so far, to repeat, reprint
//! or withdraw them.

use openprax_app::{AppError, Session, Sheet};
use openprax_domain::Permission;
use openprax_domain::prescription::SheetKind;
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::billing_ui::model;
use crate::services_ui::german;
use crate::{AppWindow, Phase, SheetRow, Sheets, patients_ui, printing, rx_ui, with_app};

/// Sheets shown unless all are asked for.
const ROWS: usize = 3;

#[derive(Default)]
pub struct SheetsState {
    sheets: Vec<Sheet>,
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut SheetsState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.sheets)),
        _ => None,
    })
}

pub fn wire(ui: &AppWindow) {
    let v = ui.global::<Sheets>();
    let w = ui.as_weak();
    v.on_select(move |i| {
        let ui = w.unwrap();
        let v = ui.global::<Sheets>();
        close_actions(&v);
        v.set_selected(if v.get_selected() == i { -1 } else { i });
    });
    let w = ui.as_weak();
    v.on_toggle_all(move || {
        let ui = w.unwrap();
        let v = ui.global::<Sheets>();
        v.set_show_all(!v.get_show_all());
        refresh(&ui);
    });
    let w = ui.as_weak();
    v.on_repeat(move |i| {
        if let Some(sheet) = sheet_at(i) {
            rx_ui::start(&w.unwrap(), Some(&sheet.id));
        }
    });
    let w = ui.as_weak();
    v.on_reprint(move |i| reprint(&w.unwrap(), i));
    let w = ui.as_weak();
    v.on_withdraw(move |i| withdraw(&w.unwrap(), i));
}

/// After unlock. Runs inside the app borrow.
pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    let role = s.user().role;
    let v = ui.global::<Sheets>();
    v.set_allowed(role.allows(Permission::ReadClinical));
    v.set_can_write(role.allows(Permission::WriteClinical));
}

fn close_actions(v: &Sheets<'_>) {
    v.set_withdrawing(false);
    v.set_reason("".into());
    v.set_status("".into());
}

/// Forgets everything (lock).
pub fn clear(ui: &AppWindow) {
    with_app(|app| app.sheets = SheetsState::default());
    let v = ui.global::<Sheets>();
    v.set_allowed(false);
    v.set_can_write(false);
    v.set_show_all(false);
    v.set_has_more(false);
    v.set_draft(false);
    v.set_selected(-1);
    close_actions(&v);
    v.set_rows(ModelRc::default());
    v.set_rows_info("".into());
    notice(ui, "", false);
}

/// A card was opened: start with the newest sheets. Those of the card before
/// go first, so that none is left if loading fails.
pub fn card_opened(ui: &AppWindow) {
    with_app(|app| app.sheets = SheetsState::default());
    let v = ui.global::<Sheets>();
    v.set_rows(ModelRc::default());
    v.set_has_more(false);
    v.set_draft(false);
    v.set_show_all(false);
    notice(ui, "", false);
    refresh(ui);
}

/// What happened, in the middle of the card.
pub fn notice(ui: &AppWindow, text: impl Into<SharedString>, error: bool) {
    let v = ui.global::<Sheets>();
    v.set_notice(text.into());
    v.set_notice_is_error(error);
}

fn status(ui: &AppWindow, text: impl Into<SharedString>, error: bool) {
    let v = ui.global::<Sheets>();
    v.set_status(text.into());
    v.set_status_is_error(error);
}

fn row(s: &Sheet) -> SheetRow {
    let first = s.items.first().map(|i| i.name.clone()).unwrap_or_default();
    let title = match s.items.len() {
        0 | 1 => first,
        2 => format!("{first} und ein weiteres"),
        n => format!("{first} und {} weitere", n - 1),
    };
    let kind = match s.kind {
        SheetKind::Prescription => "Privatrezept",
        SheetKind::Recommendation => "Empfehlung",
    };
    let state = if s.withdrawn.is_some() {
        " · zurückgezogen"
    } else {
        ""
    };
    SheetRow {
        title: title.into(),
        info: format!("{} · {kind}{state}", german(s.issued_on)).into(),
        withdrawn: s.withdrawn.is_some(),
    }
}

/// Loads the sheets of the open card.
pub fn refresh(ui: &AppWindow) {
    let v = ui.global::<Sheets>();
    v.set_selected(-1);
    close_actions(&v);
    if !v.get_allowed() {
        return;
    }
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let all = v.get_show_all();
    let can_write = v.get_can_write();
    let result = with_session(|s, state| {
        state.sheets = s.sheets(patient, (!all).then_some(ROWS + 1))?;
        // Not on a blocked record; there is nothing to go on with.
        let draft = can_write && s.sheet_proposal(patient).is_ok_and(|p| p.resumed);
        Ok::<_, AppError>((state.sheets.iter().map(row).collect::<Vec<_>>(), draft))
    });
    match result {
        Some(Ok((mut rows, draft))) => {
            v.set_has_more(rows.len() > ROWS);
            if !all {
                rows.truncate(ROWS);
            }
            v.set_rows_info(
                match (rows.is_empty(), draft) {
                    (_, true) => "Ein Entwurf ist gespeichert.",
                    (true, false) => "Noch keine ausgestellt",
                    (false, false) => "",
                }
                .into(),
            );
            v.set_draft(draft);
            v.set_rows(model(rows));
        }
        Some(Err(e)) => v.set_rows_info(e.to_string().into()),
        None => {}
    }
}

fn sheet_at(i: i32) -> Option<Sheet> {
    with_app(|app| {
        let i = usize::try_from(i).ok()?;
        app.sheets.sheets.get(i).cloned()
    })
}

fn reprint(ui: &AppWindow, i: i32) {
    let Some(sheet) = sheet_at(i) else { return };
    let result = with_session(|s, _| s.sheet_document(&sheet.id));
    match result.map(|r| {
        r.map_err(|e| e.to_string())
            .and_then(|pdf| printing::print_pdf(&pdf))
    }) {
        Some(Ok(())) => status(ui, rx_ui::PRINTING, false),
        Some(Err(e)) => status(ui, e, true),
        None => {}
    }
}

fn withdraw(ui: &AppWindow, i: i32) {
    let Some(sheet) = sheet_at(i) else { return };
    let reason = ui.global::<Sheets>().get_reason().trim().to_owned();
    if reason.is_empty() {
        return status(ui, "Bitte einen Grund angeben.", true);
    }
    match with_session(|s, _| s.withdraw_sheet(&sheet.id, &reason)) {
        Some(Ok(_)) => {
            patients_ui::entry_changed(ui, sheet.entry_id);
            refresh(ui);
            status(ui, "Zurückgezogen und vermerkt.", false);
        }
        Some(Err(e)) => status(ui, e.to_string(), true),
        None => {}
    }
}
