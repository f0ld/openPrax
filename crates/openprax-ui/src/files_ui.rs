//! Native file dialogs (P3-05).
//!
//! The dialogs are modal to the main window. When the system has no dialog
//! service (e.g. a Linux desktop without xdg-desktop-portal) they return
//! nothing and the user types the path as before.

use std::path::{Path, PathBuf};

use rfd::FileDialog;
use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;

use crate::{AppWindow, Files};

pub fn wire(ui: &AppWindow) {
    let files = ui.global::<Files>();
    let w = ui.as_weak();
    files.on_open_file(move |title, start, filter, ext| {
        let d = dialog(&w.unwrap(), &title, &start, &filter, &ext);
        to_text(d.pick_file())
    });
    let w = ui.as_weak();
    files.on_save_file(move |title, start, filter, ext| {
        let mut d = dialog(&w.unwrap(), &title, &start, &filter, &ext);
        if let Some(name) = Path::new(start.trim()).file_name() {
            d = d.set_file_name(name.to_string_lossy());
        }
        to_text(d.save_file())
    });
    let w = ui.as_weak();
    files.on_choose_folder(move |title, start| {
        let d = dialog(&w.unwrap(), &title, &start, "", "");
        let start = start.trim();
        let d = if Path::new(start).is_dir() {
            d.set_directory(start)
        } else {
            d
        };
        to_text(d.pick_folder())
    });
}

fn dialog(ui: &AppWindow, title: &str, start: &str, filter: &str, ext: &str) -> FileDialog {
    let mut d = FileDialog::new().set_title(title);
    if let Some(dir) = start_dir(start) {
        d = d.set_directory(dir);
    }
    let exts = extensions(ext);
    if !exts.is_empty() {
        d = d.add_filter(filter, &exts);
    }
    // Modal to the main window where the platform supports it.
    if let Some(Some(d2)) = ui
        .window()
        .with_winit_window(|w| Some(d.clone().set_parent(w)))
    {
        d = d2;
    }
    d
}

/// The folder a dialog opens in: the field's folder if it exists.
fn start_dir(start: &str) -> Option<PathBuf> {
    let p = Path::new(start.trim());
    if start.trim().is_empty() {
        return None;
    }
    if p.is_dir() {
        return Some(p.to_path_buf());
    }
    p.parent().filter(|d| d.is_dir()).map(Path::to_path_buf)
}

/// `"csv, TXT"` → `["csv", "TXT"]`; empty entries dropped.
fn extensions(list: &str) -> Vec<String> {
    list.split(',')
        .map(|e| e.trim().trim_start_matches('.').to_owned())
        .filter(|e| !e.is_empty())
        .collect()
}

fn to_text(p: Option<PathBuf>) -> slint::SharedString {
    p.map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_split_and_trimmed() {
        assert_eq!(extensions("csv, .TXT,,"), ["csv", "TXT"]);
        assert!(extensions("").is_empty());
    }

    #[test]
    fn start_dir_uses_existing_parent() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("neu.pdf");
        assert_eq!(start_dir(&file.to_string_lossy()), Some(tmp.path().into()));
        assert_eq!(
            start_dir(&tmp.path().to_string_lossy()),
            Some(tmp.path().into())
        );
        assert_eq!(start_dir(""), None);
        assert_eq!(start_dir("/gibt/es/nicht/x.pdf"), None);
    }
}
