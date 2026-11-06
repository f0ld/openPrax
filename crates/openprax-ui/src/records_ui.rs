//! Behandlungsende on the card and the yearly retention review (P2-18).

use openprax_app::{AppError, RetentionInfo, ReviewItem, Session, today};
use openprax_domain::retention::RetentionState;
use openprax_domain::search::parse_german_date;
use openprax_domain::{PatientId, Permission};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{AppWindow, Phase, Records, ReviewRow, patients_ui, with_app};

#[derive(Default)]
pub struct RecordsState {
    review: Vec<ReviewItem>,
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut RecordsState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.records)),
        _ => None,
    })
}

fn german(d: jiff::civil::Date) -> String {
    d.strftime("%d.%m.%Y").to_string()
}

pub fn wire(ui: &AppWindow) {
    let r = ui.global::<Records>();
    let w = ui.as_weak();
    r.on_close_treatment(move || close(&w.unwrap()));
    let w = ui.as_weak();
    r.on_reopen(move || set_end(&w.unwrap(), None));
    let w = ui.as_weak();
    r.on_load_review(move || load_review(&w.unwrap()));
    let w = ui.as_weak();
    r.on_review_open(move |i| review_open(&w.unwrap(), i));
}

/// After unlock: permissions and the yearly reminder.
pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    let r = ui.global::<Records>();
    r.set_can_review(s.user().role.allows(Permission::DeleteRecords));
    r.set_review_due(s.retention_review_due(today()).unwrap_or(false));
}

/// Re-checks whether the yearly review reminder is shown.
pub fn refresh_due(ui: &AppWindow) {
    let due = with_session(|s, _| s.retention_review_due(today()).unwrap_or(false));
    if let Some(due) = due {
        ui.global::<Records>().set_review_due(due);
    }
}

/// Status line and info for a record's retention state.
pub fn describe(info: &RetentionInfo, today: jiff::civil::Date) -> (String, String) {
    let until = info
        .retain_until
        .map(|d| format!("Aufzubewahren bis {}.", german(d)))
        .unwrap_or_default();
    let end = info.treatment_end.map(german).unwrap_or_default();
    match info.state(today) {
        RetentionState::Aktiv => ("In Behandlung".into(), String::new()),
        RetentionState::Abgeschlossen => (format!("Abgeschlossen am {end}"), until),
        RetentionState::Gesperrt if info.treatment_end.is_some() => {
            (format!("Gesperrt · abgeschlossen am {end}"), until)
        }
        RetentionState::Gesperrt => ("Gesperrt".into(), String::new()),
        RetentionState::Loeschbar => (
            format!("Abgeschlossen am {end} · Frist abgelaufen"),
            format!(
                "Aufbewahrungsfrist endete am {}. Die Akte steht auf der Prüfliste.",
                info.retain_until.map(german).unwrap_or_default()
            ),
        ),
        RetentionState::Geloescht => ("Gelöscht".into(), String::new()),
    }
}

/// Loads the panel for the open card.
pub fn refresh(ui: &AppWindow) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let result = with_session(|s, _| {
        let can_close = s.user().role.allows(Permission::WriteClinical);
        s.retention(patient).map(|i| (i, can_close))
    });
    let r = ui.global::<Records>();
    match result {
        Some(Ok((info, can_close))) => {
            let (status, text) = describe(&info, today());
            r.set_status(status.into());
            r.set_info(text.into());
            r.set_closed(info.treatment_end.is_some());
            r.set_can_close(can_close);
        }
        Some(Err(e)) => r.set_error(e.to_string().into()),
        None => {}
    }
}

/// Resets the card panel (opening another card, lock).
pub fn clear(ui: &AppWindow) {
    let r = ui.global::<Records>();
    r.set_status("".into());
    r.set_info("".into());
    r.set_closed(false);
    r.set_can_close(false);
    r.set_closing(false);
    r.set_end_date(german(today()).into());
    r.set_error("".into());
}

/// Forgets everything (lock).
pub fn reset(ui: &AppWindow) {
    clear(ui);
    with_app(|app| app.records = RecordsState::default());
    let r = ui.global::<Records>();
    r.set_can_review(false);
    r.set_review_due(false);
    r.set_review_rows(ModelRc::default());
    r.set_review_status("".into());
}

fn close(ui: &AppWindow) {
    let r = ui.global::<Records>();
    match parse_german_date(&r.get_end_date()) {
        Some(d) => set_end(ui, Some(d)),
        None => r.set_error("Bitte das Datum als TT.MM.JJJJ eingeben.".into()),
    }
}

fn set_end(ui: &AppWindow, end: Option<jiff::civil::Date>) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let result = with_session(|s, _| s.set_treatment_end(patient, end));
    let r = ui.global::<Records>();
    match result {
        Some(Ok(_)) => {
            clear(ui);
            refresh(ui);
            refresh_due(ui);
        }
        Some(Err(e)) => r.set_error(e.to_string().into()),
        None => {}
    }
}

fn load_review(ui: &AppWindow) {
    let day = today();
    let result = with_session(|s, state| {
        state.review = s.retention_review(day)?;
        Ok::<_, AppError>(state.review.iter().map(review_row).collect::<Vec<_>>())
    });
    let r = ui.global::<Records>();
    match result {
        Some(Ok(rows)) => {
            r.set_review_status(
                match rows.len() {
                    0 => "Keine Akte mit abgelaufener Frist.".to_owned(),
                    1 => "1 Akte mit abgelaufener Frist.".to_owned(),
                    n => format!("{n} Akten mit abgelaufener Frist."),
                }
                .into(),
            );
            r.set_review_rows(ModelRc::new(VecModel::from(rows)));
            r.set_review_due(false);
        }
        Some(Err(e)) => r.set_review_status(e.to_string().into()),
        None => return,
    }
    ui.set_page("retention".into());
}

fn review_row(i: &ReviewItem) -> ReviewRow {
    ReviewRow {
        name: i.display_name.clone().into(),
        info: format!(
            "Nr. {} · geb. {} · Behandlungsende {} · Frist bis {}",
            i.patient_no,
            german(i.birth_date),
            german(i.treatment_end),
            german(i.retain_until)
        )
        .into(),
        blocked: i.blocked,
    }
}

fn review_open(ui: &AppWindow, i: i32) {
    let id: Option<PatientId> = with_app(|app| {
        usize::try_from(i)
            .ok()
            .and_then(|i| app.records.review.get(i))
            .map(|r| r.patient_id)
    });
    if let Some(id) = id {
        patients_ui::open_patient(ui, id);
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn status_texts() {
        let mut info = RetentionInfo {
            treatment_end: None,
            retain_until: None,
            blocked: false,
            blocked_reason: String::new(),
            deleted_at: None,
        };
        assert_eq!(describe(&info, date(2026, 1, 1)).0, "In Behandlung");
        info.treatment_end = Some(date(2020, 5, 31));
        info.retain_until = Some(date(2030, 5, 31));
        assert_eq!(
            describe(&info, date(2026, 1, 1)),
            (
                "Abgeschlossen am 31.05.2020".to_owned(),
                "Aufzubewahren bis 31.05.2030.".to_owned()
            )
        );
        assert!(
            describe(&info, date(2030, 6, 1))
                .0
                .contains("Frist abgelaufen")
        );
    }
}
