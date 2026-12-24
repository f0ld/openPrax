//! The practice's data-protection and `GoBD` documents (P3-22 to P3-24).

use openprax_app::{
    AppError, ComplianceDoc, NoticeStatus, PracticeDetails, PracticeInfo, Session, Workstation,
    today,
};
use openprax_domain::Permission;
use openprax_domain::authority::AUTHORITIES;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{App, AppWindow, DocumentRow, Documents, Phase, with_app};

#[derive(Default)]
pub struct DocumentsState {
    /// The patient information opened for printing: a temp file, deleted on
    /// lock and on exit.
    notice_pdf: Option<tempfile::NamedTempFile>,
}

const fn about(doc: ComplianceDoc) -> &'static str {
    match doc {
        ComplianceDoc::PatientNotice => {
            "Art. 13 DSGVO. Zum Aushändigen bei der Aufnahme; auf der Karteikarte lässt sich das Datum vermerken."
        }
        ComplianceDoc::ProcessingRecords => {
            "Art. 30 DSGVO. Pflicht für jede Praxis; bleibt in der Praxis."
        }
        ComplianceDoc::Measures => {
            "Art. 32 DSGVO. Was openPrax schützt und was die Praxis selbst regeln muss, zum Ankreuzen."
        }
        ComplianceDoc::ImpactAssessment => {
            "Art. 35 DSGVO. Mit Prüfung, ob sie für Ihre Praxis überhaupt vorgeschrieben ist."
        }
        ComplianceDoc::ProcedureDocumentation => {
            "Nach den GoBD. Beschreibt, wie die Praxis mit openPrax dokumentiert und sichert. Rechnungen folgen mit dem Rechnungsmodul."
        }
    }
}

pub fn workstation(app: &App) -> Workstation {
    Workstation {
        backup_dir: app.config.backup_dir.display().to_string(),
        backup_hour: app.config.backup_hour,
        idle_minutes: app.config.idle_minutes.into(),
        update_check: app.config.update_check,
        version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

fn with_session<R>(f: impl FnOnce(&mut Session, &Workstation) -> R) -> Option<R> {
    with_app(|app| {
        let workstation = workstation(app);
        match &mut app.phase {
            Phase::Unlocked(s) => Some(f(s, &workstation)),
            _ => None,
        }
    })
}

pub fn wire(ui: &AppWindow) {
    let d = ui.global::<Documents>();
    d.set_rows(ModelRc::new(VecModel::from(
        ComplianceDoc::ALL
            .iter()
            .map(|doc| DocumentRow {
                title: doc.title().into(),
                about: about(*doc).into(),
            })
            .collect::<Vec<_>>(),
    )));
    d.set_states(ModelRc::new(VecModel::from(
        std::iter::once("Bundesland wählen …")
            .chain(AUTHORITIES.iter().map(|(state, _)| *state))
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    )));
    let w = ui.as_weak();
    d.on_load(move || load(&w.unwrap()));
    let w = ui.as_weak();
    d.on_pick_state(move |i| {
        let picked = usize::try_from(i - 1).ok().and_then(|i| AUTHORITIES.get(i));
        if let Some((_, authority)) = picked {
            w.unwrap()
                .global::<Documents>()
                .set_authority((*authority).into());
        }
    });
    let w = ui.as_weak();
    d.on_save_answers(move || save_answers(&w.unwrap()));
    let w = ui.as_weak();
    d.on_approve(move || {
        let ui = w.unwrap();
        match with_session(|s, _| s.approve_notice(today())) {
            Some(Ok(())) => refresh_notice(&ui),
            Some(Err(e)) => status(&ui, e.to_string(), true),
            None => {}
        }
    });
    let w = ui.as_weak();
    d.on_prepare(move |i| prepare(&w.unwrap(), i));
    let w = ui.as_weak();
    d.on_save_document(move || save_document(&w.unwrap()));
    let w = ui.as_weak();
    d.on_show_saved(move || {
        let ui = w.unwrap();
        let d = ui.global::<Documents>();
        if let Err(e) = crate::open_with_system(std::path::Path::new(&d.get_saved())) {
            save_status(&ui, e, true);
        }
    });
}

pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    ui.global::<Documents>()
        .set_can_manage(s.user().role.allows(Permission::ManagePractice));
}

/// Opens the approved patient information for printing, from the card.
pub fn print_notice() -> Result<(), String> {
    let pdf = with_session(|s, w| s.compliance_pdf(ComplianceDoc::PatientNotice, w, today()))
        .ok_or("openPrax ist gesperrt")?
        .map_err(|e| e.to_string())?;
    let file = tempfile::Builder::new()
        .prefix("Patienteninformation-")
        .suffix(".pdf")
        .tempfile()
        .map_err(|e| e.to_string())?;
    std::fs::write(file.path(), pdf).map_err(|e| e.to_string())?;
    let path = file.path().to_owned();
    with_app(|app| app.documents.notice_pdf = Some(file));
    crate::open_with_system(&path)
}

/// Forgets everything (lock).
pub fn clear(ui: &AppWindow) {
    with_app(|app| app.documents = DocumentsState::default());
    let d = ui.global::<Documents>();
    d.set_can_manage(false);
    show_answers(&d, &PracticeInfo::default(), &PracticeDetails::default());
    status(ui, "", false);
    save_status(ui, "", false);
    d.set_notice_status("".into());
    d.set_notice_approved(false);
    d.set_notice_complete(false);
    d.set_notice_checked(false);
    d.set_open(-1);
    d.set_path("".into());
    d.set_saved("".into());
}

fn status(ui: &AppWindow, text: impl Into<SharedString>, error: bool) {
    let d = ui.global::<Documents>();
    d.set_status(text.into());
    d.set_status_is_error(error);
}

fn save_status(ui: &AppWindow, text: impl Into<SharedString>, error: bool) {
    let d = ui.global::<Documents>();
    d.set_save_status(text.into());
    d.set_save_error(error);
}

fn show_answers(d: &Documents<'_>, p: &PracticeInfo, a: &PracticeDetails) {
    d.set_name(p.name.as_str().into());
    d.set_owner(p.owner.as_str().into());
    d.set_address(p.address.as_str().into());
    d.set_tax_number(p.tax_number.as_str().into());
    d.set_permit_authority(p.permit_authority.as_str().into());
    d.set_phone(a.phone.as_str().into());
    d.set_email(a.email.as_str().into());
    d.set_officer(a.officer.as_str().into());
    d.set_authority(a.authority.as_str().into());
    d.set_recipients(a.recipients.as_str().into());
    d.set_backup_place(a.backup_place.as_str().into());
    d.set_it_support(a.it_support.as_str().into());
}

fn load(ui: &AppWindow) {
    let result = with_session(|s, _| Ok::<_, AppError>((s.practice()?, s.practice_details()?)));
    match result {
        Some(Ok((practice, details))) => {
            show_answers(&ui.global::<Documents>(), &practice, &details);
            status(ui, "", false);
            save_status(ui, "", false);
            ui.global::<Documents>().set_open(-1);
            ui.global::<Documents>().set_saved("".into());
        }
        Some(Err(e)) => status(ui, e.to_string(), true),
        None => return,
    }
    refresh_notice(ui);
    ui.set_page("documents".into());
}

/// How far the patient information is, in one sentence.
pub fn describe(status: &NoticeStatus) -> String {
    match status {
        NoticeStatus::Incomplete(missing) => format!(
            "Noch unvollständig. Es fehlt: {}. Bis dahin entsteht nur ein Entwurf.",
            missing.join(", ")
        ),
        NoticeStatus::Draft => "Vollständig, aber noch nicht freigegeben.".into(),
        NoticeStatus::Changed => {
            "Seit der letzten Freigabe hat sich der Text geändert. Bitte erneut prüfen und freigeben.".into()
        }
        NoticeStatus::Approved(date) => format!(
            "Freigegeben am {}. Sie kann ausgehändigt werden.",
            date.strftime("%d.%m.%Y")
        ),
    }
}

fn refresh_notice(ui: &AppWindow) {
    let d = ui.global::<Documents>();
    d.set_notice_checked(false);
    match with_session(|s, _| s.notice_status()) {
        Some(Ok(state)) => {
            d.set_notice_status(describe(&state).into());
            d.set_notice_approved(matches!(state, NoticeStatus::Approved(_)));
            d.set_notice_complete(!matches!(state, NoticeStatus::Incomplete(_)));
        }
        Some(Err(e)) => d.set_notice_status(e.to_string().into()),
        None => {}
    }
}

fn save_answers(ui: &AppWindow) {
    let d = ui.global::<Documents>();
    let text = |s: SharedString| s.trim().to_owned();
    let practice = PracticeInfo {
        name: text(d.get_name()),
        owner: text(d.get_owner()),
        address: text(d.get_address()),
        tax_number: text(d.get_tax_number()),
        permit_authority: text(d.get_permit_authority()),
    };
    let details = PracticeDetails {
        phone: text(d.get_phone()),
        email: text(d.get_email()),
        officer: text(d.get_officer()),
        authority: text(d.get_authority()),
        recipients: text(d.get_recipients()),
        backup_place: text(d.get_backup_place()),
        it_support: text(d.get_it_support()),
        notice_approval: String::new(),
    };
    match with_session(|s, _| s.set_practice_details(&practice, &details)) {
        Some(Ok(())) => {
            crate::practice_renamed(ui, &practice.name);
            status(ui, "Gespeichert.", false);
            refresh_notice(ui);
        }
        Some(Err(e)) => status(ui, e.to_string(), true),
        None => {}
    }
}

fn document(i: i32) -> Option<ComplianceDoc> {
    usize::try_from(i)
        .ok()
        .and_then(|i| ComplianceDoc::ALL.get(i))
        .copied()
}

fn prepare(ui: &AppWindow, i: i32) {
    let Some(doc) = document(i) else { return };
    let dir = directories::UserDirs::new()
        .and_then(|u| u.document_dir().map(std::path::Path::to_path_buf))
        .unwrap_or_default();
    let name = format!("{}-{}.pdf", doc.file_stem(), today());
    let d = ui.global::<Documents>();
    d.set_path(dir.join(name).to_string_lossy().into_owned().into());
    d.set_saved("".into());
    save_status(ui, "", false);
    d.set_open(i);
}

fn save_document(ui: &AppWindow) {
    let d = ui.global::<Documents>();
    let Some(doc) = document(d.get_open()) else {
        return;
    };
    let dest = d.get_path().trim().to_owned();
    if dest.is_empty() {
        return save_status(ui, "Bitte eine Zieldatei angeben.", true);
    }
    let result =
        with_session(|s, w| s.save_compliance_pdf(doc, w, today(), std::path::Path::new(&dest)));
    match result {
        Some(Ok(())) => {
            d.set_open(-1);
            save_status(ui, format!("Gespeichert: {dest}"), false);
            d.set_saved(dest.into());
        }
        Some(Err(e)) => save_status(ui, e.to_string(), true),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notice_status_texts() {
        let missing = NoticeStatus::Incomplete(vec!["Anschrift", "Empfänger"]);
        assert!(describe(&missing).contains("Es fehlt: Anschrift, Empfänger."));
        let approved = NoticeStatus::Approved(jiff::civil::date(2026, 12, 23));
        assert!(describe(&approved).starts_with("Freigegeben am 23.12.2026."));
    }
}
