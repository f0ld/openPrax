//! Appointments on paper and as a file for other programs (P5-18, P5-19).
//!
//! The file can be kept up to date. Then every change of an appointment writes
//! it again, whoever is signed in, and never while openPrax is locked. Who
//! chose the file had the right to it; there is nothing in it that others who
//! see the calendar do not know.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use openprax_app::{AppointmentView, DayListOptions, ResourceKind, Sight, Who};
use openprax_domain::PatientId;
use openprax_domain::typed::{Towards, parse_day};
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::billing_ui::model;
use crate::calendar_ui::{self, attempt, index, now, say};
use crate::config::{CalendarFile, Config};
use crate::services_ui::german;
use crate::{
    App, AppWindow, Booking, Calendar, CalendarPaper, Phase, calendar_link_ui, printing, with_app,
};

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
        let sight = s.calendar_sight()?;
        all.retain(|r| r.data.kind == ResourceKind::Person && r.data.active && sight.has(&r.id));
        let of_files = s.calendar_file_people()?;
        Ok((
            all.into_iter().map(pair).collect(),
            of_files.into_iter().map(pair).collect(),
        ))
    })
}

/// The first line of the day list: all that this user sees.
fn everyone() -> &'static str {
    if limited() {
        "Meine Termine"
    } else {
        "Alle Behandler"
    }
}

fn limited() -> bool {
    attempt(|s, _| s.calendar_sight()).is_ok_and(|sight| sight != Sight::Everybody)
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
    let everyone = std::iter::once(everyone().into());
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
    let pdf = pdf.ok_or_else(|| {
        if limited() {
            "In Ihrem Kalender gibt es keine kommenden Termine dieser Person."
        } else {
            "Es gibt keine kommenden Termine."
        }
    })?;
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
    let keep = c.get_keep();
    let old = with_app(|app| app.config.calendar_file.clone());
    let mut chosen = false;
    let mut file_names = false;
    let saved = people().and_then(|(_, of_files)| {
        let person = of_files.into_iter().nth(index(c.get_file_person()));
        let (person, _) = person.ok_or("Bitte wählen, um wessen Zeiten es geht.")?;
        if !may_replace(&path) {
            return Err(format!("{} existiert bereits", path.display()));
        }
        let file = attempt(|s, _| s.calendar_file(&person, now()))?;
        file_names = file.names;
        if keep {
            // Written down before the file is, so that a file with names is
            // never there without the program knowing. If the kept file is
            // replaced at the same place, it holds what it holds until the
            // new one is there.
            choose(Some(CalendarFile {
                person,
                path: path.clone(),
                holds_names: holds_meanwhile(file.names, old.as_ref(), &path),
            }))?;
            chosen = true;
        }
        write(&path, &file.text)?;
        if chosen && !file.names {
            // The old one is gone; a failure here leaves the safe side.
            let _ = remember_now(false);
        }
        Ok(())
    });
    if let Err(e) = saved {
        if chosen {
            let _ = choose(old);
        }
        return say(ui, &sentence(&e), true);
    }
    let mut text = format!("Gespeichert: {}", path.display());
    if file_names {
        text.push_str(" (mit Namen)");
    }
    // Left behind, with whatever it holds.
    if let Some(old) = old.filter(|o| keep && o.holds_names && o.path != path) {
        let _ = write!(
            text,
            ". Die bisherige Datei {} bleibt, wie sie ist, und enthält Namen",
            old.path.display()
        );
    }
    finished(ui, &text);
}

fn stop(ui: &AppWindow) {
    let old = with_app(|app| app.config.calendar_file.clone());
    if let Err(e) = choose(None) {
        return say(ui, &sentence(&e), true);
    }
    show_kept(ui);
    clear_failure(ui);
    let text = if old.is_some_and(|o| o.holds_names) {
        "Die Datei bleibt, wie sie ist, und enthält Namen. Sie können sie löschen."
    } else {
        "Die Datei bleibt, wie sie ist. Sie können sie löschen."
    };
    say(ui, text, false);
}

/// What the kept file holds from the moment it is chosen until the new text is
/// in it: names, if it is going to have them, and also if it is replaced at the
/// same place and holds them now. Only a successful write without names says
/// otherwise.
fn holds_meanwhile(names_now: bool, old: Option<&CalendarFile>, path: &Path) -> bool {
    names_now || old.is_some_and(|o| o.path == path && o.holds_names)
}

const NOT_SAVED: &str = "Die Einstellung für die Kalenderdatei ließ sich nicht speichern";

/// Chooses the file that is kept, and keeps it with the other settings of this
/// computer. If that fails, nothing has changed.
fn choose(file: Option<CalendarFile>) -> Result<(), String> {
    with_app(|app| {
        let old = std::mem::replace(&mut app.config.calendar_file, file);
        app.config.save(&app.config_path).map_err(|_| {
            app.config.calendar_file = old;
            NOT_SAVED.to_owned()
        })
    })
}

/// A message as a sentence: one full stop at the end, never two.
pub(crate) fn sentence(text: &str) -> String {
    let text = text.trim_end().trim_end_matches('.');
    if text.ends_with(['?', '!']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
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
    /// Not written. `holds_names` is what the file on the disk held when this
    /// was tried: it is what the user has to be told, whatever is set now.
    NotWritten { error: String, holds_names: bool },
}

/// Writes the file that is kept up to date again, whoever is signed in, and
/// has the calendars at a provider brought up to date as well. What goes into the file is the business of the session, which does not give it
/// to anybody else (Abrechnung may not see the calendar).
pub fn write_kept() -> Kept {
    calendar_link_ui::changed();
    with_app(|app| {
        let Some(file) = app.config.calendar_file.clone() else {
            return Kept::Nothing;
        };
        let App {
            phase,
            config,
            config_path,
            ..
        } = app;
        let Phase::Unlocked(session) = phase else {
            return Kept::NotWritten {
                error: "openPrax ist gesperrt".into(),
                holds_names: file.holds_names,
            };
        };
        let done = session.write_kept_file(
            &file.person,
            now(),
            file.holds_names,
            &mut |on| remember(config, config_path, on),
            &mut |text| write(&file.path, text),
        );
        match done {
            Ok(w) => Kept::Written {
                names: w.names,
                before: w.before,
            },
            Err(error) => Kept::NotWritten {
                error,
                holds_names: file.holds_names,
            },
        }
    })
}

/// Keeps what the file holds with the other settings of this computer. If
/// that fails, it stays as it was.
fn remember(config: &mut Config, path: &Path, holds_names: bool) -> Result<(), String> {
    let Some(file) = &mut config.calendar_file else {
        return Ok(());
    };
    let before = std::mem::replace(&mut file.holds_names, holds_names);
    config.save(path).map_err(|_| {
        if let Some(file) = &mut config.calendar_file {
            file.holds_names = before;
        }
        NOT_SAVED.to_owned()
    })
}

/// `remember` for what is in the app.
fn remember_now(holds_names: bool) -> Result<(), String> {
    with_app(|app| remember(&mut app.config, &app.config_path, holds_names))
}

/// After every change of an appointment.
pub fn keep_up_to_date(ui: &AppWindow) {
    let _ = announce(ui, &write_kept(), Cause::Appointment);
}

/// After a person's name, record or deletion has changed: the file may name
/// someone who must not be named any more.
/// Returns the message if the file could not be written, for the page that the
/// user is on; it is in the bar at the bottom as well.
pub fn keep_up_to_date_after_person(ui: &AppWindow) -> Option<String> {
    announce(ui, &write_kept(), Cause::Person)
}

/// After the daily deletion of past appointments.
pub fn keep_up_to_date_after_deletion(ui: &AppWindow) {
    let _ = announce(ui, &write_kept(), Cause::Deletion);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    Appointment,
    Person,
    Deletion,
}

/// Says what became of it. A failure is said in the bar at the bottom of the
/// window, which every page has, and stays until the file has been written.
fn announce(ui: &AppWindow, kept: &Kept, cause: Cause) -> Option<String> {
    let bar = ui.global::<CalendarPaper>();
    if !matches!(kept, Kept::NotWritten { .. }) {
        clear_failure(ui);
    }
    match kept {
        Kept::Written {
            names: false,
            before: true,
        } => {
            say(
                ui,
                "Die Kalenderdatei wurde ohne Namen neu geschrieben.",
                false,
            );
            None
        }
        Kept::Nothing | Kept::Written { .. } => None,
        Kept::NotWritten { error, holds_names } => {
            let text = not_updated(error, *holds_names, cause);
            bar.set_kept_failure(text.as_str().into());
            // Without a calendar of their own the page has nothing to show.
            let none = attempt(|s, _| s.calendar_sight()) == Ok(Sight::Own(Vec::new()));
            let page = ui.global::<Calendar>().get_allowed() && !none;
            bar.set_kept_failure_short(short_failure(*holds_names, page).into());
            say(ui, &text, true);
            Some(text)
        }
    }
}

fn clear_failure(ui: &AppWindow) {
    let c = ui.global::<CalendarPaper>();
    c.set_kept_failure("".into());
    c.set_kept_failure_short("".into());
}

/// The line in the bar, which has little room: what matters, and where to go.
/// Whoever has no calendar is told whom to tell.
fn short_failure(holds_names: bool, has_calendar: bool) -> String {
    let what = if holds_names {
        "Kalenderdatei nicht aktualisiert, sie enthält noch alte Namen."
    } else {
        "Kalenderdatei nicht aktualisiert."
    };
    let next = if has_calendar {
        "Siehe Kalender."
    } else {
        "Bitte der Praxisleitung sagen."
    };
    format!("{what} {next}")
}

/// When the calendar opens: a file that is kept is written again if it holds
/// names, or names are on (an old file keeps days that are over and people who
/// have gone), or what it holds differs from what is set. A file without
/// names, with names off, needs nothing.
pub fn catch_up(ui: &AppWindow) {
    let holds = with_app(|app| app.config.calendar_file.as_ref().map(|f| f.holds_names));
    let on = attempt(|s, _| s.calendar_file_names());
    if holds.is_some_and(|holds| holds || on != Ok(false)) {
        keep_up_to_date(ui);
    }
}

/// The message for a file that was not written. A file that holds names is
/// said to, and what that can mean for the change the user has just made.
fn not_updated(error: &str, holds_names: bool, cause: Cause) -> String {
    let text = format!(
        "Die Kalenderdatei wurde nicht aktualisiert: {}",
        sentence(error)
    );
    if !holds_names {
        return text;
    }
    let what = match cause {
        Cause::Appointment => "Namen von früher",
        Cause::Person => {
            "Namen von früher, auch den einer Person, deren Akte Sie gerade gesperrt, gelöscht oder geändert haben"
        }
        Cause::Deletion => "Namen von Personen, deren Termine gerade gelöscht wurden",
    };
    format!("{text} Die alte Datei enthält noch {what}.")
}

/// Nothing there yet, or an older file of openPrax.
fn may_replace(path: &Path) -> bool {
    match std::fs::read(path) {
        Ok(old) => old.starts_with(openprax_domain::ics::HEAD.as_bytes()),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Why a file could not be written, in words; never the name of the temporary
/// file or the text of the system.
fn io_text(e: &std::io::Error) -> &'static str {
    use std::io::ErrorKind::{NotFound, PermissionDenied, StorageFull};
    match e.kind() {
        NotFound => "Der Ordner ist nicht erreichbar. Ist der Datenträger angeschlossen?",
        PermissionDenied => "Es fehlt die Berechtigung, in diesen Ordner zu schreiben.",
        StorageFull => "Auf dem Datenträger ist kein Platz mehr.",
        _ => "Die Datei ließ sich nicht schreiben.",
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
        .map_err(|e| format!("{}: {}", path.display(), io_text(&e)))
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

    /// The user is told in German, without the name of the temporary file or
    /// the words of the system.
    #[test]
    fn a_file_that_cannot_be_written_is_explained_in_german() {
        let dir = tempfile::tempdir().unwrap();
        let e = write(&dir.path().join("fehlt").join("a.ics"), "x").unwrap_err();
        assert!(e.contains("Der Ordner ist nicht erreichbar"), "{e}");
        let (_, why) = e.split_once(": ").unwrap();
        assert!(!why.contains("os error") && !why.contains(".tmp"), "{e}");
        let kinds = [
            (std::io::ErrorKind::PermissionDenied, "Berechtigung"),
            (std::io::ErrorKind::StorageFull, "kein Platz"),
            (std::io::ErrorKind::Other, "ließ sich nicht schreiben"),
        ];
        for (kind, word) in kinds {
            assert!(io_text(&std::io::Error::from(kind)).contains(word));
        }
    }

    /// One full stop at the end, whatever the message had.
    #[test]
    fn a_message_ends_with_one_full_stop() {
        assert_eq!(sentence("Fehler"), "Fehler.");
        assert_eq!(sentence("Fehler."), "Fehler.");
        assert_eq!(sentence("Ist er da?"), "Ist er da?");
        let text = not_updated("a: Ordner weg. Ist er da?", true, Cause::Person);
        assert!(!text.contains(".."), "{text}");
        assert!(text.contains("gesperrt"), "{text}");
        assert!(!not_updated("x", false, Cause::Person).contains("Namen"));
    }

    /// A file that is replaced at its own place holds its names until the new
    /// one is there; the settings must not say less in between.
    #[test]
    fn a_file_replaced_in_place_holds_its_names_until_it_is_written() {
        let old = |path: &str, holds_names| CalendarFile {
            person: "p".into(),
            path: path.into(),
            holds_names,
        };
        let here = Path::new("/stick/praxis.ics");
        assert!(holds_meanwhile(
            false,
            Some(&old("/stick/praxis.ics", true)),
            here
        ));
        assert!(!holds_meanwhile(
            false,
            Some(&old("/stick/praxis.ics", false)),
            here
        ));
        assert!(!holds_meanwhile(
            false,
            Some(&old("/other/praxis.ics", true)),
            here
        ));
        assert!(!holds_meanwhile(false, None, here));
        assert!(holds_meanwhile(true, None, here));
    }

    /// The bar has little room: the fact that matters is in the short line, and
    /// somebody without a calendar is not sent to one.
    #[test]
    fn the_line_in_the_bar_says_what_matters() {
        assert!(short_failure(true, true).contains("noch alte Namen"));
        assert!(short_failure(true, true).ends_with("Siehe Kalender."));
        assert!(!short_failure(false, true).contains("Namen"));
        let billing = short_failure(true, false);
        assert!(billing.contains("Praxisleitung") && !billing.contains("Siehe"));
    }
}
