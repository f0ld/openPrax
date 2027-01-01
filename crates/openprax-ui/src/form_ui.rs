//! The form „Ausgabe buchen“ and „Sonstige Einnahme“ (P7-10, P7-11): filling,
//! proposals, the draft, and booking. What the typed values mean is in
//! `booking_input`.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::time::Duration;

use jiff::civil::Date;
use openprax_app::einvoice::{DocumentKind, EInvoice, PICTURE_WARNING, Picture};
use openprax_app::{
    AppError, BookedAsset, NewBooking, OwnReceipt, ReceiptFilter, Session, StoredBooking, today,
};
use openprax_catalogs::euer;
use openprax_domain::Cents;
use openprax_domain::accounting::{Category, ReceiptKind, Rule};
use openprax_domain::billing::contained_tax;
use openprax_domain::booking::{BankEntryRef, BookingWay, LineData, VAT_RATES};
use openprax_domain::depreciation::Method;
use openprax_domain::tax_year::YearAnswers;
use slint::{ComponentHandle, Model as _, ModelRc, SharedString, VecModel};

use crate::accounting_ui::{focus, message, with_session, with_state};
use crate::billing_ui::model;
use crate::booking_input::{self as input, Asks, Field, FormInput, LINEAR, LineInput, Problem};
use crate::services_ui::german;
use crate::{AppWindow, Books, Form, FormLine, Receipts, bank_debits_ui, journal_ui, receipts_ui};

/// Typing pauses this long before it is saved.
const DRAFT_DELAY: Duration = Duration::from_millis(500);
/// Positions of an e-invoice that are named.
const NAMED_ITEMS: usize = 10;

/// The open form, beyond what its fields show.
pub struct FormState {
    /// Keys of the categories in the list, the first is none.
    keys: Vec<String>,
    /// Like the lines of the form.
    keeps: Vec<Option<String>>,
    receipts: Vec<String>,
    bank: Option<BankEntryRef>,
    draft: Option<String>,
    /// Typed since the draft was saved.
    dirty: bool,
    /// „Buchen“ was tried: what is wrong stays marked while it is corrected.
    attempted: bool,
    /// The category comes from the last booking for this name.
    proposed: bool,
    /// The name the last booking was looked up for. Other fields must not
    /// bring a proposal back that the person has changed.
    looked_up: String,
    origin: Origin,
}

/// Where the form was opened, and where it leads back to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Receipts,
    Journal,
    /// A bank statement on the page of the invoices.
    Statement,
}

/// A payment on a bank statement that is to be booked.
#[derive(Debug, Clone)]
pub struct Payment {
    pub day: Date,
    pub entry: BankEntryRef,
    /// The bill that seems to belong to it.
    pub receipt: Option<String>,
}

/// How a form starts.
struct Start {
    input: FormInput,
    draft: Option<String>,
    origin: Origin,
    receipt_label: String,
    note: String,
}

pub fn wire(ui: &AppWindow) {
    let f = ui.global::<Form>();
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            f.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $arg:ident) => {{
            let w = ui.as_weak();
            f.$set(move |$arg| $f(&w.unwrap(), $arg));
        }};
    }
    on!(on_edited, edited);
    on!(on_line_edited, line_edited, i);
    on!(on_add_line, add_line);
    on!(on_remove_line, remove_line, i);
    on!(on_direction_chosen, direction_chosen);
    on!(on_book, book);
    on!(on_close, |ui: &AppWindow| {
        ui.global::<Books>().invoke_back();
    });
    on!(on_discard, discard);
}

fn ways(income: bool) -> &'static [BookingWay] {
    if income {
        &BookingWay::ALL[..3]
    } else {
        &BookingWay::ALL
    }
}

/// Keys and names of the categories this person can choose, in this direction.
fn choices(all: &[&'static Category], income: bool) -> (Vec<String>, Vec<SharedString>) {
    let mut keys = vec![String::new()];
    let mut names = vec![SharedString::from("bitte wählen")];
    // Income first what is income, then what comes back.
    let mut offered: Vec<_> = all.iter().filter(|c| input::offered(c, income)).collect();
    if income {
        offered.sort_by_key(|c| c.side == openprax_domain::accounting::Side::Expense);
    }
    for c in offered {
        keys.push(c.key.clone());
        names.push(input::category_label(c, income).into());
    }
    (keys, names)
}

fn vat_index(percent: u8) -> u8 {
    let at = VAT_RATES.iter().position(|p| *p == percent);
    at.and_then(|i| u8::try_from(i + 1).ok()).unwrap_or(0)
}

fn index(n: u8) -> i32 {
    i32::from(n)
}

fn small(n: i32) -> u8 {
    u8::try_from(n).unwrap_or(0)
}

fn to_row(line: &LineInput, keys: &[String]) -> FormLine {
    let at = keys.iter().position(|k| *k == line.category).unwrap_or(0);
    FormLine {
        category: i32::try_from(at).unwrap_or(0),
        amount: line.amount.as_str().into(),
        vat: index(line.vat),
        vat_amount: line.vat_amount.as_str().into(),
        apart: line.apart.as_str().into(),
        private: line.private.as_str().into(),
        private_unit: i32::from(line.private_euro),
        pieces: line.pieces.as_str().into(),
        note: line.note.as_str().into(),
        recipient: line.recipient.as_str().into(),
        participants: line.participants.as_str().into(),
        occasion: line.occasion.as_str().into(),
        restaurant: line.restaurant,
        place: line.place.as_str().into(),
        meal_day: line.meal_day.as_str().into(),
        delivered: line.delivered.as_str().into(),
        asset_name: line.asset_name.as_str().into(),
        asset_kind: index(line.asset_kind),
        electric: line.electric,
        asset_day: line.asset_day.as_str().into(),
        asset_years: line.asset_years.as_str().into(),
        asset_method: index(line.asset_method),
        keeps_asset: line.keeps_asset.is_some(),
        ..FormLine::default()
    }
}

fn from_row(row: &FormLine, keys: &[String], keeps: Option<String>) -> LineInput {
    let key = usize::try_from(row.category).ok().and_then(|i| keys.get(i));
    LineInput {
        category: key.cloned().unwrap_or_default(),
        amount: row.amount.to_string(),
        vat: small(row.vat),
        vat_amount: row.vat_amount.to_string(),
        apart: row.apart.to_string(),
        private: row.private.to_string(),
        private_euro: row.private_unit == 1,
        pieces: row.pieces.to_string(),
        note: row.note.to_string(),
        recipient: row.recipient.to_string(),
        participants: row.participants.to_string(),
        occasion: row.occasion.to_string(),
        restaurant: row.restaurant,
        place: row.place.to_string(),
        meal_day: row.meal_day.to_string(),
        delivered: row.delivered.to_string(),
        asset_name: row.asset_name.to_string(),
        asset_kind: small(row.asset_kind),
        electric: row.electric,
        asset_day: row.asset_day.to_string(),
        asset_years: row.asset_years.to_string(),
        asset_method: small(row.asset_method),
        keeps_asset: keeps,
    }
}

/// What is in the fields.
fn read(ui: &AppWindow) -> Option<FormInput> {
    let f = ui.global::<Form>();
    let income = f.get_direction() == 1;
    let way = usize::try_from(f.get_way()).ok();
    let way = way.and_then(|i| ways(income).get(i).copied());
    let lines: Vec<FormLine> = f.get_lines().iter().collect();
    with_state(|a| {
        let state = a.form.as_ref()?;
        Some(FormInput {
            income,
            party: f.get_party().to_string(),
            day: f.get_day().to_string(),
            way: way.unwrap_or(BookingWay::Transfer),
            recurring: f.get_recurring(),
            due: f.get_due().to_string(),
            belongs: f.get_belongs().to_string(),
            lines: lines
                .iter()
                .enumerate()
                .map(|(i, row)| from_row(row, &state.keys, state.keeps.get(i).cloned().flatten()))
                .collect(),
            receipts: state.receipts.clone(),
            bank: state.bank.clone(),
        })
    })
}

/// Puts values into the fields. The list of categories follows the direction.
fn write(ui: &AppWindow, typed: &FormInput) {
    let all = with_session(|s, _| s.booking_categories().unwrap_or_default()).unwrap_or_default();
    let (keys, names) = choices(&all, typed.income);
    let f = ui.global::<Form>();
    f.set_direction(i32::from(typed.income));
    let allowed = ways(typed.income);
    // A list that is set anew, even with the same entries, loses its choice.
    if !f.get_categories().iter().eq(names.iter().cloned()) {
        f.set_categories(model(names));
    }
    let labels: Vec<SharedString> = allowed.iter().map(|w| w.label().into()).collect();
    if !f.get_ways().iter().eq(labels.iter().cloned()) {
        f.set_ways(model(labels));
    }
    let way = allowed.iter().position(|w| *w == typed.way).unwrap_or(0);
    f.set_way(i32::try_from(way).unwrap_or(0));
    f.set_party(typed.party.as_str().into());
    f.set_day(typed.day.as_str().into());
    f.set_recurring(typed.recurring);
    f.set_due(typed.due.as_str().into());
    f.set_belongs(typed.belongs.as_str().into());
    let rows: Vec<FormLine> = typed.lines.iter().map(|l| to_row(l, &keys)).collect();
    f.set_lines(ModelRc::new(VecModel::from(rows)));
    with_state(|a| {
        if let Some(state) = &mut a.form {
            state.keys = keys;
            state.keeps = typed.lines.iter().map(|l| l.keeps_asset.clone()).collect();
        }
    });
}

fn open(ui: &AppWindow, start: Start) {
    let typed = start.input;
    with_state(|a| {
        a.form = Some(FormState {
            keys: Vec::new(),
            keeps: Vec::new(),
            receipts: typed.receipts.clone(),
            bank: typed.bank.clone(),
            draft: start.draft.clone(),
            dirty: false,
            attempted: false,
            proposed: false,
            looked_up: typed.party.clone(),
            origin: start.origin,
        });
    });
    write(ui, &typed);
    let f = ui.global::<Form>();
    f.set_receipts(with_payment(&start.receipt_label, typed.bank.as_ref()).into());
    f.set_note(start.note.into());
    f.set_has_draft(start.draft.is_some());
    f.set_error("".into());
    f.set_open(true);
    decorate(ui);
    let key = if typed.party.is_empty() {
        "party"
    } else if typed.day.is_empty() || !typed.receipts.is_empty() && start.draft.is_none() {
        "day"
    } else {
        "0.amount"
    };
    focus(ui, key);
}

/// What the form says about its receipt and the payment on the statement.
fn with_payment(receipt: &str, bank: Option<&BankEntryRef>) -> String {
    let Some(b) = bank else {
        return receipt.to_owned();
    };
    let amount = Cents(b.amount.0.saturating_abs());
    let way = if b.amount < Cents::ZERO { "von" } else { "an" };
    let name = if b.name.is_empty() {
        String::new()
    } else {
        format!(" {way} {}", b.name)
    };
    format!("{receipt} Vom Kontoauszug: {amount}{name}.")
}

/// The drafts of this person that belong to receipts.
pub fn receipts_with_draft(s: &Session) -> Result<HashSet<String>, AppError> {
    Ok(s.booking_drafts()?
        .into_iter()
        .filter_map(|d| d.receipt_id)
        .collect())
}

/// The last draft for this receipt, or without one in this direction.
fn draft_for(s: &Session, receipt: Option<&str>, income: bool) -> Option<(String, FormInput)> {
    let drafts = s.booking_drafts().ok()?;
    drafts
        .into_iter()
        .rev()
        .filter(|d| d.receipt_id.as_deref() == receipt)
        .find_map(|d| {
            let typed: FormInput = serde_json::from_str(&d.content).ok()?;
            (receipt.is_some() || typed.income == income).then_some((d.id, typed))
        })
}

const RESTORED: &str = "Noch nicht gebucht: Ihre Eingaben von vorhin.";
const WITHOUT: &str = "Ohne Beleg.";

/// What was taken over from the last booking for the same name.
fn as_last_time(last: &StoredBooking) -> String {
    let share = last.data.lines.first().filter(|l| {
        // In euros it belongs to that amount only.
        l.private != Cents::ZERO && l.details.private_percent.is_none()
    });
    match share {
        None => "Kategorie, Umsatzsteuer, privater Anteil und Zahlungsweg wie bei der letzten \
                 Buchung für diesen Namen."
            .into(),
        Some(l) => format!(
            "Kategorie, Umsatzsteuer und Zahlungsweg wie bei der letzten Buchung für diesen \
             Namen. Der private Anteil war zuletzt {}. Bitte neu angeben, wenn es wieder einen \
             gibt.",
            Cents(l.private.0.saturating_abs())
        ),
    }
}

pub fn open_blank(ui: &AppWindow, income: bool, origin: Origin) {
    put_away(ui);
    receipts_ui::close(ui);
    let found = with_session(|s, _| draft_for(s, None, income));
    let Some(found) = found else { return };
    let (draft, typed, note) = match found {
        Some((id, typed)) => (Some(id), typed, RESTORED),
        None => (
            None,
            FormInput {
                income,
                ..FormInput::default()
            },
            "",
        ),
    };
    open(
        ui,
        Start {
            input: typed,
            draft,
            origin,
            receipt_label: WITHOUT.into(),
            note: note.into(),
        },
    );
}

/// The form for a payment of a bank statement, beside its bill if there is
/// one. What was typed for it before comes back.
pub fn open_for_payment(ui: &AppWindow, p: &Payment) {
    put_away(ui);
    receipts_ui::close(ui);
    with_state(|a| {
        a.payment = Some(p.clone());
        a.typed_before = None;
    });
    let draft = with_session(|s, _| {
        s.booking_drafts().ok()?.into_iter().rev().find_map(|d| {
            let typed: FormInput = serde_json::from_str(&d.content).ok()?;
            let same = typed.bank.as_ref().is_some_and(|b| b.key == p.entry.key);
            same.then_some((d.id, typed))
        })
    });
    let draft = draft.flatten();
    let receipt = match &draft {
        Some((_, typed)) => typed.receipts.first(),
        None => p.receipt.as_ref(),
    };
    if let Some(id) = receipt {
        receipts_ui::select(ui, id);
        if with_state(|a| a.form.is_some()) {
            return focus(ui, "0.category");
        }
        // Booked or put aside in the meantime.
        receipts_ui::close(ui);
    }
    let (draft, typed, note, proposed) = if let Some((id, mut typed)) = draft {
        typed.receipts.clear();
        (Some(id), typed, RESTORED.to_owned(), false)
    } else {
        let (typed, note) = from_payment(p);
        let proposed = note.is_some();
        (None, typed, note.unwrap_or_default(), proposed)
    };
    open(
        ui,
        Start {
            input: typed,
            draft,
            origin: Origin::Receipts,
            receipt_label: WITHOUT.into(),
            note,
        },
    );
    with_state(|a| {
        if let Some(state) = &mut a.form {
            state.proposed = proposed;
        }
    });
    focus(ui, "0.category");
}

/// What the statement says, and the rest as the last time for this name.
fn from_payment(p: &Payment) -> (FormInput, Option<String>) {
    let income = p.entry.amount < Cents::ZERO;
    let mut line = LineInput {
        amount: Cents(p.entry.amount.0.saturating_abs()).plain(),
        ..LineInput::default()
    };
    let last = with_session(|s, _| s.last_booking_with(&p.entry.name).ok().flatten()).flatten();
    let last = last.filter(|b| like_last_time(&mut line, b, income));
    let note = last.as_ref().map(as_last_time);
    let typed = FormInput {
        income,
        party: p.entry.name.clone(),
        day: german(p.day),
        way: on_statement(last.map(|b| b.data.way)),
        lines: vec![line],
        bank: Some(p.entry.clone()),
        ..FormInput::default()
    };
    (typed, note)
}

/// What is on the statement of the practice was not paid privately.
fn on_statement(way: Option<BookingWay>) -> BookingWay {
    way.filter(|w| *w != BookingWay::Private)
        .unwrap_or(BookingWay::Transfer)
}

/// Before a receipt takes the place of the form. What was typed for a payment
/// of the statement goes along to it.
pub fn make_room(ui: &AppWindow) {
    let typed = read(ui).filter(|t| t.bank.is_some() && t.receipts.is_empty());
    put_away(ui);
    with_state(|a| {
        if a.payment.is_some() && typed.is_some() {
            a.typed_before = typed;
        }
    });
}

/// Fills in what the statement says without replacing what was typed for the
/// bill: the bill knows the amounts, the statement the day.
fn join(typed: &mut FormInput, said: FormInput) {
    typed.day = said.day;
    typed.way = said.way;
    if typed.party.trim().is_empty() {
        typed.party = said.party;
    }
    if !typed.recurring {
        typed.recurring = said.recurring;
        typed.due = said.due;
        typed.belongs = said.belongs;
    }
    if typed.lines.iter().all(|l| l.category.is_empty()) {
        typed.income = said.income;
    }
    match typed.lines.as_mut_slice() {
        [only] if only.amount.trim().is_empty() => match said.lines.as_slice() {
            [line] if !only.category.is_empty() => only.amount.clone_from(&line.amount),
            _ if only.category.is_empty() && only.note.is_empty() => typed.lines = said.lines,
            [line, ..] if only.category.is_empty() => {
                let note = std::mem::take(&mut only.note);
                let more = line.note.is_empty();
                typed.lines = said.lines;
                if more {
                    typed.lines[0].note = note;
                }
            }
            // Typed in parts for the payment, and differently for the bill.
            _ => {}
        },
        lines => {
            if let Some(first) = said.lines.first() {
                for line in lines.iter_mut().filter(|l| l.category.is_empty()) {
                    line.category.clone_from(&first.category);
                    line.private.clone_from(&first.private);
                    line.private_euro = first.private_euro;
                }
            }
        }
    }
}

/// Joins the open form of a bill with its payment.
fn take_payment(ui: &AppWindow, p: &Payment) {
    let Some(mut typed) = read(ui) else { return };
    if typed.bank.as_ref().is_some_and(|b| b.key == p.entry.key) {
        return; // its draft
    }
    let before = with_state(|a| a.typed_before.take());
    let was_typed = before.is_some();
    let said = before.unwrap_or_else(|| from_payment(p).0);
    join(&mut typed, said);
    typed.bank = Some(p.entry.clone());
    write(ui, &typed);
    with_state(|a| {
        if let Some(state) = &mut a.form {
            state.bank.clone_from(&typed.bank);
            state.looked_up.clone_from(&typed.party);
            state.dirty |= was_typed;
        }
    });
    if was_typed {
        // Its draft is part of this one now.
        with_session(|s, _| {
            for d in s.booking_drafts().unwrap_or_default() {
                let same = serde_json::from_str::<FormInput>(&d.content).is_ok_and(|t| {
                    t.receipts.is_empty() && t.bank.is_some_and(|b| b.key == p.entry.key)
                });
                if same {
                    s.delete_booking_draft(&d.id).ok();
                }
            }
        });
        schedule_draft(ui);
    }
    let f = ui.global::<Form>();
    f.set_receipts(with_payment(&f.get_receipts(), typed.bank.as_ref()).into());
    f.set_note("Der Tag kommt vom Kontoauszug.".into());
    decorate(ui);
}

/// What a bill that says it all fills in.
fn from_einvoice(s: &Session, e: &EInvoice, receipt: &str) -> (FormInput, String) {
    let mut typed = FormInput {
        party: e.seller.clone(),
        receipts: vec![receipt.to_owned()],
        ..FormInput::default()
    };
    // Not the day of payment: at the turn of the year the wrong tax year.
    let mut note = format!(
        "Rechnung vom {}. Bitte den Tag eintragen, an dem gezahlt wurde.",
        german(e.issued_on)
    );
    let last = s.last_booking_with(&e.seller).ok().flatten();
    let category = last.and_then(|b| b.data.lines.first().map(|l| l.category.clone()));
    match e.proposal() {
        // For example a deposit that comes back: the form has one direction.
        Ok(parts)
            if parts.iter().any(|p| p.gross < Cents::ZERO)
                && parts.iter().any(|p| p.gross > Cents::ZERO) =>
        {
            note = format!(
                "{note} Ein Teil der Rechnung ist abgezogen, zum Beispiel Pfand. Bitte die \
                 Beträge selbst eintragen."
            );
        }
        Ok(parts) => {
            typed.income = parts.first().is_some_and(|p| p.gross < Cents::ZERO);
            typed.lines = parts
                .iter()
                .map(|p| {
                    let gross = Cents(p.gross.0.saturating_abs());
                    let vat = Cents(p.vat.0.saturating_abs());
                    let exact = vat != contained_tax(gross, p.vat_percent);
                    let offered = category.as_deref().and_then(euer::category);
                    LineInput {
                        category: offered
                            .filter(|c| input::offered(c, typed.income))
                            .map(|c| c.key.clone())
                            .unwrap_or_default(),
                        amount: gross.plain(),
                        vat: vat_index(p.vat_percent),
                        vat_amount: if exact { vat.plain() } else { String::new() },
                        ..LineInput::default()
                    }
                })
                .collect();
        }
        Err(why) => note = format!("{note} {why}"),
    }
    (typed, note)
}

/// The form beside a receipt that waits for its booking.
pub fn open_for_receipt(ui: &AppWindow, id: &str) {
    put_away(ui);
    let found = with_session(|s, a| {
        let number = s
            .receipts(ReceiptFilter::Open)?
            .into_iter()
            .find(|r| r.id == id)
            .map(|r| (r.number, r.kind));
        let Some((number, kind)) = number else {
            return Ok(None);
        };
        a.selected = Some(id.to_owned());
        let label = format!("Mit Beleg {number}.");
        let start = if let Some((draft, typed)) = draft_for(s, Some(id), false) {
            Start {
                input: typed,
                draft: Some(draft),
                origin: Origin::Receipts,
                receipt_label: label,
                note: RESTORED.into(),
            }
        } else {
            let invoice = (kind == ReceiptKind::EInvoice)
                .then(|| s.receipt_einvoice(id).ok().flatten())
                .flatten();
            let (typed, note) = match invoice {
                Some(e) => from_einvoice(s, &e, id),
                None => (
                    FormInput {
                        receipts: vec![id.to_owned()],
                        ..FormInput::default()
                    },
                    String::new(),
                ),
            };
            Start {
                input: typed,
                draft: None,
                origin: Origin::Receipts,
                receipt_label: label,
                note,
            }
        };
        Ok::<_, AppError>(Some(start))
    });
    match found {
        Some(Ok(Some(start))) => {
            open(ui, start);
            if let Some(p) = with_state(|a| a.payment.clone()) {
                take_payment(ui, &p);
            }
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        Some(Ok(None)) | None => {}
    }
}

/// The values of a line of a booking that was undone, without their signs.
fn again(line: &LineData, asset: Option<&String>) -> LineInput {
    let abs = |c: Cents| Cents(c.0.saturating_abs());
    let gross = abs(line.gross);
    let vat = abs(line.vat);
    let text = |c: Cents, only: bool| if only { c.plain() } else { String::new() };
    let entertainment = line.details.entertainment.clone().unwrap_or_default();
    let day = |d: Option<Date>| d.map(german).unwrap_or_default();
    let (private, private_euro) = match line.details.private_percent {
        Some(p) => (p.to_string(), false),
        None => (text(abs(line.private), line.private != Cents::ZERO), true),
    };
    LineInput {
        category: line.category.clone(),
        amount: gross.plain(),
        vat: vat_index(line.vat_percent),
        vat_amount: text(vat, vat != contained_tax(gross, line.vat_percent)),
        apart: String::new(),
        private,
        private_euro,
        pieces: if line.pieces > 1 {
            line.pieces.to_string()
        } else {
            String::new()
        },
        note: line.text.clone(),
        recipient: line
            .details
            .gifts
            .first()
            .map(|g| g.recipient.clone())
            .unwrap_or_default(),
        participants: entertainment.participants,
        occasion: entertainment.occasion,
        restaurant: entertainment.restaurant,
        place: entertainment.place,
        meal_day: day(entertainment.day),
        delivered: day(line.details.delivered_on),
        keeps_asset: asset.cloned(),
        ..LineInput::default()
    }
}

/// Opens the form with what a booking said that was undone.
pub fn open_again(ui: &AppWindow, old: &StoredBooking) {
    put_away(ui);
    let income = old.gross < Cents::ZERO;
    let prepared = with_session(|s, _| {
        let answers = s.year_answers(old.number.year)?;
        let lines: Vec<LineInput> = old
            .data
            .lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let asset = old.assets.iter().find(|(line, _)| *line == i);
                // One that was never bought is entered anew.
                let asset = asset
                    .map(|(_, id)| id)
                    .filter(|id| s.asset_exists(id).unwrap_or(true));
                let mut typed = again(l, asset);
                // Input tax that was deducted in part, not as computed.
                if let Some(c) = euer::category(&l.category) {
                    let usual = input::default_apart(l, c, &answers);
                    if answers.deducts_input_tax() && usual != l.vat_apart {
                        typed.apart = Cents(l.vat_apart.0.saturating_abs()).plain();
                    }
                }
                typed
            })
            .collect();
        Ok::<_, AppError>(lines)
    });
    let lines = match prepared {
        Some(Ok(lines)) => lines,
        Some(Err(e)) => return message(ui, e.to_string(), true),
        None => return,
    };
    let recurrence = old.data.recurrence;
    let typed = FormInput {
        income,
        party: old.data.party.clone(),
        day: german(old.data.day),
        way: old.data.way,
        recurring: recurrence.is_some(),
        due: recurrence.map(|r| german(r.due_on)).unwrap_or_default(),
        // Kept is the year it counted in. If that is just the year of the day,
        // it says nothing about the one that was typed.
        belongs: recurrence
            .filter(|r| r.belongs_to != old.data.day.year())
            .map(|r| r.belongs_to.to_string())
            .unwrap_or_default(),
        lines,
        receipts: old.receipts.iter().map(|(id, _)| id.clone()).collect(),
        bank: old.data.bank.clone(),
    };
    let numbers: Vec<String> = old.receipts.iter().map(|(_, n)| n.to_string()).collect();
    let receipt_label = if numbers.is_empty() {
        WITHOUT.to_owned()
    } else {
        format!("Mit Beleg {}.", numbers.join(", "))
    };
    open(
        ui,
        Start {
            input: typed,
            draft: None,
            origin: Origin::Journal,
            receipt_label,
            note: format!("Die Werte der Buchung {}. Bitte berichtigen.", old.number),
        },
    );
}

/// An Eigenbeleg says who, when and how much.
pub fn prefill_own(ui: &AppWindow, own: &OwnReceipt) {
    let Some(mut typed) = read(ui) else { return };
    typed.party.clone_from(&own.party);
    if typed.bank.is_none() {
        typed.day = german(own.day);
    }
    if let Some(line) = typed.lines.first_mut() {
        line.amount = own.amount.plain();
    }
    write(ui, &typed);
    with_state(|a| {
        if let Some(state) = &mut a.form {
            state.dirty = true;
            state.looked_up.clone_from(&typed.party);
        }
    });
    decorate(ui);
    schedule_draft(ui);
    focus(ui, "0.category");
}

fn preview(typed: &FormInput, i: usize, answers: &YearAnswers) -> String {
    let mut one = typed.clone();
    one.lines = vec![typed.lines[i].clone()];
    "x".clone_into(&mut one.party);
    if one.day.trim().is_empty() {
        one.day = german(today());
    }
    if one.lines[0].asset_name.trim().is_empty() {
        "x".clone_into(&mut one.lines[0].asset_name);
    }
    one.recurring = false;
    let Ok(built) = input::build(&one, answers, today()) else {
        return String::new();
    };
    let Some((_, BookedAsset::New(data))) = built.assets.first() else {
        return String::new();
    };
    if data.method == Method::Never {
        return "Keine Abschreibung: Sie zählt erst, wenn sie verkauft wird.".into();
    }
    let Ok(schedule) = data.asset(&[], None).schedule() else {
        return String::new();
    };
    let years = schedule.years();
    let first: Vec<String> = years
        .iter()
        .take(3)
        .map(|y| format!("{}: {}", y.year, y.regular))
        .collect();
    let mut text = format!("Abschreibung: {}", first.join(", "));
    if years.len() > 3
        && let Some(last) = years.last()
    {
        let _ = write!(text, " … bis {}", last.year);
    }
    text
}

/// Which questions each line asks, what is computed, and what is said about
/// the year.
fn decorate(ui: &AppWindow) {
    let Some(typed) = read(ui) else { return };
    let now = today();
    let year = input::tax_year(&typed, now).unwrap_or(now.year());
    let Some(Ok(answers)) = with_session(|s, _| s.year_answers(year)) else {
        return;
    };
    let f = ui.global::<Form>();
    let rows = f.get_lines();
    let mut total = Cents::ZERO;
    let mut summed = typed.lines.len() > 1;
    for (i, line) in typed.lines.iter().enumerate() {
        let Some(mut row) = rows.row_data(i) else {
            continue;
        };
        let before = row.clone();
        let category = euer::category(&line.category);
        let asks = category.map_or_else(Asks::default, |c| {
            input::asks(c, line, typed.income, &answers)
        });
        row.category_hint = category.map_or_else(Default::default, |c| c.hint.as_str().into());
        row.show_vat = asks.vat;
        row.show_apart = asks.apart;
        row.show_private = asks.private;
        row.show_pieces = asks.pieces;
        row.show_gift = asks.gift;
        row.show_meal = asks.meal;
        row.show_delivery = asks.delivery;
        row.show_asset = asks.asset;
        let pool = category.is_some_and(|c| c.rule == Rule::Pool);
        row.show_asset_kind = asks.asset && !pool;
        row.show_asset_life = asks.asset && !pool && matches!(line.asset_method, LINEAR | 1);
        let vat = input::computed_vat(line);
        row.vat_placeholder = vat.map(Cents::plain).unwrap_or_default().into();
        let apart = category
            .and_then(|c| input::computed_apart(line, c, typed.income, &answers))
            .or(vat);
        row.apart_placeholder = apart.map(Cents::plain).unwrap_or_default().into();
        row.asset_preview = if asks.asset {
            preview(&typed, i, &answers).into()
        } else {
            SharedString::default()
        };
        if row != before {
            rows.set_row_data(i, row);
        }
        if let Some(amount) = input::sum(&line.amount) {
            total = total.checked_add(amount).unwrap_or(total);
            summed |= line.amount.trim_start().contains(['+', '-']);
        }
    }
    f.set_total(if summed && total > Cents::ZERO {
        format!("Zusammen {total}").into()
    } else {
        SharedString::default()
    });
    let day = input::pay_day(&typed, now);
    f.set_day_hint(day.map(|d| german(d).into()).unwrap_or_default());
    f.set_counts_in(if typed.recurring && day.is_some() {
        format!("Zählt im Jahr {year}.").into()
    } else if input::may_be_for_december(&typed, now) {
        format!(
            "Zählt im Jahr {year}. War die Zahlung zum 10. Januar fällig, bitte oben \
             „Regelmäßig wiederkehrende Zahlung“ ankreuzen: Dann zählt sie im Jahr davor."
        )
        .into()
    } else {
        SharedString::default()
    });
    f.set_year_note(if answers.vat_regime.is_none() {
        format!(
            "Für {year} ist noch nicht angegeben, ob die Praxis Umsatzsteuer berechnet. Gebucht \
             wird ohne Abzug von Vorsteuer."
        )
        .into()
    } else {
        SharedString::default()
    });
    // What was marked is checked again while it is corrected.
    if with_state(|a| a.form.as_ref().is_some_and(|s| s.attempted)) {
        let problems = problems_of(&typed, &answers).err().unwrap_or_default();
        show_problems(ui, &problems);
    }
}

/// Everything that stands in the way of booking.
fn problems_of(typed: &FormInput, answers: &YearAnswers) -> Result<input::Built, Vec<Problem>> {
    let built = input::build(typed, answers, today())?;
    let has_receipt = !typed.receipts.is_empty();
    match with_session(|s, _| s.check_booking(&built.booking, has_receipt)) {
        Some(Ok(None)) => Ok(built),
        Some(Ok(Some(e))) => {
            let message = if typed.income {
                input::without_minus(&e.message)
            } else {
                e.message
            };
            Err(vec![Problem {
                line: e.line,
                field: input::field_of(e.line, &message),
                message,
            }])
        }
        Some(Err(e)) => Err(vec![Problem {
            line: None,
            field: Field::General,
            message: e.to_string(),
        }]),
        None => Err(Vec::new()),
    }
}

fn clear_errors(row: &mut FormLine) {
    for e in [
        &mut row.e_category,
        &mut row.e_amount,
        &mut row.e_vat,
        &mut row.e_apart,
        &mut row.e_private,
        &mut row.e_pieces,
        &mut row.e_recipient,
        &mut row.e_participants,
        &mut row.e_occasion,
        &mut row.e_place,
        &mut row.e_meal_day,
        &mut row.e_delivered,
        &mut row.e_asset_name,
        &mut row.e_asset_day,
        &mut row.e_asset_years,
        &mut row.e_asset_method,
    ] {
        *e = SharedString::new();
    }
}

fn put_error(row: &mut FormLine, field: Field, message: SharedString) -> bool {
    let slot = match field {
        Field::Amount => &mut row.e_amount,
        Field::Vat if row.show_vat => &mut row.e_vat,
        Field::Apart if row.show_apart => &mut row.e_apart,
        Field::Private if row.show_private => &mut row.e_private,
        Field::Pieces if row.show_pieces => &mut row.e_pieces,
        Field::Recipient if row.show_gift => &mut row.e_recipient,
        Field::Participants if row.show_meal => &mut row.e_participants,
        Field::Occasion if row.show_meal => &mut row.e_occasion,
        Field::Place if row.show_meal => &mut row.e_place,
        Field::MealDay if row.show_meal => &mut row.e_meal_day,
        Field::Delivered if row.show_delivery => &mut row.e_delivered,
        Field::AssetName if row.show_asset => &mut row.e_asset_name,
        Field::AssetDay if row.show_asset => &mut row.e_asset_day,
        Field::AssetYears if row.show_asset_life => &mut row.e_asset_years,
        Field::AssetMethod if row.show_asset_kind => &mut row.e_asset_method,
        // No such field on the screen: said at the category.
        _ => &mut row.e_category,
    };
    *slot = message;
    true
}

fn show_problems(ui: &AppWindow, problems: &[Problem]) {
    let f = ui.global::<Form>();
    let rows = f.get_lines();
    let mut lines: Vec<FormLine> = rows.iter().collect();
    lines.iter_mut().for_each(clear_errors);
    let mut at = [const { String::new() }; 5];
    let mut general = Vec::new();
    for p in problems {
        let message: SharedString = p.message.as_str().into();
        match (p.line, p.field) {
            (_, Field::Party) => at[0].clone_from(&p.message),
            (_, Field::Day) => at[1].clone_from(&p.message),
            (_, Field::Way) => at[2].clone_from(&p.message),
            (_, Field::Due) => at[3].clone_from(&p.message),
            (_, Field::Belongs) => at[4].clone_from(&p.message),
            (Some(i), field) if i < lines.len() => {
                put_error(&mut lines[i], field, message);
            }
            _ => general.push(p.message.clone()),
        }
    }
    for (i, row) in lines.into_iter().enumerate() {
        if rows.row_data(i).as_ref() != Some(&row) {
            rows.set_row_data(i, row);
        }
    }
    let [party, day, way, due, belongs] = at;
    f.set_e_party(party.into());
    f.set_e_day(day.into());
    f.set_e_way(way.into());
    f.set_e_due(due.into());
    f.set_e_belongs(belongs.into());
    if problems.is_empty() {
        f.set_error("".into());
    } else if general.is_empty() {
        f.set_error("Bitte die markierten Angaben ergänzen.".into());
    } else {
        f.set_error(general.join(" ").into());
    }
}

fn schedule_draft(ui: &AppWindow) {
    let w = ui.as_weak();
    with_state(|a| {
        a.draft_timer
            .start(slint::TimerMode::SingleShot, DRAFT_DELAY, move || {
                if let Some(ui) = w.upgrade() {
                    save_draft(&ui);
                }
            });
    });
}

/// Saves what was typed, or removes the draft if nothing is left of it.
pub fn save_draft(ui: &AppWindow) {
    let Some(typed) = read(ui) else { return };
    let saved = with_session(|s, a| {
        let Some(state) = &mut a.form else {
            return Ok(false);
        };
        if !std::mem::take(&mut state.dirty) {
            return Ok(state.draft.is_some());
        }
        let blank = FormInput {
            income: typed.income,
            receipts: typed.receipts.clone(),
            bank: typed.bank.clone(),
            ..FormInput::default()
        };
        if typed == blank {
            if let Some(id) = state.draft.take() {
                s.delete_booking_draft(&id)?;
            }
            return Ok(false);
        }
        let content = serde_json::to_string(&typed).unwrap_or_default();
        let receipt = typed.receipts.first().map(String::as_str);
        state.draft = Some(s.save_booking_draft(state.draft.as_deref(), receipt, &content)?);
        Ok::<_, AppError>(true)
    });
    match saved {
        Some(Ok(has)) => ui.global::<Form>().set_has_draft(has),
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn touched(ui: &AppWindow) {
    message(ui, "", false);
    with_state(|a| {
        if let Some(state) = &mut a.form {
            state.dirty = true;
        }
    });
    decorate(ui);
    schedule_draft(ui);
}

/// Fills in category, VAT and private part of a booking. `false` if its
/// category is not offered in this direction.
fn like_last_time(line: &mut LineInput, last: &StoredBooking, income: bool) -> bool {
    let first = last.data.lines.first();
    let offered =
        |l: &&LineData| euer::category(&l.category).is_some_and(|c| input::offered(c, income));
    let Some(l) = first.filter(offered) else {
        return false;
    };
    line.category.clone_from(&l.category);
    line.vat = vat_index(l.vat_percent);
    let percent = l.details.private_percent;
    line.private = percent.map(|p| p.to_string()).unwrap_or_default();
    line.private_euro = false;
    true
}

/// Proposes category, VAT, private part and way from the last booking for the
/// same name, as long as the person has not chosen a category.
fn propose(ui: &AppWindow) {
    let Some(mut typed) = read(ui) else { return };
    let proposed = with_state(|a| {
        let state = a.form.as_mut()?;
        if state.looked_up == typed.party {
            return None;
        }
        state.looked_up.clone_from(&typed.party);
        Some(state.proposed)
    });
    let Some(proposed) = proposed else { return };
    let untouched = typed.lines.len() == 1 && typed.lines[0].category.is_empty();
    if !untouched && !proposed {
        return;
    }
    let last = with_session(|s, _| s.last_booking_with(&typed.party).ok().flatten()).flatten();
    let Some(first) = typed.lines.first_mut() else {
        return;
    };
    let found = last.filter(|b| like_last_time(first, b, typed.income));
    if let Some(b) = &found {
        typed.way = if typed.bank.is_some() {
            on_statement(Some(b.data.way))
        } else {
            b.data.way
        };
    } else if proposed {
        first.category.clear();
        first.vat = 0;
        first.private.clear();
    } else {
        return;
    }
    let note = found.as_ref().map(as_last_time);
    write(ui, &typed);
    with_state(|a| {
        if let Some(state) = &mut a.form {
            state.proposed = note.is_some();
        }
    });
    ui.global::<Form>()
        .set_note(note.unwrap_or_default().into());
}

fn edited(ui: &AppWindow) {
    propose(ui);
    touched(ui);
}

fn line_edited(ui: &AppWindow, _line: i32) {
    with_state(|a| {
        if let Some(state) = &mut a.form {
            state.proposed = false;
        }
    });
    touched(ui);
}

fn add_line(ui: &AppWindow) {
    let Some(mut typed) = read(ui) else { return };
    typed.lines.push(LineInput::default());
    write(ui, &typed);
    let new = typed.lines.len() - 1;
    touched(ui);
    focus(ui, &format!("{new}.category"));
}

fn remove_line(ui: &AppWindow, i: i32) {
    let Some(mut typed) = read(ui) else { return };
    let Ok(i) = usize::try_from(i) else { return };
    if typed.lines.len() < 2 || i >= typed.lines.len() {
        return;
    }
    typed.lines.remove(i);
    write(ui, &typed);
    touched(ui);
    focus(ui, &format!("{}.amount", i.saturating_sub(1)));
}

fn direction_chosen(ui: &AppWindow) {
    // The fields still belong to the categories of the direction before.
    let now = ui.global::<Form>().get_direction();
    ui.global::<Form>().set_direction(1 - now);
    let Some(mut typed) = read(ui) else { return };
    typed.income = now == 1;
    for line in &mut typed.lines {
        let offered =
            euer::category(&line.category).is_some_and(|c| input::offered(c, typed.income));
        if !offered {
            line.category.clear();
        }
    }
    if typed.income && typed.way == BookingWay::Private {
        typed.way = BookingWay::Transfer;
    }
    write(ui, &typed);
    touched(ui);
}

/// What an e-invoice says, in words.
pub fn invoice_text(e: &EInvoice) -> String {
    let abs = |c: Cents| Cents(c.0.saturating_abs());
    let what = if e.kind == DocumentKind::CreditNote {
        "Gutschrift"
    } else {
        "E-Rechnung"
    };
    let mut text = format!(
        "{what} {} von {} vom {}. Summe {}, darin Umsatzsteuer {}.",
        e.number,
        e.seller,
        german(e.issued_on),
        abs(e.gross),
        abs(e.vat)
    );
    if let Some(due) = e.due_on {
        let _ = write!(text, " Fällig am {}.", german(due));
    }
    if !e.lines.is_empty() {
        let names: Vec<&str> = e
            .lines
            .iter()
            .take(NAMED_ITEMS)
            .map(|l| l.name.as_str())
            .collect();
        let _ = write!(text, " Positionen: {}", names.join(", "));
        if e.lines.len() > NAMED_ITEMS {
            text.push_str(" und weitere");
        }
        text.push('.');
    }
    if e.picture == Some(Picture::TotalNotFound) {
        text.push(' ');
        text.push_str(PICTURE_WARNING);
    }
    text
}

/// Books what is in the form and goes on to the next receipt.
pub fn book(ui: &AppWindow) {
    let Some(typed) = read(ui) else { return };
    let now = today();
    let year = input::tax_year(&typed, now).unwrap_or(now.year());
    let answers = match with_session(|s, _| s.year_answers(year)) {
        Some(Ok(answers)) => answers,
        Some(Err(e)) => return message(ui, e.to_string(), true),
        None => return,
    };
    with_state(|a| {
        if let Some(state) = &mut a.form {
            state.attempted = true;
        }
    });
    let built = match problems_of(&typed, &answers) {
        Ok(built) => built,
        Err(problems) => {
            show_problems(ui, &problems);
            if let Some(first) = problems.first() {
                // At large text the field's own message can be below the fold.
                message(ui, first.message.as_str(), true);
                focus(ui, &first.field.key(first.line));
            }
            return;
        }
    };
    let added = with_session(|s, a| {
        let draft = a.form.as_ref().and_then(|f| f.draft.clone());
        s.add_booking(&NewBooking {
            data: &built.booking,
            receipts: &typed.receipts,
            assets: &built.assets,
            draft: draft.as_deref(),
        })
    });
    let booked = match added {
        Some(Ok(booked)) => booked,
        Some(Err(e)) => {
            let text = e.to_string();
            let text = if typed.income {
                input::without_minus(&text)
            } else {
                text
            };
            return ui.global::<Form>().set_error(text.into());
        }
        None => return,
    };
    let origin = origin();
    drop_form(ui);
    let said = format!(
        "Gebucht als {}: {}.",
        booked.number,
        Cents(booked.gross.0.saturating_abs())
    );
    match origin {
        Origin::Receipts => next_receipt(ui, typed.receipts.first().map(String::as_str)),
        Origin::Journal => {
            journal_ui::load(ui);
            focus(ui, "journal");
        }
        Origin::Statement => return bank_debits_ui::back(ui, said),
    }
    message(ui, said, false);
}

/// Where the open form leads back to.
pub fn origin() -> Origin {
    with_state(|a| match (&a.payment, &a.form) {
        (Some(_), _) => Origin::Statement,
        (None, Some(f)) => f.origin,
        (None, None) => Origin::Receipts,
    })
}

/// After booking a receipt: the one that waits next.
fn next_receipt(ui: &AppWindow, booked: Option<&str>) {
    let at = with_state(|a| {
        a.receipts
            .iter()
            .position(|r| Some(r.id.as_str()) == booked)
    });
    receipts_ui::close(ui);
    receipts_ui::load(ui);
    let next = at.and_then(|at| {
        with_state(|a| {
            let waits = |r: &&openprax_app::Receipt| r.state == openprax_app::ReceiptState::New;
            let after = a.receipts.iter().skip(at).find(waits);
            after
                .or_else(|| a.receipts.iter().find(waits))
                .map(|r| r.id.clone())
        })
    });
    match next {
        Some(id) => receipts_ui::select(ui, &id),
        None => focus(ui, "list"),
    }
}

/// Closes the form without saving.
fn drop_form(ui: &AppWindow) {
    with_state(|a| {
        a.form = None;
        a.draft_timer.stop();
    });
    clear_fields(ui);
}

/// Closes the form; what was typed is kept as a draft.
pub fn put_away(ui: &AppWindow) {
    if with_state(|a| a.form.is_none()) {
        return;
    }
    save_draft(ui);
    drop_form(ui);
}

/// Removes what was typed for good.
pub fn forget(ui: &AppWindow) {
    let id = with_state(|a| a.form.as_ref().and_then(|f| f.draft.clone()));
    if let Some(id) = id {
        // One that cannot be removed is offered again; nothing depends on it.
        with_session(|s, _| s.delete_booking_draft(&id).ok());
    }
    drop_form(ui);
}

fn discard(ui: &AppWindow) {
    let Some(typed) = read(ui) else { return };
    let origin = origin();
    forget(ui);
    if origin == Origin::Statement {
        return bank_debits_ui::back(ui, "");
    }
    match typed.receipts.first() {
        Some(id) if origin == Origin::Receipts => {
            let id = id.clone();
            receipts_ui::load(ui);
            open_for_receipt(ui, &id);
        }
        Some(_) => focus(ui, "journal"),
        None => open_blank(ui, typed.income, origin),
    }
}

fn clear_fields(ui: &AppWindow) {
    let f = ui.global::<Form>();
    f.set_open(false);
    for set in [
        Form::set_party,
        Form::set_day,
        Form::set_day_hint,
        Form::set_due,
        Form::set_belongs,
        Form::set_counts_in,
        Form::set_total,
        Form::set_note,
        Form::set_year_note,
        Form::set_receipts,
        Form::set_e_party,
        Form::set_e_day,
        Form::set_e_way,
        Form::set_e_due,
        Form::set_e_belongs,
        Form::set_error,
    ] {
        set(&f, SharedString::new());
    }
    f.set_direction(0);
    f.set_way(0);
    f.set_recurring(false);
    f.set_has_draft(false);
    f.set_lines(ModelRc::default());
    f.set_categories(ModelRc::default());
    f.set_ways(ModelRc::default());
    ui.global::<Receipts>().set_exporting(false);
}

/// On lock: nothing of it stays in memory.
pub fn clear(ui: &AppWindow) {
    with_state(|a| {
        a.form = None;
        a.draft_timer.stop();
    });
    clear_fields(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(party: &str, lines: &[(&str, &str, &str)]) -> FormInput {
        FormInput {
            party: party.into(),
            lines: lines
                .iter()
                .map(|(category, amount, note)| LineInput {
                    category: (*category).into(),
                    amount: (*amount).into(),
                    note: (*note).into(),
                    ..LineInput::default()
                })
                .collect(),
            ..FormInput::default()
        }
    }

    /// What was typed for a bill stays when its payment is found.
    #[test]
    fn a_payment_fills_only_what_is_empty() {
        let said = || FormInput {
            day: "4.3.2026".into(),
            recurring: true,
            due: "1.3.2026".into(),
            ..typed("LABOR BEISPIEL", &[("services", "50", "")])
        };
        let joined = |mut bill: FormInput| {
            join(&mut bill, said());
            assert_eq!(bill.day, "4.3.2026");
            assert!(bill.recurring);
            assert_eq!(bill.due, "1.3.2026");
            let l = &bill.lines[0];
            let line = [&l.category, &l.amount, &l.note].map(String::clone);
            (bill.party, line)
        };
        for (bill, party, line) in [
            (
                typed("", &[("", "", "")]),
                "LABOR BEISPIEL",
                ["services", "50", ""],
            ),
            (
                typed("Labor", &[("", "", "März")]),
                "Labor",
                ["services", "50", "März"],
            ),
            (
                typed("", &[("other", "", "März")]),
                "LABOR BEISPIEL",
                ["other", "50", "März"],
            ),
            (
                typed("Labor", &[("", "49", "")]),
                "Labor",
                ["services", "49", ""],
            ),
            (
                typed("Labor", &[("other", "49", "")]),
                "Labor",
                ["other", "49", ""],
            ),
        ] {
            assert_eq!(joined(bill), (party.to_owned(), line.map(str::to_owned)));
        }
    }
}
