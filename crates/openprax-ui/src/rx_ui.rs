//! Page „Rezept schreiben“ (P6-11). What is issued is always the preview on
//! the screen; the block on the card is in `sheets_ui.rs`.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use openprax_app::{
    AppError, ItemChange, Product, Session, Sheet, SheetPreview, SheetProposal, TimelineEntry,
    preview, today,
};
use openprax_domain::prescription::{Hint, Paper, SheetDraft, SheetItem, SheetKind, hints};
use openprax_domain::{PatientId, Permission};
use slint::{ComponentHandle, Model as _, ModelRc, SharedString, VecModel};

use crate::billing_ui::model;
use crate::services_ui::german;
use crate::{AppWindow, Phase, Rx, RxHit, RxItem, patients_ui, products_ui, sheets_ui, with_app};

/// Longest side of a page image in pixels.
const PAGE_SIZE: u32 = 1600;
/// The preview waits for a pause in typing.
const PREVIEW_DELAY: Duration = Duration::from_millis(400);
/// Without a pause the draft is saved after this time.
const DRAFT_INTERVAL: Duration = Duration::from_secs(2);
const HIT_LIMIT: usize = 30;
/// Earlier sheets offered to start from.
const EARLIER: usize = 3;

/// Paper to choose from; `true` is a smaller sheet on A4, to cut out.
const PAPERS: [(Paper, bool); 5] = [
    (Paper::A6, false),
    (Paper::A5, false),
    (Paper::A4, false),
    (Paper::A6, true),
    (Paper::A5, true),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Listed,
    Free,
    Compounded,
}

/// An item of the form.
#[derive(Debug, Clone)]
struct Item {
    what: SheetItem,
    kind: Kind,
    /// As typed.
    quantity: String,
    change: Option<ItemChange>,
}

impl Item {
    fn new(item: SheetItem) -> Self {
        Self {
            kind: if item.product.is_some() {
                Kind::Listed
            } else if item.is_compounded() {
                Kind::Compounded
            } else {
                Kind::Free
            },
            quantity: item.quantity.map(|n| n.to_string()).unwrap_or_default(),
            what: item,
            change: None,
        }
    }

    /// The item with the quantity as a number, if it is one.
    fn data(&self) -> SheetItem {
        SheetItem {
            quantity: self.quantity.trim().parse().ok(),
            ..self.what.clone()
        }
    }

    /// What the form knows and the draft cannot say.
    fn problem(&self) -> Option<&'static str> {
        let quantity = self.quantity.trim();
        if !quantity.is_empty() && quantity.parse::<u32>().is_err() {
            Some("Die Anzahl ist keine ganze Zahl.")
        } else if self.kind == Kind::Compounded && !self.what.is_compounded() {
            Some("Die Zusammensetzung fehlt.")
        } else {
            None
        }
    }
}

/// The sheet being written.
struct Writing {
    patient: PatientId,
    items: Vec<Item>,
    repeats: Option<String>,
    /// Day of the sheet it was taken from.
    since: String,
    /// Changed since it was last saved as a draft.
    dirty: bool,
    saved: Instant,
}

#[derive(Default)]
pub struct RxState {
    writing: Option<Writing>,
    model: Rc<VecModel<RxItem>>,
    earlier: Vec<Sheet>,
    hits: Vec<Product>,
    /// What is on the right side, if it shows the form as it is now. Only
    /// this can be issued.
    ready: Option<SheetPreview>,
    page_pdf: Option<Arc<Vec<u8>>>,
    page_gen: u64,
    timer: slint::Timer,
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut RxState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.rx)),
        _ => None,
    })
}

pub fn wire(ui: &AppWindow) {
    let r = ui.global::<Rx>();
    r.set_papers(model(
        PAPERS
            .iter()
            .map(|(paper, on_a4)| {
                if *on_a4 {
                    format!("{} auf einem A4-Blatt, zum Abschneiden", paper.label())
                } else {
                    paper.label().to_owned()
                }
                .into()
            })
            .collect::<Vec<SharedString>>(),
    ));
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            r.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $($arg:ident),+) => {{
            let w = ui.as_weak();
            r.$set(move |$($arg),+| $f(&w.unwrap(), $($arg),+));
        }};
    }
    on!(on_start, |ui: &AppWindow| start(ui, None));
    on!(on_back, back);
    on!(on_changed, |ui: &AppWindow| {
        show_items(ui);
        changed(ui);
    });
    on!(on_take_earlier, take_earlier, i);
    on!(
        on_search,
        |ui: &AppWindow, q: SharedString| search(ui, &q),
        q
    );
    on!(on_add, add_hit, i);
    on!(on_add_text, add_text, compounded);
    on!(on_remove, remove, i);
    on!(
        on_set_name,
        |ui: &AppWindow, i, text: SharedString| edit(ui, i, |item| item.what.name = text.into()),
        i,
        text
    );
    on!(
        on_set_pzn,
        |ui: &AppWindow, i, text: SharedString| edit(ui, i, |item| item.what.pzn = text.into()),
        i,
        text
    );
    on!(
        on_set_composition,
        |ui: &AppWindow, i, text: SharedString| edit(ui, i, |item| {
            item.what.composition = text.into();
        }),
        i,
        text
    );
    on!(
        on_set_quantity,
        |ui: &AppWindow, i, text: SharedString| {
            edit(ui, i, |item| item.quantity = text.into());
        },
        i,
        text
    );
    on!(on_set_instructions, set_instructions, i, text);
    on!(on_take_new_text, take_new_text, i);
    on!(
        on_note_edited,
        |ui: &AppWindow, text: SharedString| note_edited(ui, &text),
        text
    );
    on!(on_discard, discard);
    on!(on_prepare, prepare);
    on!(on_issue, issue, print);
    on!(
        on_goto_page,
        |ui: &AppWindow, page: i32| show_page(ui, usize::try_from(page - 1).unwrap_or(0)),
        page
    );
    sheets_ui::wire(ui);
}

/// After unlock. Runs inside the app borrow.
pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    ui.global::<Rx>()
        .set_allowed(s.user().role.allows(Permission::WriteClinical));
    sheets_ui::on_unlocked(ui, s);
}

/// Forgets everything (lock).
pub fn clear(ui: &AppWindow) {
    forget(ui);
    ui.global::<Rx>().set_allowed(false);
    sheets_ui::clear(ui);
}

/// Forgets the sheet and what was shown of it. A page still being drawn
/// belongs to it, too, and must never appear under another patient.
fn forget(ui: &AppWindow) {
    with_app(|app| {
        let page_gen = app.rx.page_gen + 1;
        app.rx.timer.stop();
        app.rx = RxState {
            page_gen,
            ..RxState::default()
        };
    });
    let r = ui.global::<Rx>();
    for set in [
        Rx::set_title,
        Rx::set_warnings,
        Rx::set_signer,
        Rx::set_missing,
        Rx::set_info,
        Rx::set_query,
        Rx::set_hits_info,
        Rx::set_note,
        Rx::set_error,
        Rx::set_status,
        Rx::set_confirm,
        Rx::set_page_note,
    ] {
        set(&r, SharedString::new());
    }
    r.set_earlier(ModelRc::default());
    r.set_hits(ModelRc::default());
    r.set_items(ModelRc::default());
    r.set_page_image(slint::Image::default());
    r.set_page(1);
    r.set_pages(0);
    r.set_show_document(false);
    r.set_with_address(false);
}

/// Saves the draft and forgets the sheet. Returns what went wrong.
fn leave(ui: &AppWindow) -> Option<String> {
    let error = flush(ui);
    forget(ui);
    error
}

/// Another page is shown now.
pub fn page_changed(ui: &AppWindow) {
    if ui.get_page() != "rx"
        && with_app(|app| app.rx.writing.is_some())
        && let Some(e) = leave(ui)
    {
        sheets_ui::notice(ui, e, true);
    }
}

/// Back to the card, whose block shows that there is a draft.
fn back(ui: &AppWindow) {
    let patient = with_app(|app| app.rx.writing.as_ref().map(|w| w.patient));
    let error = leave(ui);
    sheets_ui::notice(ui, error.clone().unwrap_or_default(), error.is_some());
    show_card(ui, patient);
}

fn show_card(ui: &AppWindow, patient: Option<PatientId>) {
    if patient.is_some() && patient == patients_ui::current_patient() {
        ui.set_page("card".into());
        patients_ui::scroll_to_end(ui);
        sheets_ui::refresh(ui);
    } else {
        ui.invoke_show_patients();
    }
}

// --- Starting -----------------------------------------------------------------

/// Opens the page for the patient of the card, with the draft if there is
/// one, or else with the sheet `repeat`.
pub fn start(ui: &AppWindow, repeat: Option<&str>) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let lost = leave(ui);
    let result = with_session(|s, state| {
        let earlier = s.sheets(patient, None)?;
        state.earlier = earlier
            .iter()
            .filter(|sheet| sheet.withdrawn.is_none())
            .take(EARLIER)
            .cloned()
            .collect();
        let draft = s.sheet_proposal(patient)?;
        let since = repeat
            .and_then(|id| earlier.iter().find(|sheet| sheet.id == id))
            .map(|sheet| german(sheet.issued_on))
            .unwrap_or_default();
        match repeat {
            // Nothing written is overwritten.
            Some(id) if !draft.resumed => Ok((s.repeat_sheet(patient, id)?, since, false)),
            _ => Ok::<_, AppError>((draft, since, repeat.is_some())),
        }
    });
    let (proposal, since, waiting) = match result {
        Some(Ok(found)) => found,
        Some(Err(e)) => {
            forget(ui);
            return sheets_ui::notice(ui, e.to_string(), true);
        }
        None => return,
    };
    sheets_ui::notice(ui, lost.clone().unwrap_or_default(), lost.is_some());
    let (title, warnings) = patients_ui::card_title();
    let r = ui.global::<Rx>();
    r.set_title(title.into());
    r.set_warnings(warnings.into());
    let taken = repeat.is_some() && !waiting;
    let resumed = proposal.resumed;
    apply(ui, patient, proposal, if waiting { "" } else { &since });
    if waiting {
        r.set_info(
            format!(
                "Für diese Person gibt es noch einen Entwurf. Stellen Sie ihn aus oder verwerfen \
                 Sie ihn, dann lässt sich das Blatt vom {since} wiederholen."
            )
            .into(),
        );
    }
    if !taken && !resumed {
        let rows = with_app(|app| app.rx.earlier.iter().map(earlier_row).collect());
        r.set_earlier(model(rows));
    }
    ui.set_page("rx".into());
    update_preview(ui);
}

/// „Wie am 12.11.2026: Mittel A, Mittel B (Empfehlung)“
fn earlier_row(s: &Sheet) -> SharedString {
    let names = s
        .items
        .iter()
        .map(|i| i.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let kind = match s.kind {
        SheetKind::Prescription => "",
        SheetKind::Recommendation => " (Empfehlung)",
    };
    format!("Wie am {}: {names}{kind}", german(s.issued_on)).into()
}

fn paper_index(d: &SheetDraft) -> i32 {
    let wanted = (d.paper, d.on_a4 && d.paper != Paper::A4);
    PAPERS
        .iter()
        .position(|p| *p == wanted)
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(0)
}

/// Puts a proposal into the form.
fn apply(ui: &AppWindow, patient: PatientId, p: SheetProposal, since: &str) {
    let r = ui.global::<Rx>();
    r.set_kind(match p.draft.kind {
        SheetKind::Prescription => 0,
        SheetKind::Recommendation => 1,
    });
    r.set_paper(paper_index(&p.draft));
    r.set_with_address(p.draft.with_address);
    r.set_note(p.draft.note.clone().into());
    r.set_signer(
        format!(
            "Ausgestellt wird mit dem Datum von heute, {}, im Namen von {}. Unterschreiben Sie \
             das gedruckte Blatt.",
            german(today()),
            p.signer
        )
        .into(),
    );
    r.set_missing(missing_text(&p.missing).into());
    let mut info = Vec::new();
    if p.resumed {
        info.push("Hier geht der gespeicherte Entwurf weiter.".to_owned());
    }
    if !p.withdrawn.is_empty() {
        info.push(format!(
            "Das Blatt vom {since} wurde zurückgezogen: {}",
            p.withdrawn
        ));
    }
    if !p.left_out.is_empty() {
        info.push(format!(
            "Nicht übernommen, weil Sie es nicht mehr anbieten: {}.",
            p.left_out.join("; ")
        ));
    }
    r.set_info(info.join("\n").into());
    let mut items: Vec<Item> = p.draft.items.into_iter().map(Item::new).collect();
    for change in p.changes {
        if let Some(item) = items.get_mut(change.item) {
            item.change = Some(change);
        }
    }
    with_app(|app| {
        app.rx.writing = Some(Writing {
            patient,
            items,
            repeats: p.draft.repeats,
            since: since.to_owned(),
            dirty: false,
            saved: Instant::now(),
        });
        r.set_items(app.rx.model.clone().into());
    });
    rebuild_items(ui);
}

/// What is missing about the practice, and where to add it.
fn missing_text(missing: &[&str]) -> String {
    if missing.is_empty() {
        return String::new();
    }
    let places: Vec<String> = missing
        .iter()
        .map(|what| {
            let place = match *what {
                "Berufsbezeichnung" => " (unter „Benutzer“)",
                "Telefonnummer der Praxis" => " (unter „Datenschutz“)",
                "Anschrift der Praxis" => " (unter „Rechnungen“, „Angaben“)",
                w if w.contains("Patient") => " (in den Stammdaten)",
                _ => "",
            };
            format!("{what}{place}")
        })
        .collect();
    format!(
        "Zum Ausstellen fehlt noch: {}. Angaben zur Praxis trägt die Inhaberin oder der Inhaber ein.",
        places.join(", ")
    )
}

fn take_earlier(ui: &AppWindow, i: i32) {
    let found = with_app(|app| {
        let sheet = app.rx.earlier.get(usize::try_from(i).ok()?)?;
        let patient = app.rx.writing.as_ref()?.patient;
        Some((patient, sheet.id.clone(), german(sheet.issued_on)))
    });
    let Some((patient, id, since)) = found else {
        return;
    };
    match with_session(|s, _| s.repeat_sheet(patient, &id)) {
        Some(Ok(proposal)) => {
            apply(ui, patient, proposal, &since);
            let r = ui.global::<Rx>();
            r.set_earlier(ModelRc::default());
            focus_search(ui);
            mark_dirty();
            // At once: Strg+Enter may follow right away.
            show_now(ui);
        }
        Some(Err(e)) => ui.global::<Rx>().set_error(e.to_string().into()),
        None => {}
    }
}

fn focus_search(ui: &AppWindow) {
    let r = ui.global::<Rx>();
    r.set_focus_search(r.get_focus_search() + 1);
}

// --- Items --------------------------------------------------------------------

fn sheet_kind(ui: &AppWindow) -> SheetKind {
    if ui.global::<Rx>().get_kind() == 1 {
        SheetKind::Recommendation
    } else {
        SheetKind::Prescription
    }
}

fn item_row(item: &Item, found: &[Hint], since: &str) -> RxItem {
    let i = &item.what;
    let texts = |blocks: bool| {
        found
            .iter()
            .filter(|h| h.blocks() == blocks)
            .map(|h| h.label())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut info = Vec::new();
    if item.kind == Kind::Listed {
        if !i.maker.is_empty() {
            info.push(i.maker.clone());
        }
        if !i.pzn.is_empty() {
            info.push(format!("PZN {}", i.pzn));
        }
        info.push(products_ui::supply_text(i.supply).to_owned());
    }
    let change = item.change.as_ref();
    RxItem {
        title: i.title().into(),
        info: info.join(" · ").into(),
        kind: match item.kind {
            Kind::Listed => 0,
            Kind::Free => 1,
            Kind::Compounded => 2,
        },
        name: i.name.clone().into(),
        pzn: i.pzn.clone().into(),
        composition: i.composition.clone().into(),
        quantity: item.quantity.clone().into(),
        instructions: i.instructions.clone().into(),
        refusal: texts(true).into(),
        hint: texts(false).into(),
        change: change
            .map(|c| {
                let since = if since.is_empty() {
                    String::new()
                } else {
                    format!(" seit dem {since}")
                };
                format!(
                    "In der Produktliste{since} geändert: {}.",
                    c.fields.join(", ")
                )
            })
            .unwrap_or_default()
            .into(),
        new_text: change
            .and_then(|c| c.new_instructions.clone())
            .unwrap_or_default()
            .into(),
        focus: false,
    }
}

fn item_rows(kind: SheetKind, w: &Writing) -> Vec<RxItem> {
    let data: Vec<SheetItem> = w.items.iter().map(Item::data).collect();
    let mut found = vec![Vec::new(); data.len()];
    for (i, hint) in hints(kind, &data) {
        found[i].push(hint);
    }
    w.items
        .iter()
        .zip(&mut found)
        .map(|(item, found)| {
            // A Rezeptur has no package to look at, also while it is empty.
            if item.kind == Kind::Compounded {
                found.retain(|h| *h != Hint::SupplyUnknown);
            }
            item_row(item, found, &w.since)
        })
        .collect()
}

/// Shows the items anew; whatever had the focus loses it.
fn rebuild_items(ui: &AppWindow) {
    let kind = sheet_kind(ui);
    with_app(|app| {
        if let Some(w) = &app.rx.writing {
            app.rx.model.set_vec(item_rows(kind, w));
        }
    });
}

/// Brings hints and texts up to date. Rows are changed in place: replacing
/// them would take the focus out of the field being typed in.
fn show_items(ui: &AppWindow) {
    let kind = sheet_kind(ui);
    with_app(|app| {
        if let Some(w) = &app.rx.writing {
            for (i, row) in item_rows(kind, w).into_iter().enumerate() {
                if app.rx.model.row_data(i).as_ref() != Some(&row) {
                    app.rx.model.set_row_data(i, row);
                }
            }
        }
    });
}

fn edit(ui: &AppWindow, i: i32, f: impl FnOnce(&mut Item)) {
    let found = with_app(|app| {
        let items = &mut app.rx.writing.as_mut()?.items;
        items.get_mut(usize::try_from(i).ok()?).map(f)
    });
    if found.is_some() {
        show_items(ui);
        changed(ui);
    }
}

/// `#kürzel` while typing, as on the card. Returns the text to show instead,
/// or nothing.
fn expanded(text: &str) -> Option<String> {
    with_session(|s, _| s.expand_snippet_while_typing(text)).flatten()
}

fn set_instructions(ui: &AppWindow, i: i32, text: SharedString) -> SharedString {
    let new = expanded(&text);
    let shown = new.clone().unwrap_or_default();
    edit(ui, i, |item| {
        item.what.instructions = new.unwrap_or_else(|| text.into());
    });
    shown.into()
}

fn note_edited(ui: &AppWindow, text: &str) {
    if let Some(new) = expanded(text) {
        ui.global::<Rx>().set_note(new.into());
    }
    changed(ui);
}

/// Takes the intake text the list has now. The old one was chosen for this
/// patient, so it stays until somebody asks for this.
fn take_new_text(ui: &AppWindow, i: i32) {
    let done = with_app(|app| {
        let items = &mut app.rx.writing.as_mut()?.items;
        let item = items.get_mut(usize::try_from(i).ok()?)?;
        item.what.instructions = item.change.as_mut()?.new_instructions.take()?;
        Some(())
    });
    if done.is_some() {
        rebuild_items(ui);
        focus_search(ui);
        changed(ui);
    }
}

fn search(ui: &AppWindow, q: &str) {
    let r = ui.global::<Rx>();
    let result = with_session(|s, state| {
        state.hits = if q.trim().is_empty() {
            Vec::new()
        } else {
            s.search_products(q, HIT_LIMIT)?
        };
        Ok::<_, AppError>(
            state
                .hits
                .iter()
                .map(|p| {
                    let item = SheetItem::from_product(&p.id, p.version, &p.data);
                    RxHit {
                        title: item.title().into(),
                        info: item_row(&Item::new(item), &[], "").info,
                    }
                })
                .collect::<Vec<_>>(),
        )
    });
    match result {
        Some(Ok(rows)) => {
            r.set_hits_info(
                if rows.is_empty() && !q.trim().is_empty() {
                    "Nicht in der Produktliste. „+ Freitext“ übernimmt, was Sie getippt haben."
                } else {
                    ""
                }
                .into(),
            );
            r.set_hits(model(rows));
        }
        Some(Err(e)) => r.set_error(e.to_string().into()),
        None => {}
    }
}

/// Adds an item and moves to its first field.
fn add(ui: &AppWindow, item: Item) {
    let kind = sheet_kind(ui);
    let added = with_app(|app| {
        let w = app.rx.writing.as_mut()?;
        w.items.push(item);
        let mut row = item_rows(kind, w).pop()?;
        row.focus = true;
        app.rx.model.push(row);
        app.rx.hits.clear();
        Some(())
    });
    if added.is_none() {
        return;
    }
    let r = ui.global::<Rx>();
    r.set_query("".into());
    r.set_hits(ModelRc::default());
    r.set_hits_info("".into());
    r.set_earlier(ModelRc::default());
    changed(ui);
}

fn add_hit(ui: &AppWindow, i: i32) {
    let product = with_app(|app| {
        let i = usize::try_from(i).ok()?;
        app.rx.hits.get(i).cloned()
    });
    if let Some(p) = product {
        add(
            ui,
            Item::new(SheetItem::from_product(&p.id, p.version, &p.data)),
        );
    }
}

/// Something that is not in the list. What was typed into the search becomes
/// its name.
fn add_text(ui: &AppWindow, compounded: bool) {
    let name = ui.global::<Rx>().get_query().trim().to_owned();
    let mut item = Item::new(SheetItem {
        name,
        quantity: Some(1),
        ..SheetItem::default()
    });
    if compounded {
        item.kind = Kind::Compounded;
    }
    add(ui, item);
}

fn remove(ui: &AppWindow, i: i32) {
    let removed = with_app(|app| {
        let w = app.rx.writing.as_mut()?;
        let i = usize::try_from(i).ok().filter(|i| *i < w.items.len())?;
        w.items.remove(i);
        app.rx.model.remove(i);
        Some(())
    });
    if removed.is_some() {
        focus_search(ui);
        changed(ui);
    }
}

// --- Draft and preview --------------------------------------------------------

/// The sheet as it is on the screen, and what keeps it from being complete.
fn draft(ui: &AppWindow) -> Option<(PatientId, SheetDraft, Option<String>)> {
    let r = ui.global::<Rx>();
    let kind = sheet_kind(ui);
    let (paper, on_a4) = usize::try_from(r.get_paper())
        .ok()
        .and_then(|i| PAPERS.get(i))
        .copied()
        .unwrap_or_default();
    with_app(|app| {
        let w = app.rx.writing.as_ref()?;
        let problem = (1..)
            .zip(&w.items)
            .find_map(|(no, i)| i.problem().map(|p| format!("Mittel {no}: {p}")));
        let draft = SheetDraft {
            kind,
            paper,
            on_a4,
            with_address: r.get_with_address() && kind == SheetKind::Prescription,
            items: w.items.iter().map(Item::data).collect(),
            note: r.get_note().into(),
            repeats: w.repeats.clone(),
        };
        Some((w.patient, draft, problem))
    })
}

fn mark_dirty() {
    with_app(|app| {
        if let Some(w) = &mut app.rx.writing {
            w.dirty = true;
        }
    });
}

/// Something on the form changed: save and show it after a pause.
fn changed(ui: &AppWindow) {
    let r = ui.global::<Rx>();
    r.set_confirm("".into());
    r.set_status("".into());
    mark_dirty();
    let weak = ui.as_weak();
    let (first, overdue) = with_app(|app| {
        // The picture on the right shows something else now.
        app.rx.ready = None;
        app.rx.page_gen += 1;
        app.rx
            .timer
            .start(slint::TimerMode::SingleShot, PREVIEW_DELAY, move || {
                if let Some(ui) = weak.upgrade() {
                    show_now(&ui);
                }
            });
        let w = app.rx.writing.as_ref();
        (
            app.rx.page_pdf.is_none() && w.is_some_and(|w| !w.items.is_empty()),
            w.is_some_and(|w| w.saved.elapsed() > DRAFT_INTERVAL),
        )
    });
    if first {
        r.set_page_note(DRAWING.into());
    }
    if overdue {
        flush(ui);
    }
}

/// Saves the draft and shows the sheet as it is now.
fn show_now(ui: &AppWindow) {
    with_app(|app| app.rx.timer.stop());
    flush(ui);
    update_preview(ui);
}

/// Saves the draft if it was changed. Also before locking and closing:
/// nothing typed is lost. Returns what went wrong.
pub fn flush(ui: &AppWindow) -> Option<String> {
    let dirty = with_app(|app| {
        let w = app.rx.writing.as_mut()?;
        w.saved = Instant::now();
        w.dirty.then_some(())
    });
    dirty?;
    let (patient, draft, _) = draft(ui)?;
    // Without a session (busy elsewhere) it stays unsaved and is tried again.
    let result = with_session(|s, state| {
        s.save_sheet_draft(patient, &draft)?;
        if let Some(w) = &mut state.writing {
            w.dirty = false;
        }
        Ok::<_, AppError>(())
    });
    let e = result?.err()?;
    ui.global::<Rx>().set_error(e.to_string().into());
    Some(format!("Der Entwurf wurde nicht gespeichert: {e}"))
}

const DRAWING: &str = "Die Vorschau wird erstellt …";

/// Nothing to look at, for this reason.
fn no_page(ui: &AppWindow, note: &str) {
    with_app(|app| {
        app.rx.ready = None;
        app.rx.page_pdf = None;
        app.rx.page_gen += 1;
    });
    let r = ui.global::<Rx>();
    r.set_page_image(slint::Image::default());
    r.set_page(1);
    r.set_pages(0);
    r.set_page_note(note.into());
}

fn update_preview(ui: &AppWindow) {
    let Some((patient, draft, problem)) = draft(ui) else {
        return;
    };
    let r = ui.global::<Rx>();
    if draft.items.is_empty() {
        r.set_error("".into());
        return no_page(
            ui,
            "Hier erscheint das Blatt, sobald ein Mittel darauf steht.",
        );
    }
    let result = match problem {
        Some(problem) => Err(problem),
        None => match with_session(|s, _| s.preview_sheet(patient, &draft)) {
            Some(result) => result.map_err(|e| e.to_string()),
            None => return,
        },
    };
    match result {
        Ok(sheet) => {
            r.set_error("".into());
            if with_app(|app| app.rx.page_pdf.is_none()) {
                r.set_page_note(DRAWING.into());
            }
            let page = usize::try_from(r.get_page() - 1).unwrap_or(0);
            render_preview(ui, sheet, page);
        }
        Err(e) => {
            r.set_error(e.into());
            no_page(ui, "Keine Vorschau: Unten steht, was fehlt.");
        }
    }
}

type Rendered = Result<(Arc<Vec<u8>>, preview::PageImage), String>;

fn render_page(pdf: Arc<Vec<u8>>, index: usize) -> Rendered {
    let page = preview::render_pdf_page(&pdf, index, PAGE_SIZE).map_err(|e| e.to_string())?;
    Ok((pdf, page))
}

fn next_page_gen() -> u64 {
    with_app(|app| {
        app.rx.page_gen += 1;
        app.rx.page_gen
    })
}

fn render_preview(ui: &AppWindow, sheet: SheetPreview, page: usize) {
    let generation = next_page_gen();
    let weak = ui.as_weak();
    crate::background(
        move || {
            let result = sheet.pdf().map_err(|e| e.to_string()).and_then(|pdf| {
                let pdf = Arc::new(pdf);
                // The page shown before may be gone now.
                render_page(pdf.clone(), page)
                    .map(|r| (page, r))
                    .or_else(|_| render_page(pdf, 0).map(|r| (0, r)))
            });
            (sheet, result)
        },
        move |(sheet, result)| {
            let Some(ui) = weak.upgrade() else { return };
            match result {
                Ok((page, rendered)) => {
                    page_ready(&ui, generation, page, Ok(rendered), Some(sheet));
                }
                Err(e) => page_ready(&ui, generation, 0, Err(e), None),
            }
        },
    );
}

/// Puts a finished page on the screen, unless something newer was asked for
/// or another sheet is being written.
fn page_ready(
    ui: &AppWindow,
    generation: u64,
    index: usize,
    result: Rendered,
    sheet: Option<SheetPreview>,
) {
    if with_app(|app| app.rx.page_gen) != generation {
        return;
    }
    let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    match result {
        Ok((pdf, page)) => {
            with_app(|app| {
                app.rx.page_pdf = Some(pdf);
                if sheet.is_some() {
                    app.rx.ready = sheet;
                }
            });
            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                &page.rgba,
                page.width,
                page.height,
            );
            let r = ui.global::<Rx>();
            r.set_page_image(slint::Image::from_rgba8(buf));
            r.set_pages(count(page.page_count));
            r.set_page(count(index + 1));
            r.set_page_note("".into());
        }
        Err(e) => {
            ui.global::<Rx>().set_error(e.into());
            no_page(ui, "Die Vorschau ließ sich nicht erstellen.");
        }
    }
}

/// The document on the right side.
#[cfg(test)]
pub fn document_on_screen() -> Option<Arc<Vec<u8>>> {
    with_app(|app| app.rx.page_pdf.clone())
}

/// Whether what is on the right side can be issued.
#[cfg(test)]
pub fn is_ready() -> bool {
    with_app(|app| app.rx.ready.is_some())
}

fn show_page(ui: &AppWindow, index: usize) {
    let Some(pdf) = with_app(|app| app.rx.page_pdf.clone()) else {
        return;
    };
    // The same sheet: what can be issued stays.
    let generation = next_page_gen();
    let weak = ui.as_weak();
    crate::background(
        move || render_page(pdf, index),
        move |result| {
            if let Some(ui) = weak.upgrade() {
                page_ready(&ui, generation, index, result, None);
            }
        },
    );
}

// --- Issuing --------------------------------------------------------------------

/// Makes sure that the preview is on its way.
fn prepare(ui: &AppWindow) {
    let r = ui.global::<Rx>();
    if with_app(|app| app.rx.ready.is_none()) {
        show_now(ui);
    }
    if r.get_error().is_empty() {
        r.set_status("Bitte ansehen und dann ausstellen.".into());
    }
}

/// „Mittel 1: Der Einnahmetext fehlt.“ for everything that is still open.
fn open_hints(d: &SheetDraft) -> String {
    hints(d.kind, &d.items)
        .into_iter()
        .map(|(i, hint)| format!("Mittel {}: {}", i + 1, hint.label()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn issue(ui: &AppWindow, print: bool) {
    let r = ui.global::<Rx>();
    let found = with_app(|app| {
        let w = app.rx.writing.as_ref()?;
        Some((w.patient, w.items.is_empty(), app.rx.ready.clone()))
    });
    let (patient, sheet) = match found {
        Some((patient, _, Some(sheet))) => (patient, sheet),
        // Only what was seen can be issued: show it first.
        Some((_, false, None)) => {
            show_now(ui);
            if r.get_error().is_empty() {
                r.set_status(
                    "Die Vorschau zeigt gleich den neuen Stand. Bitte ansehen und dann noch \
                     einmal ausstellen."
                        .into(),
                );
            }
            return;
        }
        Some((_, true, _)) => {
            return r.set_status("Auf dem Blatt steht noch nichts.".into());
        }
        None => return,
    };
    let open = open_hints(sheet.draft());
    if !open.is_empty() && r.get_confirm().is_empty() {
        r.set_status("".into());
        return r.set_confirm(format!("Bitte prüfen, bevor Sie ausstellen:\n{open}").into());
    }
    r.set_confirm("".into());
    let result = with_session(|s, _| {
        let issued = s.issue_sheet(&sheet)?;
        // What follows cannot undo it.
        let entry = s
            .timeline_since(patient, issued.entry_id)
            .ok()
            .and_then(|list| list.into_iter().find(|e| e.id == issued.entry_id));
        let pdf = print.then(|| s.sheet_document(&issued.id));
        Ok::<_, AppError>((entry, pdf))
    });
    match result {
        Some(Ok((entry, pdf))) => issued(ui, patient, entry, pdf),
        Some(Err(e)) => {
            // A product or the day has changed: show how it would be now.
            show_now(ui);
            if r.get_error().is_empty() {
                r.set_status(e.to_string().into());
            }
        }
        None => {}
    }
}

fn issued(
    ui: &AppWindow,
    patient: PatientId,
    entry: Option<TimelineEntry>,
    pdf: Option<Result<Vec<u8>, AppError>>,
) {
    forget(ui);
    if let Some(entry) = entry
        && patients_ui::current_patient() == Some(patient)
    {
        patients_ui::append_entry(ui, entry);
    }
    let mut text = "Ausgestellt.".to_owned();
    let printed = pdf.map(|pdf| {
        pdf.map_err(|e| e.to_string())
            .and_then(|pdf| crate::printing::print_pdf(&pdf))
    });
    let failed = matches!(printed, Some(Err(_)));
    match printed {
        Some(Ok(())) => {
            text = format!("{text} {PRINTING}");
        }
        Some(Err(e)) => {
            text = format!(
                "{text} Es ließ sich aber nicht drucken: {e}. Links unter „Rezepte“ können Sie es \
                 erneut drucken."
            );
        }
        None => {}
    }
    sheets_ui::notice(ui, text, failed);
    show_card(ui, Some(patient));
}

/// Shorter than [`crate::printing::NOTE`]: it stands in a narrow column.
pub const PRINTING: &str = "Beim Drucken bitte „Tatsächliche Größe“ wählen und danach das \
                            PDF-Programm schließen.";

fn discard(ui: &AppWindow) {
    let patient = with_app(|app| app.rx.writing.take().map(|w| w.patient));
    let Some(patient) = patient else { return };
    let result = with_session(|s, _| s.delete_sheet_draft(patient));
    forget(ui);
    let error = result.and_then(Result::err).map(|e| e.to_string());
    sheets_ui::notice(ui, error.clone().unwrap_or_default(), error.is_some());
    show_card(ui, Some(patient));
}

#[cfg(test)]
mod tests {
    use openprax_domain::prescription::ProductRef;
    use openprax_domain::product::Supply;

    use super::*;

    #[test]
    fn every_paper_can_be_chosen_and_comes_back() {
        for (i, (paper, on_a4)) in PAPERS.into_iter().enumerate() {
            let d = SheetDraft {
                paper,
                on_a4,
                ..SheetDraft::default()
            };
            assert_eq!(usize::try_from(paper_index(&d)).unwrap(), i);
        }
        // A4 on A4 is just A4.
        let d = SheetDraft {
            paper: Paper::A4,
            on_a4: true,
            ..SheetDraft::default()
        };
        assert_eq!(
            PAPERS[usize::try_from(paper_index(&d)).unwrap()].0,
            Paper::A4
        );
    }

    #[test]
    fn typed_quantities_and_empty_rezepturen_are_noticed() {
        let mut item = Item::new(SheetItem {
            name: "Mittel A".into(),
            quantity: Some(2),
            ..SheetItem::default()
        });
        assert_eq!((item.kind, item.problem()), (Kind::Free, None));
        assert_eq!(item.data().quantity, Some(2));
        for (typed, ok) in [("", true), (" 3 ", true), ("1,5", false), ("x", false)] {
            item.quantity = typed.into();
            assert_eq!(item.problem().is_none(), ok, "{typed}");
        }
        item.quantity = "1".into();
        item.kind = Kind::Compounded;
        assert!(item.problem().unwrap().contains("Zusammensetzung"));
        item.what.composition = "Zinkoxid 10 g".into();
        assert_eq!(item.problem(), None);
        assert_eq!(Item::new(item.data()).kind, Kind::Compounded);
    }

    #[test]
    fn a_row_says_what_changed_and_what_blocks() {
        let mut item = Item::new(SheetItem {
            product: Some(ProductRef {
                id: "p".into(),
                version: 1,
            }),
            name: "Mittel A".into(),
            pzn: "01234562".into(),
            supply: Supply::Rx,
            ..SheetItem::default()
        });
        item.change = Some(ItemChange {
            item: 0,
            fields: vec!["Packung", "Einnahmetext"],
            new_instructions: Some("2 x täglich".into()),
        });
        let row = item_row(
            &item,
            &[Hint::PrescriptionOnly, Hint::NoInstructions],
            "12.11.2026",
        );
        assert_eq!(row.info, "PZN 01234562 · verschreibungspflichtig");
        assert!(row.refusal.contains("§ 48 AMG") && !row.refusal.contains("Einnahmetext"));
        assert!(row.hint.contains("Einnahmetext"));
        assert_eq!(
            row.change,
            "In der Produktliste seit dem 12.11.2026 geändert: Packung, Einnahmetext."
        );
        assert_eq!(row.new_text, "2 x täglich");
    }

    #[test]
    fn what_is_missing_says_where_to_add_it() {
        assert_eq!(missing_text(&[]), "");
        let text = missing_text(&["Telefonnummer der Praxis", "Berufsbezeichnung"]);
        assert!(text.contains("Telefonnummer der Praxis (unter „Datenschutz“)"));
        assert!(text.contains("Berufsbezeichnung (unter „Benutzer“)"));
    }
}
