//! CSV import page (P2-23).

use openprax_app::csv_import::{CsvTable, Target, guess_mapping, read_table};
use openprax_app::{ImportRow, Session};
use openprax_domain::Permission;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{AppWindow, Import, ImportColumn, ImportPreviewRow, Phase, with_app};

/// Rows listed in the check; the summary counts all.
const PREVIEW: usize = 300;

#[derive(Default)]
pub struct ImportState {
    table: Option<CsvTable>,
    mapping: Vec<Target>,
    checked: Vec<ImportRow>,
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut ImportState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.import)),
        _ => None,
    })
}

pub fn wire(ui: &AppWindow) {
    let im = ui.global::<Import>();
    im.set_target_labels(ModelRc::new(VecModel::from(
        Target::ALL
            .iter()
            .map(|t| SharedString::from(t.label()))
            .collect::<Vec<_>>(),
    )));
    let w = ui.as_weak();
    im.on_open_page(move || {
        let ui = w.unwrap();
        ui.global::<Import>().set_done("".into());
        ui.set_page("import".into());
    });
    let w = ui.as_weak();
    im.on_load(move || load(&w.unwrap()));
    let w = ui.as_weak();
    im.on_set_target(move |col, target| {
        let ui = w.unwrap();
        if let (Ok(col), Some(t)) = (
            usize::try_from(col),
            usize::try_from(target)
                .ok()
                .and_then(|t| Target::ALL.get(t)),
        ) {
            with_app(|app| {
                if let Some(slot) = app.import.mapping.get_mut(col) {
                    *slot = *t;
                }
            });
        }
        check(&ui);
    });
    let w = ui.as_weak();
    im.on_run(move || run(&w.unwrap()));
}

pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    ui.global::<Import>()
        .set_can_import(s.user().role.allows(Permission::ManagePractice));
}

pub fn clear(ui: &AppWindow) {
    with_app(|app| app.import = ImportState::default());
    let im = ui.global::<Import>();
    im.set_can_import(false);
    im.set_path("".into());
    im.set_file_info("".into());
    im.set_error("".into());
    im.set_columns(ModelRc::default());
    im.set_rows(ModelRc::default());
    im.set_summary("".into());
    im.set_ready(0);
    im.set_done("".into());
}

fn load(ui: &AppWindow) {
    let im = ui.global::<Import>();
    im.set_error("".into());
    im.set_done("".into());
    let path = im.get_path().trim().to_owned();
    let table = std::fs::read(&path)
        .map_err(|e| format!("Datei nicht lesbar: {e}"))
        .and_then(|bytes| read_table(&bytes));
    let table = match table {
        Ok(t) => t,
        Err(e) => {
            im.set_columns(ModelRc::default());
            im.set_rows(ModelRc::default());
            im.set_summary("".into());
            im.set_ready(0);
            return im.set_error(e.into());
        }
    };
    let mapping = guess_mapping(&table.headers);
    let columns: Vec<ImportColumn> = table
        .headers
        .iter()
        .enumerate()
        .map(|(i, h)| ImportColumn {
            header: h.clone().into(),
            sample: table
                .rows
                .iter()
                .find_map(|r| r.get(i).filter(|v| !v.is_empty()))
                .cloned()
                .unwrap_or_default()
                .into(),
            target: Target::ALL
                .iter()
                .position(|t| *t == mapping[i])
                .and_then(|p| i32::try_from(p).ok())
                .unwrap_or(0),
        })
        .collect();
    im.set_file_info(
        format!(
            "{} Zeilen · Zeichensatz {} · Trennzeichen „{}“",
            table.rows.len(),
            table.encoding,
            if table.delimiter == '\t' {
                "Tab".to_owned()
            } else {
                table.delimiter.to_string()
            }
        )
        .into(),
    );
    im.set_columns(ModelRc::new(VecModel::from(columns)));
    with_app(|app| {
        app.import.table = Some(table);
        app.import.mapping = mapping;
    });
    check(ui);
}

fn check(ui: &AppWindow) {
    let today = jiff::Zoned::now().date();
    let result = with_session(|s, state| {
        let Some(table) = &state.table else {
            return Ok(Vec::new());
        };
        state.checked = s.check_import(table, &state.mapping, today)?;
        Ok::<_, openprax_app::AppError>(state.checked.clone())
    });
    let im = ui.global::<Import>();
    let rows = match result {
        Some(Ok(rows)) => rows,
        Some(Err(e)) => return im.set_error(e.to_string().into()),
        None => return,
    };
    let errors = rows.iter().filter(|r| r.data.is_err()).count();
    let duplicates = rows
        .iter()
        .filter(|r| r.data.is_ok() && r.duplicate.is_some())
        .count();
    let ready = rows.len()
        - errors
        - if im.get_skip_duplicates() {
            duplicates
        } else {
            0
        };
    im.set_summary(
        format!(
            "{} Zeilen: {ready} werden übernommen, {errors} fehlerhaft, {duplicates} mögliche Doppelte{}.",
            rows.len(),
            if im.get_skip_duplicates() { " (übersprungen)" } else { "" }
        )
        .into(),
    );
    im.set_ready(i32::try_from(ready).unwrap_or(i32::MAX));
    // Problems first, so they are seen.
    let mut preview: Vec<&ImportRow> = rows.iter().collect();
    preview.sort_by_key(|r| (r.data.is_ok(), r.duplicate.is_none(), r.line));
    let preview: Vec<ImportPreviewRow> = preview
        .into_iter()
        .take(PREVIEW)
        .map(|r| match &r.data {
            Err(e) => ImportPreviewRow {
                line: r.line.to_string().into(),
                text: "".into(),
                problem: e.clone().into(),
                kind: 2,
            },
            Ok(d) => ImportPreviewRow {
                line: r.line.to_string().into(),
                text: format!(
                    "{}, geb. {}",
                    d.display_name(),
                    d.birth_date.strftime("%d.%m.%Y")
                )
                .into(),
                problem: r.duplicate.clone().unwrap_or_else(|| "ok".into()).into(),
                kind: i32::from(r.duplicate.is_some()),
            },
        })
        .collect();
    im.set_rows(ModelRc::new(VecModel::from(preview)));
}

fn run(ui: &AppWindow) {
    let im = ui.global::<Import>();
    let skip = im.get_skip_duplicates();
    let result = with_session(|s, state| {
        let records: Vec<_> = state
            .checked
            .iter()
            .filter(|r| !(skip && r.duplicate.is_some()))
            .filter_map(|r| r.data.clone().ok())
            .collect();
        s.import_patients(&records)
    });
    match result {
        Some(Ok(n)) => {
            with_app(|app| app.import = ImportState::default());
            im.set_columns(ModelRc::default());
            im.set_rows(ModelRc::default());
            im.set_summary("".into());
            im.set_file_info("".into());
            im.set_ready(0);
            im.set_done(format!("{n} Patienten importiert.").into());
        }
        Some(Err(e)) => im.set_error(e.to_string().into()),
        None => {}
    }
}
