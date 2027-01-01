//! Recording services on the card (P4-06).

use std::rc::Rc;

use jiff::civil::Date;
use openprax_app::{
    AppError, AppointmentView, FeeList, FeeListInfo, PerformedData, PerformedService, Service,
    ServiceProposal, Session, today,
};
use openprax_domain::billing::{FeeItem, VatKind};
use openprax_domain::consent::ConsentKind;
use openprax_domain::patient::search_key;
use openprax_domain::search::parse_german_date;
use openprax_domain::{Cents, PatientId, Permission};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::patients_ui;
use crate::{AppWindow, Phase, ServiceHit, ServiceItem, ServiceRow, Svc, with_app};

const HIT_LIMIT: usize = 30;
/// Services shown on the card unless all are asked for.
const ROWS: usize = 6;

/// A service in the panel; quantity and fee as typed.
#[derive(Debug, Clone)]
struct Item {
    service_id: Option<String>,
    number: String,
    title: String,
    by_analogy: bool,
    quantity: String,
    fee: String,
    vat: VatKind,
    /// The list of fees it was taken from, if any.
    source: Option<FeeList>,
}

impl Item {
    fn new(d: &PerformedData) -> Self {
        Self {
            service_id: d.service_id.clone(),
            number: d.number.clone(),
            title: d.title.clone(),
            by_analogy: d.by_analogy,
            quantity: d.quantity.to_string(),
            fee: d.fee.plain(),
            vat: d.vat,
            source: None,
        }
    }

    fn from_price_list(s: &Service) -> Self {
        Self {
            service_id: Some(s.id.clone()),
            number: s.data.number.clone(),
            title: s.data.title.clone(),
            by_analogy: false,
            quantity: "1".into(),
            fee: s.data.fee.plain(),
            vat: s.data.vat,
            source: None,
        }
    }

    /// Like a service taken over into the price list, but not stored there.
    fn from_list(item: &FeeItem, list: &FeeList) -> Self {
        Self {
            service_id: None,
            number: item.number.clone(),
            title: item.title(),
            by_analogy: false,
            quantity: "1".into(),
            fee: item.max.or(item.min).unwrap_or(Cents::ZERO).plain(),
            vat: VatKind::Healing,
            source: Some(list.clone()),
        }
    }

    fn data(&self, day: Date) -> Result<PerformedData, String> {
        let quantity = self
            .quantity
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|q| *q > 0)
            .ok_or_else(|| format!("„{}“: Die Anzahl ist keine ganze Zahl ab 1.", self.title))?;
        let fee = Cents::parse_german(&self.fee)
            .ok_or_else(|| format!("„{}“: Der Preis ist kein Betrag.", self.title))?;
        Ok(PerformedData {
            day,
            service_id: self.service_id.clone(),
            number: self.number.clone(),
            title: self.title.clone(),
            by_analogy: self.by_analogy,
            quantity,
            fee,
            vat: self.vat,
        })
    }

    /// Fee times quantity, if both can be read.
    fn amount(&self) -> Option<Cents> {
        let quantity = self.quantity.trim().parse().ok()?;
        Cents::parse_german(&self.fee)?.checked_mul(quantity)
    }
}

#[derive(Default)]
pub struct ServicesState {
    prices: Vec<Service>,
    /// What each hit becomes when it is chosen.
    hits: Vec<Item>,
    /// The imported lists, as offered after the price list and the Beihilfe.
    lists: Vec<FeeListInfo>,
    /// Where the search looks; `None` is the price list.
    source: Option<FeeList>,
    list_items: Vec<FeeItem>,
    /// The card `source` is for: a choice must not reach the next patient.
    source_patient: Option<PatientId>,
    items: Vec<Item>,
    model: Rc<VecModel<ServiceItem>>,
    /// Everything recorded for the open card, newest first.
    recorded: Vec<PerformedService>,
    /// The recorded service being changed.
    editing: Option<PerformedService>,
    /// The day the panel was opened for: „Wie am …“ is about the one before.
    day: Option<Date>,
}

fn with_session<R>(f: impl FnOnce(&mut Session, &mut ServicesState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.services)),
        _ => None,
    })
}

pub(crate) fn german(d: Date) -> String {
    d.strftime("%d.%m.%Y").to_string()
}

/// How well an item of a price or fee list fits what was typed; lower is
/// better, `None` does not fit.
pub(crate) fn rank(query: &str, number: &str, title: &str) -> Option<u8> {
    let query = query.trim();
    if query.is_empty() {
        return Some(3);
    }
    if number.eq_ignore_ascii_case(query) {
        return Some(0);
    }
    if number.to_lowercase().starts_with(&query.to_lowercase()) {
        return Some(1);
    }
    let title = search_key(title);
    search_key(query)
        .split(' ')
        .all(|word| title.contains(word))
        .then_some(2)
}

pub fn wire(ui: &AppWindow) {
    let v = ui.global::<Svc>();
    let w = ui.as_weak();
    v.on_start(move || start_here(&w.unwrap()));
    let w = ui.as_weak();
    v.on_start_plan(move || start(&w.unwrap(), true, None));
    let w = ui.as_weak();
    v.on_search(move |q| search(&w.unwrap(), &q));
    let w = ui.as_weak();
    v.on_add(move |i| {
        let ui = w.unwrap();
        let hit = with_app(|app| {
            let hit = usize::try_from(i).ok()?;
            app.services.hits.get(hit).cloned()
        });
        if let Some(item) = hit {
            add(&ui, item);
            let v = ui.global::<Svc>();
            v.set_query("".into());
            v.set_hits(ModelRc::default());
        }
    });
    let w = ui.as_weak();
    v.on_choose_source(move |i| choose_source(&w.unwrap(), i));
    let w = ui.as_weak();
    v.on_add_other(move || add_other(&w.unwrap()));
    let w = ui.as_weak();
    v.on_repeat_last(move || repeat_last(&w.unwrap()));
    let w = ui.as_weak();
    v.on_remove(move |i| {
        with_app(|app| {
            let state = &mut app.services;
            if let Some(i) = usize::try_from(i).ok().filter(|i| *i < state.items.len()) {
                state.items.remove(i);
                state.model.remove(i);
            }
        });
        show_sum(&w.unwrap());
    });
    let w = ui.as_weak();
    v.on_set_quantity(move |i, text| change(&w.unwrap(), i, |item| item.quantity = text.into()));
    let w = ui.as_weak();
    v.on_set_fee(move |i, text| change(&w.unwrap(), i, |item| item.fee = text.into()));
    let w = ui.as_weak();
    v.on_set_analogy(move |i, on| change(&w.unwrap(), i, |item| item.by_analogy = on));
    let w = ui.as_weak();
    v.on_day_edited(move || w.unwrap().global::<Svc>().set_error("".into()));
    let w = ui.as_weak();
    v.on_save(move || save(&w.unwrap(), false));
    let w = ui.as_weak();
    v.on_withdraw(move || save(&w.unwrap(), true));
    let w = ui.as_weak();
    v.on_cancel(move || close(&w.unwrap()));
    let w = ui.as_weak();
    v.on_select(move |i| select(&w.unwrap(), i));
    let w = ui.as_weak();
    v.on_toggle_all(move || {
        let ui = w.unwrap();
        let v = ui.global::<Svc>();
        v.set_show_all(!v.get_show_all());
        show_recorded(&ui);
    });
    let w = ui.as_weak();
    v.on_write_invoice(move || {
        if let Some(patient) = patients_ui::current_patient() {
            crate::billing_ui::write_for(&w.unwrap(), patient);
        }
    });
}

pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    let v = ui.global::<Svc>();
    let role = s.user().role;
    v.set_allowed(role.allows(Permission::RecordServices));
    v.set_can_bill(role.allows(Permission::Billing));
    v.set_can_plan(
        role.allows(Permission::RecordServices) && role.allows(Permission::WriteClinical),
    );
}

/// Closes the panel without saving.
pub fn close(ui: &AppWindow) {
    with_app(|app| {
        app.services.items.clear();
        app.services.model.set_vec(Vec::new());
        app.services.hits.clear();
        app.services.editing = None;
    });
    let v = ui.global::<Svc>();
    v.set_open(false);
    v.set_editing(false);
    v.set_planning(false);
    v.set_handed_out(true);
    v.set_query("".into());
    v.set_hits(ModelRc::default());
    v.set_items(ModelRc::default());
    v.set_sum("".into());
    v.set_last_visit("".into());
    v.set_other_title("".into());
    v.set_other_fee("".into());
    v.set_error("".into());
    v.set_info("".into());
}

/// Forgets everything (lock).
pub fn clear(ui: &AppWindow) {
    close(ui);
    with_app(|app| app.services = ServicesState::default());
    let v = ui.global::<Svc>();
    v.set_allowed(false);
    v.set_can_bill(false);
    v.set_can_plan(false);
    v.set_show_all(false);
    v.set_rows(ModelRc::default());
    v.set_rows_info("".into());
    v.set_sources(ModelRc::default());
    v.set_source(0);
}

/// Loads the services of the open card.
pub fn refresh(ui: &AppWindow) {
    let v = ui.global::<Svc>();
    if !v.get_allowed() {
        return;
    }
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let result = with_session(|s, state| {
        state.recorded = s.performed_services(patient)?;
        Ok::<_, AppError>(())
    });
    match result {
        Some(Ok(())) => show_recorded(ui),
        Some(Err(e)) => v.set_rows_info(e.to_string().into()),
        None => {}
    }
}

/// A card was opened: start with the newest services. Those of the card before
/// go first, so that none is left if loading fails.
pub fn card_opened(ui: &AppWindow) {
    close(ui);
    let patient = patients_ui::current_patient();
    with_app(|app| {
        let state = &mut app.services;
        state.recorded.clear();
        if state.source_patient != patient {
            state.source = None;
            state.source_patient = None;
        }
    });
    show_recorded(ui);
    ui.global::<Svc>().set_show_all(false);
    propose_source(patient);
    refresh(ui);
}

/// The list of fees used for this patient the last time. A choice made since on
/// the same card stays.
fn propose_source(patient: Option<PatientId>) {
    let Some(patient) = patient else {
        return;
    };
    with_session(|s, state| {
        if state.source_patient != Some(patient) {
            // Without a proposal it is the price list, as for everybody new.
            state.source = s.proposed_fee_list(patient).unwrap_or_default();
            state.source_patient = Some(patient);
        }
    });
}

fn show_recorded(ui: &AppWindow) {
    let v = ui.global::<Svc>();
    let all = v.get_show_all();
    let (rows, count, sum) = with_app(|app| {
        let list = &app.services.recorded;
        let open = || list.iter().filter(|p| p.invoice.is_none());
        let sum = open().fold(Cents::ZERO, |sum, p| sum + p.data.amount());
        let rows: Vec<ServiceRow> = list
            .iter()
            .take(if all { usize::MAX } else { ROWS })
            .map(row)
            .collect();
        (rows, open().count(), sum)
    });
    v.set_rows_info(
        match (rows.is_empty(), count) {
            (true, _) => "Noch keine erfasst".to_owned(),
            (_, 0) => String::new(),
            (_, 1) => format!("Eine noch nicht abgerechnet ({sum})"),
            (_, n) => format!("{n} noch nicht abgerechnet ({sum})"),
        }
        .into(),
    );
    v.set_rows(ModelRc::new(VecModel::from(rows)));
}

fn row(p: &PerformedService) -> ServiceRow {
    let d = &p.data;
    let times = if d.quantity > 1 {
        format!("{} × ", d.quantity)
    } else {
        String::new()
    };
    let title = format!("{times}{} {}", d.number, d.title);
    let state = p
        .invoice
        .map_or_else(|| "offen".to_owned(), |n| format!("Rechnung {n}"));
    let batch = p
        .sold_batch
        .as_ref()
        .filter(|b| !b.is_empty())
        .map(|b| format!(" · Ch.-B. {b}"))
        .unwrap_or_default();
    ServiceRow {
        title: title.trim().into(),
        info: format!("{} · {} · {state}{batch}", german(d.day), d.amount()).into(),
        billed: p.invoice.is_some(),
    }
}

/// „Leistungen erfassen“ on the card. Opened from an appointment, it begins with
/// the services of its type.
fn start_here(ui: &AppWindow) {
    let v = ui.global::<Svc>();
    let in_use = v.get_open() && !v.get_editing() && !v.get_planning();
    let of_appointment = patients_ui::opened_from()
        .filter(|_| !in_use)
        .and_then(|a| {
            let proposal = with_session(|s, _| s.services_to_record(&a))?;
            proposal.ok().flatten().map(|p| (a, p))
        })
        .filter(|(_, p)| !p.services.is_empty() || p.gone > 0);
    match of_appointment {
        Some((a, proposal)) => propose(ui, &a, &proposal),
        None => start(ui, false, None),
    }
}

/// The services of an appointment that is done, on its card: filled in, but not
/// saved (REQ-CAL-11).
pub fn propose(ui: &AppWindow, a: &AppointmentView, proposal: &ServiceProposal) {
    start(ui, false, Some(a.data.day));
    let v = ui.global::<Svc>();
    if !v.get_open() {
        return;
    }
    for d in &proposal.services {
        add(ui, Item::new(d));
    }
    let mut info = Vec::new();
    if !proposal.services.is_empty() {
        info.push(format!(
            "Vorschlag für „{}“. Bitte prüfen: Erfasst ist erst, was Sie speichern.",
            a.data.title
        ));
    }
    match proposal.gone {
        0 => {}
        1 => info.push("Eine Leistung dieser Terminart steht nicht mehr in der Preisliste.".into()),
        n => info.push(format!(
            "{n} Leistungen dieser Terminart stehen nicht mehr in der Preisliste."
        )),
    }
    info.push(v.get_info().into());
    info.retain(|t| !t.is_empty());
    v.set_info(info.join(" ").into());
}

/// Opens the panel, to record services or to plan them for a cost
/// information. Without a day it is that of the appointment the card was opened
/// from, or today.
fn start(ui: &AppWindow, planning: bool, day: Option<Date>) {
    let v = ui.global::<Svc>();
    if v.get_open() && !v.get_editing() && v.get_planning() == planning {
        return;
    }
    // A day that cannot be read must not become an invoice about today.
    if !planning && day.is_none() && !patients_ui::check_day(ui) {
        return;
    }
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    close(ui);
    crate::dx_ui::close(ui);
    crate::product_use_ui::put_away(ui);
    let about = || patients_ui::entry_about().and_then(crate::calendar_ui::practice_day);
    let on = day.or_else(about).unwrap_or_else(today);
    let result = with_session(|s, state| {
        state.prices = s.services(false)?;
        state.day = Some(on);
        let last = s.services_of_last_visit(patient, on)?;
        let day = state
            .recorded
            .iter()
            // What was sold is not repeated.
            .filter(|p| p.sold_batch.is_none() && p.data.day < on)
            .map(|p| p.data.day)
            .max();
        let informed = s.has_consent(patient, ConsentKind::Kosteninformation)?;
        Ok::<_, AppError>((state.prices.is_empty(), last.len(), day, informed))
    });
    v.set_day(german(on).into());
    show_sources(ui);
    with_app(|app| v.set_items(app.services.model.clone().into()));
    match result {
        Some(Ok((no_prices, count, day, informed))) => {
            if let Some(day) = day {
                let services = if count == 1 { "Leistung" } else { "Leistungen" };
                v.set_last_visit(format!("Wie am {} ({count} {services})", german(day)).into());
            }
            if no_prices {
                v.set_info(
                    "Ihre Preisliste ist noch leer. Sie finden sie unter „Rechnungen“, „Preisliste“."
                        .into(),
                );
            } else if !informed && !planning && v.get_can_plan() {
                v.set_info(
                    "Noch ist keine Kosteninformation vermerkt. Sie gehört vor die Behandlung, wenn \
                     nicht sicher ist, dass eine Versicherung alles zahlt (§ 630c Abs. 3 BGB)."
                        .into(),
                );
            }
        }
        Some(Err(e)) => v.set_error(e.to_string().into()),
        None => return,
    }
    v.set_planning(planning);
    v.set_open(true);
}

/// Offers the price list, the Beihilfe and the imported lists, and reads the
/// chosen one anew: it may have changed or gone since the panel was last open.
fn show_sources(ui: &AppWindow) {
    let v = ui.global::<Svc>();
    let result = with_session(|s, state| {
        state.lists = s.fee_lists()?;
        if let Some(FeeList::Imported(id)) = &state.source
            && !state.lists.iter().any(|l| l.id == *id)
        {
            state.source = None;
        }
        state.list_items = match &state.source {
            Some(list) => s.fee_list(list)?,
            None => Vec::new(),
        };
        let chosen = match &state.source {
            None => 0,
            Some(FeeList::Beihilfe) => 1,
            Some(FeeList::Imported(id)) => state
                .lists
                .iter()
                .position(|l| l.id == *id)
                .map_or(0, |i| i + 2),
        };
        let names: Vec<SharedString> = ["Preisliste", "Beihilfe des Bundes"]
            .into_iter()
            .map(SharedString::from)
            .chain(state.lists.iter().map(|l| l.name.clone().into()))
            .collect();
        Ok::<_, AppError>((names, chosen))
    });
    match result {
        Some(Ok((names, chosen))) => {
            v.set_sources(ModelRc::new(VecModel::from(names)));
            v.set_source(i32::try_from(chosen).unwrap_or(0));
        }
        Some(Err(e)) => v.set_error(e.to_string().into()),
        None => {}
    }
}

fn choose_source(ui: &AppWindow, i: i32) {
    with_app(|app| {
        let state = &mut app.services;
        state.source = match usize::try_from(i).unwrap_or(0) {
            0 => None,
            1 => Some(FeeList::Beihilfe),
            i => state
                .lists
                .get(i - 2)
                .map(|l| FeeList::Imported(l.id.clone())),
        };
    });
    show_sources(ui);
    let query = ui.global::<Svc>().get_query();
    search(ui, &query);
}

/// „12,00 – 20,50 €“, or whatever the list says about the amount.
pub(crate) fn fee_range(item: &FeeItem) -> String {
    match (item.min, item.max) {
        (Some(a), Some(b)) if a != b => format!("{} – {b}", a.plain()),
        (_, Some(b)) => b.to_string(),
        (Some(a), None) => format!("ab {a}"),
        (None, None) => String::new(),
    }
}

/// The best `HIT_LIMIT` of `all`, in their order among equals.
fn best<T>(all: impl Iterator<Item = (u8, T)>) -> impl Iterator<Item = T> {
    let mut hits: Vec<(u8, T)> = all.collect();
    hits.sort_by_key(|(rank, _)| *rank); // stable: the order of the list
    hits.into_iter().take(HIT_LIMIT).map(|(_, hit)| hit)
}

fn search(ui: &AppWindow, q: &str) {
    let rows: Vec<ServiceHit> = with_app(|app| {
        let state = &mut app.services;
        let found: Vec<(Item, String)> = if q.trim().is_empty() {
            Vec::new()
        } else if let Some(list) = &state.source {
            best(state.list_items.iter().filter_map(|i| {
                let text = format!("{} {}", i.heading, i.text);
                Some((rank(q, &i.number, &text)?, i))
            }))
            .map(|i| (Item::from_list(i, list), fee_range(i)))
            .collect()
        } else {
            best(
                state
                    .prices
                    .iter()
                    .filter_map(|s| Some((rank(q, &s.data.number, &s.data.title)?, s))),
            )
            .map(|s| (Item::from_price_list(s), s.data.fee.to_string()))
            .collect()
        };
        let rows = found
            .iter()
            .map(|(item, fee)| ServiceHit {
                number: item.number.clone().into(),
                title: item.title.clone().into(),
                fee: fee.into(),
            })
            .collect();
        state.hits = found.into_iter().map(|(item, _)| item).collect();
        rows
    });
    ui.global::<Svc>()
        .set_hits(ModelRc::new(VecModel::from(rows)));
}

fn item_row(item: &Item, hint: &str) -> ServiceItem {
    ServiceItem {
        number: item.number.clone().into(),
        title: item.title.clone().into(),
        quantity: item.quantity.clone().into(),
        fee: item.fee.clone().into(),
        by_analogy: item.by_analogy,
        amount: item
            .amount()
            .map_or_else(|| "–".to_owned(), |a| a.to_string())
            .into(),
        hint: hint.into(),
    }
}

/// Hints for fees above the maximum of a fee list.
fn hint(item: &Item) -> String {
    let Some(fee) = Cents::parse_german(&item.fee) else {
        return String::new();
    };
    with_session(|s, _| s.fee_hints(item.source.as_ref(), &item.number, fee))
        .and_then(Result::ok)
        .unwrap_or_default()
        .join(" ")
}

fn add(ui: &AppWindow, item: Item) {
    let row = item_row(&item, &hint(&item));
    with_app(|app| {
        app.services.model.push(row);
        app.services.items.push(item);
    });
    ui.global::<Svc>().set_error("".into());
    show_sum(ui);
}

fn add_other(ui: &AppWindow) {
    let v = ui.global::<Svc>();
    let title = v.get_other_title().trim().to_owned();
    let fee = v.get_other_fee().trim().to_owned();
    if title.is_empty() && fee.is_empty() {
        return;
    }
    if title.is_empty() || Cents::parse_german(&fee).is_none() {
        v.set_error("Bitte Text und Preis der Leistung angeben.".into());
        return;
    }
    add(
        ui,
        Item {
            service_id: None,
            number: String::new(),
            title,
            by_analogy: false,
            quantity: "1".into(),
            fee,
            vat: VatKind::Healing,
            source: None,
        },
    );
    v.set_other_title("".into());
    v.set_other_fee("".into());
}

fn repeat_last(ui: &AppWindow) {
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    let of_last_visit = |s: &mut Session, state: &mut ServicesState| {
        s.services_of_last_visit(patient, state.day.unwrap_or_else(today))
    };
    match with_session(of_last_visit) {
        Some(Ok(list)) => {
            for d in &list {
                add(ui, Item::new(d));
            }
        }
        Some(Err(e)) => ui.global::<Svc>().set_error(e.to_string().into()),
        None => {}
    }
}

/// Changes one item. The row is updated in place: replacing the list would
/// take the focus out of the field being typed in.
fn change(ui: &AppWindow, i: i32, f: impl FnOnce(&mut Item)) {
    let changed = with_app(|app| {
        let i = usize::try_from(i).ok()?;
        let item = app.services.items.get_mut(i)?;
        f(item);
        Some((i, item.clone()))
    });
    if let Some((i, item)) = changed {
        let row = item_row(&item, &hint(&item));
        with_app(|app| app.services.model.set_row_data(i, row));
        show_sum(ui);
    }
}

fn show_sum(ui: &AppWindow) {
    let sum = with_app(|app| {
        app.services
            .items
            .iter()
            .try_fold(Cents::ZERO, |sum, i| sum.checked_add(i.amount()?))
    });
    ui.global::<Svc>()
        .set_sum(sum.map_or_else(|| "–".to_owned(), |s| s.to_string()).into());
}

/// Opens a recorded service for a change.
fn select(ui: &AppWindow, i: i32) {
    let found = with_app(|app| {
        let i = usize::try_from(i).ok()?;
        app.services.recorded.get(i).cloned()
    });
    let Some(p) = found.filter(|p| p.invoice.is_none()) else {
        return;
    };
    close(ui);
    crate::dx_ui::close(ui);
    crate::product_use_ui::put_away(ui);
    let v = ui.global::<Svc>();
    v.set_day(german(p.data.day).into());
    v.set_editing(true);
    with_app(|app| v.set_items(app.services.model.clone().into()));
    add(ui, Item::new(&p.data));
    with_app(|app| app.services.editing = Some(p));
    v.set_open(true);
}

/// Puts the cost information into the record and shows it.
fn save_plan(ui: &AppWindow, patient: PatientId) {
    let v = ui.global::<Svc>();
    let handed_out = v.get_handed_out();
    let result = with_session(|s, state| {
        let items = state
            .items
            .iter()
            .map(|i| i.data(today()))
            .collect::<Result<Vec<_>, _>>()?;
        s.create_cost_information(patient, &items, handed_out)
            .map_err(|e| e.to_string())
    });
    match result {
        Some(Ok(file)) => {
            close(ui);
            patients_ui::show_new_attachment(ui, file);
        }
        Some(Err(e)) => v.set_error(SharedString::from(e)),
        None => {}
    }
}

fn save(ui: &AppWindow, withdrawn: bool) {
    let v = ui.global::<Svc>();
    let Some(patient) = patients_ui::current_patient() else {
        return;
    };
    if v.get_planning() {
        return save_plan(ui, patient);
    }
    let Some(day) = parse_german_date(v.get_day().trim()) else {
        v.set_error("Bitte den Behandlungstag als TT.MM.JJJJ angeben.".into());
        return;
    };
    let result = with_session(|s, state| {
        // Taking back keeps what was recorded, whatever is typed here.
        if let Some(p) = state.editing.as_ref().filter(|_| withdrawn) {
            return s
                .change_service(&p.id, &p.data, true)
                .map_err(|e| e.to_string());
        }
        let items = state
            .items
            .iter()
            .map(|i| i.data(day))
            .collect::<Result<Vec<_>, _>>()?;
        match (&state.editing, items.first()) {
            (_, None) => Err("Bitte mindestens eine Leistung auswählen.".to_owned()),
            (Some(p), Some(data)) => s
                .change_service(&p.id, data, false)
                .map_err(|e| e.to_string()),
            (None, Some(_)) => s
                .record_services_from(patient, &items, state.source.as_ref())
                .map_err(|e| e.to_string()),
        }
    });
    match result {
        Some(Ok(())) => {
            close(ui);
            refresh(ui);
        }
        Some(Err(e)) => v.set_error(SharedString::from(e)),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_win_over_texts() {
        assert_eq!(rank("21.1", "21.1", "Akupunktur"), Some(0));
        assert_eq!(rank("21", "21.1", "Akupunktur"), Some(1));
        assert_eq!(rank("2A", "2a", "Anamnese"), Some(0));
        assert_eq!(
            rank("ÄRZT beratung", "5", "Beratung, auch ärztlich"),
            Some(2)
        );
        assert_eq!(rank("massage", "5", "Beratung"), None);
        assert_eq!(rank("", "5", "Beratung"), Some(3));
    }

    #[test]
    fn typed_values_are_checked() {
        let item = |quantity: &str, fee: &str| Item {
            service_id: None,
            number: "1".into(),
            title: "Beratung".into(),
            by_analogy: false,
            quantity: quantity.into(),
            fee: fee.into(),
            vat: VatKind::Healing,
            source: None,
        };
        let day = today();
        let d = item(" 2 ", "12,5").data(day).unwrap();
        assert_eq!((d.quantity, d.fee), (2, Cents(1250)));
        assert_eq!(item("2", "12,5").amount(), Some(Cents(2500)));
        for (q, f) in [
            ("0", "1"),
            ("", "1"),
            ("1,5", "1"),
            ("-1", "1"),
            ("1", ""),
            ("1", "x"),
        ] {
            assert!(item(q, f).data(day).is_err(), "{q} {f}");
        }
        assert_eq!(item("x", "1").amount(), None);
    }
}
