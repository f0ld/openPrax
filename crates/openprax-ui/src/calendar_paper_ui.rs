//! Appointments on paper and as a file for other programs (P5-18, P5-19).
//!
//! The file can be kept up to date. Then every change of an appointment writes
//! it again, whoever is signed in, and never while openPrax is locked. Who
//! chose the file had the right to it; there is nothing in it that others who
//! see the calendar do not know.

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
    let saved = people().and_then(|(_, of_files)| {
        let person = of_files.into_iter().nth(index(c.get_file_person()));
        let (person, _) = person.ok_or("Bitte wählen, um wessen Zeiten es geht.")?;
        if !may_replace(&path) {
            return Err(format!("{} existiert bereits.", path.display()));
        }
        let file = attempt(|s, _| s.calendar_file(&person, now()))?;
        write(&path, &file.text)?;
        Ok(person)
    });
    let person = match saved {
        Ok(person) => person,
        Err(e) => return say(ui, &e, true),
    };
    let text = format!("Gespeichert: {}", path.display());
    if c.get_keep() {
        choose(Some(CalendarFile { person, path }));
    }
    finished(ui, &text);
}

fn stop(ui: &AppWindow) {
    choose(None);
    show_kept(ui);
    let text = "Die Datei bleibt, wie sie ist. Sie können sie löschen.";
    say(ui, text, false);
}

fn choose(file: Option<CalendarFile>) {
    with_app(|app| {
        app.config.calendar_file = file;
        let _ = app.config.save(&app.config_path);
    });
}

fn show_kept(ui: &AppWindow) {
    let kept = with_app(|app| {
        let file = app.config.calendar_file.as_ref();
        file.map(|f| f.path.display().to_string())
    });
    let c = ui.global::<CalendarPaper>();
    c.set_kept(kept.unwrap_or_default().into());
}

/// After every change of an appointment.
pub fn keep_up_to_date(ui: &AppWindow) {
    let Some(file) = with_app(|app| app.config.calendar_file.clone()) else {
        return;
    };
    let written = attempt(|s, _| s.calendar_file_kept(&file.person, now()))
        .and_then(|content| write(&file.path, &content.text));
    if let Err(e) = written {
        let text = format!("Die Kalenderdatei wurde nicht aktualisiert: {e}");
        say(ui, &text, true);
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
