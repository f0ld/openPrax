//! Access-log viewer (P2-20).

use openprax_app::{AccessRecord, action_label};
use openprax_domain::{Permission, UserId};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{AccessLog, AccessRow, AppWindow, Phase, with_app};

/// Rows shown at most; filter for older ones.
const LIMIT: usize = 500;

#[derive(Default)]
pub struct AccessLogState {
    /// User IDs behind the filter labels; index 0 is "Alle Benutzer".
    users: Vec<Option<UserId>>,
}

pub fn wire(ui: &AppWindow) {
    let a = ui.global::<AccessLog>();
    let w = ui.as_weak();
    a.on_load(move || load(&w.unwrap()));
    let w = ui.as_weak();
    a.on_show_for_card(move || {
        let ui = w.unwrap();
        let no = crate::patients_ui::current_patient_no();
        if let Some(no) = no {
            let a = ui.global::<AccessLog>();
            a.set_user_index(0);
            a.set_patient_no(no.to_string().into());
            ui.set_page("access-log".into());
            load(&ui);
        }
    });
}

/// After unlock: permission and the user filter.
/// Runs inside the app borrow, so it gets its state passed in.
pub fn on_unlocked(ui: &AppWindow, s: &openprax_app::Session, state: &mut AccessLogState) {
    let a = ui.global::<AccessLog>();
    let can = s.user().role.allows(Permission::ViewAccessLog);
    a.set_can_view(can);
    let users = if can {
        s.users().unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut labels = vec![SharedString::from("Alle Benutzer")];
    labels.extend(
        users
            .iter()
            .map(|u| SharedString::from(u.display_name.as_str())),
    );
    a.set_user_labels(ModelRc::new(VecModel::from(labels)));
    a.set_user_index(0);
    state.users = std::iter::once(None)
        .chain(users.iter().map(|u| Some(u.id)))
        .collect();
}

pub fn clear(ui: &AppWindow) {
    with_app(|app| app.access_log = AccessLogState::default());
    let a = ui.global::<AccessLog>();
    a.set_can_view(false);
    a.set_rows(ModelRc::default());
    a.set_user_labels(ModelRc::new(VecModel::from(vec![SharedString::from(
        "Alle Benutzer",
    )])));
    a.set_user_index(0);
    a.set_patient_no("".into());
    a.set_status("".into());
}

fn load(ui: &AppWindow) {
    let a = ui.global::<AccessLog>();
    let no_text = a.get_patient_no().trim().to_owned();
    let patient_no = if no_text.is_empty() {
        None
    } else if let Ok(n) = no_text.parse::<u32>() {
        Some(n)
    } else {
        a.set_status("Bitte eine Patientennummer (nur Ziffern) eingeben.".into());
        return;
    };
    let index = usize::try_from(a.get_user_index()).unwrap_or(0);
    let result = with_app(|app| {
        let user = app.access_log.users.get(index).copied().flatten();
        match &mut app.phase {
            Phase::Unlocked(s) => Some(s.access_log(user, patient_no, LIMIT)),
            _ => None,
        }
    });
    match result {
        Some(Ok(records)) => {
            a.set_status(
                match records.len() {
                    0 => "Keine Einträge.".to_owned(),
                    LIMIT => format!("Die neuesten {LIMIT} Einträge – zum Eingrenzen filtern."),
                    n => format!("{n} Einträge, neueste zuerst."),
                }
                .into(),
            );
            let rows: Vec<AccessRow> = records.iter().map(row).collect();
            a.set_rows(ModelRc::new(VecModel::from(rows)));
        }
        Some(Err(e)) => a.set_status(e.to_string().into()),
        None => {}
    }
}

fn row(r: &AccessRecord) -> AccessRow {
    let when = r.at.parse::<jiff::Timestamp>().map_or_else(
        |_| r.at.clone(),
        |t| {
            t.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%d.%m.%Y %H:%M")
                .to_string()
        },
    );
    let patient = match (r.patient_no, r.patient_name.as_str()) {
        (None, _) => "–".to_owned(),
        (Some(no), "") => format!("Nr. {no} (gelöscht)"),
        (Some(no), name) => format!("{name} (Nr. {no})"),
    };
    AccessRow {
        when: when.into(),
        who: r.user_name.clone().into(),
        patient: patient.into(),
        what: action_label(&r.action).into(),
    }
}
