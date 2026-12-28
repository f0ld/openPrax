//! „Mittel angewendet“ and „Mittel verkauft“ on the card (P6-14, P6-15).
//!
//! What was applied becomes text in the quick entry, so that it is corrected
//! and found like everything else on the card. A sale is recorded as a
//! service.

use openprax_app::{AppError, Product, Sale, Session, today};
use openprax_domain::Permission;
use openprax_domain::batch::{applied_line, checked_batch};
use openprax_domain::prescription::SheetItem;
use openprax_domain::search::parse_german_date;
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::billing_ui::model;
use crate::services_ui::german;
use crate::{
    AppWindow, Phase, Records, UseHit, Used, patients_ui, products_ui, services_ui, with_app,
};

const HIT_LIMIT: usize = 30;

#[derive(Default)]
pub struct UsedState {
    hits: Vec<Product>,
    /// The product to sell, once chosen.
    product: Option<Product>,
    /// Applied products noted so far.
    lines: Vec<String>,
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut UsedState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.used)),
        _ => None,
    })
}

pub fn wire(ui: &AppWindow) {
    let v = ui.global::<Used>();
    let w = ui.as_weak();
    v.on_start(move |what| start(&w.unwrap(), &what));
    let w = ui.as_weak();
    v.on_search(move |q| search(&w.unwrap(), &q));
    let w = ui.as_weak();
    v.on_choose(move |i| choose(&w.unwrap(), i));
    let w = ui.as_weak();
    v.on_edited(move || show_sum(&w.unwrap()));
    let w = ui.as_weak();
    v.on_add_line(move || {
        add_line(&w.unwrap());
    });
    let w = ui.as_weak();
    v.on_save(move || {
        let ui = w.unwrap();
        if ui.global::<Used>().get_open() == "sell" {
            sell(&ui);
        } else {
            take_over(&ui);
        }
    });
    let w = ui.as_weak();
    v.on_cancel(move || close(&w.unwrap()));
    let w = ui.as_weak();
    v.on_put_away(move || put_away(&w.unwrap()));
}

/// After unlock. Runs inside the app borrow.
pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    ui.global::<Used>()
        .set_can_apply(s.user().role.allows(Permission::WriteClinical));
}

/// Closes the panel without saving.
pub fn close(ui: &AppWindow) {
    with_app(|app| app.used = UsedState::default());
    let v = ui.global::<Used>();
    v.set_open("".into());
    v.set_status("".into());
    v.set_lines(ModelRc::default());
    v.set_day("".into());
    empty_fields(&v);
}

/// Makes room for something else, another card or the lock: what was noted
/// goes into the quick entry, which keeps it as a draft.
pub fn put_away(ui: &AppWindow) {
    let v = ui.global::<Used>();
    if v.get_open() == "apply" {
        let mut lines = with_app(|app| app.used.lines.clone());
        // As typed: what is wrong with it can be seen there, too.
        let rest = applied_line(&v.get_name(), &v.get_amount(), &v.get_batch());
        lines.extend(Some(rest).filter(|r| !r.is_empty()));
        if !lines.is_empty() {
            let p = ui.global::<crate::Patients>();
            p.set_quick_text(with_lines(&p.get_quick_text(), &lines).into());
        }
    }
    close(ui);
}

fn empty_fields(v: &Used<'_>) {
    v.set_name("".into());
    v.set_hits(ModelRc::default());
    v.set_amount("".into());
    v.set_batch("".into());
    v.set_mixed(false);
    v.set_quantity("1".into());
    v.set_sum("".into());
    v.set_error("".into());
}

/// Forgets everything (lock).
pub fn clear(ui: &AppWindow) {
    close(ui);
    let v = ui.global::<Used>();
    v.set_can_apply(false);
    v.set_can_sell(false);
}

/// A card was opened.
pub fn card_opened(ui: &AppWindow) {
    close(ui);
    let sells = with_session(|s, _| {
        s.user().role.allows(Permission::RecordServices) && s.sells_products().unwrap_or(false)
    });
    ui.global::<Used>().set_can_sell(sells.unwrap_or(false));
}

fn start(ui: &AppWindow, what: &str) {
    let v = ui.global::<Used>();
    if v.get_open() == what
        || patients_ui::current_patient().is_none()
        || ui.global::<Records>().get_blocked()
    {
        return;
    }
    crate::dx_ui::close(ui);
    services_ui::close(ui);
    put_away(ui);
    patients_ui::close_correction(ui);
    let about = patients_ui::entry_about().and_then(crate::calendar_ui::practice_day);
    v.set_day(german(about.unwrap_or_else(today)).into());
    v.set_open(what.into());
}

fn title(p: &Product) -> String {
    SheetItem::from_product(&p.id, p.version, &p.data).title()
}

fn search(ui: &AppWindow, q: &str) {
    let v = ui.global::<Used>();
    v.set_error("".into());
    v.set_status("".into());
    let selling = v.get_open() == "sell";
    let result = with_session(|s, state| {
        state.product = None;
        state.hits = if q.trim().is_empty() {
            Vec::new()
        } else if selling {
            // Only what has a price can be sold.
            let mut list = s.search_products(q, usize::MAX)?;
            list.retain(|p| p.price.is_some());
            list.truncate(HIT_LIMIT);
            list
        } else {
            s.search_products(q, HIT_LIMIT)?
        };
        Ok::<_, AppError>(
            state
                .hits
                .iter()
                .map(|p| UseHit {
                    title: title(p).into(),
                    info: match p.price.filter(|_| selling) {
                        Some(price) => price.amount.to_string(),
                        None => [&p.data.maker, products_ui::supply_text(p.data.supply)]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · "),
                    }
                    .into(),
                })
                .collect::<Vec<_>>(),
        )
    });
    match result {
        Some(Ok(rows)) => {
            if selling && rows.is_empty() && !q.trim().is_empty() {
                v.set_error(
                    "Kein Produkt mit einem Verkaufspreis gefunden. Preise stehen unter „Produkte“."
                        .into(),
                );
            }
            v.set_hits(model(rows));
        }
        Some(Err(e)) => v.set_error(e.to_string().into()),
        None => {}
    }
    show_sum(ui);
}

fn choose(ui: &AppWindow, i: i32) {
    let chosen = with_app(|app| {
        let i = usize::try_from(i).ok()?;
        let product = app.used.hits.get(i).cloned()?;
        app.used.hits.clear();
        app.used.product = Some(product.clone());
        Some(product)
    });
    let Some(product) = chosen else { return };
    let v = ui.global::<Used>();
    v.set_name(
        if v.get_open() == "sell" {
            title(&product)
        } else {
            product.data.name
        }
        .into(),
    );
    v.set_hits(ModelRc::default());
    show_sum(ui);
}

// --- Applied --------------------------------------------------------------------

/// The line for what stands in the fields; `None` if they are empty.
fn line(v: &Used<'_>, mixed: bool) -> Result<Option<String>, String> {
    let (name, amount) = (v.get_name(), v.get_amount());
    let batch = checked_batch(&v.get_batch())?;
    if name.trim().is_empty() {
        return if amount.trim().is_empty() && batch.is_empty() {
            Ok(None)
        } else {
            Err("Bitte das Mittel angeben.".into())
        };
    }
    let line = applied_line(&name, &amount, &batch);
    Ok(Some(if mixed {
        format!("gemischt mit {line}")
    } else {
        line
    }))
}

/// Notes what stands in the fields and empties them. Returns whether that
/// worked.
fn add_line(ui: &AppWindow) -> bool {
    let v = ui.global::<Used>();
    let mixed = v.get_mixed() && with_app(|app| !app.used.lines.is_empty());
    match line(&v, mixed) {
        Ok(new) => {
            let lines = with_app(|app| {
                app.used.lines.extend(new);
                app.used.product = None;
                app.used.lines.clone()
            });
            v.set_lines(model(
                lines
                    .iter()
                    .map(|l| l.as_str().into())
                    .collect::<Vec<SharedString>>(),
            ));
            empty_fields(&v);
            true
        }
        Err(e) => {
            v.set_error(e.into());
            false
        }
    }
}

/// The text of the quick entry with the lines at its end; an empty one
/// becomes an entry of the kind „Medikation“.
fn with_lines(text: &str, lines: &[String]) -> String {
    let added = lines.join("\n");
    let text = text.trim_end();
    if text.is_empty() {
        format!("M: {added}")
    } else if text.ends_with(':') {
        format!("{text} {added}")
    } else {
        format!("{text}\n{added}")
    }
}

fn take_over(ui: &AppWindow) {
    if !add_line(ui) {
        return;
    }
    let lines = with_app(|app| app.used.lines.clone());
    if lines.is_empty() {
        return ui
            .global::<Used>()
            .set_error("Bitte das Mittel angeben.".into());
    }
    close(ui);
    let p = ui.global::<crate::Patients>();
    p.set_quick_text(with_lines(&p.get_quick_text(), &lines).into());
}

// --- Sold ------------------------------------------------------------------------

fn quantity(v: &Used<'_>) -> Option<u32> {
    v.get_quantity().trim().parse().ok().filter(|n| *n > 0)
}

fn show_sum(ui: &AppWindow) {
    let v = ui.global::<Used>();
    let found = with_session(|s, state| {
        let price = state.product.as_ref()?.price?;
        let small = s.billing_settings().ok()?.is_small_business(today());
        Some((price, small))
    })
    .flatten()
    .filter(|_| v.get_open() == "sell");
    let text = found.map(|(price, small)| {
        let tax = if small {
            "ohne Umsatzsteuer (§ 19 UStG)".to_owned()
        } else {
            format!("darin {} % Umsatzsteuer", price.vat.percent(today()))
        };
        let sum = quantity(&v).and_then(|n| Some((n, price.amount.checked_mul(n)?)));
        match sum {
            Some((1, _)) | None => format!("{}, {tax}", price.amount),
            Some((n, sum)) => format!("{n} × {} = {sum}, {tax}", price.amount),
        }
    });
    v.set_sum(text.unwrap_or_default().into());
}

fn sell(ui: &AppWindow) {
    let v = ui.global::<Used>();
    v.set_status("".into());
    let fail = |text: String| v.set_error(text.into());
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let Some(product) = with_app(|app| app.used.product.clone()) else {
        return fail("Bitte ein Produkt aus der Liste wählen.".into());
    };
    let Some(quantity) = quantity(&v) else {
        return fail("Die Anzahl ist keine ganze Zahl ab 1.".into());
    };
    let Some(day) = parse_german_date(v.get_day().trim()) else {
        return fail("Bitte den Tag als TT.MM.JJJJ angeben.".into());
    };
    let sale = Sale {
        day,
        product_id: product.id.clone(),
        quantity,
        batch: v.get_batch().into(),
    };
    match with_session(|s, _| s.record_sale(patient, &sale)) {
        Some(Ok(())) => {
            with_app(|app| app.used.product = None);
            empty_fields(&v);
            v.set_status(
                format!(
                    "Erfasst: {quantity} × {}. Es steht links bei den Leistungen und kommt mit auf \
                     die nächste Rechnung.",
                    title(&product)
                )
                .into(),
            );
            services_ui::refresh(ui);
        }
        Some(Err(e)) => fail(e.to_string()),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use openprax_domain::entry::{EntryKind, parse_quick_entry};

    use super::*;

    #[test]
    fn applied_products_go_to_the_end_of_the_entry() {
        let lines = [
            applied_line("Mittel A", "2 ml i.m.", "12A34"),
            format!("gemischt mit {}", applied_line("Mittel B", "1 ml", "")),
        ];
        let text = with_lines("", &lines);
        assert_eq!(
            parse_quick_entry(&text),
            (
                EntryKind::Medikation,
                "Mittel A, 2 ml i.m., Ch.-B. 12A34\ngemischt mit Mittel B, 1 ml".into()
            )
        );
        assert_eq!(
            with_lines("T: Quaddeln\n", &lines[..1]),
            "T: Quaddeln\nMittel A, 2 ml i.m., Ch.-B. 12A34"
        );
        assert_eq!(
            with_lines("M:", &lines[..1]),
            "M: Mittel A, 2 ml i.m., Ch.-B. 12A34"
        );
    }
}
