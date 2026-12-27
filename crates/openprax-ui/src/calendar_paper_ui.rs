//! Appointments on paper and as a file for other programs (P5-18, P5-19).
//!
//! The file can be kept up to date. Then every change of an appointment writes
//! it again, whoever is signed in, and never while openPrax is locked. Who
//! chose the file had the right to it; there is nothing in it that others who
//! see the calendar do not know.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use openprax_app::{AppointmentView, DayListOptions, ResourceKind, Who};
use openprax_domain::PatientId;
use openprax_domain::typed::{Towards, parse_day};
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::billing_ui::model;
use crate::calendar_ui::{self, attempt, index, now, say};
use crate::config::CalendarFile;
use crate::services_ui::german;
use crate::{AppWindow, Booking, Calendar, CalendarPaper, printing, with_app};

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<CalendarPaper>();
    let w = ui.as_weak();
    c.on_open(move || open(&w.unwrap()));
    let w = ui.as_weak();
    c.on_print(move || print(&w.unwrap()));
    let w = ui.as_weak();
    c.on_save(move || save(&w.unwrap()));
    let w = ui.as_weak();
    c.on_stop(move || stop(&w.unwrap()));
    let w = ui.as_weak();
    c.on_back(move || calendar_ui::back(&w.unwrap()));
}

/// Everything typed or chosen here.
pub fn clear(ui: &AppWindow) {
    let c = ui.global::<CalendarPaper>();
    c.set_day("".into());
    c.set_path("".into());
    c.set_kept("".into());
    c.set_kept_note("".into());
    c.set_kept_warning(false);
    c.set_names(false);
    c.set_people(ModelRc::default());
    c.set_file_people(ModelRc::default());
    c.set_person(0);
    c.set_file_person(0);
    c.set_contact_data(false);
    c.set_keep(false);
}

/// Practitioners in the order of the lists: ID and name.
type People = Vec<(String, String)>;

fn people() -> Result<(People, People), String> {
    attempt(|s, _| {
        let pair = |r: openprax_app::Resource| (r.id, r.data.name);
        let mut all = s.calendar_resources()?;
        all.retain(|r| r.data.kind == ResourceKind::Person && r.data.active);
        let of_files = s.calendar_file_people()?;
        Ok((
            all.into_iter().map(pair).collect(),
            of_files.into_iter().map(pair).collect(),
        ))
    })
}

fn open(ui: &AppWindow) {
    if ui.global::<Booking>().get_open() {
        return;
    }
    calendar_ui::close_question(ui);
    say(ui, "", false);
    let (all, of_files) = match people() {
        Ok(people) => people,
        Err(e) => return say(ui, &e, true),
    };
    let day = with_app(|app| app.calendar.page.as_ref().map(|p| p.cursor.day));
    let c = ui.global::<CalendarPaper>();
    c.set_day(day.map(german).unwrap_or_default().into());
    let names = |people: People| people.into_iter().map(|(_, name)| SharedString::from(name));
    let everyone = std::iter::once("Alle Behandler".into());
    c.set_people(model(everyone.chain(names(all)).collect()));
    c.set_file_people(model(names(of_files).collect()));
    show_kept(ui);
    let page = ui.global::<Calendar>();
    page.set_action("paper".into());
    page.set_panel_open(true);
}

fn print(ui: &AppWindow) {
    let c = ui.global::<CalendarPaper>();
    let typed = c.get_day();
    let options = |all: &People| DayListOptions {
        // The first line is everyone.
        person: index(c.get_person())
            .checked_sub(1)
            .and_then(|i| all.get(i))
            .map(|(id, _)| id.clone()),
        contact_data: c.get_contact_data(),
    };
    let printed = people().and_then(|(all, _)| {
        let today = attempt(|s, _| Ok(s.calendar_settings()?.zone.today(now())))?;
        let day = parse_day(&typed, today, Towards::Future)?;
        let pdf = attempt(|s, _| s.day_list(day, &options(&all), now()))?;
        printing::print_pdf(&pdf)
    });
    match printed {
        Ok(()) => finished(ui, printing::NOTE),
        Err(e) => say(ui, &e, true),
    }
}

/// The slip for the patient of an appointment.
pub fn print_slip(ui: &AppWindow, a: &AppointmentView) {
    let Who::Patient(patient) = &a.who else {
        return;
    };
    match print_slip_of(patient.id) {
        Ok(note) => say(ui, note, false),
        Err(e) => say(ui, &e, true),
    }
}

/// Returns what to say about the open file.
pub fn print_slip_of(patient: PatientId) -> Result<&'static str, String> {
    let pdf = attempt(|s, _| s.appointment_slip(patient, now()))?;
    let pdf = pdf.ok_or("Es gibt keine kommenden Termine.")?;
    printing::print_pdf(&pdf).map(|()| printing::NOTE)
}

fn finished(ui: &AppWindow, message: &str) {
    calendar_ui::back(ui);
    say(ui, message, false);
}

// --- The file ------------------------------------------------------------------

fn save(ui: &AppWindow) {
    let c = ui.global::<CalendarPaper>();
    let typed = c.get_path().trim().to_owned();
    if typed.is_empty() {
        return say(ui, "Bitte angeben, wohin die Datei soll.", true);
    }
    let mut path = PathBuf::from(typed);
    if path.extension().is_none() {
        path.set_extension("ics");
    }
    // What is kept is written down before the file is, so that a file with
    // names is never there without the program knowing.
    let mut before = None;
    let saved = people().and_then(|(_, of_files)| {
        let person = of_files.into_iter().nth(index(c.get_file_person()));
        let (person, _) = person.ok_or("Bitte wählen, um wessen Zeiten es geht.")?;
        if !may_replace(&path) {
            return Err(format!("{} existiert bereits.", path.display()));
        }
        let file = attempt(|s, _| s.calendar_file(&person, now()))?;
        if c.get_keep() {
            before = Some(choose(Some(CalendarFile {
                person,
                path: path.clone(),
                holds_names: file.names,
            })));
        }
        write(&path, &file.text)?;
        Ok(file.names)
    });
    let names = match saved {
        Ok(names) => names,
        Err(e) => {
            if let Some(old) = before {
                choose(old);
            }
            return say(ui, &e, true);
        }
    };
    let mut text = format!("Gespeichert: {}", path.display());
    if names {
        text.push_str(" (mit Namen)");
    }
    // Left behind, with whatever it holds.
    if let Some(old) = before.flatten().filter(|o| o.holds_names && o.path != path) {
        let _ = write!(
            text,
            ". Die bisherige Datei {} bleibt, wie sie ist, und enthält Namen",
            old.path.display()
        );
    }
    finished(ui, &text);
}

fn stop(ui: &AppWindow) {
    let old = choose(None);
    show_kept(ui);
    let text = if old.is_some_and(|o| o.holds_names) {
        "Die Datei bleibt, wie sie ist, und enthält Namen. Sie können sie löschen."
    } else {
        "Die Datei bleibt, wie sie ist. Sie können sie löschen."
    };
    say(ui, text, false);
}

/// Returns the file that was kept before.
fn choose(file: Option<CalendarFile>) -> Option<CalendarFile> {
    with_app(|app| {
        let old = std::mem::replace(&mut app.config.calendar_file, file);
        let _ = app.config.save(&app.config_path);
        old
    })
}

/// What the file that is kept holds, as the program knows it, and whether that
/// is a reason to worry: it is, when it holds what the practice has switched
/// off.
fn kept_note(holds_names: bool, names_on: bool) -> (&'static str, bool) {
    match (holds_names, names_on) {
        (false, false) => ("Diese Datei enthält nur Zeiten, keine Namen.", false),
        (true, true) => (
            "Diese Datei enthält die Namen der Personen mit Termin.",
            false,
        ),
        (true, false) => (
            "Diese Datei enthält noch Namen: Sie konnte nicht neu geschrieben werden. Bitte löschen Sie sie, wenn das so bleibt.",
            true,
        ),
        (false, true) => (
            "Diese Datei enthält noch keine Namen. Sie wird bei der nächsten Änderung neu geschrieben.",
            false,
        ),
    }
}

fn show_kept(ui: &AppWindow) {
    let kept = with_app(|app| app.config.calendar_file.clone());
    let names_on = attempt(|s, _| s.calendar_file_names()).unwrap_or(false);
    let c = ui.global::<CalendarPaper>();
    c.set_names(names_on);
    let Some(file) = kept else {
        c.set_kept("".into());
        c.set_kept_note("".into());
        c.set_kept_warning(false);
        return;
    };
    let (note, warning) = kept_note(file.holds_names, names_on);
    c.set_kept(file.path.display().to_string().into());
    c.set_kept_note(note.into());
    c.set_kept_warning(warning);
}

/// What became of writing the file that is kept up to date.
#[derive(Debug, PartialEq, Eq)]
pub enum Kept {
    /// There is none.
    Nothing,
    /// Written; with names or without, and whether the file held names before.
    Written { names: bool, before: bool },
    /// Not written, and what is on the disk holds names.
    NotWrittenWithNames(String),
    /// Not written, and nothing is known to be wrong with what is there.
    NotWritten(String),
}

/// Writes the file that is kept up to date again.
pub fn write_kept() -> Kept {
    let Some(file) = with_app(|app| app.config.calendar_file.clone()) else {
        return Kept::Nothing;
    };
    let fail = |e: String| {
        let names_on = attempt(|s, _| s.calendar_file_names());
        // If nobody can say, the file may be what it was.
        let still = file.holds_names && names_on != Ok(true);
        if still {
            Kept::NotWrittenWithNames(e)
        } else {
            Kept::NotWritten(e)
        }
    };
    let content = attempt(|s, _| s.calendar_file_kept(&file.person, now()));
    let content = match content {
        Ok(content) => content,
        Err(e) => return fail(e),
    };
    if content.names && !file.holds_names {
        // The file is going to hold names: written down before, in the access
        // log and here, so that neither can say less than the disk does.
        let noted = attempt(|s, _| s.note_kept_file_names()).and_then(|()| remember(true));
        if let Err(e) = noted {
            return fail(e);
        }
    }
    if let Err(e) = write(&file.path, &content.text) {
        return fail(e);
    }
    if !content.names && file.holds_names {
        // If this fails, the file is taken for one with names for a while.
        let _ = remember(false);
    }
    Kept::Written {
        names: content.names,
        before: file.holds_names,
    }
}

/// Keeps what the file holds with the other settings of this computer.
fn remember(holds_names: bool) -> Result<(), String> {
    with_app(|app| {
        let Some(file) = &mut app.config.calendar_file else {
            return Ok(());
        };
        file.holds_names = holds_names;
        app.config
            .save(&app.config_path)
            .map_err(|_| "Die Einstellung für die Kalenderdatei ließ sich nicht speichern.".into())
    })
}

/// After every change of an appointment.
pub fn keep_up_to_date(ui: &AppWindow) {
    match write_kept() {
        Kept::Written {
            names: false,
            before: true,
        } => {
            say(
                ui,
                "Die Kalenderdatei wurde ohne Namen neu geschrieben.",
                false,
            );
        }
        Kept::Nothing | Kept::Written { .. } => {}
        Kept::NotWritten(e) => say(ui, &not_updated(&e, false), true),
        Kept::NotWrittenWithNames(e) => say(ui, &not_updated(&e, true), true),
    }
}

/// When the calendar opens: a file that is kept and does not hold what the
/// practice has set (names that should be gone, or are not there yet) is
/// written again, and says so if that fails. Otherwise the file is left alone.
pub fn catch_up(ui: &AppWindow) {
    let holds = with_app(|app| app.config.calendar_file.as_ref().map(|f| f.holds_names));
    let on = attempt(|s, _| s.calendar_file_names());
    if holds.is_some_and(|holds| on != Ok(holds)) {
        keep_up_to_date(ui);
    }
}

/// The message for a file that was not written.
fn not_updated(error: &str, with_names: bool) -> String {
    let text = format!("Die Kalenderdatei wurde nicht aktualisiert: {error}");
    if with_names {
        format!("{text}. Die alte Datei enthält noch Namen.")
    } else {
        text
    }
}

/// Nothing there yet, or an older file of openPrax.
fn may_replace(path: &Path) -> bool {
    match std::fs::read(path) {
        Ok(old) => old.starts_with(openprax_domain::ics::HEAD.as_bytes()),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Whole or not at all: another program may read it at any time.
fn write(path: &Path, content: &str) -> Result<(), String> {
    let folder = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let written = tempfile::NamedTempFile::new_in(folder).and_then(|mut file| {
        file.write_all(content.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|e| e.error)
    });
    written
        .map(drop)
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the page says about the file that is kept: nothing when it holds
    /// what the practice has set, a warning when it holds names that should be
    /// gone.
    #[test]
    fn the_kept_file_is_described_by_what_it_holds_and_what_is_set() {
        let (text, warning) = kept_note(false, false);
        assert!(!warning && text.contains("nur Zeiten"));
        let (text, warning) = kept_note(true, true);
        assert!(!warning && text.contains("die Namen"));
        let (text, warning) = kept_note(true, false);
        assert!(warning && text.contains("noch Namen") && text.contains("löschen"));
        assert!(!kept_note(false, true).1);
    }

    #[test]
    fn only_our_own_files_are_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("praxis.ics");
        assert!(may_replace(&path));
        write(&path, &openprax_domain::ics::write(&[], now())).unwrap();
        assert!(may_replace(&path));
        write(&path, "BEGIN:VCALENDAR\r\nPRODID:-//Mozilla//DE\r\n").unwrap();
        assert!(!may_replace(&path), "the calendar of another program");
        assert!(!may_replace(dir.path()), "a folder");
        assert!(write(&dir.path().join("fehlt").join("a.ics"), "").is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
