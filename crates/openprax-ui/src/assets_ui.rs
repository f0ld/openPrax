//! Tab „Anlagen“ (P7-17): the register, one asset with its depreciation, and
//! what can happen to it. Every figure comes from the app layer.

use jiff::civil::Date;
use openprax_app::{
    AppError, AssetLink, AssetPayment, AssetVersion, Session, StoredAsset, time_of, today,
};
use openprax_domain::Cents;
use openprax_domain::accounting::AssetKind;
use openprax_domain::assets::{AssetData, DisposalKind};
use openprax_domain::depreciation::{AssetYear, Method, special_limit, special_years};
use openprax_domain::typed::{Towards, parse_day};
use slint::{ComponentHandle, ModelRc, SharedString};

use crate::accounting_ui::{focus, message, with_session, with_state};
use crate::asset_input::{self as input, AssetInput, METHOD_HINTS, METHODS};
use crate::billing_ui::model;
use crate::services_ui::german;
use crate::{AppWindow, AssetRow, Assets, journal_ui};

/// The open asset.
#[derive(Default)]
pub struct AssetsState {
    /// Like the rows of the list.
    ids: Vec<String>,
    opened: Option<String>,
    /// The form changes the open one instead of adding.
    changing: bool,
    payments: Vec<String>,
    specials: Vec<String>,
}

pub fn wire(ui: &AppWindow) {
    let a = ui.global::<Assets>();
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            a.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $arg:ident) => {{
            let w = ui.as_weak();
            a.$set(move |$arg| $f(&w.unwrap(), $arg));
        }};
    }
    on!(on_refresh, list);
    on!(on_open, open_row, i);
    on!(on_show_payment, show_payment, i);
    on!(on_start_change, start_change);
    on!(on_start_dispose, |ui: &AppWindow| start(
        ui,
        "dispose",
        "dispose-kind"
    ));
    on!(on_start_special, |ui: &AppWindow| start(
        ui,
        "special",
        "special-year"
    ));
    on!(on_start_void, |ui: &AppWindow| start(
        ui,
        "void",
        "void-reason"
    ));
    on!(on_cancel, cancel);
    on!(on_dispose, dispose);
    on!(on_undo_disposal, undo_disposal);
    on!(on_add_special, add_special);
    on!(on_undo_special, undo_special, i);
    on!(on_void_now, void_now);
    on!(on_start_add, start_add);
    on!(on_method_chosen, method_chosen);
    on!(on_save, save);
}

/// What the asset is now, in one or two words.
fn state(a: &StoredAsset) -> String {
    match (&a.void, &a.disposal) {
        (Some(_), _) => "als Irrtum gekennzeichnet".into(),
        (None, Some(d)) => format!("{} am {}", d.kind.label(), german(d.day)),
        (None, None) => "in Gebrauch".into(),
    }
}

fn year_figures(y: AssetYear) -> String {
    let mut text = format!("Abschreibung {}", y.regular);
    if y.special != Cents::ZERO {
        text = format!("{text}, Sonderabschreibung {}", y.special);
    }
    if y.disposed != Cents::ZERO {
        text = format!("{text}, beim Abgang abgesetzt {}", y.disposed);
    }
    format!("{text},\nam Jahresende noch {}", y.closing)
}

/// This year, or why there is no figure.
fn figures(a: &StoredAsset, year: i16) -> String {
    match a.schedule() {
        Err(e) => e.to_string(),
        Ok(None) => "Zählt in keinem Jahr.".into(),
        Ok(Some(s)) => match s.year(year) {
            Some(y) => format!("{year}: {}", year_figures(y)),
            None => "Nicht mehr in der Praxis.".into(),
        },
    }
}

fn row(a: &StoredAsset, year: i16) -> AssetRow {
    AssetRow {
        name: a.data.name.clone().into(),
        info: format!(
            "{} · Kosten {} · {}",
            german(a.data.acquired_on),
            a.data.cost,
            state(a)
        )
        .into(),
        figures: figures(a, year).into(),
    }
}

/// Fills the list.
pub fn list(ui: &AppWindow) {
    let v = ui.global::<Assets>();
    let void = v.get_show_void();
    let result = with_session(|s, a| {
        let all = s.assets(void)?;
        a.assets.ids = all.iter().map(|x| x.id.clone()).collect();
        let year = today().year();
        Ok::<_, AppError>(all.iter().map(|x| row(x, year)).collect::<Vec<_>>())
    });
    match result {
        Some(Ok(rows)) => {
            v.set_summary(
                match rows.len() {
                    0 => "Keine Anlagen.".to_owned(),
                    1 => "Eine Anlage.".to_owned(),
                    n => format!("{n} Anlagen."),
                }
                .into(),
            );
            v.set_rows(model(rows));
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn open_row(ui: &AppWindow, i: i32) {
    let id = with_state(|a| {
        usize::try_from(i)
            .ok()
            .and_then(|i| a.assets.ids.get(i).cloned())
    });
    if let Some(id) = id {
        message(ui, "", false);
        show(ui, &id);
        focus(ui, "asset");
    }
}

fn facts(d: &AssetData) -> String {
    let mut text = format!(
        "{}. Angeschafft am {}. Kosten {}, Preis ohne Umsatzsteuer {}, Anzahl {}. Abschreibung: {}",
        d.kind.label(),
        german(d.acquired_on),
        d.cost,
        d.net,
        d.pieces,
        method_text(d.method),
    );
    if d.electric {
        text.push_str(" Elektroauto.");
    }
    if let Some(o) = d.opening {
        text = format!("{text} Buchwert zu Beginn von {}: {}.", o.year, o.value);
        if o.special != Cents::ZERO {
            text = format!("{text} Davor Sonderabschreibung {}.", o.special);
        }
    }
    if d.method == Method::Pool {
        text.push_str(" Ein Sammelposten bleibt bestehen, auch wenn etwas daraus verkauft wird.");
    }
    if !d.note.is_empty() {
        text = format!("{text} Bemerkung: {}", d.note);
    }
    text
}

fn method_text(m: Method) -> String {
    match m {
        Method::Linear { months } => format!("linear über {}.", input::life_words(months)),
        Method::Declining {
            months,
            rate,
            linear_from,
        } => {
            let change = linear_from
                .map(|y| format!(", ab {y} in gleichen Teilen"))
                .unwrap_or_default();
            format!(
                "degressiv mit {} %, Nutzungsdauer {}{change}.",
                Cents(i64::from(rate)).plain(),
                input::life_words(months)
            )
        }
        other => format!("{}.", other.label()),
    }
}

fn payment(p: &AssetPayment) -> String {
    format!(
        "Buchung {} vom {}: {} {}",
        p.number,
        german(p.day),
        match p.link {
            AssetLink::Purchase => "Anschaffung",
            AssetLink::Sale => "Verkauf",
        },
        Cents(p.amount.0.saturating_abs())
    )
}

fn version(v: &AssetVersion) -> String {
    let what = match &v.void {
        Some(reason) => format!("Als Irrtum gekennzeichnet: {reason}"),
        None => format!("„{}“. {}", v.data.name, facts(&v.data)),
    };
    format!(
        "Fassung {}, {}, {}. {what}",
        v.version,
        time_of(&v.valid_from),
        v.author_name
    )
}

/// Whether a special depreciation can be entered at all (§ 7g Abs. 5 EStG).
fn may_have_special(a: &StoredAsset) -> bool {
    a.void.is_none()
        && matches!(
            a.data.kind,
            AssetKind::Car | AssetKind::Office | AssetKind::Other
        )
        && matches!(
            a.data.method,
            Method::Linear { .. } | Method::Declining { .. }
        )
}

struct Detail {
    asset: StoredAsset,
    payments: Vec<AssetPayment>,
    history: Vec<AssetVersion>,
}

fn detail(s: &Session, id: &str) -> Result<Detail, AppError> {
    Ok(Detail {
        asset: s.asset(id)?,
        payments: s.asset_payments(id)?,
        history: s.asset_history(id)?,
    })
}

fn texts(all: impl Iterator<Item = String>) -> ModelRc<SharedString> {
    model(all.map(SharedString::from).collect())
}

/// Shows an asset.
pub fn show(ui: &AppWindow, id: &str) {
    close(ui);
    let found = with_session(|s, a| {
        let d = detail(s, id)?;
        a.assets.opened = Some(d.asset.id.clone());
        a.assets.payments = d.payments.iter().map(|p| p.booking_id.clone()).collect();
        a.assets.specials = d.asset.specials.iter().map(|x| x.id.clone()).collect();
        Ok::<_, AppError>(d)
    });
    let d = match found {
        Some(Ok(d)) => d,
        Some(Err(e)) => return message(ui, e.to_string(), true),
        None => return,
    };
    let a = &d.asset;
    let v = ui.global::<Assets>();
    v.set_title(format!("{} · {}", a.data.name, state(a)).into());
    v.set_facts(facts(&a.data).into());
    let years = match a.schedule() {
        Ok(Some(s)) => s
            .years()
            .iter()
            .map(|y| format!("{}: {}", y.year, year_figures(*y)))
            .collect(),
        Ok(None) => Vec::new(),
        Err(e) => vec![e.to_string()],
    };
    v.set_years(texts(years.into_iter()));
    v.set_payments(texts(d.payments.iter().map(payment)));
    v.set_specials(texts(
        a.specials
            .iter()
            .map(|x| format!("Sonderabschreibung {}: {}", x.year, x.amount)),
    ));
    v.set_history(texts(d.history.iter().map(version)));
    let disposal = a.disposal.as_ref().map_or_else(String::new, |x| {
        let mut text = format!("{} am {}.", x.kind.label(), german(x.day));
        if let Some(value) = x.kind.value() {
            text = format!("{text} Wert dabei: {value}.");
        }
        if !x.note.is_empty() {
            text = format!("{text} {}", x.note);
        }
        text
    });
    v.set_disposal(disposal.into());
    v.set_can_change(a.void.is_none());
    v.set_can_dispose(a.void.is_none() && a.disposal.is_none() && a.data.method != Method::Pool);
    v.set_can_special(may_have_special(a));
    if may_have_special(a) {
        let (first, last) = special_years(a.data.acquired_on);
        v.set_special_info(
            format!(
                "Möglich in den Jahren {first} bis {last}, zusammen höchstens {} % der \
                 Anschaffungskosten.",
                special_limit(a.data.acquired_on)
            )
            .into(),
        );
    }
    v.set_selected(true);
}

/// Opens one of the forms below the asset.
fn start(ui: &AppWindow, action: &str, key: &str) {
    message(ui, "", false);
    let v = ui.global::<Assets>();
    clear_forms(&v);
    v.set_dispose_kinds(texts(
        [
            "bitte wählen",
            "Verkauft",
            "Ausgemustert",
            "Privat übernommen",
        ]
        .map(str::to_owned)
        .into_iter(),
    ));
    v.set_action(action.into());
    focus(ui, key);
}

pub fn cancel(ui: &AppWindow) {
    let v = ui.global::<Assets>();
    clear_forms(&v);
    v.set_action("".into());
    message(ui, "", false);
    with_state(|a| a.assets.changing = false);
    focus(ui, if v.get_selected() { "asset" } else { "assets" });
}

fn clear_forms(v: &Assets) {
    for set in [
        Assets::set_dispose_day,
        Assets::set_dispose_value,
        Assets::set_dispose_note,
        Assets::set_e_dispose,
        Assets::set_e_dispose_kind,
        Assets::set_e_dispose_day,
        Assets::set_e_dispose_value,
        Assets::set_special_year,
        Assets::set_special_amount,
        Assets::set_e_special,
        Assets::set_reason,
        Assets::set_e_void,
        Assets::set_e_form,
    ] {
        set(v, SharedString::new());
    }
    v.set_dispose_kind(0);
    v.set_special_profit(false);
    v.set_special_use(false);
}

pub fn close(ui: &AppWindow) {
    with_state(|a| {
        a.assets.opened = None;
        a.assets.changing = false;
        a.assets.payments.clear();
        a.assets.specials.clear();
    });
    let v = ui.global::<Assets>();
    clear_forms(&v);
    write_form(&v, &AssetInput::default());
    clear_errors(&v);
    v.set_selected(false);
    v.set_action("".into());
    v.set_can_change(false);
    v.set_can_dispose(false);
    v.set_can_special(false);
    for set in [
        Assets::set_title,
        Assets::set_facts,
        Assets::set_disposal,
        Assets::set_special_info,
        Assets::set_form_title,
    ] {
        set(&v, SharedString::new());
    }
    for set in [
        Assets::set_years,
        Assets::set_payments,
        Assets::set_specials,
        Assets::set_history,
    ] {
        set(&v, ModelRc::default());
    }
}

pub fn clear(ui: &AppWindow) {
    close(ui);
    let v = ui.global::<Assets>();
    v.set_rows(ModelRc::default());
    v.set_summary("".into());
    v.set_show_void(false);
}

/// After a change: the list and the asset as they are now.
fn after(ui: &AppWindow, id: &str, said: &str, key: &str) {
    list(ui);
    show(ui, id);
    message(ui, said, false);
    focus(ui, key);
}

fn opened() -> Option<String> {
    with_state(|a| a.assets.opened.clone())
}

fn show_payment(ui: &AppWindow, i: i32) {
    let id = with_state(|a| {
        usize::try_from(i)
            .ok()
            .and_then(|i| a.assets.payments.get(i).cloned())
    });
    if let Some(id) = id {
        journal_ui::open_booking(ui, &id);
    }
}

fn dispose(ui: &AppWindow) {
    let v = ui.global::<Assets>();
    let Some(id) = opened() else { return };
    v.set_e_dispose("".into());
    let mut wrong: Vec<(&str, String)> = Vec::new();
    let day = parse_day(&v.get_dispose_day(), today(), Towards::Past)
        .map_err(|e| wrong.push(("dispose-day", e)))
        .ok();
    let kind = match v.get_dispose_kind() {
        1 => Some(DisposalKind::Sold),
        2 => Some(DisposalKind::Scrapped),
        3 => Cents::parse_german(&v.get_dispose_value())
            .filter(|c| *c >= Cents::ZERO)
            .map(|value| DisposalKind::Withdrawn { value })
            .or_else(|| {
                wrong.push(("dispose-value", "Bitte den Wert angeben.".into()));
                None
            }),
        _ => {
            wrong.insert(
                0,
                ("dispose-kind", "Bitte wählen, was geschehen ist.".into()),
            );
            None
        }
    };
    let of = |key: &str| -> SharedString {
        let found = wrong.iter().find(|(k, _)| *k == key);
        found.map_or("", |(_, m)| m).into()
    };
    v.set_e_dispose_kind(of("dispose-kind"));
    v.set_e_dispose_day(of("dispose-day"));
    v.set_e_dispose_value(of("dispose-value"));
    let (Some(day), Some(kind), true) = (day, kind, wrong.is_empty()) else {
        if let Some((key, text)) = wrong.first() {
            // Also above: the field's own text can be just out of view.
            message(ui, text.clone(), true);
            focus(ui, key);
        }
        return;
    };
    let note = v.get_dispose_note();
    match with_session(|s, _| s.dispose_asset(&id, day, kind, &note)) {
        Some(Ok(())) => after(ui, &id, "Abgang gespeichert.", "undo-disposal"),
        Some(Err(e)) => v.set_e_dispose(e.to_string().into()),
        None => {}
    }
}

fn undo_disposal(ui: &AppWindow) {
    let Some(id) = opened() else { return };
    match with_session(|s, _| s.undo_disposal(&id)) {
        Some(Ok(())) => after(ui, &id, "Abgang zurückgenommen.", "dispose"),
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn special_input(v: &Assets) -> Result<(i16, Cents), String> {
    let year = v.get_special_year().trim().parse::<i16>();
    let year = year.map_err(|_| "Bitte das Jahr angeben, z. B. 2026.")?;
    let amount = Cents::parse_german(&v.get_special_amount())
        .filter(|c| *c > Cents::ZERO)
        .ok_or("Bitte einen Betrag über 0 € angeben.")?;
    if !(v.get_special_profit() && v.get_special_use()) {
        return Err(
            "Bitte beide Voraussetzungen bestätigen. Trifft eine nicht zu, ist keine \
                    Sonderabschreibung möglich."
                .into(),
        );
    }
    Ok((year, amount))
}

fn add_special(ui: &AppWindow) {
    let v = ui.global::<Assets>();
    let Some(id) = opened() else { return };
    let done = special_input(&v).and_then(|(year, amount)| {
        with_session(|s, _| s.add_special_depreciation(&id, year, amount))
            .unwrap_or(Ok(()))
            .map_err(|e| e.to_string())
    });
    match done {
        Ok(()) => after(ui, &id, "Sonderabschreibung gespeichert.", "asset"),
        Err(e) => {
            message(ui, e.clone(), true);
            v.set_e_special(e.into());
            focus(ui, "special-year");
        }
    }
}

fn undo_special(ui: &AppWindow, i: i32) {
    let Some(id) = opened() else { return };
    let special = with_state(|a| {
        usize::try_from(i)
            .ok()
            .and_then(|i| a.assets.specials.get(i).cloned())
    });
    let Some(special) = special else { return };
    match with_session(|s, _| s.undo_special_depreciation(&id, &special)) {
        Some(Ok(())) => after(ui, &id, "Sonderabschreibung zurückgenommen.", "asset"),
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn void_now(ui: &AppWindow) {
    let v = ui.global::<Assets>();
    let Some(id) = opened() else { return };
    let reason = v.get_reason();
    match with_session(|s, _| s.void_asset(&id, &reason)) {
        Some(Ok(())) => after(ui, &id, "Als Irrtum gekennzeichnet.", "asset"),
        Some(Err(e)) => {
            v.set_e_void(e.to_string().into());
            focus(ui, "void-reason");
        }
        None => {}
    }
}

fn read_form(v: &Assets) -> AssetInput {
    AssetInput {
        name: v.get_name().into(),
        note: v.get_note().into(),
        kind: usize::try_from(v.get_kind()).unwrap_or(0),
        electric: v.get_electric(),
        day: v.get_day().into(),
        cost: v.get_cost().into(),
        net: v.get_net().into(),
        pieces: v.get_pieces().into(),
        method: usize::try_from(v.get_method()).unwrap_or(0),
        life: v.get_life().into(),
        rate: v.get_rate().into(),
        change_year: v.get_change_year().into(),
        opening_year: v.get_opening_year().into(),
        opening_value: v.get_opening_value().into(),
        opening_special: v.get_opening_special().into(),
    }
}

fn write_form(v: &Assets, i: &AssetInput) {
    v.set_name(i.name.as_str().into());
    v.set_note(i.note.as_str().into());
    v.set_kind(i32::try_from(i.kind).unwrap_or(0));
    v.set_electric(i.electric);
    v.set_day(i.day.as_str().into());
    v.set_cost(i.cost.as_str().into());
    v.set_net(i.net.as_str().into());
    v.set_pieces(i.pieces.as_str().into());
    v.set_method(i32::try_from(i.method).unwrap_or(0));
    v.set_life(i.life.as_str().into());
    v.set_rate(i.rate.as_str().into());
    v.set_change_year(i.change_year.as_str().into());
    v.set_opening_year(i.opening_year.as_str().into());
    v.set_opening_value(i.opening_value.as_str().into());
    v.set_opening_special(i.opening_special.as_str().into());
}

/// The fields of the form, in their order.
const FIELDS: [&str; 13] = [
    "name",
    "kind",
    "day",
    "cost",
    "net",
    "pieces",
    "method",
    "life",
    "rate",
    "change-year",
    "opening-year",
    "opening-value",
    "opening-special",
];

/// Shows an error at its field, or takes it away.
fn set_error(v: &Assets, field: &str, text: SharedString) {
    match field {
        "name" => v.set_e_name(text),
        "kind" => v.set_e_kind(text),
        "day" => v.set_e_day(text),
        "cost" => v.set_e_cost(text),
        "net" => v.set_e_net(text),
        "pieces" => v.set_e_pieces(text),
        "method" => v.set_e_method(text),
        "life" => v.set_e_life(text),
        "rate" => v.set_e_rate(text),
        "change-year" => v.set_e_change_year(text),
        "opening-year" => v.set_e_opening_year(text),
        "opening-value" => v.set_e_opening_value(text),
        "opening-special" => v.set_e_opening_special(text),
        _ => v.set_e_form(text),
    }
}

fn clear_errors(v: &Assets) {
    for field in FIELDS {
        set_error(v, field, SharedString::new());
    }
}

fn open_form(ui: &AppWindow, title: &str, typed: &AssetInput) {
    message(ui, "", false);
    let v = ui.global::<Assets>();
    clear_forms(&v);
    clear_errors(&v);
    let first = std::iter::once("bitte wählen".to_owned());
    v.set_kinds(texts(
        first
            .clone()
            .chain(AssetKind::ALL.iter().map(|k| k.label().to_owned())),
    ));
    v.set_methods(texts(
        first.chain(METHODS.iter().map(|m| m.label().to_owned())),
    ));
    write_form(&v, typed);
    method_chosen(ui);
    v.set_form_title(title.into());
    v.set_action("form".into());
    focus(ui, "name");
}

fn start_add(ui: &AppWindow) {
    close(ui);
    let typed = AssetInput {
        pieces: "1".into(),
        ..AssetInput::default()
    };
    open_form(ui, "Anlage aus der Zeit vor openPrax", &typed);
}

fn start_change(ui: &AppWindow) {
    let Some(id) = opened() else { return };
    let Some(Ok(a)) = with_session(|s, _| s.asset(&id)) else {
        return;
    };
    with_state(|a| a.assets.changing = true);
    open_form(ui, "Angaben ändern", &input::typed(&a.data));
}

fn method_chosen(ui: &AppWindow) {
    let v = ui.global::<Assets>();
    let chosen = usize::try_from(v.get_method()).unwrap_or(0);
    let hint = chosen.checked_sub(1).and_then(|i| METHOD_HINTS.get(i));
    v.set_method_hint(hint.copied().unwrap_or("").into());
}

fn save(ui: &AppWindow) {
    let v = ui.global::<Assets>();
    if v.get_action() != "form" {
        return;
    }
    clear_errors(&v);
    v.set_e_form("".into());
    let now: Date = today();
    let data = match input::build(&read_form(&v), now) {
        Ok(data) => data,
        Err(all) => {
            for (field, text) in &all {
                set_error(&v, field, text.into());
            }
            if let Some((field, text)) = all.first() {
                message(ui, text.clone(), true);
                focus(ui, field);
            }
            return;
        }
    };
    let done = with_session(|s, a| match &a.assets.opened {
        Some(id) if a.assets.changing => {
            let before = s.asset(id)?.version;
            let after = s.change_asset(id, &data)?;
            let said = if after.version == before {
                "Nichts geändert."
            } else {
                "Änderung gespeichert."
            };
            Ok::<_, AppError>((after.id, said))
        }
        _ => Ok((s.add_asset(&data)?.id, "Anlage gespeichert.")),
    });
    match done {
        Some(Ok((id, said))) => after(ui, &id, said, "asset"),
        Some(Err(e)) => {
            v.set_e_form(e.to_string().into());
            message(ui, e.to_string(), true);
            focus(ui, "asset-form");
        }
        None => {}
    }
}

/// Opens an asset from elsewhere: a booking, or a row of the year.
pub fn open_by_id(ui: &AppWindow, id: &str) {
    crate::accounting_ui::load(ui, "assets");
    show(ui, id);
    focus(ui, "asset");
}
