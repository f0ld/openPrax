//! Behandlungsende, Sperrung and deletion on the card; the Aufbewahrung page
//! with the yearly review, blocked records, the books of past years and the
//! deletion log (P2-18, P2-19, P7-23).

use jiff::civil::Date;
use openprax_app::{
    AppError, BlockedItem, BookPurgeReport, BookYear, DeletedBookYear, DeletionLogEntry,
    InvoiceFilter, RetentionInfo, ReviewItem, Session, Sight, today,
};
use openprax_domain::patient::born;
use openprax_domain::retention::RetentionState;
use openprax_domain::search::parse_german_date;
use openprax_domain::typed::long_day;
use openprax_domain::{PatientId, Permission};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{
    AppWindow, BookYearRow, Phase, Records, ReviewRow, calendar_paper_ui, calendar_ui,
    card_appointments_ui, patients_ui, with_app,
};

#[derive(Default)]
pub struct RecordsState {
    review: Vec<ReviewItem>,
    blocked: Vec<BlockedItem>,
    /// Blocked record waiting for the reason to open it.
    pending_open: Option<PatientId>,
    books: Vec<BookYear>,
    /// The day for which the page was made. What can be deleted is judged by
    /// it, so that nothing goes that was not offered.
    day: Option<Date>,
    /// The year whose books are about to be deleted.
    pending_year: Option<i16>,
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut RecordsState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.records)),
        _ => None,
    })
}

fn german(d: jiff::civil::Date) -> String {
    d.strftime("%d.%m.%Y").to_string()
}

pub fn wire(ui: &AppWindow) {
    let r = ui.global::<Records>();
    let w = ui.as_weak();
    r.on_close_treatment(move || close(&w.unwrap()));
    let w = ui.as_weak();
    r.on_reopen(move || set_end(&w.unwrap(), None));
    let w = ui.as_weak();
    r.on_extend(move || {
        let ui = w.unwrap();
        let r = ui.global::<Records>();
        match parse_german_date(&r.get_extend_date()) {
            Some(d) => extend(&ui, Some(d)),
            None => r.set_error("Bitte das Datum als TT.MM.JJJJ eingeben.".into()),
        }
    });
    let w = ui.as_weak();
    r.on_lift_extension(move || extend(&w.unwrap(), None));
    let w = ui.as_weak();
    r.on_load_review(move || load_review(&w.unwrap()));
    let w = ui.as_weak();
    r.on_review_open(move |i| review_open(&w.unwrap(), i));
    let w = ui.as_weak();
    r.on_blocked_open(move |i| blocked_open(&w.unwrap(), i));
    let w = ui.as_weak();
    r.on_confirm_open(move || confirm_open(&w.unwrap()));
    let w = ui.as_weak();
    r.on_block(move || block(&w.unwrap(), true));
    let w = ui.as_weak();
    r.on_unblock(move || block(&w.unwrap(), false));
    let w = ui.as_weak();
    r.on_delete_record(move || delete(&w.unwrap()));
    let w = ui.as_weak();
    r.on_book_delete(move |i| ask_book_year(&w.unwrap(), i));
    let w = ui.as_weak();
    r.on_book_delete_confirmed(move || delete_book_year(&w.unwrap()));
    let w = ui.as_weak();
    r.on_pdf_prepare(move |zip| pdf_prepare(&w.unwrap(), zip));
    let w = ui.as_weak();
    r.on_pdf_save(move || pdf_save(&w.unwrap()));
    let w = ui.as_weak();
    r.on_pdf_show(move || {
        let ui = w.unwrap();
        let r = ui.global::<Records>();
        if let Err(e) = crate::open_with_system(std::path::Path::new(&r.get_pdf_saved())) {
            r.set_pdf_status(e.into());
        }
    });
}

/// After unlock: permissions and the yearly reminder.
pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    let r = ui.global::<Records>();
    r.set_can_review(s.user().role.allows(Permission::DeleteRecords));
    r.set_review_due(s.retention_review_due(today()).unwrap_or(false));
}

/// Re-checks whether the yearly review reminder is shown.
pub fn refresh_due(ui: &AppWindow) {
    let due = with_session(|s, _| s.retention_review_due(today()).unwrap_or(false));
    if let Some(due) = due {
        ui.global::<Records>().set_review_due(due);
    }
}

/// Status line and info for a record's retention state.
pub fn describe(info: &RetentionInfo, today: jiff::civil::Date) -> (String, String) {
    let why = info
        .extension
        .as_ref()
        .filter(|e| !e.reason.is_empty())
        .map(|e| format!(": {}", e.reason))
        .unwrap_or_default();
    let until = info
        .retain_until
        .map(|d| {
            if info.is_extended() {
                format!("Aufzubewahren bis {} (verlängert{why}).", german(d))
            } else {
                format!("Aufzubewahren bis {}.", german(d))
            }
        })
        .unwrap_or_default();
    let end = info.treatment_end.map(german).unwrap_or_default();
    match info.state(today) {
        RetentionState::Aktiv => (
            "In Behandlung".into(),
            info.extension.as_ref().map_or_else(String::new, |e| {
                format!(
                    "Nach Behandlungsende mindestens bis {} aufzubewahren (verlängert{why}).",
                    german(e.until)
                )
            }),
        ),
        RetentionState::Abgeschlossen => (format!("Abgeschlossen am {end}"), until),
        RetentionState::Gesperrt if info.treatment_end.is_some() => {
            (format!("Gesperrt · abgeschlossen am {end}"), until)
        }
        RetentionState::Gesperrt => ("Gesperrt".into(), String::new()),
        RetentionState::Loeschbar => (
            format!(
                "{}Abgeschlossen am {end} · Frist abgelaufen",
                if info.blocked { "Gesperrt · " } else { "" }
            ),
            format!(
                "Aufbewahrungsfrist endete am {}. Die Akte steht auf der Prüfliste.",
                info.retain_until.map(german).unwrap_or_default()
            ),
        ),
        RetentionState::Geloescht => ("Gelöscht".into(), String::new()),
    }
}

/// Every invoice and Stornorechnung of the patient.
fn invoice_count(patient: PatientId) -> usize {
    let filter = InvoiceFilter {
        patient: Some(patient),
        ..InvoiceFilter::default()
    };
    with_session(|s, _| s.invoices(&filter).map_or(0, |i| i.len())).unwrap_or(0)
}

/// „Noch 2 Termine eingetragen, der nächste am …“; empty if there is none, or
/// if the user has nothing to do with the calendar.
fn coming(patient: PatientId) -> String {
    let coming = with_session(|s, _| s.coming_appointments(patient, calendar_ui::now()));
    let Some(Ok(coming)) = coming else {
        return String::new();
    };
    let Some(next) = coming.first() else {
        return String::new();
    };
    let day = long_day(next.data.day);
    let start = openprax_domain::calendar::clock(next.data.time.start());
    let mine = limited();
    match coming.len() {
        1 => {
            let is = if mine {
                "In Ihrem Kalender ist"
            } else {
                "Es ist"
            };
            format!("{is} noch ein Termin eingetragen, am {day} um {start} Uhr.")
        }
        n => {
            let are = if mine {
                "In Ihrem Kalender sind"
            } else {
                "Es sind"
            };
            format!("{are} noch {n} Termine eingetragen, der nächste am {day} um {start} Uhr.")
        }
    }
}

/// Whether this user sees only their own appointments (E-18).
fn limited() -> bool {
    let sight = with_session(|s, _| s.calendar_sight());
    sight.is_some_and(|s| s.is_ok_and(|s| s != Sight::Everybody))
}

/// Said wherever the end of a treatment or a block is decided: the sentence
/// about what is still booked must not be taken for all there is.
fn coming_limit() -> &'static str {
    if limited() {
        "Termine bei anderen sehen Sie nicht. Sie werden hier auch nicht abgesagt."
    } else {
        ""
    }
}

/// Cancels what is still ahead, if the user wants that. The error is a text.
fn cancel_coming(ui: &AppWindow, patient: PatientId) -> Option<String> {
    if !ui.global::<Records>().get_cancel_coming() {
        return None;
    }
    let done = with_session(|s, _| s.cancel_coming_appointments(patient, calendar_ui::now()))?;
    calendar_paper_ui::keep_up_to_date(ui);
    let e = done.err()?;
    Some(format!("Die Termine wurden nicht abgesagt: {e}"))
}

/// After the end of the treatment or a block has changed.
fn changed(ui: &AppWindow, error: Option<String>) {
    clear(ui);
    refresh(ui);
    refresh_due(ui);
    card_appointments_ui::refresh(ui);
    ui.global::<Records>()
        .set_error(error.unwrap_or_default().into());
}

/// What the Inhaber confirms before a record is deleted for good.
fn delete_text(person: &str, invoices: usize) -> String {
    let billing = match invoices {
        0 => String::new(),
        n => format!(
            " Gelöscht {} mit allen Zahlungen und Mahnungen. Bitte klären Sie vorher, etwa mit der \
             Steuerberatung, dass das Finanzamt die Steuer für diese Jahre nicht mehr ändern kann \
             (Festsetzungsfrist). Solange es das kann, müssen Sie Rechnungen länger aufbewahren \
             (§ 147 Abs. 3 AO).",
            if n == 1 {
                "wird auch 1 Rechnung".to_owned()
            } else {
                format!("werden auch {n} Rechnungen")
            }
        ),
    };
    format!(
        "{person} wird mit allen Einträgen, Diagnosen, Anhängen und Einwilligungen endgültig \
         gelöscht. Übrig bleiben nur Patientennummer, Löschdatum und Ihr Name im Löschprotokoll. \
         In vorhandenen Datensicherungen bleibt die Akte enthalten, bis diese turnusgemäß ersetzt \
         werden (spätestens nach etwa einem Jahr).{billing}"
    )
}

/// Loads the panel for the open card.
pub fn refresh(ui: &AppWindow) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let result = with_session(|s, _| {
        let role = s.user().role;
        s.retention(patient).map(|i| {
            (
                i,
                role.allows(Permission::WriteClinical),
                role.allows(Permission::BlockRecords),
                role.allows(Permission::DeleteRecords),
                role.allows(Permission::ExportRecords) && role.allows(Permission::ReadClinical),
            )
        })
    });
    let r = ui.global::<Records>();
    match result {
        Some(Ok((info, can_close, can_block, can_delete, can_print))) => {
            let day = today();
            let (status, text) = describe(&info, day);
            r.set_status(status.into());
            r.set_info(text.into());
            r.set_closed(info.treatment_end.is_some());
            r.set_can_close(can_close && (!info.blocked || can_block));
            r.set_blocked(info.blocked);
            r.set_can_block(can_block);
            r.set_can_extend(can_delete);
            r.set_extended(info.extension.is_some());
            let deletable = can_delete && info.state(day).may_delete();
            r.set_deletable(deletable);
            r.set_coming(coming(patient).into());
            r.set_coming_limit(coming_limit().into());
            let kept = with_session(|s, _| s.appointments_keep_record(patient, day));
            let kept = kept.filter(|_| deletable).and_then(|k| k.ok().flatten());
            r.set_delete_hindered(kept.unwrap_or_default().into());
            r.set_can_print(can_print);
            let p = ui.global::<crate::Patients>();
            // Asked only when it can be needed.
            r.set_delete_text(if deletable {
                let person = format!("{} ({})", p.get_card_name(), p.get_card_facts());
                delete_text(&person, invoice_count(patient)).into()
            } else {
                "".into()
            });
        }
        Some(Err(e)) => r.set_error(e.to_string().into()),
        None => {}
    }
}

/// Resets the card panel (opening another card, lock).
pub fn clear(ui: &AppWindow) {
    let r = ui.global::<Records>();
    r.set_status("".into());
    r.set_info("".into());
    r.set_closed(false);
    r.set_can_close(false);
    r.set_closing(false);
    r.set_end_date(german(today()).into());
    r.set_error("".into());
    r.set_blocked(false);
    r.set_can_block(false);
    r.set_blocking(false);
    r.set_block_reason("".into());
    r.set_can_extend(false);
    r.set_extended(false);
    r.set_extending(false);
    r.set_lifting(false);
    r.set_extend_date("".into());
    r.set_extend_reason("".into());
    r.set_deletable(false);
    r.set_delete_hindered("".into());
    r.set_coming("".into());
    r.set_coming_limit("".into());
    r.set_cancel_coming(false);
    r.set_delete_confirm(false);
    r.set_delete_text("".into());
    r.set_can_print(false);
    r.set_pdf_open(false);
    r.set_pdf_path("".into());
    r.set_pdf_status("".into());
    r.set_pdf_saved("".into());
}

/// Forgets everything (lock).
pub fn reset(ui: &AppWindow) {
    clear(ui);
    with_app(|app| app.records = RecordsState::default());
    let r = ui.global::<Records>();
    r.set_can_review(false);
    r.set_review_due(false);
    r.set_review_rows(ModelRc::default());
    r.set_review_status("".into());
    r.set_blocked_rows(ModelRc::default());
    r.set_deletion_rows(ModelRc::default());
    r.set_book_rows(ModelRc::default());
    r.set_book_confirm("".into());
    r.set_book_text("".into());
    r.set_book_error("".into());
    r.set_book_done("".into());
    r.set_page_message("".into());
    r.set_open_for("".into());
    r.set_open_reason("".into());
    r.set_open_error("".into());
}

fn close(ui: &AppWindow) {
    let r = ui.global::<Records>();
    match parse_german_date(&r.get_end_date()) {
        Some(d) => set_end(ui, Some(d)),
        None => r.set_error("Bitte das Datum als TT.MM.JJJJ eingeben.".into()),
    }
}

fn set_end(ui: &AppWindow, end: Option<jiff::civil::Date>) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let result = with_session(|s, _| s.set_treatment_end(patient, end));
    let r = ui.global::<Records>();
    match result {
        Some(Ok(_)) => {
            let error = end.and_then(|_| cancel_coming(ui, patient));
            changed(ui, error);
        }
        Some(Err(e)) => r.set_error(e.to_string().into()),
        None => {}
    }
}

fn extend(ui: &AppWindow, until: Option<jiff::civil::Date>) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let r = ui.global::<Records>();
    let reason = r.get_extend_reason();
    let result = with_session(|s, _| s.extend_retention(patient, until, &reason));
    match result {
        Some(Ok(_)) => {
            clear(ui);
            refresh(ui);
            refresh_due(ui);
        }
        Some(Err(e)) => r.set_error(e.to_string().into()),
        None => {}
    }
}

/// Suggests `Dokumente/Karteikarte-Nr-<no>-<date>.pdf` (or
/// `Datenauskunft-…zip`): the patient number, not the name, so the file name
/// itself reveals nothing.
fn pdf_prepare(ui: &AppWindow, zip: bool) {
    let Some(no) = patients_ui::current_patient_no() else {
        return;
    };
    let dir = directories::UserDirs::new()
        .and_then(|u| u.document_dir().map(std::path::Path::to_path_buf))
        .unwrap_or_default();
    let (stem, ext) = if zip {
        ("Datenauskunft", "zip")
    } else {
        ("Karteikarte", "pdf")
    };
    let name = format!(
        "{stem}-Nr-{no}-{}.{ext}",
        jiff::Zoned::now().strftime("%Y-%m-%d")
    );
    let r = ui.global::<Records>();
    r.set_pdf_path(dir.join(name).to_string_lossy().into_owned().into());
    r.set_pdf_status("".into());
    r.set_pdf_saved("".into());
    r.set_pdf_zip(zip);
    r.set_pdf_billing(false);
    r.set_pdf_can_billing(!zip && has_billing());
    r.set_pdf_open(true);
}

/// Whether there is anything of the billing to print, for this user.
fn has_billing() -> bool {
    let Some(patient) = patients_ui::current_patient() else {
        return false;
    };
    with_session(|s, _| {
        s.user().role.allows(Permission::Billing)
            && s.performed_services(patient)
                .is_ok_and(|done| !done.is_empty())
    })
    .unwrap_or(false)
}

fn pdf_save(ui: &AppWindow) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let r = ui.global::<Records>();
    let dest = r.get_pdf_path().trim().to_owned();
    if dest.is_empty() {
        return r.set_pdf_status("Bitte eine Zieldatei angeben.".into());
    }
    let zip = r.get_pdf_zip();
    let with_billing = r.get_pdf_can_billing() && r.get_pdf_billing();
    let result = with_session(|s, _| {
        let path = std::path::Path::new(&dest);
        if zip {
            s.export_patient(patient, path)
        } else {
            s.save_card_pdf(patient, with_billing, path)
        }
    });
    match result {
        Some(Ok(())) => {
            r.set_pdf_open(false);
            r.set_pdf_status(format!("Gespeichert: {dest}").into());
            r.set_pdf_saved(dest.into());
        }
        Some(Err(e)) => r.set_pdf_status(e.to_string().into()),
        None => {}
    }
}

fn block(ui: &AppWindow, blocked: bool) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let r = ui.global::<Records>();
    let reason = r.get_block_reason().trim().to_owned();
    let result = with_session(|s, _| s.set_blocked(patient, blocked, &reason));
    match result {
        Some(Ok(())) => {
            let error = blocked.then(|| cancel_coming(ui, patient)).flatten();
            // Blocked or not: the kept calendar file names or no longer names
            // the person (REQ-CAL-10), whether or not appointments were cancelled.
            let kept = calendar_paper_ui::keep_up_to_date_after_person(ui);
            let error = match (error, kept) {
                (Some(a), Some(b)) => Some(format!("{a} {b}")),
                (a, b) => a.or(b),
            };
            changed(ui, error);
            crate::consents_ui::refresh(ui);
        }
        Some(Err(e)) => r.set_error(e.to_string().into()),
        None => {}
    }
}

fn delete(ui: &AppWindow) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let r = ui.global::<Records>();
    if !crate::jobs::make_way_for_deletion(ui) {
        r.set_delete_confirm(false);
        return r.set_error(
            "Bitte warten Sie mit dem Löschen, bis die Datensicherung fertig ist.".into(),
        );
    }
    let result = with_session(|s, _| s.delete_record(patient, today()));
    match result {
        Some(Ok(report)) => {
            patients_ui::forget_card(ui);
            // The appointments of the record went with it.
            let kept = calendar_paper_ui::keep_up_to_date_after_person(ui);
            clear(ui);
            crate::consents_ui::clear(ui);
            load_review(ui);
            refresh_due(ui);
            r.set_page_message(
                format!(
                    "Akte Nr. {} gelöscht ({} Einträge, {} Anhänge). {}",
                    report.patient_no,
                    report.entries,
                    report.attachments,
                    kept.unwrap_or_default()
                )
                .trim_end()
                .to_owned()
                .into(),
            );
        }
        Some(Err(e)) => {
            r.set_delete_confirm(false);
            r.set_error(e.to_string().into());
        }
        None => {}
    }
}

fn load_review(ui: &AppWindow) {
    load_review_on(ui, today());
}

pub(crate) fn load_review_on(ui: &AppWindow, day: Date) {
    let result = with_session(|s, state| {
        state.review = s.retention_review(day)?;
        state.blocked = s.blocked_records()?;
        state.pending_open = None;
        state.pending_year = None;
        state.day = Some(day);
        state.books = if s.user().role.allows(Permission::Accounting) {
            s.book_years()?
        } else {
            Vec::new()
        };
        Ok::<_, AppError>((
            state.review.iter().map(review_row).collect::<Vec<_>>(),
            state.blocked.iter().map(blocked_row).collect::<Vec<_>>(),
            deletion_rows(&s.deletion_log()?, &s.deleted_book_years()?),
            state
                .books
                .iter()
                .map(|y| book_row(y, day))
                .collect::<Vec<_>>(),
        ))
    });
    let r = ui.global::<Records>();
    r.set_page_message("".into());
    r.set_open_for("".into());
    r.set_open_reason("".into());
    r.set_open_error("".into());
    r.set_book_confirm("".into());
    r.set_book_error("".into());
    r.set_book_done("".into());
    match result {
        Some(Ok((rows, blocked, deleted, books))) => {
            r.set_book_rows(ModelRc::new(VecModel::from(books)));
            r.set_review_status(
                match rows.len() {
                    0 => "Keine Akte mit abgelaufener Frist.".to_owned(),
                    1 => "1 Akte mit abgelaufener Frist.".to_owned(),
                    n => format!("{n} Akten mit abgelaufener Frist."),
                }
                .into(),
            );
            r.set_review_rows(ModelRc::new(VecModel::from(rows)));
            r.set_blocked_rows(ModelRc::new(VecModel::from(blocked)));
            r.set_deletion_rows(ModelRc::new(VecModel::from(deleted)));
            r.set_review_due(false);
        }
        Some(Err(e)) => r.set_review_status(e.to_string().into()),
        None => return,
    }
    ui.set_page("retention".into());
}

fn review_row(i: &ReviewItem) -> ReviewRow {
    ReviewRow {
        name: i.display_name.clone().into(),
        info: format!(
            "Nr. {} · {} · Behandlungsende {} · Frist bis {}",
            i.patient_no,
            born(i.birth_date),
            german(i.treatment_end),
            german(i.retain_until)
        )
        .into(),
        blocked: i.blocked,
    }
}

fn blocked_row(i: &BlockedItem) -> ReviewRow {
    ReviewRow {
        name: i.display_name.clone().into(),
        info: format!(
            "Nr. {} · {} · Grund: {}",
            i.patient_no,
            born(i.birth_date),
            i.reason
        )
        .into(),
        blocked: false,
    }
}

/// Records and books, the last deletion first.
fn deletion_rows(records: &[DeletionLogEntry], books: &[DeletedBookYear]) -> Vec<ReviewRow> {
    let records = records.iter().map(|e| {
        let name = format!("Patient Nr. {}", e.patient_no);
        (
            &e.deleted_at,
            deletion_row(name, &e.deleted_at, &e.deleted_by, e.retain_until),
        )
    });
    let books = books.iter().map(|e| {
        let name = book_name(e.year);
        (
            &e.deleted_at,
            deletion_row(name, &e.deleted_at, &e.deleted_by, e.retain_until),
        )
    });
    let mut all: Vec<_> = records.chain(books).collect();
    all.sort_by(|a, b| b.0.cmp(a.0));
    all.into_iter().map(|(_, row)| row).collect()
}

fn deletion_row(name: String, at: &str, by: &str, until: Date) -> ReviewRow {
    let at = at.parse::<jiff::Timestamp>().map_or_else(
        |_| at.to_owned(),
        |t| {
            t.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%d.%m.%Y, %H:%M Uhr")
                .to_string()
        },
    );
    ReviewRow {
        name: name.into(),
        info: format!(
            "gelöscht am {at} von {by} · Frist lief bis {}",
            german(until)
        )
        .into(),
        blocked: false,
    }
}

// --- Books (P7-23) ---

fn book_name(year: i16) -> String {
    format!("Buchhaltung {year}")
}

fn book_row(y: &BookYear, day: Date) -> BookYearRow {
    let why = if y.kept_by.is_empty() {
        String::new()
    } else {
        let names: Vec<_> = y.kept_by.iter().map(|n| format!("„{n}“")).collect();
        format!(" wegen {}", names.join(", "))
    };
    let until = match y.retain_until {
        // Something is still being written off, or is not written off at all.
        None => format!("Frist noch offen{why}."),
        Some(until) if until < day => format!("Aufbewahrungsfrist endete am {}.", german(until)),
        Some(until) => format!("Aufzubewahren bis {}{why}.", german(until)),
    };
    let locked = if y.locked {
        ""
    } else {
        " Noch nicht festgeschrieben."
    };
    BookYearRow {
        name: book_name(y.year).into(),
        info: format!("{until}{locked}").into(),
        deletable: y.may_delete(day),
    }
}

/// What the Inhaber confirms before the books of a year are deleted for good.
fn book_text(year: i16) -> String {
    format!(
        "Alle Buchungen, Angaben und Abschlüsse für {year} werden mit ihren Belegen endgültig \
         gelöscht. Belege, die auch zu einem anderen Jahr gehören, und Anlagen, die noch in \
         Gebrauch sind, bleiben. Rechnungen und Zahlungen von Patienten bleiben bei der Akte. \
         Bitte klären Sie vorher, etwa mit der Steuerberatung, dass das Finanzamt die Steuer für \
         dieses Jahr nicht mehr ändern kann (Festsetzungsfrist). Solange es das kann, müssen Sie \
         alles länger aufbewahren (§ 147 Abs. 3 AO). Übrig bleiben nur Jahr, Löschdatum und Ihr \
         Name im Löschprotokoll. In vorhandenen Datensicherungen bleibt die Buchhaltung \
         enthalten, bis diese turnusgemäß ersetzt werden (spätestens nach etwa einem Jahr)."
    )
}

fn ask_book_year(ui: &AppWindow, i: i32) {
    let year = with_app(|app| {
        let r = &mut app.records;
        let y = usize::try_from(i).ok().and_then(|i| r.books.get(i));
        r.pending_year = y
            .filter(|y| r.day.is_some_and(|day| y.may_delete(day)))
            .map(|y| y.year);
        r.pending_year
    });
    let r = ui.global::<Records>();
    r.set_book_error("".into());
    if let Some(year) = year {
        r.set_book_text(book_text(year).into());
        r.set_book_confirm(book_name(year).into());
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn book_report(year: i16, r: BookPurgeReport) -> String {
    format!(
        "{} gelöscht ({}, {}, {}).",
        book_name(year),
        count(r.bookings, "Buchung", "Buchungen"),
        count(r.receipts, "Beleg", "Belege"),
        count(r.assets, "Anlage", "Anlagen")
    )
}

fn delete_book_year(ui: &AppWindow) {
    let r = ui.global::<Records>();
    let Some((year, day)) = with_app(|app| app.records.pending_year.zip(app.records.day)) else {
        return;
    };
    if !crate::jobs::make_way_for_deletion(ui) {
        r.set_book_confirm("".into());
        return r.set_book_error(
            "Bitte warten Sie mit dem Löschen, bis die Datensicherung fertig ist.".into(),
        );
    }
    match with_session(|s, _| s.delete_book_year(year, day)) {
        Some(Ok(report)) => {
            load_review_on(ui, day);
            r.set_book_done(book_report(year, report).into());
        }
        Some(Err(e)) => {
            r.set_book_confirm("".into());
            r.set_book_error(e.to_string().into());
        }
        None => {}
    }
}

/// Opens a record from the review list; a blocked one asks for a reason.
fn review_open(ui: &AppWindow, i: i32) {
    let item = with_app(|app| {
        usize::try_from(i)
            .ok()
            .and_then(|i| app.records.review.get(i))
            .map(|r| (r.patient_id, r.blocked, r.display_name.clone()))
    });
    match item {
        Some((id, true, name)) => ask_reason(ui, id, &name),
        Some((id, false, _)) => patients_ui::open_patient(ui, id),
        None => {}
    }
}

fn blocked_open(ui: &AppWindow, i: i32) {
    let item = with_app(|app| {
        usize::try_from(i)
            .ok()
            .and_then(|i| app.records.blocked.get(i))
            .map(|r| (r.patient_id, r.display_name.clone()))
    });
    if let Some((id, name)) = item {
        ask_reason(ui, id, &name);
    }
}

fn ask_reason(ui: &AppWindow, id: PatientId, name: &str) {
    with_app(|app| app.records.pending_open = Some(id));
    let r = ui.global::<Records>();
    r.set_open_for(name.into());
    r.set_open_reason("".into());
    r.set_open_error("".into());
}

fn confirm_open(ui: &AppWindow) {
    let r = ui.global::<Records>();
    let reason = r.get_open_reason().trim().to_owned();
    if reason.is_empty() {
        r.set_open_error("Bitte einen Grund angeben.".into());
        return;
    }
    let Some(id) = with_app(|app| app.records.pending_open) else {
        return;
    };
    if let Some(e) = patients_ui::open_blocked(ui, id, &reason) {
        r.set_open_error(e.into());
    } else {
        with_app(|app| app.records.pending_open = None);
        r.set_open_for("".into());
        r.set_open_reason("".into());
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    /// REQ-GOBD-3: the period does not end while the tax can still change,
    /// which only the practice knows.
    #[test]
    fn req_gobd_3_deleting_invoices_asks_about_taxes() {
        assert!(!delete_text("Müller, Anna", 0).contains("Steuer"));
        let one = delete_text("Müller, Anna", 1);
        assert!(one.contains("wird auch 1 Rechnung mit"), "{one}");
        let some = delete_text("Müller, Anna", 3);
        assert!(some.contains("werden auch 3 Rechnungen mit"), "{some}");
        assert!(some.contains("§ 147 Abs. 3 AO"));
    }

    /// REQ-ACC-20.
    #[test]
    fn books_say_how_long_they_stay() {
        let day = date(2037, 1, 1);
        let mut y = BookYear {
            year: 2025,
            retain_until: Some(date(2036, 12, 31)),
            kept_by: Vec::new(),
            locked: true,
        };
        let row = |y: &BookYear, day| {
            let r = book_row(y, day);
            (r.info.to_string(), r.deletable)
        };
        assert_eq!(
            row(&y, day),
            ("Aufbewahrungsfrist endete am 31.12.2036.".into(), true)
        );
        assert_eq!(
            row(&y, date(2036, 12, 31)),
            ("Aufzubewahren bis 31.12.2036.".into(), false)
        );
        y.locked = false;
        assert_eq!(
            row(&y, day),
            (
                "Aufbewahrungsfrist endete am 31.12.2036. Noch nicht festgeschrieben.".into(),
                false
            )
        );
        y.locked = true;
        y.kept_by = vec!["Liege".into(), "Auto".into()];
        y.retain_until = Some(date(2045, 12, 31));
        assert_eq!(
            row(&y, day).0,
            "Aufzubewahren bis 31.12.2045 wegen „Liege“, „Auto“."
        );
        y.retain_until = None;
        assert_eq!(
            row(&y, day),
            ("Frist noch offen wegen „Liege“, „Auto“.".into(), false)
        );
        assert!(book_text(2025).contains("§ 147 Abs. 3 AO"));
        let report = BookPurgeReport {
            bookings: 1,
            receipts: 2,
            assets: 0,
        };
        assert_eq!(
            book_report(2025, report),
            "Buchhaltung 2025 gelöscht (1 Buchung, 2 Belege, 0 Anlagen)."
        );
    }

    #[test]
    fn status_texts() {
        let mut info = RetentionInfo {
            treatment_end: None,
            retain_until: None,
            extension: None,
            blocked: false,
            blocked_reason: String::new(),
            deleted_at: None,
        };
        assert_eq!(describe(&info, date(2026, 1, 1)).0, "In Behandlung");
        info.treatment_end = Some(date(2020, 5, 31));
        info.retain_until = Some(date(2030, 5, 31));
        assert_eq!(
            describe(&info, date(2026, 1, 1)),
            (
                "Abgeschlossen am 31.05.2020".to_owned(),
                "Aufzubewahren bis 31.05.2030.".to_owned()
            )
        );
        assert!(
            describe(&info, date(2030, 6, 1))
                .0
                .contains("Frist abgelaufen")
        );

        info.extension = Some(openprax_app::RetentionExtension {
            until: date(2035, 1, 1),
            reason: "laufendes Verfahren".into(),
            author: "Erika".into(),
            created_at: String::new(),
        });
        info.retain_until = Some(date(2035, 1, 1));
        assert_eq!(
            describe(&info, date(2030, 6, 1)).1,
            "Aufzubewahren bis 01.01.2035 (verlängert: laufendes Verfahren)."
        );
        // The Empfang does not see the reason.
        info.extension.as_mut().unwrap().reason.clear();
        assert_eq!(
            describe(&info, date(2030, 6, 1)).1,
            "Aufzubewahren bis 01.01.2035 (verlängert)."
        );
        // Later documentation can require more than the extension.
        info.retain_until = Some(date(2036, 1, 1));
        assert_eq!(
            describe(&info, date(2030, 6, 1)).1,
            "Aufzubewahren bis 01.01.2036."
        );
    }
}
