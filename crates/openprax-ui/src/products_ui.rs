//! Page „Produkte“ (P6-10, P6-14, P6-15): the practice's own list, who got
//! something of a batch, and whether anything is sold. Files are in
//! `product_file_ui.rs`.

use openprax_app::{
    AppError, BatchHit, BatchHits, BatchUse, Product, ProductVersion, Session, today,
};
use openprax_domain::billing::VatKind;
use openprax_domain::patient::search_key;
use openprax_domain::prescription::Hint;
use openprax_domain::product::{ProductData, SalePrice, Supply, pzn_is_plausible};
use openprax_domain::{Cents, Permission, UserId};
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::billing_ui::model;
use crate::patients_ui::local_day;
use crate::services_ui::german;
use crate::{AppWindow, BatchRow, Phase, ProductRow, Products, product_file_ui, with_app};

/// Rows that are shown at once where there can be very many.
pub const SHOWN: usize = 200;

const UNSAVED: &str =
    "Diese Änderungen sind noch nicht gespeichert. Bitte „Speichern“ oder „Abbrechen“.";

/// A sale is taxed, one way or the other (REQ-RX-15).
pub const SALE_VAT: [VatKind; 2] = [VatKind::Standard, VatKind::Reduced];

#[derive(Default)]
pub struct ProductsState {
    /// Everything, also what is not offered any more.
    list: Vec<Product>,
    /// The rows on the screen, as indexes into `list`.
    shown: Vec<usize>,
    /// The product in the form; `None` is a new one.
    open: Option<Product>,
    /// The form as it was opened.
    before: Form,
    /// What was typed when the practice was locked.
    kept: Option<Kept>,
    hits: Vec<BatchHit>,
    pub file: product_file_ui::FileState,
}

/// An unsaved form over locking. It names no patient, so it may wait in
/// memory, but only for the account that wrote it.
struct Kept {
    user: UserId,
    /// The page was open, too.
    on_page: bool,
    open: Option<Product>,
    before: Form,
    form: Form,
}

/// What stands in the form.
#[derive(Debug, Clone, Default, PartialEq)]
struct Form {
    data: ProductData,
    price: String,
    vat: i32,
}

pub fn with_session<R>(f: impl FnOnce(&mut Session, &mut ProductsState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.products)),
        _ => None,
    })
}

pub fn message(ui: &AppWindow, text: impl Into<SharedString>, error: bool) {
    let p = ui.global::<Products>();
    p.set_message(text.into());
    p.set_message_is_error(error);
}

pub fn wire(ui: &AppWindow) {
    let p = ui.global::<Products>();
    p.set_supply_labels(model(
        Supply::ALL
            .iter()
            .map(|s| s.label().into())
            .collect::<Vec<SharedString>>(),
    ));
    p.set_vat_labels(model(
        SALE_VAT
            .iter()
            .map(|v| format!("{} %", v.percent(today())).into())
            .collect::<Vec<SharedString>>(),
    ));
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            p.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $arg:ident) => {{
            let w = ui.as_weak();
            p.$set(move |$arg| $f(&w.unwrap(), $arg));
        }};
    }
    on!(on_load, load);
    on!(
        on_show,
        |ui: &AppWindow, view: SharedString| show(ui, &view),
        view
    );
    on!(on_refresh, show_rows);
    on!(on_open, open_row, i);
    on!(on_start_new, |ui: &AppWindow| {
        if !unsaved(ui) {
            open_form(ui, None);
        }
    });
    on!(on_form_edited, form_edited);
    on!(on_save, save);
    on!(on_close_form, close_form);
    on!(on_show_history, toggle_history);
    on!(on_search_batch, search_batch);
    on!(on_show_all_hits, show_all_hits);
    on!(on_open_hit, open_hit, i);
    on!(on_set_selling, set_selling, yes);
    product_file_ui::wire(ui);
}

/// After unlock. Runs inside the app borrow.
pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    let role = s.user().role;
    let p = ui.global::<Products>();
    p.set_allowed(role.allows(Permission::ReadClinical) || role.allows(Permission::RecordServices));
    p.set_can_edit(role.allows(Permission::WriteClinical));
    p.set_can_price(role.allows(Permission::Billing));
    p.set_can_manage(role.allows(Permission::ManagePractice));
    p.set_can_search_batch(role.allows(Permission::ReadClinical));
    p.set_selling(s.sells_products().unwrap_or(false));
}

/// Before locking: what was typed and not saved is kept for this account.
/// The page itself forgets it with everything else.
pub fn keep(ui: &AppWindow) {
    let p = ui.global::<Products>();
    if !p.get_form_open() {
        return;
    }
    let (form, on_page) = (read(&p), ui.get_page() == "products");
    with_session(|s, state| {
        state.kept = (form != state.before).then(|| Kept {
            user: s.user().id,
            on_page,
            open: state.open.clone(),
            before: state.before.clone(),
            form,
        });
    });
}

/// After unlocking: puts back what [`keep`] has kept, or drops it for good if
/// somebody else has logged in.
pub fn restore(ui: &AppWindow) {
    let p = ui.global::<Products>();
    let kept = with_session(|s, state| state.kept.take().filter(|k| k.user == s.user().id));
    let Some(kept) = kept.flatten().filter(|_| p.get_allowed()) else {
        return;
    };
    fill(&p, &kept.form);
    p.set_form_new(kept.open.is_none());
    with_app(|app| {
        app.products.open = kept.open;
        app.products.before = kept.before;
    });
    form_edited(ui);
    p.set_form_error(UNSAVED.into());
    p.set_form_open(true);
    if kept.on_page {
        load(ui);
    }
}

/// Forgets everything (lock) but what waits for the same account.
pub fn clear(ui: &AppWindow) {
    with_app(|app| {
        app.products = ProductsState {
            kept: app.products.kept.take(),
            ..ProductsState::default()
        };
    });
    let p = ui.global::<Products>();
    for set in [
        Products::set_allowed,
        Products::set_can_edit,
        Products::set_can_price,
        Products::set_can_manage,
        Products::set_can_search_batch,
        Products::set_selling,
        Products::set_only_unknown,
    ] {
        set(&p, false);
    }
    p.set_only_active(true);
    p.set_query("".into());
    p.set_rows(ModelRc::default());
    p.set_summary("".into());
    forget_form(&p);
    leave_tool(ui);
    p.set_view("list".into());
    message(ui, "", false);
}

fn forget_form(p: &Products<'_>) {
    p.set_form_open(false);
    fill(p, &Form::default());
    p.set_form_error("".into());
    p.set_form_hint("".into());
    p.set_no_price("".into());
    p.set_history(ModelRc::default());
    p.set_history_open(false);
}

/// Forgets what the views beside the list showed: names and a whole file.
fn leave_tool(ui: &AppWindow) {
    with_app(|app| app.products.hits = Vec::new());
    let p = ui.global::<Products>();
    p.set_batch("".into());
    forget_hits(&p);
    product_file_ui::clear(ui);
}

/// Opens the page.
fn load(ui: &AppWindow) {
    if !ui.global::<Products>().get_allowed() {
        return;
    }
    show(ui, "list");
    ui.set_page("products".into());
}

fn show(ui: &AppWindow, view: &str) {
    if view != "list" && unsaved(ui) {
        return;
    }
    leave_tool(ui);
    message(ui, "", false);
    let p = ui.global::<Products>();
    match view {
        "list" => reload(ui),
        "export" => product_file_ui::propose_export(ui),
        _ => {}
    }
    p.set_view(view.into());
}

// --- List -------------------------------------------------------------------

/// Reads the list again.
fn reload(ui: &AppWindow) {
    let result = with_session(|s, state| {
        state.list = s.products(true)?;
        s.sells_products()
    });
    match result {
        Some(Ok(selling)) => {
            ui.global::<Products>().set_selling(selling);
            show_rows(ui);
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

/// Whether every word is somewhere in the product, or begins its PZN. Like
/// `Store::search_products`, but also for products that are switched off.
fn fits(words: &[&str], d: &ProductData) -> bool {
    if words.is_empty() {
        return true;
    }
    let text = search_key(&format!("{} {} {} {}", d.name, d.maker, d.form, d.package));
    let short = d.pzn.trim_start_matches('0');
    words
        .iter()
        .all(|w| text.contains(w) || d.pzn.starts_with(w) || short.starts_with(w))
}

/// „Abgabe“ where nothing else says what „unbekannt“ is about.
pub fn supply_text(supply: Supply) -> &'static str {
    match supply {
        Supply::Unknown => "Abgabe unbekannt",
        other => other.label(),
    }
}

/// „Tropfen, 50 ml · PZN 01234567 · apothekenpflichtig“
fn info(d: &ProductData) -> String {
    let what = [&d.form, &d.package]
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let pzn = if d.pzn.is_empty() {
        String::new()
    } else {
        format!("PZN {}", d.pzn)
    };
    [what.as_str(), &pzn, supply_text(d.supply)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn show_rows(ui: &AppWindow) {
    let p = ui.global::<Products>();
    let query = search_key(&p.get_query());
    let words: Vec<&str> = query.split(' ').filter(|w| !w.is_empty()).collect();
    let (only_active, only_unknown, selling) = (
        p.get_only_active(),
        p.get_only_unknown(),
        p.get_selling() && p.get_can_price(),
    );
    let (rows, all) = with_app(|app| {
        let state = &mut app.products;
        state.shown = (0..state.list.len())
            .filter(|&i| {
                let d = &state.list[i].data;
                (d.active || !only_active)
                    && (d.supply == Supply::Unknown || !only_unknown)
                    && fits(&words, d)
            })
            .collect();
        let rows: Vec<ProductRow> = state
            .shown
            .iter()
            .map(|&i| {
                let product = &state.list[i];
                ProductRow {
                    name: product.data.name.clone().into(),
                    info: info(&product.data).into(),
                    price: product
                        .price
                        .filter(|_| selling)
                        .map(|price| price.amount.to_string())
                        .unwrap_or_default()
                        .into(),
                    active: product.data.active,
                }
            })
            .collect();
        (rows, state.list.len())
    });
    p.set_summary(
        match (rows.len(), all) {
            (_, 0) if p.get_can_edit() => {
                "Noch leer. Legen Sie die Mittel an, die Sie aufschreiben oder empfehlen. Sie \
                 können auch beim Schreiben eines Rezepts freien Text verwenden."
                    .to_owned()
            }
            (_, 0) => "Noch leer.".to_owned(),
            (0, _) => "Nichts gefunden.".to_owned(),
            (1, _) => "Ein Produkt".to_owned(),
            (n, _) => format!("{n} Produkte"),
        }
        .into(),
    );
    p.set_rows(model(rows));
}

fn open_row(ui: &AppWindow, i: i32) {
    if unsaved(ui) {
        return;
    }
    let found = with_app(|app| {
        let i = app.products.shown.get(usize::try_from(i).ok()?)?;
        app.products.list.get(*i).cloned()
    });
    if found.is_some() {
        open_form(ui, found);
    }
}

// --- Form -------------------------------------------------------------------

fn index(i: usize) -> i32 {
    i32::try_from(i).unwrap_or(0)
}

fn supply_at(i: i32) -> Supply {
    usize::try_from(i)
        .ok()
        .and_then(|i| Supply::ALL.get(i))
        .copied()
        .unwrap_or_default()
}

fn fill(p: &Products<'_>, f: &Form) {
    let d = &f.data;
    p.set_name(d.name.clone().into());
    p.set_pzn(d.pzn.clone().into());
    p.set_maker(d.maker.clone().into());
    p.set_form(d.form.clone().into());
    p.set_package(d.package.clone().into());
    p.set_instructions(d.instructions.clone().into());
    p.set_active(d.active);
    p.set_supply(index(
        Supply::ALL.iter().position(|s| *s == d.supply).unwrap_or(0),
    ));
    p.set_price(f.price.clone().into());
    p.set_vat(f.vat);
}

fn read(p: &Products<'_>) -> Form {
    Form {
        data: ProductData {
            name: p.get_name().into(),
            pzn: p.get_pzn().into(),
            maker: p.get_maker().into(),
            form: p.get_form().into(),
            package: p.get_package().into(),
            supply: supply_at(p.get_supply()),
            instructions: p.get_instructions().into(),
            active: p.get_active(),
        },
        price: p.get_price().into(),
        vat: p.get_vat(),
    }
}

/// Whether the open form holds something that would be lost. Then it says so,
/// and whatever was about to happen has to wait.
fn unsaved(ui: &AppWindow) -> bool {
    let p = ui.global::<Products>();
    let unsaved = p.get_form_open() && read(&p) != with_app(|app| app.products.before.clone());
    if unsaved {
        p.set_view("list".into());
        p.set_form_error(UNSAVED.into());
    }
    unsaved
}

fn open_form(ui: &AppWindow, product: Option<Product>) {
    let p = ui.global::<Products>();
    let form = product.as_ref().map_or_else(
        || Form {
            data: ProductData {
                active: true,
                ..ProductData::default()
            },
            ..Form::default()
        },
        |product| Form {
            data: product.data.clone(),
            price: product
                .price
                .map(|price| price.amount.plain())
                .unwrap_or_default(),
            vat: product
                .price
                .and_then(|price| SALE_VAT.iter().position(|v| *v == price.vat))
                .map_or(0, index),
        },
    );
    message(ui, "", false);
    // Gone for a moment, so that the new form starts at its top with the
    // focus where it belongs.
    p.set_form_open(false);
    p.set_form_new(product.is_none());
    p.set_form_error("".into());
    p.set_history_open(false);
    p.set_history(ModelRc::default());
    fill(&p, &form);
    with_app(|app| {
        app.products.open = product;
        app.products.before = form;
    });
    form_edited(ui);
    p.set_form_open(true);
}

/// What the choice of „Abgabe“ means for the price, and whether the PZN fits.
fn form_edited(ui: &AppWindow) {
    let p = ui.global::<Products>();
    let supply = supply_at(p.get_supply());
    let no_price = if !p.get_selling() {
        "Der Verkauf ist nicht eingeschaltet (Schaltfläche „Verkauf …“ über der Liste).".to_owned()
    } else if supply.sellable() {
        String::new()
    } else if supply == Supply::Unknown {
        "Erst möglich, wenn die Abgabe bekannt ist.".to_owned()
    } else {
        format!(
            "Nicht möglich. Was {} ist, dürfen nur Apotheken verkaufen (§ 43 AMG).",
            supply.label()
        )
    };
    p.set_no_price(no_price.into());
    p.set_form_hint(
        match supply {
            Supply::Unknown => {
                "Bitte auf der Packung nachsehen. Solange die Abgabe unbekannt ist, erinnert openPrax beim Schreiben daran."
            }
            Supply::Rx => {
                "Heilpraktiker dürfen dieses Arzneimittel nicht verordnen (§ 48 AMG). openPrax nimmt es nicht auf ein Privatrezept."
            }
            _ => "",
        }
        .into(),
    );
}

/// The price in the form, checked before anything is saved.
fn price(p: &Products<'_>, supply: Supply) -> Result<Option<SalePrice>, String> {
    let text = p.get_price();
    if text.trim().is_empty() || !p.get_selling() || !supply.sellable() {
        return Ok(None);
    }
    let price = SalePrice {
        amount: Cents::parse_german(&text).ok_or("Der Preis ist kein Betrag. Beispiel: 12,90")?,
        vat: usize::try_from(p.get_vat())
            .ok()
            .and_then(|i| SALE_VAT.get(i))
            .copied()
            .unwrap_or(VatKind::Standard),
    };
    price.check(supply)?;
    Ok(Some(price))
}

fn save(ui: &AppWindow) {
    let p = ui.global::<Products>();
    if !p.get_form_open() {
        return;
    }
    let form = read(&p);
    let (can_edit, can_price, selling) = (p.get_can_edit(), p.get_can_price(), p.get_selling());
    let price = match price(&p, form.data.supply) {
        Ok(price) => price,
        Err(e) => return p.set_form_error(e.into()),
    };
    let result = with_session(|s, state| {
        let id = state.open.as_ref().map(|o| o.id.clone());
        let mut saved = match (can_edit, &state.open) {
            (true, _) => s.save_product(id.as_deref(), &form.data)?,
            (false, Some(open)) => open.clone(),
            (false, None) => return Err(AppError::Forbidden),
        };
        // While nothing is sold, an earlier price is kept as it is.
        if can_price && selling && saved.data.supply.sellable() {
            saved = s.set_product_price(&saved.id, price)?;
        }
        Ok(saved)
    });
    match result {
        Some(Ok(saved)) => {
            close_form(ui);
            reload(ui);
            let odd = !pzn_is_plausible(&saved.data.pzn);
            message(
                ui,
                format!(
                    "„{}“ ist gespeichert.{}",
                    saved.data.name,
                    if odd {
                        format!(" {}", Hint::CheckPzn.label())
                    } else {
                        String::new()
                    }
                ),
                odd,
            );
        }
        Some(Err(e)) => p.set_form_error(e.to_string().into()),
        None => {}
    }
}

fn close_form(ui: &AppWindow) {
    let p = ui.global::<Products>();
    forget_form(&p);
    p.set_focus_list(p.get_focus_list() + 1);
    with_app(|app| app.products.open = None);
}

/// „12.11.2026, Erika Muster: Packung (vorher: 30 ml)“
fn history_line(version: &ProductVersion, before: Option<&ProductVersion>) -> String {
    let head = format!(
        "{}, {}",
        local_day(&version.valid_from),
        version.author_name
    );
    let Some(before) = before else {
        return format!("{head}: angelegt");
    };
    let (new, old) = (&version.product, &before.product);
    let mut what: Vec<String> = old
        .data
        .changes(&new.data)
        .into_iter()
        .map(|field| {
            let was = value(&old.data, field);
            let was = if was.is_empty() { "leer" } else { was };
            format!("{field} (vorher: {was})")
        })
        .collect();
    if old.data.active != new.data.active {
        what.push(
            if new.data.active {
                "wieder angeboten"
            } else {
                "nicht mehr angeboten"
            }
            .into(),
        );
    }
    if old.price != new.price {
        let was = old
            .price
            .map_or_else(|| "keiner".to_owned(), |p| p.amount.to_string());
        what.push(format!("Preis (vorher: {was})"));
    }
    format!("{head}: {}", what.join(", "))
}

fn value<'a>(d: &'a ProductData, field: &str) -> &'a str {
    match field {
        "Name" => &d.name,
        "PZN" => &d.pzn,
        "Hersteller" => &d.maker,
        "Darreichungsform" => &d.form,
        "Packung" => &d.package,
        "Abgabe" => d.supply.label(),
        _ => &d.instructions,
    }
}

fn toggle_history(ui: &AppWindow) {
    let p = ui.global::<Products>();
    if p.get_history_open() {
        return p.set_history_open(false);
    }
    let result = with_session(|s, state| {
        let id = state.open.as_ref().map(|o| o.id.clone());
        s.product_history(&id.ok_or(AppError::NotFound)?)
    });
    match result {
        Some(Ok(versions)) => {
            let lines: Vec<SharedString> = versions
                .iter()
                .enumerate()
                .map(|(i, v)| history_line(v, versions.get(i + 1)).into())
                .collect();
            p.set_history(model(lines));
            p.set_history_open(true);
        }
        Some(Err(e)) => p.set_form_error(e.to_string().into()),
        None => {}
    }
}

// --- Batches and selling ------------------------------------------------------

/// How many people, and what is not shown.
fn batch_summary(found: &BatchHits) -> String {
    let mut people: Vec<_> = found.hits.iter().map(|h| h.patient_id).collect();
    people.dedup(); // sorted by patient
    let mut text = match people.len() {
        0 => "In den Karteikarten und Verkäufen steht diese Charge nicht.".to_owned(),
        1 => "Eine Person gefunden.".to_owned(),
        n => format!("{n} Personen gefunden."),
    };
    if found.hits.iter().any(|h| h.how == BatchUse::Mentioned) {
        text.push_str(
            " „Erwähnt“ heißt: Die Zeichen stehen im Text, aber nicht hinter „Ch.-B.“. Bitte prüfen.",
        );
    }
    let blocked = match found.blocked {
        0 => return text,
        1 => "Außerdem nennt eine gesperrte Karteikarte die Charge.".to_owned(),
        n => format!("Außerdem nennen {n} gesperrte Karteikarten die Charge."),
    };
    format!("{text} {blocked} Gesperrte Karteikarten öffnet nur Inhaber/in, unter „Aufbewahrung“.")
}

fn forget_hits(p: &Products<'_>) {
    p.set_batch_info("".into());
    p.set_batch_more("".into());
    p.set_batch_rows(ModelRc::default());
}

/// „Gezeigt sind die ersten 200 von 312 Fundstellen.“, or nothing.
pub fn first_of(all: usize, what: &str) -> String {
    if all > SHOWN {
        format!("Gezeigt sind die ersten {SHOWN} von {all} {what}.")
    } else {
        String::new()
    }
}

fn search_batch(ui: &AppWindow) {
    let p = ui.global::<Products>();
    message(ui, "", false);
    forget_hits(&p);
    let batch = p.get_batch().to_string();
    let result = with_session(|s, state| {
        let found = s.batch_search(&batch)?;
        state.hits.clone_from(&found.hits);
        Ok::<_, AppError>(found)
    });
    match result {
        Some(Ok(found)) => {
            p.set_batch_info(batch_summary(&found).into());
            p.set_batch_more(first_of(found.hits.len(), "Fundstellen").into());
            show_hits(&p, &found.hits[..found.hits.len().min(SHOWN)]);
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn show_hits(p: &Products<'_>, hits: &[BatchHit]) {
    p.set_batch_rows(model(hits.iter().map(batch_row).collect()));
}

fn batch_row(h: &BatchHit) -> BatchRow {
    let how = match h.how {
        BatchUse::Sold => "Verkauft",
        BatchUse::Applied => "Angewendet",
        BatchUse::Mentioned => "Erwähnt",
    };
    // The day of a sale, or the time of an entry.
    let day = h
        .when
        .parse::<jiff::civil::Date>()
        .ok()
        .filter(|_| h.entry_id.is_none())
        .map_or_else(|| local_day(&h.when), german);
    BatchRow {
        patient: h.patient_name.clone().into(),
        info: format!("{how} am {day}").into(),
        text: h.text.clone().into(),
    }
}

/// In a recall everybody counts, however many there are.
fn show_all_hits(ui: &AppWindow) {
    let p = ui.global::<Products>();
    p.set_batch_more("".into());
    let hits = with_app(|app| app.products.hits.clone());
    show_hits(&p, &hits);
}

fn open_hit(ui: &AppWindow, i: i32) {
    let hit = with_app(|app| {
        let i = usize::try_from(i).ok()?;
        app.products.hits.get(i).cloned()
    });
    if let Some(hit) = hit
        && let Some(e) = crate::patients_ui::open_entry(ui, hit.patient_id, hit.entry_id)
    {
        message(ui, e, true);
    }
}

fn set_selling(ui: &AppWindow, on: bool) {
    let p = ui.global::<Products>();
    match with_session(|s, _| s.set_sells_products(on)) {
        Some(Ok(())) => {
            p.set_selling(on);
            message(
                ui,
                if on {
                    "Eingeschaltet."
                } else {
                    "Ausgeschaltet. Erfasste Verkäufe bleiben erhalten."
                },
                false,
            );
        }
        Some(Err(e)) => {
            // Back to what holds.
            p.set_selling(!on);
            message(ui, e.to_string(), true);
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use openprax_domain::PatientId;

    use super::*;

    fn version(version: u32, data: ProductData, price: Option<Cents>) -> ProductVersion {
        ProductVersion {
            product: Product {
                id: "p".into(),
                version,
                data,
                price: price.map(|amount| SalePrice {
                    amount,
                    vat: VatKind::Standard,
                }),
            },
            valid_from: "2026-11-12T10:00:00Z".into(),
            author_name: "Erika Musterfrau".into(),
        }
    }

    #[test]
    fn the_history_names_what_changed_and_what_it_was() {
        let old = ProductData {
            name: "Mittel A".into(),
            package: "30 ml".into(),
            active: true,
            ..ProductData::default()
        };
        let new = ProductData {
            package: "50 ml".into(),
            maker: "Firma".into(),
            active: false,
            ..old.clone()
        };
        let first = version(1, old, Some(Cents(1_290)));
        assert_eq!(
            history_line(&first, None),
            "12.11.2026, Erika Musterfrau: angelegt"
        );
        assert_eq!(
            history_line(&version(2, new, None), Some(&first)),
            "12.11.2026, Erika Musterfrau: Hersteller (vorher: leer), Packung (vorher: 30 ml), \
             nicht mehr angeboten, Preis (vorher: 12,90 €)"
        );
    }

    #[test]
    fn products_are_found_by_word_and_number() {
        let d = ProductData {
            name: "Ölbad Süd".into(),
            maker: "Firma Nord".into(),
            pzn: "01234562".into(),
            ..ProductData::default()
        };
        for words in [&["ol", "nord"][..], &["0123"], &["1234"], &["sud"], &[]] {
            assert!(fits(words, &d), "{words:?}");
        }
        for words in [&["west"][..], &["234"], &["ol", "west"]] {
            assert!(!fits(words, &d), "{words:?}");
        }
    }

    #[test]
    fn a_long_list_says_how_long_it_is() {
        assert_eq!(first_of(200, "Fundstellen"), "");
        assert_eq!(
            first_of(201, "Fundstellen"),
            "Gezeigt sind die ersten 200 von 201 Fundstellen."
        );
    }

    #[test]
    fn the_batch_search_says_what_it_does_not_show() {
        let (a, b) = (PatientId::new(), PatientId::new());
        let hit = |patient_id, how| BatchHit {
            patient_id,
            patient_name: "Muster, Erika".into(),
            how,
            text: String::new(),
            when: String::new(),
            entry_id: None,
        };
        let text = batch_summary(&BatchHits {
            hits: vec![
                hit(a, BatchUse::Sold),
                hit(a, BatchUse::Applied),
                hit(b, BatchUse::Applied),
            ],
            blocked: 0,
        });
        assert_eq!(text, "2 Personen gefunden.");
        let text = batch_summary(&BatchHits {
            hits: vec![hit(a, BatchUse::Mentioned)],
            blocked: 2,
        });
        assert!(text.starts_with("Eine Person") && text.contains("„Erwähnt“"));
        assert!(text.contains("2 gesperrte Karteikarten"));
    }
}
