//! Records of single patients from `SoliPrax` on the import page (P3-21): one
//! file or a folder full of them, whose they are, and what they add.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Duration;

use openprax_app::{
    AppError, EntryState, FileCheck, PatientFile, PatientRecord, Session, read_patient_file,
};
use openprax_domain::patient::born;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{
    AppWindow, Import, Phase, RecordEntryRow, RecordFileRow, RecordFiles, patients_ui, with_app,
};

/// A record on paper has a few megabytes at most.
const MAX_BYTES: u64 = 200 << 20;
/// Patients offered when searching for the right one.
const OFFERED: usize = 20;

#[derive(Default)]
pub struct RecordFilesState {
    items: Vec<Item>,
    current: Option<usize>,
    /// Files of a folder still to be read, and how many there were.
    waiting: VecDeque<PathBuf>,
    total: usize,
    timer: slint::Timer,
}

struct Item {
    /// The file, until its content says whose it is.
    name: String,
    file: Result<PatientFile, String>,
    owners: Vec<PatientRecord>,
    left_out: Option<&'static str>,
    chosen: Option<usize>,
    check: Option<FileCheck>,
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut RecordFilesState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.record_files)),
        _ => None,
    })
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

pub fn wire(ui: &AppWindow) {
    let r = ui.global::<RecordFiles>();
    let w = ui.as_weak();
    r.on_select(move |i| {
        with_app(|app| app.record_files.current = usize::try_from(i).ok());
        refresh(&w.unwrap());
    });
    let w = ui.as_weak();
    r.on_choose_owner(move |i| choose(&w.unwrap(), i));
    let w = ui.as_weak();
    r.on_search(move |q| search(&w.unwrap(), &q));
    let w = ui.as_weak();
    r.on_run(move || run(&w.unwrap()));
    let w = ui.as_weak();
    r.on_open_card(move || {
        let id = with_app(|app| current(&app.record_files)?.owner().map(|o| o.id));
        if let Some(id) = id {
            patients_ui::open_patient(&w.unwrap(), id);
        }
    });
}

/// Forgets the files, also when the program is locked.
pub fn clear(ui: &AppWindow) {
    with_app(|app| app.record_files = RecordFilesState::default());
    let r = ui.global::<RecordFiles>();
    r.set_progress("".into());
    r.set_query("".into());
    refresh(ui);
}

/// Shows a file if it is the record of a patient. `false` if it is not.
pub fn show_file(ui: &AppWindow, path: &Path, bytes: &[u8]) -> bool {
    let Some(file) = read_patient_file(bytes) else {
        return false;
    };
    match file {
        Err(e) => ui.global::<Import>().set_error(e.into()),
        Ok(file) => {
            add(path, Ok(file));
            with_app(|app| app.record_files.current = Some(0));
            refresh(ui);
        }
    }
    true
}

/// Reads all records in a folder, one after the other, so that the window
/// stays usable.
pub fn load_folder(ui: &AppWindow, folder: &Path) {
    let im = ui.global::<Import>();
    let found = match std::fs::read_dir(folder) {
        Ok(found) => found,
        Err(e) => return im.set_error(format!("Ordner nicht lesbar: {e}").into()),
    };
    let is_record = |p: &PathBuf| {
        p.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("rps") || e.eq_ignore_ascii_case("pdf"))
    };
    let mut files: Vec<PathBuf> = found
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(is_record)
        .collect();
    if files.is_empty() {
        return im.set_error(
            "In diesem Ordner liegen keine Karteikarten aus SoliPrax (Dateien .rps oder .pdf)."
                .into(),
        );
    }
    files.sort();
    with_app(|app| {
        app.record_files.total = files.len();
        app.record_files.waiting = files.into();
    });
    next_file(ui);
}

fn next_file(ui: &AppWindow) {
    let (path, done, total) = with_app(|app| {
        let r = &mut app.record_files;
        let path = r.waiting.pop_front();
        (path, r.total - r.waiting.len(), r.total)
    });
    let r = ui.global::<RecordFiles>();
    let Some(path) = path else {
        r.set_progress("".into());
        sort_items();
        return refresh(ui);
    };
    r.set_progress(format!("Datei {done} von {total} wird gelesen …").into());
    add(&path, read(&path));
    let w = ui.as_weak();
    with_app(|app| {
        app.record_files.timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(1),
            move || {
                if let Some(ui) = w.upgrade() {
                    next_file(&ui);
                }
            },
        );
    });
}

fn read(path: &Path) -> Result<PatientFile, String> {
    let size = std::fs::metadata(path).map(|m| m.len());
    if size.is_ok_and(|n| n > MAX_BYTES) {
        return Err("Diese Datei ist zu groß für eine Karteikarte.".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Datei nicht lesbar: {e}"))?;
    read_patient_file(&bytes)
        .unwrap_or_else(|| Err("Diese Datei ist keine Karteikarte aus SoliPrax.".into()))
}

fn add(path: &Path, file: Result<PatientFile, String>) {
    with_session(|s, state| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut item = Item {
            name: name.into_owned(),
            file,
            owners: Vec::new(),
            left_out: None,
            chosen: None,
            check: None,
        };
        item.find_owner(s);
        state.items.push(item);
    });
}

impl Item {
    fn owner(&self) -> Option<&PatientRecord> {
        self.owners.get(self.chosen?)
    }

    /// Only a name that is there once decides by itself.
    fn find_owner(&mut self, s: &Session) {
        let Ok(file) = &self.file else { return };
        match s.owners_of_file(file) {
            Ok(owners) => {
                self.chosen = (owners.patients.len() == 1).then_some(0);
                self.owners = owners.patients;
                self.left_out = owners.left_out;
                self.compare(s);
            }
            Err(e) => self.file = Err(e.to_string()),
        }
    }

    fn compare(&mut self, s: &Session) {
        self.check = None;
        if let (Ok(file), Some(owner)) = (&self.file, self.owner()) {
            match s.check_patient_file(file, owner.id) {
                Ok(check) => self.check = Some(check),
                Err(e) => self.left_out = Some(leak_free(&e)),
            }
        }
    }

    fn is_useful(&self) -> bool {
        self.check.as_ref().is_some_and(FileCheck::is_useful)
    }

    /// 0 something to take over, 1 to be decided or not readable, 2 nothing new.
    fn state(&self) -> i32 {
        match &self.check {
            Some(c) if c.is_useful() => 0,
            Some(c) if c.conflict.is_none() => 2,
            _ => 1,
        }
    }

    fn title(&self) -> String {
        match &self.file {
            Ok(f) => format!("{} · {}", f.name, f.label()),
            Err(_) => self.name.clone(),
        }
    }

    fn detail(&self) -> String {
        let file = match &self.file {
            Ok(f) => f,
            Err(e) => return e.clone(),
        };
        let Some(owner) = self.owner() else {
            return match (self.owners.len(), self.left_out) {
                (0, Some(reason)) => reason.to_owned(),
                (0, None) => "Diesen Namen gibt es in openPrax noch nicht. Bitte zuerst die \
                              Patientendaten importieren oder den Patienten anlegen."
                    .to_owned(),
                _ => "Mehrere Patienten heißen so. Bitte unten wählen, wem die Karteikarte gehört."
                    .to_owned(),
            };
        };
        let mut parts = vec![who(owner)];
        let Some(check) = &self.check else {
            parts.extend(self.left_out.map(ToOwned::to_owned));
            return parts.join(" · ");
        };
        if let Some(conflict) = &check.conflict {
            return conflict.clone();
        }
        let new = check.new_entries();
        let known = file.entries.len() - new;
        match new {
            0 if check.fills.is_empty() => parts.push("alles schon übernommen".into()),
            0 => {}
            1 => parts.push("1 neuer Eintrag".into()),
            n => parts.push(format!("{n} neue Einträge")),
        }
        if new > 0 && known > 0 {
            parts.push(format!("{known} schon vorhanden"));
        }
        if !check.fills.is_empty() {
            parts.push(format!("ergänzt {}", check.fills.join(", ")));
        }
        parts.join(" · ")
    }
}

/// Messages of [`AppError`] that can stand beside a file.
fn leak_free(e: &AppError) -> &'static str {
    match e {
        AppError::RecordBlocked => "Die Akte ist gesperrt.",
        _ => "Die Karteikarte ist nicht lesbar.",
    }
}

fn who(p: &PatientRecord) -> String {
    let d = &p.data;
    format!(
        "{}, {}, Nr. {}",
        d.display_name(),
        born(d.birth_date),
        p.patient_no
    )
}

/// What needs a decision first, then what adds something.
fn sort_items() {
    with_app(|app| {
        let r = &mut app.record_files;
        let order = |i: &Item| [1, 0, 2][usize::try_from(i.state()).unwrap_or(2)];
        r.items.sort_by_key(order);
        r.current = (!r.items.is_empty()).then_some(0);
    });
}

fn current(r: &RecordFilesState) -> Option<&Item> {
    r.items.get(r.current?)
}

fn choose(ui: &AppWindow, index: i32) {
    with_session(|s, state| {
        let Some(item) = state.current.and_then(|i| state.items.get_mut(i)) else {
            return;
        };
        // The first line asks to choose.
        item.chosen = usize::try_from(index - 1).ok();
        item.compare(s);
    });
    refresh(ui);
}

/// For somebody who is called differently here, for example after a marriage.
fn search(ui: &AppWindow, query: &str) {
    if query.trim().is_empty() {
        return;
    }
    let found = with_session(|s, state| {
        let hits = s.search_patients(query, OFFERED)?.hits;
        let item = state.current.and_then(|i| state.items.get_mut(i));
        let Some(item) = item else {
            return Ok(true);
        };
        if hits.is_empty() {
            return Ok(false);
        }
        item.owners = s.patients_of_hits(&hits)?;
        item.chosen = None;
        item.check = None;
        Ok::<_, AppError>(true)
    });
    refresh(ui);
    let problem = match found {
        Some(Ok(false)) => format!("Niemand gefunden für „{}“.", query.trim()),
        Some(Err(e)) => e.to_string(),
        _ => return,
    };
    ui.global::<RecordFiles>().set_problem(problem.into());
}

/// Takes over all files that have something new and a patient.
fn run(ui: &AppWindow) {
    let result = with_session(|s, state| {
        let (mut files, mut entries, mut completed) = (0, 0, 0);
        let mut problem = None;
        for item in &state.items {
            let (Ok(file), Some(owner), true) = (&item.file, item.owner(), item.is_useful()) else {
                continue;
            };
            match s.import_patient_file(file, owner.id) {
                Ok(check) => {
                    files += 1;
                    entries += check.new_entries();
                    completed += usize::from(!check.fills.is_empty());
                }
                Err(e) => {
                    problem = Some(format!("{}: {e}", item.title()));
                    break;
                }
            }
        }
        // Files of the same patient may have less to add now.
        for item in &mut state.items {
            item.compare(s);
        }
        (files, entries, completed, problem)
    });
    let Some((files, entries, completed, problem)) = result else {
        return;
    };
    let im = ui.global::<Import>();
    im.set_error(problem.unwrap_or_default().into());
    if files > 0 {
        let entries = match entries {
            1 => "1 Eintrag übernommen.".to_owned(),
            n => format!("{n} Einträge übernommen."),
        };
        let data = match completed {
            0 => String::new(),
            1 => " Stammdaten bei einem Patienten ergänzt.".to_owned(),
            n => format!(" Stammdaten bei {n} Patienten ergänzt."),
        };
        im.set_done((entries + &data).into());
    }
    refresh(ui);
}

fn entry_rows(file: &PatientFile, check: Option<&FileCheck>) -> Vec<RecordEntryRow> {
    let row = |(i, e): (usize, &openprax_app::FileEntry)| {
        let state = check.and_then(|c| c.states.get(i));
        RecordEntryRow {
            day: e
                .day
                .map_or_else(
                    || "ohne Datum".to_owned(),
                    |d| d.strftime("%d.%m.%Y").to_string(),
                )
                .into(),
            heading: e.heading.clone().into(),
            text: e
                .text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .into(),
            note: match state {
                Some(EntryState::New) => "neu",
                Some(EntryState::Known) => "schon übernommen",
                Some(EntryState::Present) => "steht schon da",
                None => "",
            }
            .into(),
            is_new: state.is_none_or(|s| *s == EntryState::New),
        }
    };
    // Newest first, like the record.
    file.entries.iter().enumerate().rev().map(row).collect()
}

fn refresh(ui: &AppWindow) {
    let r = ui.global::<RecordFiles>();
    with_app(|app| {
        let state = &app.record_files;
        let files: Vec<RecordFileRow> = state
            .items
            .iter()
            .map(|i| RecordFileRow {
                name: i.title().into(),
                detail: i.detail().into(),
                state: i.state(),
            })
            .collect();
        r.set_summary(summary(&state.items).into());
        let useful = state.items.iter().filter(|i| i.is_useful());
        let checks: Vec<&FileCheck> = useful.filter_map(|i| i.check.as_ref()).collect();
        let entries: usize = checks.iter().map(|c| c.new_entries()).sum();
        r.set_can_run(!checks.is_empty());
        r.set_run_text(run_text(entries, checks.len()).into());
        r.set_files(ModelRc::new(VecModel::from(files)));
        r.set_file(state.current.map_or(-1, count));
        show_current(&r, current(state));
    });
}

/// „40 Dateien: 31 mit neuen Angaben, 8 ohne Neues, 1 nicht lesbar.“
fn summary(items: &[Item]) -> String {
    if items.len() < 2 {
        return String::new();
    }
    let count = |f: &dyn Fn(&Item) -> bool| items.iter().filter(|i| f(i)).count();
    let parts = [
        (count(&|i| i.state() == 0), "mit neuen Angaben"),
        (count(&|i| i.state() == 2), "ohne Neues"),
        (count(&|i| i.state() == 1 && i.file.is_ok()), "zu klären"),
        (count(&|i| i.file.is_err()), "nicht lesbar"),
    ];
    let parts: Vec<String> = parts
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
    format!("{} Dateien: {}.", items.len(), parts.join(", "))
}

fn run_text(entries: usize, files: usize) -> String {
    let what = match entries {
        0 if files == 0 => return "Nichts zu übernehmen".into(),
        0 => "Angaben".to_owned(),
        1 => "1 Eintrag".to_owned(),
        n => format!("{n} Einträge"),
    };
    match files {
        1 => format!("{what} übernehmen"),
        n => format!("{what} aus {n} Dateien übernehmen"),
    }
}

fn show_current(r: &RecordFiles<'_>, item: Option<&Item>) {
    let owner = item.and_then(Item::owner);
    r.set_can_open(owner.is_some());
    let file = item.and_then(|i| i.file.as_ref().ok());
    r.set_can_choose(file.is_some());
    let mut owners: Vec<SharedString> = vec!["Bitte wählen …".into()];
    owners.extend(item.iter().flat_map(|i| &i.owners).map(|o| who(o).into()));
    r.set_owners(ModelRc::new(VecModel::from(owners)));
    r.set_owner(item.and_then(|i| i.chosen).map_or(0, |i| count(i + 1)));
    let check = item.and_then(|i| i.check.as_ref());
    r.set_problem(
        check
            .and_then(|c| c.conflict.clone())
            .unwrap_or_default()
            .into(),
    );
    let mut remarks = file.map(|f| f.remarks.clone()).unwrap_or_default();
    if let (Some(file), Some(owner)) = (file, owner)
        && file.birth_date.is_none()
    {
        remarks.push(format!(
            "In der Datei steht nur der Name, kein Geburtsdatum. Bitte prüfen, ob sie zu {} gehört.",
            who(owner)
        ));
    }
    if let Some(gone) = check.map(|c| c.gone).filter(|n| *n > 0) {
        remarks.push(format!(
            "{gone} früher übernommene Einträge stehen nicht mehr oder anders in dieser Datei. In \
             openPrax bleiben sie, wie sie sind."
        ));
    }
    r.set_remarks(remarks.join("\n").into());
    let rows = file.map(|f| entry_rows(f, check)).unwrap_or_default();
    r.set_entries(ModelRc::new(VecModel::from(rows)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_says_what_happens() {
        assert_eq!(run_text(0, 0), "Nichts zu übernehmen");
        assert_eq!(run_text(0, 1), "Angaben übernehmen");
        assert_eq!(run_text(1, 1), "1 Eintrag übernehmen");
        assert_eq!(run_text(12, 3), "12 Einträge aus 3 Dateien übernehmen");
    }
}
