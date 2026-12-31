//! Consents panel on the card (P2-15).

use openprax_app::{AppError, Consent, NoticeStatus, Session};
use openprax_domain::Permission;
use openprax_domain::consent::ConsentKind;
use openprax_domain::search::parse_german_date;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::patients_ui;
use crate::{AppWindow, ConsentRow, Consents, Phase, with_app};

#[derive(Default)]
pub struct ConsentState {
    consents: Vec<Consent>,
    /// Attachment IDs offered as signed documents; index 0 is "ohne Dokument".
    doc_ids: Vec<Option<String>>,
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut ConsentState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.consents)),
        _ => None,
    })
}

fn german(d: jiff::civil::Date) -> String {
    d.strftime("%d.%m.%Y").to_string()
}

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<Consents>();
    c.set_kind_labels(ModelRc::new(VecModel::from(
        ConsentKind::ALL
            .iter()
            .map(|k| SharedString::from(k.label()))
            .collect::<Vec<_>>(),
    )));
    let w = ui.as_weak();
    c.on_add(move || add(&w.unwrap()));
    let w = ui.as_weak();
    c.on_notice_given(move || {
        let ui = w.unwrap();
        let kind = ConsentKind::Datenschutzhinweis;
        record(&ui, kind, jiff::Zoned::now().date(), None);
    });
    let w = ui.as_weak();
    c.on_print_notice(move || {
        if let Err(e) = crate::documents_ui::print_notice() {
            w.unwrap().global::<Consents>().set_error(e.into());
        }
    });
    let w = ui.as_weak();
    c.on_request_revoke(move |i| {
        let ui = w.unwrap();
        let text = with_app(|app| {
            usize::try_from(i)
                .ok()
                .and_then(|i| app.consents.consents.get(i))
                .map(|c| {
                    format!(
                        "Widerruf von „{}“ ab heute erfassen? {}",
                        c.kind.label(),
                        c.kind.revoke_consequence()
                    )
                })
        });
        if let Some(text) = text {
            let c = ui.global::<Consents>();
            c.set_revoke_text(text.into());
            c.set_revoke_pending(i);
        }
    });
    let w = ui.as_weak();
    c.on_confirm_revoke(move || revoke(&w.unwrap()));
}

/// Loads the panel for the open card (and after attachments change).
pub fn refresh(ui: &AppWindow) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let docs = patients_ui::attachment_choices();
    let result = with_session(|s, state| {
        let blocked = s.retention(patient).is_ok_and(|r| r.blocked);
        let can_edit = s.user().role.allows(Permission::WriteMasterData) && !blocked;
        let can_link = can_edit && s.user().role.allows(Permission::ReadClinical);
        state.consents = s.consents(patient)?;
        state.doc_ids = std::iter::once(None)
            .chain(if can_link {
                docs.iter().map(|(id, _)| Some(id.clone())).collect()
            } else {
                Vec::new()
            })
            .collect();
        let rows: Vec<ConsentRow> = state.consents.iter().map(row).collect();
        let labels: Vec<SharedString> = std::iter::once(SharedString::from("ohne Dokument"))
            .chain(if can_link {
                docs.iter()
                    .map(|(_, n)| SharedString::from(format!("Dokument: {n}")))
                    .collect()
            } else {
                Vec::new()
            })
            .collect();
        let notice_due = can_edit
            && !state
                .consents
                .iter()
                .any(|c| c.kind == ConsentKind::Datenschutzhinweis && c.is_active());
        let printable = notice_due && matches!(s.notice_status()?, NoticeStatus::Approved(_));
        // What is still missing is offered first: a new patient is handed the
        // notice, signs the contract, and so on.
        let next = ConsentKind::ALL.iter().position(|kind| {
            !state
                .consents
                .iter()
                .any(|c| c.kind == *kind && c.is_active())
        });
        Ok::<_, AppError>((rows, labels, can_edit, notice_due, printable, next))
    });
    let c = ui.global::<Consents>();
    match result {
        Some(Ok((rows, labels, can_edit, notice_due, printable, next))) => {
            if !c.get_adding() {
                c.set_new_kind(next.and_then(|i| i32::try_from(i).ok()).unwrap_or(0));
            }
            c.set_notice_due(notice_due);
            c.set_notice_printable(printable);
            c.set_rows(ModelRc::new(VecModel::from(rows)));
            c.set_doc_labels(ModelRc::new(VecModel::from(labels)));
            c.set_can_edit(can_edit);
        }
        Some(Err(e)) => c.set_error(e.to_string().into()),
        None => {}
    }
}

fn row(c: &Consent) -> ConsentRow {
    let revoked = c
        .revoked_at
        .map(|r| format!(" · widerrufen am {}", german(r)))
        .unwrap_or_default();
    let document = if c.document_id.is_some() {
        " · mit Dokument"
    } else {
        ""
    };
    let info = format!(
        "{} {}{revoked}{document}",
        c.kind.date_label(),
        german(c.granted_at)
    );
    ConsentRow {
        id: c.id.clone().into(),
        label: c.kind.label().into(),
        info: info.into(),
        active: c.is_active(),
    }
}

/// Resets the panel (opening another card, lock).
pub fn clear(ui: &AppWindow) {
    with_app(|app| app.consents = ConsentState::default());
    let c = ui.global::<Consents>();
    c.set_rows(ModelRc::default());
    c.set_doc_labels(ModelRc::new(VecModel::from(vec![SharedString::from(
        "ohne Dokument",
    )])));
    c.set_notice_due(false);
    c.set_notice_printable(false);
    c.set_adding(false);
    c.set_new_kind(0);
    c.set_new_doc(0);
    c.set_new_date(german(jiff::Zoned::now().date()).into());
    c.set_error("".into());
    c.set_revoke_pending(-1);
}

fn add(ui: &AppWindow) {
    let c = ui.global::<Consents>();
    let Some(date) = parse_german_date(&c.get_new_date()) else {
        return c.set_error("Bitte das Datum als TT.MM.JJJJ eingeben.".into());
    };
    let kind = usize::try_from(c.get_new_kind())
        .ok()
        .and_then(|i| ConsentKind::ALL.get(i))
        .copied();
    let Some(kind) = kind else { return };
    let doc_index = usize::try_from(c.get_new_doc()).unwrap_or(0);
    let doc = with_app(|app| app.consents.doc_ids.get(doc_index).cloned().flatten());
    record(ui, kind, date, doc.as_deref());
}

fn record(ui: &AppWindow, kind: ConsentKind, date: jiff::civil::Date, document: Option<&str>) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let c = ui.global::<Consents>();
    let result = with_session(|s, _| s.add_consent(patient, kind, date, document));
    match result {
        Some(Ok(_)) => {
            clear(ui);
            refresh(ui);
        }
        Some(Err(e)) => c.set_error(e.to_string().into()),
        None => {}
    }
}

fn revoke(ui: &AppWindow) {
    let c = ui.global::<Consents>();
    let Ok(i) = usize::try_from(c.get_revoke_pending()) else {
        return;
    };
    let today = jiff::Zoned::now().date();
    let result = with_session(|s, state| {
        let id = state
            .consents
            .get(i)
            .map(|c| c.id.clone())
            .ok_or(AppError::NotFound)?;
        s.revoke_consent(&id, today)
    });
    c.set_revoke_pending(-1);
    match result {
        Some(Ok(_)) => refresh(ui),
        Some(Err(e)) => c.set_error(e.to_string().into()),
        None => {}
    }
}
