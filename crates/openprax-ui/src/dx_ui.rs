//! Diagnosis picker on the card (P2-13) and ICD-10-GM import in settings (P2-12).

use openprax_app::{AppError, IcdHit, Session};
use openprax_domain::Permission;
use openprax_domain::diagnosis::{Certainty, Diagnosis, Laterality};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::patients_ui;
use crate::{AppWindow, Dx, DxItem, IcdRow, Phase, with_app};

const HIT_LIMIT: usize = 30;

/// UI-thread state of the picker.
#[derive(Default)]
pub struct DxState {
    hits: Vec<IcdHit>,
    items: Vec<Diagnosis>,
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut DxState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.dx)),
        _ => None,
    })
}

fn index(i: i32) -> Option<usize> {
    usize::try_from(i).ok()
}

pub fn wire(ui: &AppWindow) {
    let d = ui.global::<Dx>();
    let w = ui.as_weak();
    d.on_search(move |q| search(&w.unwrap(), &q));
    let w = ui.as_weak();
    d.on_add(move |i| {
        let ui = w.unwrap();
        let added = with_app(|app| {
            let hit = index(i).and_then(|i| app.dx.hits.get(i)).cloned()?;
            app.dx.items.push(Diagnosis {
                icd_code: Some(hit.entry.code),
                icd_version: Some(hit.version),
                text: hit.entry.title,
                certainty: Certainty::Gesichert,
                laterality: Laterality::Keine,
            });
            Some(())
        });
        if added.is_some() {
            let d = ui.global::<Dx>();
            d.set_query("".into());
            d.set_hits(ModelRc::default());
            show_items(&ui);
        }
    });
    let w = ui.as_weak();
    d.on_add_free(move || {
        let ui = w.unwrap();
        let d = ui.global::<Dx>();
        let text = d.get_free_text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        with_app(|app| {
            app.dx.items.push(Diagnosis {
                icd_code: None,
                icd_version: None,
                text,
                certainty: Certainty::Gesichert,
                laterality: Laterality::Keine,
            });
        });
        d.set_free_text("".into());
        show_items(&ui);
    });
    let w = ui.as_weak();
    d.on_remove(move |i| {
        with_app(|app| {
            if let Some(i) = index(i).filter(|i| *i < app.dx.items.len()) {
                app.dx.items.remove(i);
            }
        });
        show_items(&w.unwrap());
    });
    let w = ui.as_weak();
    d.on_set_certainty(move |i, c| {
        with_app(|app| {
            if let (Some(item), Some(c)) = (
                index(i).and_then(|i| app.dx.items.get_mut(i)),
                index(c).and_then(|c| Certainty::ALL.get(c)),
            ) {
                item.certainty = *c;
            }
        });
        show_items(&w.unwrap());
    });
    let w = ui.as_weak();
    d.on_set_laterality(move |i, l| {
        with_app(|app| {
            if let (Some(item), Some(l)) = (
                index(i).and_then(|i| app.dx.items.get_mut(i)),
                index(l).and_then(|l| Laterality::ALL.get(l)),
            ) {
                item.laterality = *l;
            }
        });
        show_items(&w.unwrap());
    });
    let w = ui.as_weak();
    d.on_save(move || save(&w.unwrap()));
    let w = ui.as_weak();
    d.on_cancel(move || close(&w.unwrap()));
    let w = ui.as_weak();
    d.on_import(move || import(&w.unwrap()));
}

/// Sets role-dependent flags and the catalogue label after unlocking.
pub fn on_unlocked(ui: &AppWindow, session: &Session) {
    let d = ui.global::<Dx>();
    d.set_can_import(session.user().role.allows(Permission::ManagePractice));
    d.set_catalog(catalog_label(session).into());
}

fn catalog_label(session: &Session) -> String {
    match session.icd_version() {
        Ok(Some(v)) => v,
        _ => "kein ICD-Katalog importiert (Freitext möglich)".into(),
    }
}

/// Clears the picker (on lock and when the card closes).
pub fn close(ui: &AppWindow) {
    with_app(|app| app.dx = DxState::default());
    let d = ui.global::<Dx>();
    d.set_open(false);
    d.set_query("".into());
    d.set_hits(ModelRc::default());
    d.set_items(ModelRc::default());
    d.set_free_text("".into());
    d.set_error("".into());
}

fn show_items(ui: &AppWindow) {
    let rows: Vec<DxItem> = with_app(|app| {
        app.dx
            .items
            .iter()
            .map(|d| DxItem {
                code: d.icd_code.clone().unwrap_or_default().into(),
                text: d.text.clone().into(),
                certainty: Certainty::ALL
                    .iter()
                    .position(|c| *c == d.certainty)
                    .and_then(|i| i32::try_from(i).ok())
                    .unwrap_or(0),
                laterality: Laterality::ALL
                    .iter()
                    .position(|l| *l == d.laterality)
                    .and_then(|i| i32::try_from(i).ok())
                    .unwrap_or(0),
            })
            .collect()
    });
    ui.global::<Dx>()
        .set_items(ModelRc::new(VecModel::from(rows)));
}

fn search(ui: &AppWindow, q: &str) {
    let result = with_session(|s, state| {
        let hits = s.search_icd(q, HIT_LIMIT)?;
        state.hits.clone_from(&hits);
        Ok::<_, AppError>(hits)
    });
    let d = ui.global::<Dx>();
    match result {
        Some(Ok(hits)) => {
            let rows: Vec<IcdRow> = hits
                .iter()
                .map(|h| IcdRow {
                    code: h.entry.code.clone().into(),
                    title: h.entry.title.clone().into(),
                    terminal: h.entry.terminal,
                })
                .collect();
            d.set_hits(ModelRc::new(VecModel::from(rows)));
            d.set_error("".into());
        }
        Some(Err(e)) => d.set_error(e.to_string().into()),
        None => {}
    }
}

fn save(ui: &AppWindow) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    if !patients_ui::check_day(ui) {
        return;
    }
    let about = patients_ui::entry_about();
    let result = with_session(|s, state| match about {
        Some(at) => s.add_diagnoses_about(patient, &state.items, at, crate::calendar_ui::now()),
        None => s.add_diagnoses(patient, &state.items),
    });
    match result {
        Some(Ok(entry)) => {
            close(ui);
            patients_ui::append_entry(ui, entry);
        }
        Some(Err(e)) => ui.global::<Dx>().set_error(e.to_string().into()),
        None => {}
    }
}

fn import(ui: &AppWindow) {
    let d = ui.global::<Dx>();
    let path = d.get_import_path().trim().to_owned();
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => return d.set_import_status(format!("Datei nicht lesbar: {e}").into()),
    };
    let fallback = std::path::Path::new(&path).file_stem().map_or_else(
        || "ICD-10-GM".to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    let result = with_session(|s, _| {
        let r = s.import_icd(&bytes, &fallback);
        (r, catalog_label(s))
    });
    if let Some((r, label)) = result {
        d.set_catalog(label.into());
        d.set_import_status(
            match r {
                Ok((version, n)) => format!("{n} Kodes aus „{version}“ importiert."),
                Err(e) => format!("Import fehlgeschlagen: {e}"),
            }
            .into(),
        );
    }
}
