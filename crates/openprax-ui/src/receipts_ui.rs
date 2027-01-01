//! Tab „Belege“ (P7-10): the list, one receipt with its preview, adding files
//! by name, by dropping and from a watched folder, and the Eigenbeleg.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use openprax_app::{
    Added, AppError, OwnReceipt, Receipt, ReceiptFilter, ReceiptState, preview, today,
};
use openprax_domain::accounting::{ReceiptKind, is_overdue};
use openprax_domain::typed::{Towards, parse_day};
use slint::{ComponentHandle, Image, ModelRc, SharedString};

use crate::accounting_ui::{focus, message, with_session, with_state};
use crate::billing_ui::model;
use crate::patients_ui::{PREVIEW_MAX, decode_preview, size_label};
use crate::services_ui::german;
use crate::{AppWindow, Books, Phase, ReceiptRow, Receipts, form_ui, with_app};

/// How often the folder for receipts is looked at while the tab is open.
const FOLDER_INTERVAL: Duration = Duration::from_secs(3);

pub fn wire(ui: &AppWindow) {
    let r = ui.global::<Receipts>();
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            r.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $arg:ident) => {{
            let w = ui.as_weak();
            r.$set(move |$arg| $f(&w.unwrap(), $arg));
        }};
    }
    on!(on_refresh, load);
    on!(on_open, open_row, i);
    on!(on_add, add_typed);
    on!(on_take, take, i);
    on!(on_take_all, take_all);
    on!(on_save_folder, save_folder);
    on!(on_goto_page, goto_page, page);
    on!(on_start_discard, start_discard);
    on!(on_discard, discard);
    on!(on_cancel_discard, |ui: &AppWindow| {
        ui.global::<Receipts>().set_discarding(false);
        focus(ui, "view");
    });
    on!(on_restore, restore);
    on!(on_book_this, |ui: &AppWindow| {
        let id = with_state(|a| a.selected.clone());
        if let Some(id) = id {
            form_ui::open_for_receipt(ui, &id);
        }
    });
    on!(on_start_export, |ui: &AppWindow| {
        ui.global::<Receipts>().set_exporting(true);
    });
    on!(on_export_copy, export);
    on!(on_own_start, own_start);
    on!(on_own_save, own_save);
    on!(on_own_cancel, |ui: &AppWindow| {
        clear_own(ui);
        match with_state(|a| a.payment.clone()) {
            Some(p) => form_ui::open_for_payment(ui, &p),
            None => focus(ui, "list"),
        }
    });
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn row(r: &Receipt, angefangen: bool) -> ReceiptRow {
    let overdue = matches!(r.state, ReceiptState::New) && is_overdue(r.received_on, today());
    let mut state = match &r.state {
        ReceiptState::New if overdue => "Seit mehr als 10 Tagen nicht gebucht".to_owned(),
        ReceiptState::New => "Noch nicht gebucht".to_owned(),
        ReceiptState::Booked => "Gebucht".to_owned(),
        ReceiptState::Discarded { .. } => "Aussortiert".to_owned(),
    };
    if angefangen {
        state.push_str(" · angefangen");
    }
    ReceiptRow {
        head: format!("{} · {}", r.number, german(r.received_on)).into(),
        name: r.name.clone().into(),
        state: state.into(),
        alert: overdue,
    }
}

/// Fills the list, its filter and the folder.
pub fn load(ui: &AppWindow) {
    let v = ui.global::<Receipts>();
    let open_only = v.get_open_only();
    let year = usize::try_from(v.get_year_index()).unwrap_or(0);
    let result = with_session(|s, a| {
        let now = today().year();
        a.receipt_years = s.receipt_years()?;
        if !a.receipt_years.contains(&now) {
            a.receipt_years.insert(0, now);
        }
        let filter = if open_only {
            ReceiptFilter::Open
        } else {
            ReceiptFilter::Year(a.receipt_years.get(year).copied().unwrap_or(now))
        };
        a.receipts = s.receipts(filter)?;
        let started = form_ui::receipts_with_draft(s)?;
        let rows: Vec<ReceiptRow> = a
            .receipts
            .iter()
            .map(|r| row(r, started.contains(&r.id)))
            .collect();
        let counts = s.receipt_counts(today())?;
        let years: Vec<SharedString> = a
            .receipt_years
            .iter()
            .map(|y| y.to_string().into())
            .collect();
        Ok::<_, AppError>((rows, counts, years))
    });
    match result {
        Some(Ok((rows, counts, years))) => {
            v.set_years(model(years));
            v.set_rows(model(rows));
            v.set_open_label(format!("Noch nicht gebucht ({})", counts.open).into());
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn open_row(ui: &AppWindow, i: i32) {
    let id = with_state(|a| {
        let r = usize::try_from(i).ok().and_then(|i| a.receipts.get(i));
        r.map(|r| r.id.clone())
    });
    if let Some(id) = id {
        message(ui, "", false);
        select(ui, &id);
    }
}

fn facts(r: &Receipt) -> String {
    let state = match &r.state {
        ReceiptState::New => "Noch nicht gebucht".to_owned(),
        ReceiptState::Booked => "Gebucht".to_owned(),
        ReceiptState::Discarded { reason, by, .. } => format!("Aussortiert von {by}: {reason}"),
    };
    format!(
        "{state}. Erhalten am {}, {}, {}, hinzugefügt von {}.",
        german(r.received_on),
        r.kind.label(),
        size_label(r.size),
        r.added_by
    )
}

/// Shows a receipt; one that waits for its booking with the form beside it.
pub fn select(ui: &AppWindow, id: &str) {
    form_ui::make_room(ui);
    close(ui);
    let opened = with_session(|s, a| {
        let (receipt, data) = s.open_receipt(id)?;
        a.selected = Some(receipt.id.clone());
        let invoice = match receipt.kind {
            ReceiptKind::EInvoice => Some(s.receipt_einvoice(id)),
            _ => None,
        };
        Ok::<_, AppError>((receipt, data, invoice))
    });
    let (receipt, data, invoice) = match opened {
        Some(Ok(found)) => found,
        Some(Err(AppError::Forbidden)) => {
            message(ui, "Diesen Beleg sieht nur der Inhaber.", true);
            return focus(ui, "list");
        }
        Some(Err(e)) => {
            message(ui, e.to_string(), true);
            return focus(ui, "list");
        }
        None => return,
    };
    let v = ui.global::<Receipts>();
    v.set_selected(true);
    v.set_title(format!("{} · {}", receipt.number, receipt.name).into());
    v.set_facts(facts(&receipt).into());
    v.set_state(
        match receipt.state {
            ReceiptState::New => "new",
            ReceiptState::Booked => "booked",
            ReceiptState::Discarded { .. } => "discarded",
        }
        .into(),
    );
    match invoice {
        Some(Ok(Some(e))) => v.set_invoice_text(form_ui::invoice_text(&e).into()),
        Some(Err(e)) => v.set_invoice_text(e.to_string().into()),
        _ => {}
    }
    show_preview(ui, &receipt, data);
    if receipt.state == ReceiptState::New {
        form_ui::open_for_receipt(ui, &receipt.id);
    } else {
        focus(ui, "view");
    }
}

fn show_preview(ui: &AppWindow, receipt: &Receipt, data: Vec<u8>) {
    let v = ui.global::<Receipts>();
    if receipt.mime == "application/pdf" {
        with_state(|a| a.preview_pdf = Some(Arc::new(data)));
        render(ui, 0);
    } else if receipt.mime.starts_with("image/") {
        match decode_preview(&data) {
            Some(image) => {
                v.set_image(image);
                v.set_has_image(true);
            }
            None => v.set_note("Für dieses Bild gibt es keine Vorschau.".into()),
        }
    } else if receipt.kind != ReceiptKind::EInvoice {
        v.set_note("Für diese Art von Datei gibt es keine Vorschau.".into());
    }
}

/// Renders page `index` of the open PDF on a worker thread.
fn render(ui: &AppWindow, index: usize) {
    let Some((data, generation)) = with_state(|a| {
        a.preview_gen += 1;
        a.preview_pdf.clone().map(|d| (d, a.preview_gen))
    }) else {
        return;
    };
    let v = ui.global::<Receipts>();
    if !v.get_has_image() {
        v.set_note("Vorschau wird erstellt …".into());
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
            // Closed, locked or another page asked for meanwhile.
            if with_state(|a| a.preview_gen) != generation || with_session(|_, _| ()).is_none() {
                return;
            }
            let v = ui.global::<Receipts>();
            match result {
                Ok((buf, pages)) => {
                    v.set_image(Image::from_rgba8(buf));
                    v.set_has_image(true);
                    v.set_note("".into());
                    v.set_page(count(index + 1));
                    v.set_pages(count(pages));
                }
                Err(e) => {
                    v.set_has_image(false);
                    v.set_note(format!("{e} Sie können eine Kopie speichern.").into());
                }
            }
        },
    );
}

fn goto_page(ui: &AppWindow, page: i32) {
    if let Ok(index) = usize::try_from(page - 1) {
        render(ui, index);
    }
}

/// Closes the receipt and the Eigenbeleg and drops the file from memory.
pub fn close(ui: &AppWindow) {
    with_state(|a| {
        a.selected = None;
        a.preview_pdf = None;
        a.preview_gen += 1;
    });
    let v = ui.global::<Receipts>();
    v.set_selected(false);
    v.set_has_image(false);
    v.set_image(Image::default());
    for set in [
        Receipts::set_title,
        Receipts::set_facts,
        Receipts::set_state,
        Receipts::set_invoice_text,
        Receipts::set_note,
        Receipts::set_reason,
        Receipts::set_e_reason,
        Receipts::set_export_path,
        Receipts::set_export_status,
    ] {
        set(&v, SharedString::new());
    }
    v.set_page(1);
    v.set_pages(0);
    v.set_discarding(false);
    v.set_exporting(false);
    clear_own(ui);
}

/// Forgets everything of the tab.
pub fn clear(ui: &AppWindow) {
    close(ui);
    let v = ui.global::<Receipts>();
    v.set_rows(ModelRc::default());
    v.set_waiting(ModelRc::default());
    v.set_path("".into());
    v.set_scanned(false);
    v.set_open_only(true);
    v.set_year_index(0);
    v.set_open_label("Noch nicht gebucht".into());
}

// --- Adding --------------------------------------------------------------------

fn add_typed(ui: &AppWindow) {
    let v = ui.global::<Receipts>();
    let path = v.get_path().trim().to_owned();
    if path.is_empty() {
        return message(
            ui,
            "Bitte eine Datei wählen oder ihren Pfad eingeben.",
            true,
        );
    }
    if add_path(ui, Path::new(&path), v.get_scanned()) {
        v.set_path("".into());
        v.set_scanned(false);
    }
}

fn scanned_by_name(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    ["jpg", "jpeg", "png", "webp", "tif", "tiff", "gif"]
        .iter()
        .any(|e| ext.eq_ignore_ascii_case(e))
}

/// A file dropped on the window. Returns whether the page took it.
pub fn dropped(ui: &AppWindow, path: &Path) -> bool {
    let b = ui.global::<Books>();
    if ui.get_page() != "accounting" || !b.get_allowed() {
        return false;
    }
    if b.get_tab() != "receipts" {
        crate::accounting_ui::load(ui, "receipts");
    }
    add_path(ui, path, scanned_by_name(path));
    true
}

/// Stores the file as a receipt and opens it. `true` if it is kept now.
fn add_path(ui: &AppWindow, path: &Path, scanned: bool) -> bool {
    match store_file(path, scanned) {
        Some(Ok(stored)) => {
            load(ui);
            select(ui, &stored.id);
            message(ui, stored.text, false);
            true
        }
        Some(Err(e)) => {
            message(ui, e, true);
            false
        }
        None => false,
    }
}

/// A file that was stored as a receipt.
struct Stored {
    id: String,
    /// What to say.
    text: String,
    /// It was there before.
    known: bool,
    /// The original is still in the folder.
    left: bool,
}

fn store_file(path: &Path, scanned: bool) -> Option<Result<Stored, String>> {
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => return Some(Err(format!("Datei nicht lesbar: {}", e.kind()))),
    };
    let name = path
        .file_name()
        .map_or_else(|| "Beleg".to_owned(), |n| n.to_string_lossy().into_owned());
    with_session(|s, _| {
        let added = s
            .add_receipt(&name, &data, scanned, today())
            .map_err(|e| e.to_string())?;
        Ok(match added {
            Added::New(r) => {
                let text = format!("Gespeichert als Beleg {}.", r.number);
                Stored {
                    id: r.id,
                    text,
                    known: false,
                    left: false,
                }
            }
            Added::Known(r) => {
                let text = format!("Diese Datei ist schon als Beleg {} da.", r.number);
                Stored {
                    id: r.id,
                    text,
                    known: true,
                    left: false,
                }
            }
        })
    })
}

// --- The folder for receipts ---------------------------------------------------

pub fn watch(ui: &AppWindow) {
    let w = ui.as_weak();
    poll_folder(ui);
    with_state(|a| {
        a.folder_timer
            .start(slint::TimerMode::Repeated, FOLDER_INTERVAL, move || {
                if let Some(ui) = w.upgrade() {
                    poll_folder(&ui);
                }
            });
    });
}

/// Lists the files that wait in the folder. Nothing is taken without a press.
pub fn poll_folder(ui: &AppWindow) {
    let changed = with_app(|app| {
        let (Phase::Unlocked(_), Some(dir)) = (&app.phase, app.config.receipt_dir.clone()) else {
            return None;
        };
        let a = &mut app.accounting;
        let (mut ready, snapshot) = crate::scan_inbox::poll(&dir, &a.snapshot);
        a.snapshot = snapshot;
        ready.retain(|p| !a.taken.contains(p));
        (ready != a.waiting).then(|| a.waiting.clone_from(&ready))
    });
    if changed.is_some() {
        show_waiting(ui);
    }
}

fn show_waiting(ui: &AppWindow) {
    let names: Vec<SharedString> = with_state(|a| {
        a.waiting
            .iter()
            .map(|p| {
                p.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    .into()
            })
            .collect()
    });
    ui.global::<Receipts>().set_waiting(model(names));
}

/// Stores one file of the folder and deletes the original, which has been
/// encrypted then.
fn take_file(path: &PathBuf) -> Option<Result<Stored, String>> {
    let mut stored = store_file(path, true)?;
    if let Ok(stored) = &mut stored {
        stored.left = std::fs::remove_file(path).is_err();
        with_state(|a| {
            a.waiting.retain(|p| p != path);
            a.snapshot.remove(path);
            if stored.left {
                a.taken.insert(path.clone());
            }
        });
        if stored.left {
            stored
                .text
                .push_str(" Die Datei im Ordner ließ sich nicht löschen, bitte selbst.");
        }
    }
    Some(stored)
}

fn take(ui: &AppWindow, i: i32) {
    let path = with_state(|a| {
        usize::try_from(i)
            .ok()
            .and_then(|i| a.waiting.get(i).cloned())
    });
    let Some(path) = path else { return };
    let taken = take_file(&path);
    show_waiting(ui);
    match taken {
        Some(Ok(stored)) => {
            load(ui);
            select(ui, &stored.id);
            message(ui, stored.text, false);
        }
        Some(Err(e)) => message(ui, e, true),
        None => {}
    }
}

fn take_all(ui: &AppWindow) {
    let paths = with_state(|a| a.waiting.clone());
    let (mut taken, mut known, mut left, mut failed) = (0, 0, 0, Vec::new());
    for path in &paths {
        match take_file(path) {
            Some(Ok(stored)) => {
                taken += usize::from(!stored.known);
                known += usize::from(stored.known);
                left += usize::from(stored.left);
            }
            Some(Err(e)) => failed.push(e),
            None => return,
        }
    }
    show_waiting(ui);
    load(ui);
    let text = all_taken(taken, known, left, &failed);
    message(ui, text, left > 0 || !failed.is_empty());
    focus(ui, "list");
}

fn all_taken(taken: usize, known: usize, left: usize, failed: &[String]) -> String {
    let mut said = vec![match taken {
        1 => "1 Datei übernommen.".to_owned(),
        n => format!("{n} Dateien übernommen."),
    }];
    match known {
        0 => {}
        1 => said.push("1 war schon da.".into()),
        n => said.push(format!("{n} waren schon da.")),
    }
    match left {
        0 => {}
        1 => said.push("1 ließ sich im Ordner nicht löschen, bitte selbst.".into()),
        n => said.push(format!(
            "{n} ließen sich im Ordner nicht löschen, bitte selbst."
        )),
    }
    if let Some(e) = failed.first() {
        said.push(format!("{} nicht übernommen: {e}", failed.len()));
    }
    said.join(" ")
}

/// The folder must not be one that openPrax writes into itself, nor the one of
/// the patients: a letter about a patient would become a receipt.
fn folder_problem(dir: &Path) -> Option<&'static str> {
    let full = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
    let dir = full(dir);
    with_app(|app| {
        let c = &app.config;
        if c.scan_dir.as_deref().is_some_and(|s| full(s) == dir) {
            Some("Das ist der Scan-Ordner für Karteikarten. Bitte einen anderen wählen.")
        } else if dir.starts_with(full(&c.data_dir)) || dir.starts_with(full(&c.backup_dir)) {
            Some("Bitte einen Ordner außerhalb der Daten und der Sicherungen wählen.")
        } else {
            None
        }
    })
}

fn save_folder(ui: &AppWindow) {
    let v = ui.global::<Receipts>();
    let text = v.get_folder().trim().to_owned();
    let dir = (!text.is_empty()).then(|| PathBuf::from(&text));
    if let Some(d) = &dir {
        if !d.is_dir() {
            return v.set_folder_status(format!("{text} ist kein Ordner.").into());
        }
        if let Some(problem) = folder_problem(d) {
            return v.set_folder_status(problem.into());
        }
    }
    let saved = with_app(|app| {
        app.config.receipt_dir.clone_from(&dir);
        app.accounting.snapshot.clear();
        app.accounting.waiting.clear();
        app.accounting.taken.clear();
        app.config.save(&app.config_path)
    });
    v.set_waiting(ModelRc::default());
    if let Err(e) = saved {
        let text = format!("Der Ordner gilt nur bis zum Beenden, er ließ sich nicht merken: {e}");
        return v.set_folder_status(text.into());
    }
    v.set_folder_status(
        if dir.is_some() {
            "Beleg-Ordner gespeichert."
        } else {
            "Beleg-Ordner ausgeschaltet."
        }
        .into(),
    );
}

// --- One receipt ---------------------------------------------------------------

fn start_discard(ui: &AppWindow) {
    ui.global::<Receipts>().set_discarding(true);
    focus(ui, "reason");
}

fn discard(ui: &AppWindow) {
    let v = ui.global::<Receipts>();
    let reason = v.get_reason();
    if reason.trim().is_empty() {
        v.set_e_reason("Bitte angeben, warum der Beleg nicht gebraucht wird.".into());
        return focus(ui, "reason");
    }
    let done = with_session(|s, a| {
        let id = a.selected.clone().ok_or(AppError::NotFound)?;
        s.discard_receipt(&id, &reason)
    });
    after_change(ui, done, "Aussortiert.");
}

fn restore(ui: &AppWindow) {
    let done = with_session(|s, a| {
        let id = a.selected.clone().ok_or(AppError::NotFound)?;
        s.restore_receipt(&id)
    });
    after_change(ui, done, "Zurückgeholt.");
}

fn after_change(ui: &AppWindow, done: Option<Result<(), AppError>>, said: &str) {
    match done {
        Some(Ok(())) => {
            form_ui::forget(ui);
            close(ui);
            load(ui);
            message(ui, said, false);
            focus(ui, "list");
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn export(ui: &AppWindow) {
    let v = ui.global::<Receipts>();
    let dest = v.get_export_path().trim().to_owned();
    if dest.is_empty() {
        return v.set_export_status("Bitte eine Zieldatei angeben.".into());
    }
    let done = with_session(|s, a| {
        let id = a.selected.clone().ok_or(AppError::NotFound)?;
        s.export_receipt(&id, Path::new(&dest))
    });
    match done {
        Some(Ok(())) => v.set_export_status(format!("Gespeichert: {dest}").into()),
        Some(Err(e)) => v.set_export_status(e.to_string().into()),
        None => {}
    }
}

// --- Eigenbeleg ----------------------------------------------------------------

fn own_start(ui: &AppWindow) {
    form_ui::make_room(ui);
    close(ui);
    message(ui, "", false);
    let v = ui.global::<Receipts>();
    v.set_own_open(true);
    if let Some(p) = with_state(|a| a.payment.clone()) {
        v.set_own_party(p.entry.name.into());
        v.set_own_day(german(p.day).into());
        v.set_own_amount(
            openprax_domain::Cents(p.entry.amount.0.saturating_abs())
                .plain()
                .into(),
        );
    }
    focus(ui, "own-party");
}

fn clear_own(ui: &AppWindow) {
    let v = ui.global::<Receipts>();
    v.set_own_open(false);
    for set in [
        Receipts::set_own_party,
        Receipts::set_own_text,
        Receipts::set_own_amount,
        Receipts::set_own_day,
        Receipts::set_own_reason,
        Receipts::set_own_error,
    ] {
        set(&v, SharedString::new());
    }
}

fn own_save(ui: &AppWindow) {
    let v = ui.global::<Receipts>();
    let Some(amount) = crate::booking_input::sum(&v.get_own_amount()) else {
        return v.set_own_error("Bitte den Betrag angeben, zum Beispiel 4,50.".into());
    };
    let day = match parse_day(&v.get_own_day(), today(), Towards::Past) {
        Ok(day) => day,
        Err(e) => return v.set_own_error(e.into()),
    };
    let own = OwnReceipt {
        day,
        party: v.get_own_party().into(),
        text: v.get_own_text().into(),
        amount,
        reason: v.get_own_reason().into(),
    };
    match with_session(|s, _| s.create_own_receipt(&own)) {
        Some(Ok(r)) => {
            close(ui);
            load(ui);
            select(ui, &r.id);
            form_ui::prefill_own(ui, &own);
            message(ui, format!("Eigenbeleg {} angelegt.", r.number), false);
        }
        Some(Err(e)) => v.set_own_error(e.to_string().into()),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taking_all_names_what_was_there_and_what_is_left() {
        assert_eq!(all_taken(3, 0, 0, &[]), "3 Dateien übernommen.");
        assert_eq!(
            all_taken(1, 1, 2, &["Datei nicht lesbar".into()]),
            "1 Datei übernommen. 1 war schon da. 2 ließen sich im Ordner nicht löschen, bitte \
             selbst. 1 nicht übernommen: Datei nicht lesbar"
        );
    }
}
