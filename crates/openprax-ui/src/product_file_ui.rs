//! The product list as a file (P6-13): import with a look at what changes,
//! and export.

use std::path::Path;

use openprax_app::csv_import::CsvTable;
use openprax_app::product_csv::{Column, ProductPlan, Question, guess_columns};
use openprax_app::{AppError, today};
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::billing_ui::model;
use crate::products_ui::{SHOWN, first_of, message, with_session};
use crate::{AppWindow, ImportQuestion, ProductColumn, Products, with_app};

/// Lines with an error shown at once.
const ERRORS: usize = 20;

/// A file that is being looked at.
#[derive(Default)]
pub struct FileState {
    table: Option<CsvTable>,
    columns: Vec<Column>,
    plan: ProductPlan,
    answers: Vec<bool>,
}

#[cfg(test)]
impl FileState {
    pub fn is_empty(&self) -> bool {
        self.table.is_none() && self.answers.is_empty()
    }
}

pub fn wire(ui: &AppWindow) {
    let p = ui.global::<Products>();
    p.set_targets(model(
        Column::ALL
            .iter()
            .map(|c| c.label().into())
            .collect::<Vec<SharedString>>(),
    ));
    let w = ui.as_weak();
    p.on_read_file(move || read_file(&w.unwrap()));
    let w = ui.as_weak();
    p.on_set_target(move |column, target| set_target(&w.unwrap(), column, target));
    p.on_answer(|i, yes| {
        with_app(|app| {
            let answers = &mut app.products.file.answers;
            if let Some(a) = usize::try_from(i).ok().and_then(|i| answers.get_mut(i)) {
                *a = yes;
            }
        });
    });
    let w = ui.as_weak();
    p.on_answer_all(move || answer_all(&w.unwrap()));
    let w = ui.as_weak();
    p.on_run_import(move || run_import(&w.unwrap()));
    let w = ui.as_weak();
    p.on_run_export(move || run_export(&w.unwrap()));
}

/// Forgets the file.
pub fn clear(ui: &AppWindow) {
    ui.global::<Products>().set_file("".into());
    forget_table(ui);
}

fn forget_table(ui: &AppWindow) {
    with_app(|app| app.products.file = FileState::default());
    let p = ui.global::<Products>();
    p.set_file_info("".into());
    p.set_columns(ModelRc::default());
    forget_plan(&p);
}

fn forget_plan(p: &Products<'_>) {
    p.set_plan("".into());
    p.set_plan_notes("".into());
    p.set_plan_errors("".into());
    p.set_questions(ModelRc::default());
    p.set_questions_more("".into());
    p.set_plan_ready(false);
}

fn read_file(ui: &AppWindow) {
    let p = ui.global::<Products>();
    let path = p.get_file().trim().to_owned();
    forget_table(ui);
    message(ui, "", false);
    if path.is_empty() {
        return message(ui, "Bitte eine Datei wählen.", true);
    }
    match with_session(|s, _| s.read_product_list(Path::new(&path))) {
        Some(Ok(table)) => {
            let delimiter = if table.delimiter == '\t' {
                "Tabulator".to_owned()
            } else {
                format!("„{}“", table.delimiter)
            };
            p.set_file_info(
                format!(
                    "{} Zeilen · Zeichensatz {} · Trennzeichen {delimiter}",
                    table.rows.len(),
                    table.encoding
                )
                .into(),
            );
            let columns = guess_columns(&table.headers);
            p.set_columns(model(
                table
                    .headers
                    .iter()
                    .zip(&columns)
                    .enumerate()
                    .map(|(i, (header, column))| ProductColumn {
                        header: header.clone().into(),
                        sample: table
                            .rows
                            .iter()
                            .find_map(|r| r.get(i).filter(|v| !v.is_empty()))
                            .map(|v| crate::import_ui::sample(v))
                            .unwrap_or_default(),
                        target: Column::ALL
                            .iter()
                            .position(|c| c == column)
                            .and_then(|i| i32::try_from(i).ok())
                            .unwrap_or(0),
                    })
                    .collect(),
            ));
            with_app(|app| {
                app.products.file.table = Some(table);
                app.products.file.columns = columns;
            });
            show_plan(ui);
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn set_target(ui: &AppWindow, column: i32, target: i32) {
    with_app(|app| {
        let target = usize::try_from(target)
            .ok()
            .and_then(|t| Column::ALL.get(t));
        let column = usize::try_from(column)
            .ok()
            .and_then(|c| app.products.file.columns.get_mut(c));
        if let (Some(target), Some(column)) = (target, column) {
            *column = *target;
        }
    });
    show_plan(ui);
}

fn question(q: &Question, yes: bool) -> ImportQuestion {
    let shown = |s: &str| SharedString::from(if s.is_empty() { "leer" } else { s });
    ImportQuestion {
        title: format!("{}: {} (Zeile {})", q.product, q.field, q.line).into(),
        old: shown(&q.old),
        new: shown(&q.new),
        warning: if q.lowers_rx {
            "Bisher verschreibungspflichtig. Bitte auf der Packung prüfen."
        } else {
            ""
        }
        .into(),
        yes,
    }
}

/// „2 Produkte neu, 1 wird geändert, 14 bleiben gleich.“
fn summary(new: &[String], changed: &[String], unchanged: usize) -> String {
    let mut parts = Vec::new();
    match new.len() {
        0 => {}
        1 => parts.push(format!("„{}“ ist neu", new[0])),
        n => parts.push(format!("{n} Produkte sind neu")),
    }
    match changed.len() {
        0 => {}
        1 => parts.push("bei einem ändern sich Angaben".to_owned()),
        n => parts.push(format!("bei {n} ändern sich Angaben")),
    }
    match unchanged {
        0 => {}
        1 => parts.push("eines bleibt, wie es ist".to_owned()),
        n => parts.push(format!("{n} bleiben, wie sie sind")),
    }
    if parts.is_empty() {
        return "In der Datei steht nichts, was sich übernehmen lässt.".to_owned();
    }
    let mut text = parts.join(", ") + ".";
    if !changed.is_empty() {
        text = format!("{text} Geändert: {}.", some(changed));
    }
    text
}

/// The first of a list that may be long.
fn some(names: &[String]) -> String {
    const NAMES: usize = 10;
    let text = names
        .iter()
        .take(NAMES)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("; ");
    if names.len() > NAMES {
        format!("{text} und {} weitere", names.len() - NAMES)
    } else {
        text
    }
}

fn show_plan(ui: &AppWindow) {
    let p = ui.global::<Products>();
    forget_plan(&p);
    message(ui, "", false);
    let result = with_session(|s, state| {
        let file = &mut state.file;
        let Some(table) = &file.table else {
            return Ok(None);
        };
        let plan = s.plan_product_import(table, &file.columns)?;
        file.answers = vec![false; plan.questions.len()];
        file.plan = plan.clone();
        Ok::<_, AppError>(Some(plan))
    });
    let plan = match result {
        Some(Ok(Some(plan))) => plan,
        Some(Err(e)) => return message(ui, e.to_string(), true),
        _ => return,
    };
    p.set_plan(summary(&plan.new, &plan.changed, plan.unchanged).into());
    p.set_plan_notes(plan.notes.join("\n").into());
    let mut errors: Vec<String> = plan.errors.iter().take(ERRORS).cloned().collect();
    if plan.errors.len() > ERRORS {
        errors.push(format!("und {} weitere", plan.errors.len() - ERRORS));
    }
    if !errors.is_empty() {
        errors.insert(0, "Diese Zeilen werden ausgelassen:".into());
    }
    p.set_plan_errors(errors.join("\n").into());
    p.set_questions(model(
        plan.questions
            .iter()
            .take(SHOWN)
            .map(|q| question(q, false))
            .collect(),
    ));
    let more = first_of(plan.questions.len(), "Angaben");
    if !more.is_empty() {
        p.set_questions_more(
            format!(
                "{more} Die übrigen bleiben, wie sie sind. Lesen Sie die Datei nach dem Import \
                 noch einmal, dann folgen die nächsten."
            )
            .into(),
        );
    }
    p.set_plan_ready(
        !(plan.new.is_empty() && plan.changed.is_empty() && plan.questions.is_empty()),
    );
}

/// Everything on the screen but what makes a product less strict: that needs
/// a look at each (T51).
fn answer_all(ui: &AppWindow) {
    let rows: Vec<ImportQuestion> = with_app(|app| {
        let file = &mut app.products.file;
        file.plan
            .questions
            .iter()
            .zip(&mut file.answers)
            .take(SHOWN)
            .map(|(q, yes)| {
                *yes = *yes || !q.lowers_rx;
                question(q, *yes)
            })
            .collect()
    });
    ui.global::<Products>().set_questions(model(rows));
}

fn run_import(ui: &AppWindow) {
    let result = with_session(|s, state| s.import_products(&state.file.plan, &state.file.answers));
    match result {
        Some(Ok((new, changed))) => {
            clear(ui);
            let text = match (new, changed) {
                (0, 0) => "Nichts geändert.".to_owned(),
                (n, c) => format!("Importiert: {n} neu, {c} geändert."),
            };
            message(ui, text, false);
        }
        Some(Err(e)) => {
            // The list has changed meanwhile, or a product stands twice: the
            // new comparison shows it.
            show_plan(ui);
            message(ui, e.to_string(), true);
        }
        None => {}
    }
}

pub fn propose_export(ui: &AppWindow) {
    let dir = directories::UserDirs::new()
        .and_then(|u| u.document_dir().map(Path::to_path_buf))
        .unwrap_or_default();
    let file = dir.join(format!("Produktliste-{}.csv", today()));
    ui.global::<Products>()
        .set_file(file.to_string_lossy().into_owned().into());
}

fn run_export(ui: &AppWindow) {
    let dest = ui.global::<Products>().get_file().trim().to_owned();
    if dest.is_empty() {
        return message(ui, "Bitte eine Zieldatei angeben.", true);
    }
    match with_session(|s, _| s.export_products(Path::new(&dest))) {
        Some(Ok(n)) => message(ui, format!("{n} Produkte gespeichert: {dest}"), false),
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_is_a_sentence() {
        let names = |names: &[&str]| -> Vec<String> { names.iter().map(|s| (*s).into()).collect() };
        let summary = |new, changed, same| super::summary(&names(new), &names(changed), same);
        assert_eq!(
            summary(&["Mittel A"], &[], 1),
            "„Mittel A“ ist neu, eines bleibt, wie es ist."
        );
        assert_eq!(
            summary(&["A", "B"], &["C: Packung"], 0),
            "2 Produkte sind neu, bei einem ändern sich Angaben. Geändert: C: Packung."
        );
        assert!(summary(&[], &[], 0).starts_with("In der Datei steht nichts"));
        let many: Vec<String> = (0..12).map(|n| n.to_string()).collect();
        assert!(some(&many).ends_with("9 und 2 weitere"));
    }
}
