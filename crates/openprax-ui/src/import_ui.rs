//! Import of patient master data from CSV (P2-23), Excel and Access files,
//! among them the export of `SoliPrax` (P3-20).

use std::fmt::Write as _;
use std::path::Path;

use openprax_app::access_db::{AccessDb, AccessError};
use openprax_app::csv_import::{CsvTable, MappedRow, Target, guess_mapping, read_table};
use openprax_app::excel::{as_csv_table, is_excel, read_rows};
use openprax_app::soliprax::{Patients, read_patients};
use openprax_app::{ImportRow, Session};
use openprax_domain::Permission;
use openprax_domain::patient::born;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{AppWindow, Import, ImportColumn, ImportPreviewRow, Phase, record_files_ui, with_app};

/// Rows listed in the check; the summary counts all.
const PREVIEW: usize = 300;

#[derive(Default)]
pub struct ImportState {
    access: Option<AccessDb>,
    table: Option<CsvTable>,
    mapping: Vec<Target>,
    /// Instead of `table`: people from a file whose columns are known.
    people: Vec<MappedRow>,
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
    im.on_select_table(move |i| {
        if let Ok(i) = usize::try_from(i) {
            select_table(&w.unwrap(), i);
        }
    });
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
    im.set_error("".into());
    im.set_done("".into());
    reset(&im);
    record_files_ui::clear(ui);
}

/// Forgets the file read, not its path.
fn reset(im: &Import<'_>) {
    im.set_needs_password(false);
    im.set_password("".into());
    im.set_tables(ModelRc::default());
    im.set_file_info("".into());
    im.set_columns(ModelRc::default());
    im.set_rows(ModelRc::default());
    im.set_summary("".into());
    im.set_ready(0);
    im.set_loaded(false);
}

fn load(ui: &AppWindow) {
    let im = ui.global::<Import>();
    im.set_error("".into());
    im.set_done("".into());
    let path = im.get_path().trim().to_owned();
    let password = im.get_password().to_string();
    reset(&im);
    with_app(|app| app.import = ImportState::default());
    record_files_ui::clear(ui);
    if Path::new(&path).is_dir() {
        return record_files_ui::load_folder(ui, Path::new(&path));
    }
    let is_access = Path::new(&path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mdb") || e.eq_ignore_ascii_case("accdb"));
    if is_access {
        return load_access(ui, Path::new(&path), &password);
    }
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => return im.set_error(format!("Datei nicht lesbar: {e}").into()),
    };
    if is_excel(&bytes) {
        return load_excel(ui, bytes);
    }
    if record_files_ui::show_file(ui, Path::new(&path), &bytes) {
        return;
    }
    if bytes.starts_with(b"%PDF") {
        return im.set_error(
            "Diese PDF-Datei ist keine Auskunft über gespeicherte Daten aus SoliPrax. Andere \
             PDF-Dateien lassen sich auf der Karteikarte als Anhang hinzufügen."
                .into(),
        );
    }
    if wrong_soliprax_file(Path::new(&path)) {
        return im.set_error(
            "Diese Liste aus SoliPrax enthält nicht alle Patienten. Bitte in SoliPrax die \
             Patientendaten exportieren und hier die Datei „Patientendaten.xls“ wählen."
                .into(),
        );
    }
    let table = read_table(&bytes);
    match table {
        Ok(t) => {
            let info = format!(
                "{} Zeilen · Zeichensatz {} · Trennzeichen „{}“",
                t.rows.len(),
                t.encoding,
                if t.delimiter == '\t' {
                    "Tab".to_owned()
                } else {
                    t.delimiter.to_string()
                }
            );
            show(ui, t, &info);
        }
        Err(e) => im.set_error(e.into()),
    }
}

/// The other lists `SoliPrax` can write. They name only patients who got an
/// invoice, or nobody, and have no names of columns.
fn wrong_soliprax_file(path: &Path) -> bool {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    ["behandlungen", "behandlungsleistungen", "buchungen"].contains(&name.to_lowercase().as_str())
}

fn load_excel(ui: &AppWindow, bytes: Vec<u8>) {
    let im = ui.global::<Import>();
    let rows = match read_rows(bytes) {
        Ok(rows) => rows,
        Err(e) => return im.set_error(e.into()),
    };
    if let Some(patients) = read_patients(&rows, jiff::Zoned::now().date()) {
        return show_soliprax(ui, patients);
    }
    match as_csv_table(rows) {
        Ok(t) => {
            let info = format!("{} Zeilen · Excel", t.rows.len());
            show(ui, t, &info);
        }
        Err(e) => im.set_error(e.into()),
    }
}

/// The columns are known, so there is nothing to assign.
fn show_soliprax(ui: &AppWindow, p: Patients) {
    let im = ui.global::<Import>();
    let count = p.people.len();
    let mut info = format!(
        "Export aus SoliPrax erkannt: {count} Patienten. Angaben ohne eigenes Feld in openPrax \
         stehen danach in der Notiz, zum Beispiel weitere Telefonnummern, wer die Rechnung bekommt \
         und die letzte Behandlung."
    );
    if !p.left_out.is_empty() {
        let _ = write!(info, " Nicht übernommen: {}.", p.left_out.join(", "));
    }
    if let Some(stated) = p.stated.filter(|n| *n != count) {
        im.set_error(
            format!(
                "SoliPrax nennt am Ende der Datei {stated} Patienten, gelesen wurden {count}. \
                 Bitte die Liste unten vergleichen oder die Datei neu exportieren."
            )
            .into(),
        );
    }
    im.set_file_info(info.into());
    im.set_loaded(true);
    with_app(|app| app.import.people = p.people);
    check(ui);
}

fn load_access(ui: &AppWindow, path: &Path, password: &str) {
    let im = ui.global::<Import>();
    let given = (!password.is_empty()).then_some(password);
    let db = match AccessDb::open(path, given) {
        Ok(db) => db,
        Err(e) => {
            im.set_needs_password(matches!(
                e,
                AccessError::PasswordRequired | AccessError::WrongPassword
            ));
            return im.set_error(e.to_string().into());
        }
    };
    let tables = db.tables();
    if tables.is_empty() {
        let linked = db.linked_tables();
        return im.set_error(
            if linked.is_empty() {
                "Die Access-Datei enthält keine Tabellen.".to_owned()
            } else {
                "Diese Datei enthält nur Verknüpfungen. Die Daten liegen in einer anderen \
                 Access-Datei, oft im selben Ordner."
                    .to_owned()
            }
            .into(),
        );
    }
    im.set_tables(ModelRc::new(VecModel::from(
        tables.iter().map(SharedString::from).collect::<Vec<_>>(),
    )));
    let best = with_app(|app| {
        let db = app.import.access.insert(db);
        likely_patients(db, &tables)
    });
    im.set_table(i32::try_from(best).unwrap_or(0));
    select_table(ui, best);
}

/// The table whose columns fit patient master data best.
fn likely_patients(db: &mut AccessDb, tables: &[String]) -> usize {
    let score = |t: &String| {
        db.columns(t).map_or(0, |columns| {
            let mapping = guess_mapping(&columns);
            let found = mapping.iter().filter(|t| **t != Target::Ignore).count();
            // Without a birth date nobody can be imported.
            found
                + if mapping.contains(&Target::BirthDate) {
                    100
                } else {
                    0
                }
        })
    };
    let scores: Vec<usize> = tables.iter().map(score).collect();
    let best = scores.iter().max().copied().unwrap_or(0);
    scores.iter().position(|s| *s == best).unwrap_or(0)
}

fn select_table(ui: &AppWindow, index: usize) {
    let im = ui.global::<Import>();
    im.set_error("".into());
    let table = with_app(|app| {
        let db = app.import.access.as_mut()?;
        let name = db.tables().get(index)?.clone();
        Some(db.as_csv_table(&name))
    });
    match table {
        Some(Ok(t)) => {
            let info = format!("{} Datensätze · {}", t.rows.len(), t.encoding);
            show(ui, t, &info);
        }
        Some(Err(e)) => {
            im.set_columns(ModelRc::default());
            im.set_rows(ModelRc::default());
            im.set_summary("".into());
            im.set_file_info("".into());
            im.set_ready(0);
            im.set_loaded(false);
            im.set_error(e.to_string().into());
        }
        None => {}
    }
}

/// The start of a value on one line.
pub fn sample(value: &str) -> SharedString {
    let words: Vec<&str> = value.split_whitespace().take(20).collect();
    words.join(" ").chars().take(80).collect::<String>().into()
}

/// Shows a table's columns with a proposed mapping and checks the rows.
fn show(ui: &AppWindow, table: CsvTable, info: &str) {
    let im = ui.global::<Import>();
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
                .map(|v| sample(v))
                .unwrap_or_default(),
            target: Target::ALL
                .iter()
                .position(|t| *t == mapping[i])
                .and_then(|p| i32::try_from(p).ok())
                .unwrap_or(0),
        })
        .collect();
    im.set_file_info(info.into());
    im.set_columns(ModelRc::new(VecModel::from(columns)));
    im.set_loaded(true);
    with_app(|app| {
        app.import.table = Some(table);
        app.import.mapping = mapping;
    });
    check(ui);
}

fn check(ui: &AppWindow) {
    let today = jiff::Zoned::now().date();
    let result = with_session(|s, state| {
        state.checked = match &state.table {
            Some(table) => s.check_import(table, &state.mapping, today)?,
            None => s.check_rows(state.people.clone())?,
        };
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
    preview.sort_by_key(|r| {
        (
            r.data.is_ok(),
            r.duplicate.is_none(),
            r.hint.is_none(),
            r.line,
        )
    });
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
                text: format!("{}, {}", d.display_name(), born(d.birth_date)).into(),
                problem: r
                    .duplicate
                    .clone()
                    .or_else(|| r.hint.clone())
                    .unwrap_or_else(|| "ok".into())
                    .into(),
                kind: i32::from(r.duplicate.is_some() || r.hint.is_some()),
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
        let without_date = records.iter().filter(|r| r.birth_date.is_none()).count();
        s.import_patients(&records).map(|n| (n, without_date))
    });
    match result {
        Some(Ok((n, without_date))) => {
            with_app(|app| app.import = ImportState::default());
            reset(&im);
            let missing = match without_date {
                0 => String::new(),
                1 => " Bei einem Patienten fehlt das Geburtsdatum; bitte in den Stammdaten \
                      ergänzen, zum Beispiel beim nächsten Besuch."
                    .to_owned(),
                m => format!(
                    " Bei {m} Patienten fehlt das Geburtsdatum; bitte in den Stammdaten ergänzen, \
                     zum Beispiel beim nächsten Besuch."
                ),
            };
            let patients = if n == 1 { "Patient" } else { "Patienten" };
            im.set_done(format!("{n} {patients} importiert.{missing}").into());
        }
        Some(Err(e)) => im.set_error(e.to_string().into()),
        None => {}
    }
}
