//! Patient list, form and card (P2-05..P2-08, UI of P2-03).
//!
//! These operations take well under the 30–100 ms budgets (see the store
//! benchmarks), so they run on the UI thread.

use std::rc::Rc;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use openprax_app::{AppError, PatientHit, PatientRecord, Session, TimelineEntry};
use openprax_domain::Permission;
use openprax_domain::patient::{InsuranceKind, MasterData, Sex};
use openprax_domain::search::parse_german_date;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{AppWindow, EntryRow, PatientForm, PatientRow, Patients, Phase, with_app};

/// Entries loaded per page of the timeline.
const PAGE: usize = 50;
/// Rows shown in the patient list.
const LIST_LIMIT: usize = 200;

const SEXES: [Sex; 5] = [
    Sex::Unbekannt,
    Sex::Weiblich,
    Sex::Maennlich,
    Sex::Divers,
    Sex::OhneAngabe,
];

/// UI-thread state of the patient screens.
#[derive(Default)]
pub struct PatientScreens {
    hits: Vec<PatientHit>,
    card: Option<PatientRecord>,
    entries: Vec<TimelineEntry>,
    rows_model: Rc<VecModel<PatientRow>>,
    entries_model: Rc<VecModel<EntryRow>>,
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut PatientScreens) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.patients)),
        _ => None,
    })
}

fn local(ts: &str, fmt: &str) -> String {
    ts.parse::<Timestamp>()
        .map(|t| t.to_zoned(TimeZone::system()).strftime(fmt).to_string())
        .unwrap_or_default()
}

fn german_date(d: jiff::civil::Date) -> String {
    d.strftime("%d.%m.%Y").to_string()
}

fn row(h: &PatientHit) -> PatientRow {
    PatientRow {
        id: h.id.to_string().into(),
        no: h.patient_no.to_string().into(),
        name: h.display_name.clone().into(),
        birth: german_date(h.birth_date).into(),
        city: h.city.clone().into(),
    }
}

fn entry_row(e: &TimelineEntry) -> EntryRow {
    EntryRow {
        id: e.id.to_string().into(),
        kind: e.kind.label().into(),
        date: local(&e.created_at, "%d.%m.%Y %H:%M").into(),
        author: e.author_name.clone().into(),
        body: e.body.clone().into(),
        changed: e
            .changed_at
            .as_deref()
            .map(|c| {
                format!(
                    "geändert am {} (Version {})",
                    local(c, "%d.%m.%Y %H:%M"),
                    e.version
                )
            })
            .unwrap_or_default()
            .into(),
    }
}

/// Installs the models and callbacks.
pub fn wire(ui: &AppWindow) {
    let (rows, entries) = with_app(|app| {
        (
            app.patients.rows_model.clone(),
            app.patients.entries_model.clone(),
        )
    });
    let p = ui.global::<Patients>();
    p.set_rows(ModelRc::from(rows));
    p.set_entries(ModelRc::from(entries));

    let w = ui.as_weak();
    p.on_search(move |q| search(&w.unwrap(), &q));
    let w = ui.as_weak();
    p.on_open(move |i| open_index(&w.unwrap(), i));
    let w = ui.as_weak();
    p.on_save_form(move |force| save_form(&w.unwrap(), force));
    let w = ui.as_weak();
    p.on_cancel_form(move || {
        let ui = w.unwrap();
        let editing = ui.global::<Patients>().get_editing();
        ui.set_page(if editing { "card" } else { "patients" }.into());
    });
    let w = ui.as_weak();
    p.on_edit(move || edit(&w.unwrap()));
    let w = ui.as_weak();
    p.on_save_quick_entry(move || save_quick_entry(&w.unwrap()));
    let w = ui.as_weak();
    p.on_load_older(move || load_older(&w.unwrap()));
    let w = ui.as_weak();
    p.on_back(move || show_list(&w.unwrap()));
    let w = ui.as_weak();
    ui.on_show_patients(move || show_list(&w.unwrap()));
    let w = ui.as_weak();
    ui.on_new_patient(move || new_patient(&w.unwrap()));
}

/// Sets role-dependent flags after unlocking.
pub fn on_unlocked(ui: &AppWindow, session: &Session) {
    let role = session.user().role;
    ui.set_can_create(role.allows(Permission::WriteMasterData));
    ui.set_can_edit(role.allows(Permission::WriteMasterData));
    ui.global::<Patients>()
        .set_clinical_allowed(role.allows(Permission::ReadClinical));
}

/// Removes every patient detail from the UI (on lock).
pub fn clear(ui: &AppWindow) {
    with_app(|app| {
        app.patients.hits.clear();
        app.patients.card = None;
        app.patients.entries.clear();
        app.patients.rows_model.set_vec(Vec::new());
        app.patients.entries_model.set_vec(Vec::new());
    });
    let p = ui.global::<Patients>();
    p.set_query("".into());
    p.set_status("".into());
    p.set_card_name("".into());
    p.set_card_facts("".into());
    p.set_card_warnings("".into());
    p.set_card_master(ModelRc::default());
    p.set_quick_text("".into());
    p.set_form(PatientForm::default());
    p.set_duplicates(ModelRc::default());
    p.set_form_error("".into());
    p.set_card_error("".into());
}

fn show_list(ui: &AppWindow) {
    let q = ui.global::<Patients>().get_query();
    ui.set_page("patients".into());
    search(ui, &q);
}

fn search(ui: &AppWindow, q: &str) {
    let result = with_session(|s, screens| {
        let r = s.search_patients(q, LIST_LIMIT)?;
        screens
            .rows_model
            .set_vec(r.hits.iter().map(row).collect::<Vec<_>>());
        screens.hits = r.hits;
        Ok::<_, AppError>(r.total)
    });
    let p = ui.global::<Patients>();
    p.set_selected(0);
    match result {
        Some(Ok(total)) => p.set_status(
            if q.trim().is_empty() {
                format!("Zuletzt behandelt · {total} Patienten insgesamt")
            } else if total > LIST_LIMIT {
                format!("{total} Treffer, die ersten {LIST_LIMIT} werden angezeigt – bitte genauer suchen")
            } else {
                format!("{total} Treffer")
            }
            .into(),
        ),
        Some(Err(e)) => p.set_status(e.to_string().into()),
        None => {}
    }
}

fn open_index(ui: &AppWindow, i: i32) {
    let id = with_app(|app| {
        usize::try_from(i)
            .ok()
            .and_then(|i| app.patients.hits.get(i))
            .map(|h| h.id)
    });
    if let Some(id) = id {
        open(ui, id);
    }
}

fn open(ui: &AppWindow, id: openprax_domain::PatientId) {
    let result = with_session(|s, screens| {
        let record = s.open_patient(id, None)?;
        let clinical = s.user().role.allows(Permission::ReadClinical);
        let (entries, total) = if clinical {
            (s.timeline(id, PAGE, None)?, s.entry_count(id)?)
        } else {
            (Vec::new(), 0)
        };
        screens
            .entries_model
            .set_vec(entries.iter().map(entry_row).collect::<Vec<_>>());
        let more = total > entries.len();
        screens.entries = entries;
        screens.card = Some(record.clone());
        Ok::<_, AppError>((record, more))
    });
    let p = ui.global::<Patients>();
    match result {
        Some(Ok((record, more))) => {
            show_card_header(ui, &record);
            p.set_more_entries(more);
            p.set_quick_text("".into());
            p.set_card_error("".into());
            ui.set_page("card".into());
            p.set_scroll_request(p.get_scroll_request() + 1);
        }
        Some(Err(e)) => p.set_status(e.to_string().into()),
        None => {}
    }
}

fn show_card_header(ui: &AppWindow, r: &PatientRecord) {
    let d = &r.data;
    let today = jiff::Zoned::now().date();
    let mut facts = vec![
        format!("{} Jahre", d.age_on(today)),
        format!("geb. {}", german_date(d.birth_date)),
        format!("Nr. {}", r.patient_no),
        d.insurance_kind.label().to_owned(),
    ];
    if !d.insurer.is_empty() {
        facts.push(d.insurer.clone());
    }
    let mut master: Vec<SharedString> = Vec::new();
    if !d.street.is_empty() {
        master.push(d.street.clone().into());
    }
    if !d.postcode.is_empty() || !d.city.is_empty() {
        master.push(
            format!("{} {}", d.postcode, d.city)
                .trim()
                .to_owned()
                .into(),
        );
    }
    for (label, value) in [
        ("Tel.", &d.phone),
        ("E-Mail", &d.email),
        ("Notiz", &d.notes),
    ] {
        if !value.is_empty() {
            master.push(format!("{label}: {value}").into());
        }
    }
    if master.is_empty() {
        master.push("Keine weiteren Angaben".into());
    }
    master.push(
        format!(
            "Stand: Version {}, {}",
            r.version,
            local(&r.valid_from, "%d.%m.%Y")
        )
        .into(),
    );
    let p = ui.global::<Patients>();
    p.set_card_name(d.display_name().into());
    p.set_card_facts(facts.join(" · ").into());
    p.set_card_warnings(d.warnings.clone().into());
    p.set_card_master(ModelRc::new(VecModel::from(master)));
}

fn save_quick_entry(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    let text = p.get_quick_text();
    if text.trim().is_empty() {
        return;
    }
    let result = with_session(|s, screens| {
        let id = screens
            .card
            .as_ref()
            .map(|c| c.id)
            .ok_or(AppError::NotFound)?;
        let e = s.add_quick_entry(id, &text)?;
        screens.entries_model.push(entry_row(&e));
        screens.entries.push(e);
        Ok::<_, AppError>(())
    });
    match result {
        Some(Ok(())) => {
            p.set_quick_text("".into());
            p.set_card_error("".into());
            p.set_scroll_request(p.get_scroll_request() + 1);
        }
        Some(Err(e)) => p.set_card_error(e.to_string().into()),
        None => {}
    }
}

fn load_older(ui: &AppWindow) {
    let result = with_session(|s, screens| {
        let (Some(card), Some(first)) = (screens.card.as_ref(), screens.entries.first()) else {
            return Ok(false);
        };
        let older = s.timeline(card.id, PAGE, Some(first))?;
        let more = older.len() == PAGE;
        let mut all = older;
        all.append(&mut screens.entries);
        screens
            .entries_model
            .set_vec(all.iter().map(entry_row).collect::<Vec<_>>());
        screens.entries = all;
        Ok::<_, AppError>(more)
    });
    let p = ui.global::<Patients>();
    match result {
        Some(Ok(more)) => p.set_more_entries(more),
        Some(Err(e)) => p.set_card_error(e.to_string().into()),
        None => {}
    }
}

fn new_patient(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    p.set_editing(false);
    p.set_form(PatientForm {
        insurance: 3, // Selbstzahler
        ..PatientForm::default()
    });
    p.set_form_error("".into());
    p.set_duplicates(ModelRc::default());
    ui.set_page("patient-form".into());
}

fn edit(ui: &AppWindow) {
    let Some(r) = with_app(|app| app.patients.card.clone()) else {
        return;
    };
    let d = &r.data;
    let p = ui.global::<Patients>();
    p.set_editing(true);
    p.set_form(PatientForm {
        surname: d.surname.clone().into(),
        given: d.given_names.clone().into(),
        birth: german_date(d.birth_date).into(),
        sex: SEXES
            .iter()
            .position(|s| *s == d.sex)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(0),
        street: d.street.clone().into(),
        postcode: d.postcode.clone().into(),
        city: d.city.clone().into(),
        phone: d.phone.clone().into(),
        email: d.email.clone().into(),
        insurance: InsuranceKind::ALL
            .iter()
            .position(|k| *k == d.insurance_kind)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(3),
        insurer: d.insurer.clone().into(),
        warnings: d.warnings.clone().into(),
        notes: d.notes.clone().into(),
        reason: SharedString::default(),
    });
    p.set_form_error("".into());
    p.set_duplicates(ModelRc::default());
    ui.set_page("patient-form".into());
}

enum Outcome {
    Saved(openprax_domain::PatientId),
    Duplicates(Vec<String>),
}

/// Converts the form into master data.
fn form_data(f: &PatientForm) -> Result<MasterData, String> {
    let birth =
        parse_german_date(&f.birth).ok_or("Bitte das Geburtsdatum als TT.MM.JJJJ eingeben.")?;
    let mut d = MasterData::new(&f.surname, &f.given, birth);
    d.sex = usize::try_from(f.sex)
        .ok()
        .and_then(|i| SEXES.get(i))
        .copied()
        .unwrap_or_default();
    d.street = f.street.to_string();
    d.postcode = f.postcode.to_string();
    d.city = f.city.to_string();
    d.phone = f.phone.to_string();
    d.email = f.email.to_string();
    d.insurance_kind = usize::try_from(f.insurance)
        .ok()
        .and_then(|i| InsuranceKind::ALL.get(i))
        .copied()
        .unwrap_or_default();
    d.insurer = f.insurer.to_string();
    d.warnings = f.warnings.to_string();
    d.notes = f.notes.to_string();
    Ok(d)
}

fn save_form(ui: &AppWindow, force: bool) {
    let p = ui.global::<Patients>();
    let form = p.get_form();
    let editing = p.get_editing();
    let data = match form_data(&form) {
        Ok(d) => d,
        Err(e) => return p.set_form_error(e.into()),
    };
    let result = with_session(|s, screens| {
        if editing {
            let id = screens
                .card
                .as_ref()
                .map(|c| c.id)
                .ok_or(AppError::NotFound)?;
            s.update_patient(id, &data, &form.reason)?;
            return Ok(Outcome::Saved(id));
        }
        if !force {
            let dups = s.find_duplicates(&data)?;
            if !dups.is_empty() {
                return Ok(Outcome::Duplicates(
                    dups.iter()
                        .map(|h| {
                            format!(
                                "{} (geb. {}, Nr. {})",
                                h.display_name,
                                german_date(h.birth_date),
                                h.patient_no
                            )
                        })
                        .collect(),
                ));
            }
        }
        Ok::<_, AppError>(Outcome::Saved(s.create_patient(&data)?.id))
    });
    match result {
        Some(Ok(Outcome::Saved(id))) => {
            p.set_duplicates(ModelRc::default());
            p.set_form_error("".into());
            open(ui, id);
        }
        Some(Ok(Outcome::Duplicates(d))) => {
            p.set_form_error("".into());
            p.set_duplicates(ModelRc::new(VecModel::from(
                d.into_iter().map(SharedString::from).collect::<Vec<_>>(),
            )));
        }
        Some(Err(e)) => p.set_form_error(e.to_string().into()),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_conversion() {
        let f = PatientForm {
            surname: "Müller".into(),
            given: "Anna".into(),
            birth: "12.03.1980".into(),
            sex: 1,
            insurance: 0,
            ..PatientForm::default()
        };
        let d = form_data(&f).unwrap();
        assert_eq!(d.birth_date, jiff::civil::date(1980, 3, 12));
        assert_eq!(d.sex, Sex::Weiblich);
        assert_eq!(d.insurance_kind, InsuranceKind::Privat);
        assert!(
            form_data(&PatientForm {
                birth: "1980".into(),
                ..f
            })
            .is_err()
        );
    }
}
