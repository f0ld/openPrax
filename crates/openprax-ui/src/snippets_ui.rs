//! Textbausteine in the settings page and live expansion (P2-11).

use openprax_app::AppError;
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{AppWindow, Patients, Phase, SnippetRow, Snippets, with_app};

pub fn wire(ui: &AppWindow) {
    let s = ui.global::<Snippets>();
    let w = ui.as_weak();
    s.on_save(move || save(&w.unwrap()));
    let w = ui.as_weak();
    s.on_delete(move |k: slint::SharedString| delete(&w.unwrap(), k.as_str()));
    let w = ui.as_weak();
    s.on_edit(move |k, t| {
        let ui = w.unwrap();
        let s = ui.global::<Snippets>();
        s.set_new_shortcut(k);
        s.set_new_text(t);
    });
    let w = ui.as_weak();
    ui.global::<Patients>().on_quick_edited(move |text| {
        let ui = w.unwrap();
        let expanded = with_app(|app| match &app.phase {
            Phase::Unlocked(s) => s.expand_snippet_while_typing(&text),
            _ => None,
        });
        if let Some(e) = expanded {
            ui.global::<Patients>().set_quick_text(e.into());
        }
    });
}

/// Reloads the list (after unlock and after every change).
pub fn refresh(ui: &AppWindow) {
    let rows = with_app(|app| match &app.phase {
        Phase::Unlocked(s) => s.snippets().ok(),
        _ => None,
    })
    .unwrap_or_default();
    let rows: Vec<SnippetRow> = rows
        .into_iter()
        .map(|s| SnippetRow {
            shortcut: s.shortcut.into(),
            text: s.text.into(),
        })
        .collect();
    ui.global::<Snippets>()
        .set_rows(ModelRc::new(VecModel::from(rows)));
}

pub fn clear(ui: &AppWindow) {
    let s = ui.global::<Snippets>();
    s.set_rows(ModelRc::default());
    s.set_new_shortcut("".into());
    s.set_new_text("".into());
    s.set_error("".into());
}

fn run(ui: &AppWindow, f: impl FnOnce(&mut openprax_app::Session) -> Result<(), AppError>) {
    let r = with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s)),
        _ => None,
    });
    let s = ui.global::<Snippets>();
    match r {
        Some(Ok(())) => {
            s.set_error("".into());
            refresh(ui);
        }
        Some(Err(e)) => s.set_error(e.to_string().into()),
        None => {}
    }
}

fn save(ui: &AppWindow) {
    let g = ui.global::<Snippets>();
    let (k, t) = (g.get_new_shortcut(), g.get_new_text());
    run(ui, |s| s.save_snippet(&k, &t).map(|_| ()));
    if g.get_error().is_empty() {
        g.set_new_shortcut("".into());
        g.set_new_text("".into());
    }
}

fn delete(ui: &AppWindow, shortcut: &str) {
    run(ui, |s| s.delete_snippet(shortcut));
}
