//! Patient list, form and card (P2-05..P2-08, UI of P2-03).
//!
//! These operations take well under the 30–100 ms budgets (see the store
//! benchmarks), so they run on the UI thread.

use std::rc::Rc;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use openprax_app::{
    AppError, AppointmentView, Attachment, FulltextHit, ListOrder, PatientHit, PatientList,
    PatientRecord, PatientStatus, Session, StatusFilter, TimelineEntry, entry_note, entry_time,
    preview, time_of,
};
use openprax_domain::Permission;
use openprax_domain::calendar::{PracticeZone, clock};
use openprax_domain::entry::{EntryDraft, EntryKind, parse_quick_entry};
use openprax_domain::patient::{InsuranceKind, MasterData, Sex, born};
use openprax_domain::search::parse_german_date;
use openprax_domain::typed::{long_day, parse_past};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use openprax_domain::diff;

use crate::{
    AppWindow, AttachmentRow, EntryRow, FulltextRow, HistoryRow, PatientForm, PatientRow, Patients,
    Phase, with_app,
};

/// Entries loaded per page of the timeline.
const PAGE: usize = 50;
/// Rows the patient list shows at first, and more on request.
const LIST_LIMIT: usize = 200;

const SEXES: [Sex; 5] = [
    Sex::Unbekannt,
    Sex::Weiblich,
    Sex::Maennlich,
    Sex::Divers,
    Sex::OhneAngabe,
];

/// UI-thread state of the patient screens.
#[derive(Default)]
pub struct PatientScreens {
    hits: Vec<PatientHit>,
    card: Option<PatientRecord>,
    entries: Vec<TimelineEntry>,
    rows_model: Rc<VecModel<PatientRow>>,
    entries_model: Rc<VecModel<EntryRow>>,
    attachments: Vec<Attachment>,
    preview_id: Option<String>,
    /// The open PDF attachment (decrypted, in memory only) and a counter
    /// that discards page renders finished after the user moved on.
    preview_pdf: Option<std::sync::Arc<Vec<u8>>>,
    preview_gen: u64,
    scan_snapshot: crate::scan_inbox::Snapshot,
    scan_ready: Vec<std::path::PathBuf>,
    scan_timer: slint::Timer,
    ft_hits: Vec<FulltextHit>,
    ft_timer: slint::Timer,
    /// What is written now is about this time, not about today: that of the
    /// appointment from which the card was opened, or a day the user entered.
    about: Option<Timestamp>,
    /// The day in the field, if the user entered one.
    about_day: Option<Date>,
    /// The text of the field that `about` stands for. Another one has not been
    /// understood, and nothing is saved with it.
    about_text: String,
    /// The appointment from which the card was opened, if it is not ahead.
    opened_from: Option<AppointmentView>,
    /// The page to go back to; empty: the list.
    back_to: String,
    /// The last saved draft for the open card.
    last_draft: EntryDraft,
    draft_timer: slint::Timer,
}

impl PatientScreens {
    /// Entries are about today again.
    fn forget_day(&mut self) {
        self.about = None;
        self.about_day = None;
        self.about_text.clear();
        self.opened_from = None;
    }
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut PatientScreens) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.patients)),
        _ => None,
    })
}

fn local(ts: &str, fmt: &str) -> String {
    ts.parse::<Timestamp>()
        .map(|t| t.to_zoned(TimeZone::system()).strftime(fmt).to_string())
        .unwrap_or_default()
}

/// The day of a stored time, as it was here.
pub fn local_day(ts: &str) -> String {
    local(ts, "%d.%m.%Y")
}

fn german_date(d: jiff::civil::Date) -> String {
    d.strftime("%d.%m.%Y").to_string()
}

/// The day here, which „inaktiv“ is measured from.
pub fn today() -> Date {
    crate::calendar_ui::now()
        .to_zoned(TimeZone::system())
        .date()
}

/// „geb. 12.03.1980 · inaktiv“: the word follows the birth date.
pub fn with_status(born: String, status: Option<PatientStatus>) -> String {
    match status.and_then(PatientStatus::note) {
        Some(word) => format!("{born} · {word}"),
        None => born,
    }
}

pub fn born_and_status(h: &PatientHit, today: Date) -> String {
    with_status(born(h.birth_date), Some(h.status(today)))
}

fn row(h: &PatientHit, today: Date) -> PatientRow {
    PatientRow {
        id: h.id.to_string().into(),
        no: h.patient_no.to_string().into(),
        name: h.display_name.clone().into(),
        birth: born(h.birth_date).into(),
        status: h.status(today).note().unwrap_or_default().into(),
        city: h.city.clone().into(),
    }
}

fn entry_row(e: &TimelineEntry) -> EntryRow {
    EntryRow {
        id: e.id.to_string().into(),
        kind: e.kind.label().into(),
        date: entry_time(e).into(),
        author: e.author_name.clone().into(),
        body: e.body.clone().into(),
        note: entry_note(e).into(),
    }
}

/// The day that new entries are about.
fn wire_day(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    let w = ui.as_weak();
    p.on_entry_today(move || entry_today(&w.unwrap()));
    let w = ui.as_weak();
    p.on_entry_day_edited(move |text| day_edited(&w.unwrap(), &text));
    let w = ui.as_weak();
    p.on_entry_day_done(move || {
        check_day(&w.unwrap());
    });
    let w = ui.as_weak();
    p.on_entry_yesterday(move || {
        let ui = w.unwrap();
        // The date instead of the word: a draft may be opened days later.
        let Ok(zone) = practice_zone() else { return };
        let today = zone.today(crate::calendar_ui::now());
        let day = today.saturating_sub(1.days()).strftime("%d.%m.%Y");
        let day = day.to_string();
        ui.global::<Patients>().set_entry_day(day.as_str().into());
        day_edited(&ui, &day);
    });
}

/// Installs the models and callbacks.
/// The list with the kinds says what the text begins with, and choosing one
/// writes it there. So there is one place that counts: the text.
fn wire_kind(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    let labels: Vec<SharedString> = EntryKind::ALL.iter().map(|k| k.label().into()).collect();
    p.set_kind_labels(ModelRc::new(VecModel::from(labels)));
    let w = ui.as_weak();
    p.on_quick_changed(move || {
        let ui = w.unwrap();
        let p = ui.global::<Patients>();
        let (kind, _) = parse_quick_entry(&p.get_quick_text());
        let i = EntryKind::ALL.iter().position(|k| *k == kind);
        p.set_entry_kind(i.and_then(|i| i32::try_from(i).ok()).unwrap_or(0));
    });
    let w = ui.as_weak();
    p.on_entry_kind_chosen(move || {
        let ui = w.unwrap();
        let p = ui.global::<Patients>();
        let kind = usize::try_from(p.get_entry_kind())
            .ok()
            .and_then(|i| EntryKind::ALL.get(i));
        if let Some(kind) = kind {
            p.set_quick_text(with_kind(&p.get_quick_text(), *kind).into());
        }
        p.set_entry_focus_request(p.get_entry_focus_request().wrapping_add(1));
    });
}

/// The same entry as another kind.
fn with_kind(text: &str, kind: EntryKind) -> String {
    let (_, body) = parse_quick_entry(text);
    if kind == EntryKind::default() && parse_quick_entry(&body).0 == kind {
        body // needs no name
    } else {
        format!("{}: {body}", kind.label())
    }
}

/// The list: search, status, order and more rows.
fn wire_list(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    let w = ui.as_weak();
    p.on_search(move |q| search(&w.unwrap(), &q));
    let w = ui.as_weak();
    p.on_filter_changed(move || {
        let ui = w.unwrap();
        search(&ui, &ui.global::<Patients>().get_query());
    });
    let w = ui.as_weak();
    p.on_show_more(move || {
        let ui = w.unwrap();
        reload(&ui, LIST_LIMIT);
        // The button goes with the last rows; the focus must not.
        let p = ui.global::<Patients>();
        if !p.get_more() {
            p.set_search_focus_request(p.get_search_focus_request().wrapping_add(1));
        }
    });
    let w = ui.as_weak();
    p.on_refresh_status(move || show_status(&w.unwrap()));
}

pub fn wire(ui: &AppWindow) {
    let (rows, entries) = with_app(|app| {
        (
            app.patients.rows_model.clone(),
            app.patients.entries_model.clone(),
        )
    });
    let p = ui.global::<Patients>();
    p.set_rows(ModelRc::from(rows));
    p.set_entries(ModelRc::from(entries));

    wire_list(ui);
    let w = ui.as_weak();
    p.on_open(move |i| open_index(&w.unwrap(), i));
    let w = ui.as_weak();
    p.on_save_form(move |force| save_form(&w.unwrap(), force));
    let w = ui.as_weak();
    p.on_cancel_form(move || {
        let ui = w.unwrap();
        if crate::calendar_ui::patient_given_up(&ui) {
            return;
        }
        let editing = ui.global::<Patients>().get_editing();
        ui.set_page(if editing { "card" } else { "patients" }.into());
    });
    let w = ui.as_weak();
    p.on_edit(move || edit(&w.unwrap()));
    let w = ui.as_weak();
    p.on_save_quick_entry(move || save_quick_entry(&w.unwrap()));
    wire_day(ui);
    wire_kind(ui);
    let w = ui.as_weak();
    p.on_load_older(move || load_older(&w.unwrap()));
    let w = ui.as_weak();
    p.on_back(move || go_back(&w.unwrap()));
    let w = ui.as_weak();
    ui.on_show_patients(move || show_list(&w.unwrap()));
    let w = ui.as_weak();
    ui.on_new_patient(move || new_patient(&w.unwrap()));
    let w = ui.as_weak();
    p.on_select_entry(move |i| select_entry(&w.unwrap(), i));
    let w = ui.as_weak();
    p.on_save_correction(move || save_correction(&w.unwrap()));
    let w = ui.as_weak();
    p.on_cancel_edit(move || cancel_edit(&w.unwrap()));
    let w = ui.as_weak();
    p.on_open_history(move || open_history(&w.unwrap()));
    let w = ui.as_weak();
    p.on_attach_from_path(move || {
        let ui = w.unwrap();
        let path = ui.global::<Patients>().get_attach_path().trim().to_owned();
        if !path.is_empty() {
            attach_file(&ui, std::path::Path::new(&path));
        }
    });
    let w = ui.as_weak();
    p.on_open_attachment(move |i| open_attachment(&w.unwrap(), i));
    let w = ui.as_weak();
    p.on_export_attachment(move |c| export_attachment(&w.unwrap(), c));
    let w = ui.as_weak();
    p.on_print_attachment(move || print_attachment(&w.unwrap()));
    let w = ui.as_weak();
    p.on_close_preview(move || close_preview(&w.unwrap()));
    let w = ui.as_weak();
    p.on_preview_goto(move |page| {
        if let Ok(page) = usize::try_from(page - 1) {
            render_pdf_page(&w.unwrap(), page);
        }
    });
    let w = ui.as_weak();
    p.on_assign_scan(move |i| assign_scan(&w.unwrap(), i));
    let w = ui.as_weak();
    p.on_save_scan_dir(move || save_scan_dir(&w.unwrap()));
    let scan_dir = with_app(|app| app.config.scan_dir.clone());
    p.set_scan_dir(
        scan_dir
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
    );
    let w = ui.as_weak();
    p.on_ft_search(move |q| ft_schedule(&w.unwrap(), &q));
    let w = ui.as_weak();
    p.on_ft_open(move |i| ft_open(&w.unwrap(), i));
    start_draft_timer(ui);
    start_scan_timer(ui);
}

/// Sets role-dependent flags after unlocking.
pub fn on_unlocked(ui: &AppWindow, session: &Session) {
    let role = session.user().role;
    ui.set_can_create(role.allows(Permission::WriteMasterData));
    ui.set_can_edit(role.allows(Permission::WriteMasterData));
    ui.set_can_write_clinical(role.allows(Permission::WriteClinical));
    ui.global::<Patients>()
        .set_clinical_allowed(role.allows(Permission::ReadClinical));
}

/// Removes every patient detail from the UI (on lock).
pub fn clear(ui: &AppWindow) {
    with_app(|app| {
        app.patients.hits.clear();
        app.patients.card = None;
        app.patients.entries.clear();
        app.patients.last_draft = EntryDraft::default();
        app.patients.forget_day();
        app.patients.back_to.clear();
        app.patients.attachments.clear();
        app.patients.preview_id = None;
        app.patients.preview_pdf = None;
        app.patients.preview_gen += 1;
        app.patients.scan_ready.clear();
        app.patients.scan_snapshot.clear();
        app.patients.ft_hits.clear();
        app.patients.ft_timer.stop();
        app.patients.rows_model.set_vec(Vec::new());
        app.patients.entries_model.set_vec(Vec::new());
    });
    let p = ui.global::<Patients>();
    p.set_query("".into());
    p.set_status("".into());
    p.set_status_filter(0);
    p.set_order(0);
    p.set_more(false);
    p.set_selected(0);
    p.set_card_status("".into());
    p.set_coming_note("".into());
    p.set_card_name("".into());
    p.set_card_facts("".into());
    p.set_card_warnings("".into());
    p.set_card_master(ModelRc::default());
    p.set_quick_text("".into());
    show_day(ui, "", "");
    p.set_form(PatientForm::default());
    p.set_duplicates(ModelRc::default());
    p.set_form_error("".into());
    p.set_card_error("".into());
    p.set_history(ModelRc::default());
    p.set_edit_text("".into());
    p.set_edit_reason("".into());
    p.set_selected_entry(-1);
    p.set_show_history(false);
    p.set_attachments(ModelRc::default());
    p.set_scan_files(ModelRc::default());
    p.set_scan_status("".into());
    p.set_ft_query("".into());
    p.set_ft_rows(ModelRc::default());
    p.set_ft_status("".into());
    p.set_highlight_entry(-1);
    p.set_attach_path("".into());
    p.set_attach_status("".into());
    p.set_preview_open(false);
    p.set_preview_image(slint::Image::default());
    p.set_export_path("".into());
    p.set_export_confirm(false);
    p.set_export_status("".into());
}

/// Esc on the card: to where it was opened from.
fn go_back(ui: &AppWindow) {
    let page = with_app(|app| std::mem::take(&mut app.patients.back_to));
    if page.is_empty() {
        return show_list(ui);
    }
    crate::product_use_ui::put_away(ui);
    flush_draft(ui);
    match page.as_str() {
        "calendar" => ui.global::<crate::Calendar>().invoke_load(),
        "follow-up" => ui.global::<crate::FollowUp>().invoke_load(),
        page => ui.set_page(page.into()),
    }
}

fn show_list(ui: &AppWindow) {
    crate::product_use_ui::put_away(ui);
    flush_draft(ui);
    ui.set_page("patients".into());
    reload(ui, 0);
}

/// A new search: from the top, with the first rows.
fn search(ui: &AppWindow, q: &str) {
    let p = ui.global::<Patients>();
    p.set_selected(0);
    fill_list(ui, q, LIST_LIMIT);
}

/// The same list again, with `more` further rows. The selected patient stays
/// selected.
fn reload(ui: &AppWindow, more: usize) {
    let p = ui.global::<Patients>();
    let selected = usize::try_from(p.get_selected()).unwrap_or(0);
    let (shown, id) = with_app(|app| {
        let hits = &app.patients.hits;
        (hits.len(), hits.get(selected).map(|h| h.id))
    });
    let q = p.get_query();
    fill_list(ui, &q, shown.max(LIST_LIMIT) + more);
    let found = with_app(|app| {
        let mut hits = app.patients.hits.iter();
        id.and_then(|id| hits.position(|h| h.id == id))
    });
    p.set_selected(found.and_then(|i| i32::try_from(i).ok()).unwrap_or(0));
}

fn chosen_list(p: &Patients) -> PatientList {
    PatientList {
        status: match p.get_status_filter() {
            1 => StatusFilter::Active,
            2 => StatusFilter::Inactive,
            3 => StatusFilter::Deceased,
            _ => StatusFilter::All,
        },
        order: if p.get_order() == 1 {
            ListOrder::Name
        } else {
            ListOrder::LastContact
        },
        today: today(),
    }
}

fn fill_list(ui: &AppWindow, q: &str, limit: usize) {
    let p = ui.global::<Patients>();
    let list = chosen_list(&p);
    let result = with_session(|s, screens| {
        let r = s.list_patients(q, &list, limit)?;
        let rows: Vec<_> = r.hits.iter().map(|h| row(h, list.today)).collect();
        show_rows(&screens.rows_model, rows);
        let shown = r.hits.len();
        screens.hits = r.hits;
        Ok::<_, AppError>((shown, r.total))
    });
    match result {
        Some(Ok((shown, total))) => {
            p.set_more(shown < total);
            p.set_status(list_status(q, list, shown, total).into());
        }
        Some(Err(e)) => p.set_status(e.to_string().into()),
        None => {}
    }
}

/// Rows that only follow those shown are added, so that the list stays where
/// it is scrolled to.
fn show_rows(model: &VecModel<PatientRow>, rows: Vec<PatientRow>) {
    let kept = model.row_count();
    let only_more =
        kept > 0 && kept <= rows.len() && model.iter().zip(&rows).all(|(old, new)| old == *new);
    if only_more {
        model.extend(rows.into_iter().skip(kept));
    } else {
        model.set_vec(rows);
    }
}

/// What the list shows, in words.
fn list_status(q: &str, list: PatientList, shown: usize, total: usize) -> String {
    let kind = match list.status {
        StatusFilter::All => "",
        StatusFilter::Active => " · nur aktive",
        StatusFilter::Inactive => " · nur inaktive",
        StatusFilter::Deceased => " · nur verstorbene",
    };
    let part = if shown < total {
        format!(" · {shown} angezeigt")
    } else {
        String::new()
    };
    let patients = if total == 1 { "Patient" } else { "Patienten" };
    if q.trim().is_empty() {
        let order = match list.order {
            ListOrder::LastContact => "Zuletzt behandelt",
            ListOrder::Name => "Alphabetisch",
        };
        let all = if list.status == StatusFilter::All {
            " insgesamt"
        } else {
            ""
        };
        format!("{order}{kind} · {total} {patients}{all}{part}")
    } else {
        format!("{total} Treffer{kind}, nach Namen sortiert{part}")
    }
}

fn open_index(ui: &AppWindow, i: i32) {
    let id = with_app(|app| {
        usize::try_from(i)
            .ok()
            .and_then(|i| app.patients.hits.get(i))
            .map(|h| h.id)
    });
    if let Some(id) = id {
        open(ui, id);
    }
}

fn open(ui: &AppWindow, id: openprax_domain::PatientId) {
    let _ = open_with(ui, None, |s| s.open_patient(id, None));
}

/// Opens a blocked card (Inhaber), logging `reason`. Returns the error text.
pub fn open_blocked(
    ui: &AppWindow,
    id: openprax_domain::PatientId,
    reason: &str,
) -> Option<String> {
    open_with(ui, None, |s| s.open_patient(id, Some(reason)))
}

/// The same from „Gesperrte Akte“ in the calendar, which does not know whose
/// record it is.
pub fn open_blocked_appointment(ui: &AppWindow, id: &str, reason: &str) -> Option<String> {
    open_with(ui, None, |s| s.open_blocked_appointment(id, reason))
}

/// Forgets the open card without saving its draft (record deleted).
pub fn forget_card(ui: &AppWindow) {
    with_app(|app| {
        app.patients.card = None;
        app.patients.entries.clear();
        app.patients.entries_model.set_vec(Vec::new());
        app.patients.attachments.clear();
        app.patients.last_draft = EntryDraft::default();
        app.patients.forget_day();
        app.patients.back_to.clear();
        app.patients.preview_id = None;
        app.patients.preview_pdf = None;
        app.patients.preview_gen += 1;
    });
    crate::card_appointments_ui::clear(ui);
    let p = ui.global::<Patients>();
    p.set_quick_text("".into());
    show_day(ui, "", "");
    p.set_card_name("".into());
    p.set_card_status("".into());
    p.set_card_facts("".into());
    p.set_card_warnings("".into());
    p.set_card_master(ModelRc::default());
    p.set_attachments(ModelRc::default());
}

/// Opens a card; with `from`, the timeline starts at that entry (search hit)
/// and it is highlighted.
fn open_with(
    ui: &AppWindow,
    from: Option<openprax_domain::EntryId>,
    open: impl FnOnce(&mut Session) -> Result<PatientRecord, AppError>,
) -> Option<String> {
    crate::product_use_ui::put_away(ui);
    flush_draft(ui);
    crate::dx_ui::close(ui);
    let result = with_session(|s, screens| {
        let record = open(s)?;
        let id = record.id;
        let clinical = s.user().role.allows(Permission::ReadClinical);
        let (entries, total) = if clinical {
            let entries = match from {
                Some(e) => s.timeline_since(id, e)?,
                None => s.timeline(id, PAGE, None)?,
            };
            (entries, s.entry_count(id)?)
        } else {
            (Vec::new(), 0)
        };
        let attachments = if clinical {
            s.attachments(id)?
        } else {
            Vec::new()
        };
        let draft = if s.user().role.allows(Permission::WriteClinical) {
            s.draft(id)?.unwrap_or_default()
        } else {
            EntryDraft::default()
        };
        // Everything is read: only now does the card change. If something
        // failed before, the old one stays as a whole.
        screens.attachments = attachments;
        screens.preview_id = None;
        screens.preview_pdf = None;
        screens.preview_gen += 1;
        screens
            .entries_model
            .set_vec(entries.iter().map(entry_row).collect::<Vec<_>>());
        let more = total > entries.len();
        screens.entries = entries;
        screens.card = Some(record.clone());
        screens.forget_day();
        screens.back_to.clear();
        screens.last_draft.clone_from(&draft);
        Ok::<_, AppError>((record, more, draft))
    });
    let p = ui.global::<Patients>();
    match result {
        Some(Ok((record, more, draft))) => {
            show_card_header(ui, &record);
            p.set_more_entries(more);
            p.set_quick_text(draft.text.into());
            show_day(ui, "", "");
            if let Some(at) = draft.at {
                about_again(ui, at);
            }
            p.set_back_to("Liste".into());
            cancel_edit(ui);
            close_preview(ui);
            show_attachments(ui);
            p.set_attach_status("".into());
            crate::consents_ui::clear(ui);
            crate::consents_ui::refresh(ui);
            crate::records_ui::clear(ui);
            crate::records_ui::refresh(ui);
            crate::card_appointments_ui::card_opened(ui);
            crate::services_ui::card_opened(ui);
            crate::sheets_ui::card_opened(ui);
            crate::product_use_ui::card_opened(ui);
            p.set_card_error("".into());
            ui.set_page("card".into());
            if from.is_some() {
                // Search hit: it is the first loaded entry; show it on top.
                p.set_highlight_entry(0);
                p.set_scroll_top_request(p.get_scroll_top_request() + 1);
            } else {
                p.set_highlight_entry(-1);
                p.set_scroll_request(p.get_scroll_request() + 1);
            }
            None
        }
        Some(Err(e)) => {
            p.set_status(e.to_string().into());
            Some(e.to_string())
        }
        None => None,
    }
}

fn show_card_header(ui: &AppWindow, r: &PatientRecord) {
    let d = &r.data;
    let today = jiff::Zoned::now().date();
    let mut facts: Vec<String> = Vec::new();
    facts.extend(d.age_on(today).map(|age| format!("{age} Jahre")));
    facts.push(born(d.birth_date));
    facts.push(format!("Nr. {}", r.patient_no));
    facts.push(d.insurance_kind.label().to_owned());
    if !d.insurer.is_empty() {
        facts.push(d.insurer.clone());
    }
    let mut master: Vec<SharedString> = Vec::new();
    if !d.street.is_empty() {
        master.push(d.street.clone().into());
    }
    if !d.postcode.is_empty() || !d.city.is_empty() {
        master.push(
            format!("{} {}", d.postcode, d.city)
                .trim()
                .to_owned()
                .into(),
        );
    }
    for (label, value) in [
        ("Tel.", &d.phone),
        ("E-Mail", &d.email),
        ("Notiz", &d.notes),
    ] {
        if !value.is_empty() {
            master.push(format!("{label}: {value}").into());
        }
    }
    if master.is_empty() {
        master.push("Keine weiteren Angaben".into());
    }
    master.push(
        format!(
            "Stand: Version {}, {}",
            r.version,
            local(&r.valid_from, "%d.%m.%Y")
        )
        .into(),
    );
    let p = ui.global::<Patients>();
    p.set_card_name(d.display_name().into());
    p.set_card_facts(facts.join(" · ").into());
    p.set_card_warnings(d.warnings.clone().into());
    p.set_card_master(ModelRc::new(VecModel::from(master)));
    show_status(ui);
}

/// „Inaktiv, zuletzt da am 03.11.2024“ below the name; nothing for somebody
/// active.
fn show_status(ui: &AppWindow) {
    let today = today();
    let found = with_session(|s, screens| {
        let card = screens.card.as_ref()?;
        s.patient_status(card.id, today).ok()
    })
    .flatten();
    let text = match found {
        Some((status, last)) if status != PatientStatus::Aktiv => {
            format!("{}, zuletzt da am {}", status.label(), german_date(last))
        }
        _ => String::new(),
    };
    ui.global::<Patients>().set_card_status(text.into());
}

fn save_quick_entry(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    let text = p.get_quick_text();
    if text.trim().is_empty() || !check_day(ui) {
        return;
    }
    let result = with_session(|s, screens| {
        let id = screens
            .card
            .as_ref()
            .map(|c| c.id)
            .ok_or(AppError::NotFound)?;
        let e = match screens.about {
            Some(at) => s.add_quick_entry_about(id, &text, at, crate::calendar_ui::now())?,
            None => s.add_quick_entry(id, &text)?,
        };
        s.save_draft(id, &EntryDraft::default())?;
        screens.last_draft = EntryDraft::default();
        Ok::<_, AppError>(e)
    });
    match result {
        Some(Ok(e)) => {
            p.set_quick_text("".into());
            p.set_card_error("".into());
            place_entry(ui, e);
        }
        Some(Err(e)) => p.set_card_error(e.to_string().into()),
        None => {}
    }
}

/// Shows a new entry where its date belongs: one about an earlier day is not
/// always the last one.
fn place_entry(ui: &AppWindow, entry: TimelineEntry) {
    let p = ui.global::<Patients>();
    let more = p.get_more_entries();
    let placed = with_session(|s, screens| {
        let older = |e: &TimelineEntry| e.created_at <= entry.created_at;
        let i = screens.entries.partition_point(older);
        let last = i == screens.entries.len();
        if i == 0 && more {
            // Its neighbours are not loaded yet.
            let patient = screens.card.as_ref().map(|c| c.id);
            screens.entries = s.timeline_since(patient.ok_or(AppError::NotFound)?, entry.id)?;
            let rows: Vec<_> = screens.entries.iter().map(entry_row).collect();
            screens.entries_model.set_vec(rows);
        } else {
            screens.entries_model.insert(i, entry_row(&entry));
            screens.entries.insert(i, entry);
        }
        Ok::<_, AppError>((i, last))
    });
    match placed {
        Some(Ok((i, last))) => {
            let row = i32::try_from(i).unwrap_or(-1);
            // A new entry makes somebody active again.
            show_status(ui);
            p.set_highlight_entry(if last { -1 } else { row });
            p.set_scroll_request(p.get_scroll_request() + 1);
        }
        Some(Err(e)) => p.set_card_error(e.to_string().into()),
        None => {}
    }
}

fn load_older(ui: &AppWindow) {
    let result = with_session(|s, screens| {
        let (Some(card), Some(first)) = (screens.card.as_ref(), screens.entries.first()) else {
            return Ok((false, 0));
        };
        let older = s.timeline(card.id, PAGE, Some(first))?;
        let more = older.len() == PAGE;
        let added = older.len();
        let mut all = older;
        all.append(&mut screens.entries);
        screens
            .entries_model
            .set_vec(all.iter().map(entry_row).collect::<Vec<_>>());
        screens.entries = all;
        Ok::<_, AppError>((more, added))
    });
    let p = ui.global::<Patients>();
    match result {
        Some(Ok((more, added))) => {
            p.set_more_entries(more);
            // Keep a search-hit highlight on the same entry.
            let h = p.get_highlight_entry();
            if h >= 0 {
                p.set_highlight_entry(h + i32::try_from(added).unwrap_or(0));
            }
        }
        Some(Err(e)) => p.set_card_error(e.to_string().into()),
        None => {}
    }
}

fn new_patient(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    p.set_editing(false);
    p.set_form(PatientForm {
        insurance: 3, // Selbstzahler
        ..PatientForm::default()
    });
    p.set_form_error("".into());
    p.set_duplicates(ModelRc::default());
    ui.set_page("patient-form".into());
}

fn edit(ui: &AppWindow) {
    let Some(r) = with_app(|app| app.patients.card.clone()) else {
        return;
    };
    let d = &r.data;
    let p = ui.global::<Patients>();
    p.set_editing(true);
    p.set_form(PatientForm {
        surname: d.surname.clone().into(),
        given: d.given_names.clone().into(),
        birth: d.birth_date.map(german_date).unwrap_or_default().into(),
        sex: SEXES
            .iter()
            .position(|s| *s == d.sex)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(0),
        street: d.street.clone().into(),
        postcode: d.postcode.clone().into(),
        city: d.city.clone().into(),
        phone: d.phone.clone().into(),
        email: d.email.clone().into(),
        insurance: InsuranceKind::ALL
            .iter()
            .position(|k| *k == d.insurance_kind)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(3),
        insurer: d.insurer.clone().into(),
        warnings: d.warnings.clone().into(),
        notes: d.notes.clone().into(),
        reason: SharedString::default(),
        deceased: with_session(|s, _| s.is_deceased(r.id).unwrap_or(false)).unwrap_or(false),
    });
    p.set_coming_note(coming_note(r.id).into());
    p.set_form_error("".into());
    p.set_duplicates(ModelRc::default());
    ui.set_page("patient-form".into());
}

/// How many appointments are still ahead, for whoever marks somebody as
/// deceased. openPrax cancels none by itself.
fn coming_note(id: openprax_domain::PatientId) -> String {
    let now = crate::calendar_ui::now();
    let coming = with_session(|s, _| s.coming_appointments(id, now).map(|a| a.len()).ok());
    let text = match coming.flatten() {
        None | Some(0) => return String::new(),
        Some(1) => "ist noch 1 Termin".to_owned(),
        Some(n) => format!("sind noch {n} Termine"),
    };
    format!(
        "Für diese Person {text} eingetragen. openPrax sagt nichts von selbst ab; \
         bitte bei Bedarf im Kalender absagen."
    )
}

enum Outcome {
    Saved(openprax_domain::PatientId),
    Duplicates(Vec<String>),
}

/// Converts the form into master data. The birth date may only stay empty if
/// it was missing before (`birth_unknown`), so that a new phone number can be
/// saved without it.
fn form_data(f: &PatientForm, birth_unknown: bool) -> Result<MasterData, String> {
    let birth = if birth_unknown && f.birth.trim().is_empty() {
        None
    } else {
        Some(parse_german_date(&f.birth).ok_or("Bitte das Geburtsdatum als TT.MM.JJJJ eingeben.")?)
    };
    let mut d = MasterData::new(&f.surname, &f.given, birth);
    d.sex = usize::try_from(f.sex)
        .ok()
        .and_then(|i| SEXES.get(i))
        .copied()
        .unwrap_or_default();
    d.street = f.street.to_string();
    d.postcode = f.postcode.to_string();
    d.city = f.city.to_string();
    d.phone = f.phone.to_string();
    d.email = f.email.to_string();
    d.insurance_kind = usize::try_from(f.insurance)
        .ok()
        .and_then(|i| InsuranceKind::ALL.get(i))
        .copied()
        .unwrap_or_default();
    d.insurer = f.insurer.to_string();
    d.warnings = f.warnings.to_string();
    d.notes = f.notes.to_string();
    Ok(d)
}

fn save_form(ui: &AppWindow, force: bool) {
    let p = ui.global::<Patients>();
    let form = p.get_form();
    let editing = p.get_editing();
    let birth_unknown = editing
        && with_app(|app| {
            let card = app.patients.card.as_ref();
            card.is_some_and(|c| c.data.birth_date.is_none())
        });
    let data = match form_data(&form, birth_unknown) {
        Ok(d) => d,
        Err(e) => return p.set_form_error(e.into()),
    };
    let result = with_session(|s, screens| {
        if editing {
            let id = screens
                .card
                .as_ref()
                .map(|c| c.id)
                .ok_or(AppError::NotFound)?;
            s.update_patient(id, &data, &form.reason)?;
            if s.is_deceased(id)? != form.deceased {
                s.set_deceased(id, form.deceased)?;
            }
            return Ok(Outcome::Saved(id));
        }
        if !force {
            let dups = s.find_duplicates(&data)?;
            if !dups.is_empty() {
                return Ok(Outcome::Duplicates(
                    dups.iter()
                        .map(|h| {
                            format!(
                                "{} ({}, Nr. {})",
                                h.display_name,
                                born(h.birth_date),
                                h.patient_no
                            )
                        })
                        .collect(),
                ));
            }
        }
        Ok::<_, AppError>(Outcome::Saved(s.create_patient(&data)?.id))
    });
    match result {
        Some(Ok(Outcome::Saved(id))) => {
            if editing {
                // A corrected name (Art. 16 DSGVO) must not stay in the kept
                // calendar file.
                let _ = crate::calendar_paper_ui::keep_up_to_date_after_person(ui);
            }
            p.set_duplicates(ModelRc::default());
            p.set_form_error("".into());
            if !crate::calendar_ui::patient_ready(ui, id, &data) {
                open(ui, id);
            }
        }
        Some(Ok(Outcome::Duplicates(d))) => {
            p.set_form_error("".into());
            p.set_duplicates(ModelRc::new(VecModel::from(
                d.into_iter().map(SharedString::from).collect::<Vec<_>>(),
            )));
        }
        Some(Err(e)) => p.set_form_error(e.to_string().into()),
        None => {}
    }
}

// --- Attachments (P2-14) ---

/// Longest side of an image preview, in pixels.
pub(crate) const PREVIEW_MAX: u32 = 1600;

pub(crate) fn size_label(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)] // display only
    let b = bytes as f64;
    if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB", b / 1024.0 / 1024.0).replace('.', ",")
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

pub(crate) fn kind_label(mime: &str) -> &'static str {
    match mime {
        "application/pdf" => "PDF",
        m if m.starts_with("image/") => "Bild",
        "text/plain" => "Text",
        _ => "Datei",
    }
}

fn attachment_row(a: &Attachment) -> AttachmentRow {
    AttachmentRow {
        id: a.id.clone().into(),
        name: a.filename.clone().into(),
        info: format!(
            "{} · {} · {}",
            kind_label(&a.mime),
            size_label(a.size),
            local(&a.imported_at, "%d.%m.%Y")
        )
        .into(),
    }
}

fn show_attachments(ui: &AppWindow) {
    let rows: Vec<AttachmentRow> = with_app(|app| {
        app.patients
            .attachments
            .iter()
            .map(attachment_row)
            .collect()
    });
    ui.global::<Patients>()
        .set_attachments(ModelRc::new(VecModel::from(rows)));
}

/// Attaches a file to the open card (path field, drag and drop, scan inbox).
/// Returns whether the file is now stored.
pub fn attach_file(ui: &AppWindow, path: &std::path::Path) -> bool {
    let p = ui.global::<Patients>();
    if ui.get_page() != "card" {
        return false;
    }
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => {
            p.set_attach_status(format!("Datei nicht lesbar: {e}").into());
            return false;
        }
    };
    let name = path
        .file_name()
        .map_or_else(|| "Anhang".to_owned(), |n| n.to_string_lossy().into_owned());
    let result = with_session(|s, screens| {
        let id = screens
            .card
            .as_ref()
            .map(|c| c.id)
            .ok_or(AppError::NotFound)?;
        let a = s.add_attachment(id, &name, &data)?;
        screens.attachments.insert(0, a.clone());
        Ok::<_, AppError>(a)
    });
    match result {
        Some(Ok(a)) => {
            p.set_attach_path("".into());
            p.set_attach_status(format!("„{}“ verschlüsselt gespeichert.", a.filename).into());
            show_attachments(ui);
            crate::consents_ui::refresh(ui);
            crate::records_ui::refresh(ui);
            true
        }
        Some(Err(e)) => {
            p.set_attach_status(e.to_string().into());
            false
        }
        None => false,
    }
}

/// openPrax has put a document into the open card itself: show it.
pub fn show_new_attachment(ui: &AppWindow, a: Attachment) {
    with_app(|app| app.patients.attachments.insert(0, a));
    show_attachments(ui);
    crate::consents_ui::refresh(ui);
    crate::records_ui::refresh(ui);
    open_attachment(ui, 0);
}

fn print_attachment(ui: &AppWindow) {
    let result = with_session(|s, screens| {
        let id = screens.preview_id.clone().ok_or(AppError::NotFound)?;
        s.print_attachment(&id)
    });
    let status = match result {
        Some(Ok(pdf)) => match crate::printing::print_pdf(&pdf) {
            Ok(()) => crate::printing::NOTE.to_owned(),
            Err(e) => e,
        },
        Some(Err(e)) => e.to_string(),
        None => return,
    };
    ui.global::<Patients>().set_export_status(status.into());
}

// --- Scan-Eingang (watched folder, P2-14) ---

const SCAN_INTERVAL: std::time::Duration = std::time::Duration::from_secs(3);

fn start_scan_timer(ui: &AppWindow) {
    let w = ui.as_weak();
    with_app(|app| {
        app.patients
            .scan_timer
            .start(slint::TimerMode::Repeated, SCAN_INTERVAL, move || {
                if let Some(ui) = w.upgrade() {
                    poll_scans(&ui);
                }
            });
    });
}

/// Polls the scan folder while unlocked and shows ready files on the card.
pub fn poll_scans(ui: &AppWindow) {
    let changed = with_app(|app| {
        let (Phase::Unlocked(_), Some(dir)) = (&app.phase, app.config.scan_dir.clone()) else {
            return None;
        };
        let (ready, snapshot) = crate::scan_inbox::poll(&dir, &app.patients.scan_snapshot);
        app.patients.scan_snapshot = snapshot;
        (ready != app.patients.scan_ready).then(|| {
            app.patients.scan_ready.clone_from(&ready);
            ready
        })
    });
    if let Some(ready) = changed {
        let names: Vec<SharedString> = ready
            .iter()
            .map(|p| {
                p.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    .into()
            })
            .collect();
        ui.global::<Patients>()
            .set_scan_files(ModelRc::new(VecModel::from(names)));
    }
}

fn assign_scan(ui: &AppWindow, i: i32) {
    let path = with_app(|app| {
        usize::try_from(i)
            .ok()
            .and_then(|i| app.patients.scan_ready.get(i))
            .cloned()
    });
    let Some(path) = path else { return };
    if attach_file(ui, &path) {
        // The plaintext original leaves the scan folder once it is stored
        // encrypted. (A plain delete: on SSDs an overwrite would not reliably
        // erase it either; the practice computer itself should be encrypted.)
        if let Err(e) = std::fs::remove_file(&path) {
            ui.global::<Patients>().set_attach_status(
                format!("Gespeichert, aber das Original konnte nicht gelöscht werden: {e}").into(),
            );
        }
        with_app(|app| {
            app.patients.scan_ready.retain(|p| p != &path);
            app.patients.scan_snapshot.remove(&path);
        });
        let names: Vec<SharedString> = with_app(|app| {
            app.patients
                .scan_ready
                .iter()
                .map(|p| {
                    p.file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                        .into()
                })
                .collect()
        });
        ui.global::<Patients>()
            .set_scan_files(ModelRc::new(VecModel::from(names)));
    }
}

fn save_scan_dir(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    let text = p.get_scan_dir().trim().to_owned();
    let dir = (!text.is_empty()).then(|| std::path::PathBuf::from(&text));
    if let Some(d) = &dir
        && !d.is_dir()
    {
        return p.set_scan_status(format!("{text} ist kein Ordner.").into());
    }
    // Otherwise a letter about a patient could end up among the receipts.
    let receipts = with_app(|app| app.config.receipt_dir.clone());
    let same =
        |a: &std::path::Path, b: &std::path::Path| a.canonicalize().ok() == b.canonicalize().ok();
    if let (Some(d), Some(r)) = (&dir, &receipts)
        && same(d, r)
    {
        return p.set_scan_status("Das ist der Beleg-Ordner. Bitte einen anderen wählen.".into());
    }
    with_app(|app| {
        app.config.scan_dir.clone_from(&dir);
        app.patients.scan_snapshot.clear();
        app.patients.scan_ready.clear();
        let _ = app.config.save(&app.config_path);
    });
    p.set_scan_files(ModelRc::default());
    p.set_scan_status(
        if dir.is_some() {
            "Scan-Ordner gespeichert."
        } else {
            "Scan-Eingang ausgeschaltet."
        }
        .into(),
    );
}

pub(crate) fn decode_preview(data: &[u8]) -> Option<slint::Image> {
    let img = image::load_from_memory(data)
        .ok()?
        .thumbnail(PREVIEW_MAX, PREVIEW_MAX)
        .to_rgba8();
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        img.as_raw(),
        img.width(),
        img.height(),
    );
    Some(slint::Image::from_rgba8(buf))
}

fn open_attachment(ui: &AppWindow, i: i32) {
    let p = ui.global::<Patients>();
    let result = with_session(|s, screens| {
        let id = usize::try_from(i)
            .ok()
            .and_then(|i| screens.attachments.get(i))
            .map(|a| a.id.clone())
            .ok_or(AppError::NotFound)?;
        let (a, data) = s.open_attachment(&id)?;
        screens.preview_id = Some(a.id.clone());
        Ok::<_, AppError>((a, data))
    });
    match result {
        Some(Ok((a, data))) => {
            let is_pdf = a.mime == "application/pdf";
            let image = a
                .mime
                .starts_with("image/")
                .then(|| decode_preview(&data))
                .flatten();
            p.set_preview_is_image(image.is_some());
            p.set_preview_image(image.unwrap_or_default());
            p.set_preview_page(0);
            p.set_preview_pages(0);
            p.set_preview_note("".into());
            with_app(|app| app.patients.preview_pdf = is_pdf.then(|| std::sync::Arc::new(data)));
            if is_pdf {
                render_pdf_page(ui, 0);
            }
            p.set_preview_title(
                format!(
                    "{} ({}, {})",
                    a.filename,
                    kind_label(&a.mime),
                    size_label(a.size)
                )
                .into(),
            );
            p.set_export_confirm(false);
            p.set_export_status("".into());
            p.set_export_path("".into());
            p.set_preview_open(true);
        }
        Some(Err(e)) => p.set_attach_status(e.to_string().into()),
        None => {}
    }
}

fn export_attachment(ui: &AppWindow, confirmed: bool) {
    let p = ui.global::<Patients>();
    let dest = p.get_export_path().trim().to_owned();
    if dest.is_empty() {
        return p.set_export_status("Bitte eine Zieldatei angeben.".into());
    }
    if !confirmed {
        // Safe default (spec 4, UX 5): state the consequence, then ask.
        return p.set_export_confirm(true);
    }
    p.set_export_confirm(false);
    let result = with_session(|s, screens| {
        let id = screens.preview_id.clone().ok_or(AppError::NotFound)?;
        s.export_attachment(&id, std::path::Path::new(&dest))
    });
    match result {
        Some(Ok(())) => p.set_export_status(format!("Exportiert nach {dest}").into()),
        Some(Err(e)) => p.set_export_status(e.to_string().into()),
        None => {}
    }
}

/// Renders page `index` (0-based) of the open PDF on a worker thread.
fn render_pdf_page(ui: &AppWindow, index: usize) {
    let Some((data, generation)) = with_app(|app| {
        let screens = &mut app.patients;
        screens.preview_gen += 1;
        screens
            .preview_pdf
            .clone()
            .map(|d| (d, screens.preview_gen))
    }) else {
        return;
    };
    let p = ui.global::<Patients>();
    if !p.get_preview_is_image() {
        p.set_preview_note("Vorschau wird erstellt …".into());
    }
    let weak = ui.as_weak();
    crate::background(
        move || {
            preview::render_pdf_page(&data, index, PREVIEW_MAX).map(|page| {
                let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                    &page.rgba,
                    page.width,
                    page.height,
                );
                (buf, page.page_count)
            })
        },
        move |result| {
            let Some(ui) = weak.upgrade() else { return };
            if with_app(|app| app.patients.preview_gen) != generation {
                return; // closed or another page requested meanwhile
            }
            let p = ui.global::<Patients>();
            match result {
                Ok((buf, pages)) => {
                    p.set_preview_image(slint::Image::from_rgba8(buf));
                    p.set_preview_is_image(true);
                    p.set_preview_note("".into());
                    p.set_preview_page(i32::try_from(index + 1).unwrap_or(i32::MAX));
                    p.set_preview_pages(i32::try_from(pages).unwrap_or(i32::MAX));
                }
                Err(e) => {
                    p.set_preview_is_image(false);
                    p.set_preview_note(
                        format!("{e} Sie können eine entschlüsselte Kopie exportieren.").into(),
                    );
                }
            }
        },
    );
}

fn close_preview(ui: &AppWindow) {
    with_app(|app| {
        app.patients.preview_id = None;
        app.patients.preview_pdf = None;
        app.patients.preview_gen += 1;
    });
    let p = ui.global::<Patients>();
    p.set_preview_open(false);
    p.set_preview_image(slint::Image::default());
    p.set_export_confirm(false);
    p.set_export_status("".into());
}

// --- Full-text search (P2-16) ---

/// Searching waits for a pause in typing, so the access log gets one entry
/// per search rather than one per keystroke.
const FT_DELAY: std::time::Duration = std::time::Duration::from_millis(300);
const FT_LIMIT: usize = 100;

fn ft_schedule(ui: &AppWindow, query: &str) {
    let q = query.trim().to_owned();
    let p = ui.global::<Patients>();
    if q.chars().count() < openprax_store::fulltext::MIN_WORD {
        with_app(|app| {
            app.patients.ft_hits.clear();
            app.patients.ft_timer.stop();
        });
        p.set_ft_rows(ModelRc::default());
        p.set_ft_status(if q.is_empty() {
            "".into()
        } else {
            "Bitte mindestens 3 Zeichen eingeben.".into()
        });
        return;
    }
    let w = ui.as_weak();
    with_app(|app| {
        app.patients
            .ft_timer
            .start(slint::TimerMode::SingleShot, FT_DELAY, move || {
                if let Some(ui) = w.upgrade() {
                    ft_run(&ui, &q);
                }
            });
    });
}

fn ft_run(ui: &AppWindow, q: &str) {
    let result = with_session(|s, screens| {
        let hits = s.fulltext_search(q, FT_LIMIT)?;
        screens.ft_hits.clone_from(&hits);
        Ok::<_, AppError>(hits)
    });
    let p = ui.global::<Patients>();
    match result {
        Some(Ok(hits)) => {
            let rows: Vec<FulltextRow> = hits
                .iter()
                .map(|h| FulltextRow {
                    patient: h.patient_name.clone().into(),
                    meta: format!("{} · {}", time_of(&h.created_at), h.kind.label()).into(),
                    snippet: h.snippet.clone().into(),
                })
                .collect();
            p.set_ft_status(
                match rows.len() {
                    0 => "Keine Treffer.".to_owned(),
                    n if n >= FT_LIMIT => format!(
                        "Die {FT_LIMIT} zuletzt gespeicherten Treffer – bitte genauer suchen."
                    ),
                    n => format!("{n} Treffer, zuletzt gespeicherte zuerst"),
                }
                .into(),
            );
            p.set_ft_rows(ModelRc::new(VecModel::from(rows)));
        }
        Some(Err(e)) => p.set_ft_status(e.to_string().into()),
        None => {}
    }
}

fn ft_open(ui: &AppWindow, i: i32) {
    let hit = with_app(|app| {
        usize::try_from(i)
            .ok()
            .and_then(|i| app.patients.ft_hits.get(i))
            .cloned()
    });
    if let Some(hit) = hit {
        let open = |s: &mut Session| s.open_patient(hit.patient_id, None);
        let _ = open_with(ui, Some(hit.entry_id), open);
    }
}

// --- Drafts (P2-09) ---

/// How often unsaved entry text is written to the encrypted draft table.
const DRAFT_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);

fn start_draft_timer(ui: &AppWindow) {
    let w = ui.as_weak();
    with_app(|app| {
        app.patients
            .draft_timer
            .start(slint::TimerMode::Repeated, DRAFT_INTERVAL, move || {
                if let Some(ui) = w.upgrade() {
                    flush_draft(&ui);
                }
            });
    });
}

/// Saves the quick-entry text as a draft if it changed. Called by the timer
/// and before locking, so no input is lost.
pub fn flush_draft(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    let text = p.get_quick_text().to_string();
    let day = p.get_entry_day();
    let _ = with_session(|s, screens| {
        let Some(id) = screens.card.as_ref().map(|c| c.id) else {
            return Ok(());
        };
        let draft = EntryDraft {
            text,
            // While a day is being typed, the one before is better than none.
            at: if screens.about_text == day.as_str() {
                screens.about
            } else {
                screens.last_draft.at
            },
        };
        // Without a text there is nothing to keep, whatever the day.
        let same = draft.stored() == screens.last_draft.stored();
        if same || !s.user().role.allows(Permission::WriteClinical) {
            return Ok(());
        }
        s.save_draft(id, &draft)?;
        screens.last_draft = draft;
        Ok::<_, AppError>(())
    });
}

// --- Corrections (P2-10) ---

fn select_entry(ui: &AppWindow, i: i32) {
    let body = with_app(|app| {
        usize::try_from(i)
            .ok()
            .and_then(|i| app.patients.entries.get(i))
            .map(|e| e.body.clone())
    });
    let p = ui.global::<Patients>();
    if let Some(body) = body {
        p.set_edit_text(body.into());
        p.set_edit_reason("".into());
        p.set_show_history(false);
        p.set_selected_entry(i);
        p.set_card_error("".into());
    }
}

fn cancel_edit(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    p.set_selected_entry(-1);
    p.set_show_history(false);
    p.set_edit_text("".into());
    p.set_edit_reason("".into());
}

fn save_correction(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    let (text, reason) = (p.get_edit_text(), p.get_edit_reason());
    let Ok(i) = usize::try_from(p.get_selected_entry()) else {
        return;
    };
    let result = with_session(|s, screens| {
        let id = screens
            .entries
            .get(i)
            .map(|e| e.id)
            .ok_or(AppError::NotFound)?;
        let e = s.correct_entry(id, &text, &reason)?;
        screens.entries_model.set_row_data(i, entry_row(&e));
        screens.entries[i] = e;
        Ok::<_, AppError>(())
    });
    match result {
        Some(Ok(())) => cancel_edit(ui),
        Some(Err(e)) => p.set_card_error(e.to_string().into()),
        None => {}
    }
}

fn open_history(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    let Ok(i) = usize::try_from(p.get_selected_entry()) else {
        return;
    };
    let result = with_session(|s, screens| {
        let id = screens
            .entries
            .get(i)
            .map(|e| e.id)
            .ok_or(AppError::NotFound)?;
        s.entry_history(id)
    });
    match result {
        Some(Ok(versions)) => {
            let rows: Vec<HistoryRow> = versions
                .iter()
                .enumerate()
                .map(|(n, v)| {
                    let reason = if v.reason.is_empty() {
                        String::new()
                    } else {
                        format!(" · Grund: {}", v.reason)
                    };
                    let title = format!(
                        "Version {} · {} · {}{reason}",
                        v.version,
                        local(&v.valid_from, "%d.%m.%Y %H:%M"),
                        v.author_name
                    );
                    let diff = n
                        .checked_sub(1)
                        .map(|prev| diff::summary(&versions[prev].body, &v.body))
                        .unwrap_or_default();
                    HistoryRow {
                        title: title.into(),
                        body: v.body.clone().into(),
                        diff: diff.into(),
                    }
                })
                .collect();
            p.set_history(ModelRc::new(VecModel::from(rows)));
            p.set_show_history(true);
        }
        Some(Err(e)) => p.set_card_error(e.to_string().into()),
        None => {}
    }
}

/// The open card's attachments as (id, filename), for linking documents.
pub fn attachment_choices() -> Vec<(String, String)> {
    with_app(|app| {
        app.patients
            .attachments
            .iter()
            .map(|a| (a.id.clone(), a.filename.clone()))
            .collect()
    })
}

/// Opens a patient's card (command palette).
pub fn open_patient(ui: &AppWindow, id: openprax_domain::PatientId) {
    open(ui, id);
}

/// Opens the card for an appointment. `about` is one of an earlier day, by its
/// time and in words: entries written now get that date. `today` is
/// that of the practice. Returns whether the card is open.
pub fn open_for_appointment(
    ui: &AppWindow,
    id: openprax_domain::PatientId,
    a: &AppointmentView,
    about: Option<(Timestamp, String)>,
    today: Date,
) -> bool {
    let page = ui.get_page();
    open(ui, id);
    if ui.get_page() != "card" || current_patient() != Some(id) {
        return false;
    }
    let back = match page.as_str() {
        "start" => "Start",
        "calendar" => "Kalender",
        "follow-up" => "Nachbereitung",
        _ => "",
    };
    with_app(|app| {
        app.patients.opened_from = Some(a.clone()).filter(|a| a.data.day <= today);
        if !back.is_empty() {
            app.patients.back_to = page.into();
        }
    });
    if !back.is_empty() {
        ui.global::<Patients>().set_back_to(back.into());
    }
    if let Some((at, text)) = about.filter(|_| ui.get_can_write_clinical()) {
        let day = a.data.day.strftime("%d.%m.%Y").to_string();
        with_app(|app| {
            app.patients.about = Some(at);
            app.patients.about_day = Some(a.data.day);
            app.patients.about_text.clone_from(&day);
        });
        show_day(ui, &day, &text);
    }
    true
}

/// The time that entries on the open card get, if it is not now.
pub fn entry_about() -> Option<Timestamp> {
    with_app(|app| app.patients.about)
}

/// The appointment that the open card is about, unless it is still ahead or the
/// user is writing about another day.
pub fn opened_from() -> Option<AppointmentView> {
    with_app(|app| {
        let day = app.patients.about_day;
        let a = app.patients.opened_from.clone();
        a.filter(|a| day.is_none_or(|d| d == a.data.day))
    })
}

/// The field with the day, and what it was understood as.
fn show_day(ui: &AppWindow, text: &str, about: &str) {
    let p = ui.global::<Patients>();
    p.set_entry_day(text.into());
    p.set_entry_about(about.into());
    p.set_entry_day_error("".into());
}

/// The day in words, with the time if it is known.
fn day_label(day: Date, time: Option<u16>) -> String {
    let time = time.map(|t| format!(", {} Uhr", clock(t)));
    format!("{}{}", long_day(day), time.unwrap_or_default())
}

/// A day of which no time is known counts at noon.
const NOON: u16 = 12 * 60;

fn practice_zone() -> Result<PracticeZone, String> {
    crate::calendar_ui::attempt(|s, _| Ok(s.calendar_settings()?.zone))
}

/// A draft that was about another day goes on with it.
fn about_again(ui: &AppWindow, at: Timestamp) {
    let Ok(zone) = practice_zone() else { return };
    let (day, minute) = zone.wall_clock(at);
    let time = Some(minute).filter(|m| *m != NOON);
    let clock = time.map(|t| format!(" {}", clock(t))).unwrap_or_default();
    let text = format!("{}{clock}", day.strftime("%d.%m.%Y"));
    with_app(|app| {
        app.patients.about = Some(at);
        app.patients.about_day = Some(day);
        app.patients.about_text.clone_from(&text);
    });
    show_day(ui, &text, &day_label(day, time));
}

/// What the text of the field means: the time that entries get, `None` for now,
/// and the day.
fn read_day(text: &str) -> Result<(Option<Timestamp>, Date, Option<u16>), String> {
    let zone = practice_zone()?;
    let now = crate::calendar_ui::now();
    let today = zone.today(now);
    if text.trim().is_empty() {
        return Ok((None, today, None));
    }
    let (day, time) = parse_past(text, today)?;
    let at = (day < today || time.is_some()).then(|| zone.instant(day, time.unwrap_or(NOON)));
    if at.is_some_and(|at| at > now) {
        return Err("Diese Uhrzeit liegt in der Zukunft.".into());
    }
    Ok((at, day, time))
}

/// Typing in the field. What cannot be read yet is only an error once the user
/// goes on, see [`check_day`].
fn day_edited(ui: &AppWindow, text: &str) {
    let p = ui.global::<Patients>();
    p.set_entry_day_error("".into());
    let found = read_day(text).ok();
    let label = match found {
        Some((Some(_), day, time)) => day_label(day, time),
        _ => String::new(),
    };
    with_app(|app| {
        let screens = &mut app.patients;
        screens.about = found.and_then(|(at, ..)| at);
        screens.about_day = found.map(|(_, day, _)| day);
        if found.is_some() {
            text.clone_into(&mut screens.about_text);
        }
    });
    p.set_entry_about(label.into());
}

/// Whether the day in the field is one. Otherwise says why not, and nothing may
/// be saved: it would silently be about today.
pub fn check_day(ui: &AppWindow) -> bool {
    let p = ui.global::<Patients>();
    let text = p.get_entry_day();
    if with_app(|app| app.patients.about_text == text.as_str()) {
        return true;
    }
    match read_day(&text) {
        Ok(_) => {
            day_edited(ui, &text);
            true
        }
        Err(e) => {
            p.set_entry_day_error(e.into());
            false
        }
    }
}

/// Entries are about today again, and so are services.
fn entry_today(ui: &AppWindow) {
    with_app(|app| {
        app.patients.forget_day();
    });
    show_day(ui, "", "");
}

/// Adds to what is being written on the open card, for the user to go on with.
pub fn add_to_draft(ui: &AppWindow, text: &str) {
    let p = ui.global::<Patients>();
    let old = p.get_quick_text();
    let text = if old.trim().is_empty() {
        format!("N: {text}")
    } else {
        format!("{}\n{text}", old.trim_end())
    };
    p.set_quick_text(text.into());
}

/// Opens a card at an entry, or at its newest one. Returns the error text.
pub fn open_entry(
    ui: &AppWindow,
    id: openprax_domain::PatientId,
    entry: Option<openprax_domain::EntryId>,
) -> Option<String> {
    open_with(ui, entry, |s| s.open_patient(id, None))
}

/// „Erika Muster, geb. 01.02.1970“ and the warnings of the open card.
pub fn card_title() -> (String, String) {
    with_app(|app| {
        app.patients
            .card
            .as_ref()
            .map(|c| {
                let d = &c.data;
                let name = format!("{} {}", d.given_names, d.surname);
                let title = format!("{}, {}", name.trim(), born(d.birth_date));
                (title, d.warnings.clone())
            })
            .unwrap_or_default()
    })
}

/// Shows the newest entry of the open card.
pub fn scroll_to_end(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    p.set_scroll_request(p.get_scroll_request() + 1);
}

/// An entry of the open card got a new version elsewhere.
pub fn entry_changed(ui: &AppWindow, id: openprax_domain::EntryId) {
    let result = with_session(|s, screens| {
        let (Some(card), Some(i)) = (
            screens.card.as_ref(),
            screens.entries.iter().position(|e| e.id == id),
        ) else {
            return Ok(());
        };
        let since = s.timeline_since(card.id, id)?;
        if let Some(e) = since.into_iter().find(|e| e.id == id) {
            screens.entries_model.set_row_data(i, entry_row(&e));
            screens.entries[i] = e;
        }
        Ok::<_, AppError>(())
    });
    if let Some(Err(e)) = result {
        ui.global::<Patients>().set_card_error(e.to_string().into());
    }
}

/// Closes the form for a correction, whose place something else takes.
pub fn close_correction(ui: &AppWindow) {
    cancel_edit(ui);
}

/// Patient number of the open card.
pub fn current_patient_no() -> Option<u32> {
    with_app(|app| app.patients.card.as_ref().map(|c| c.patient_no))
}

/// The patient whose card is open.
pub fn current_patient() -> Option<openprax_domain::PatientId> {
    with_app(|app| app.patients.card.as_ref().map(|c| c.id))
}

/// Whose card is open, with the master data.
pub fn current_data() -> Option<(openprax_domain::PatientId, MasterData)> {
    with_app(|app| app.patients.card.as_ref().map(|c| (c.id, c.data.clone())))
}

/// Adds a saved entry to the open timeline and scrolls to it.
pub fn append_entry(ui: &AppWindow, entry: TimelineEntry) {
    place_entry(ui, entry);
    crate::records_ui::refresh(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_kind_keeps_the_text() {
        let as_kind = |text, kind| with_kind(text, kind);
        assert_eq!(as_kind("", EntryKind::Befund), "Befund: ");
        assert_eq!(
            as_kind("B: weich", EntryKind::Ueberlegungen),
            "Überlegungen: weich"
        );
        assert_eq!(as_kind("Befund: weich", EntryKind::Verlauf), "weich");
        assert_eq!(
            as_kind("Befund: N: x", EntryKind::Verlauf),
            "Verlauf: N: x",
            "without its name it would be a note"
        );
        for kind in EntryKind::ALL {
            let text = with_kind("T: Puls: 72\nweiter", kind);
            assert_eq!(parse_quick_entry(&text), (kind, "Puls: 72\nweiter".into()));
        }
    }

    #[test]
    fn form_conversion() {
        let f = PatientForm {
            surname: "Müller".into(),
            given: "Anna".into(),
            birth: "12.03.1980".into(),
            sex: 1,
            insurance: 0,
            ..PatientForm::default()
        };
        let d = form_data(&f, false).unwrap();
        assert_eq!(d.birth_date, Some(jiff::civil::date(1980, 3, 12)));
        assert_eq!(d.sex, Sex::Weiblich);
        assert_eq!(d.insurance_kind, InsuranceKind::Privat);
        let with_birth = |birth: &str| PatientForm {
            birth: birth.into(),
            ..f.clone()
        };
        assert!(form_data(&with_birth("1980"), true).is_err());
        // Only a date that was missing before may stay empty.
        assert!(form_data(&with_birth(" "), false).is_err());
        let d = form_data(&with_birth(" "), true).unwrap();
        assert_eq!(d.birth_date, None);
    }
}
