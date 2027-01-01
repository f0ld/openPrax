//! Invoices, payments, reminders and the price list (P4-05, P4-07 to P4-13).

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use jiff::civil::Date;
use openprax_app::{
    AppError, BankEntry, BankImport, BillingSettings, Closing, FeeList, FeeListInfo, Fit, Invoice,
    InvoiceDraft, InvoiceFilter, InvoiceKind, InvoicePreview, InvoiceView, MAX_FEE_LIST_NAME_LEN,
    NewPayment, Part, PerformedService, PracticeInfo, Service, ServiceData, Session, Unbilled,
    preview, today,
};
use openprax_domain::billing::{FeeItem, InvoiceState, PaymentWay, VatKind};
use openprax_domain::patient::search_key;
use openprax_domain::search::parse_german_date;
use openprax_domain::{Cents, PatientId, Permission};
use slint::{ComponentHandle, Model as _, ModelRc, SharedString, VecModel};

use crate::form_ui::Payment;
use crate::patients_ui::local_day;
use crate::services_ui::{fee_range, german, rank};
use crate::{
    AppWindow, BankRow, Billing, ChoiceRow, FeeListRow, InvoiceRow, PaymentRow, Phase, PriceRow,
    SumLine, UnbilledRow, bank_debits_ui, export_ui, patients_ui, with_app,
};

/// Longest side of a page image in pixels.
const PAGE_SIZE: u32 = 1600;
/// The preview waits for a pause in typing.
const PREVIEW_DELAY: Duration = Duration::from_millis(400);
/// Interest below one euro is not worth asking for.
const SMALLEST_INTEREST: Cents = Cents(100);
/// Entries of a fee list shown at once.
const LIST_LIMIT: usize = 60;

/// The invoice being written.
struct Writing {
    patient: PatientId,
    services: Vec<PerformedService>,
    /// Chosen or not, like `services`.
    chosen: Vec<bool>,
    diagnoses: Vec<(String, bool)>,
    /// Changed since it was last saved as a draft.
    dirty: bool,
}

/// A bank statement that is being checked.
#[derive(Default)]
struct Statement {
    import: BankImport,
    /// For each entry: chosen or not, and which of the choices.
    picks: Vec<(bool, usize)>,
    /// For each entry: the invoices it can be booked on. The first is none.
    choices: Vec<Vec<Vec<Part>>>,
    /// The entries shown.
    shown: Vec<usize>,
}

impl Statement {
    /// What was chosen for this entry, if nothing about it has changed since.
    fn chosen_before(&self, entry: &BankEntry, choices: &[Vec<Part>]) -> Option<(bool, usize)> {
        let at = self.import.entries.iter().position(|e| e == entry)?;
        let (chosen, choice) = self.picks[at];
        let parts = self.choices[at].get(choice)?;
        let now = choices.iter().position(|c| c == parts)?;
        Some((chosen, now))
    }
}

#[derive(Default)]
pub struct BillingState {
    statement: Option<Statement>,
    invoices: Vec<Invoice>,
    unbilled: Vec<Unbilled>,
    years: Vec<i16>,
    writing: Option<Writing>,
    view: Option<InvoiceView>,
    prices: Vec<Service>,
    /// The service in the form; `None` is a new one.
    price_id: Option<String>,
    list: Vec<FeeItem>,
    /// The imported lists, as offered after the Beihilfe.
    lists: Vec<FeeListInfo>,
    /// The list the form was filled from; its amounts are the ones to compare.
    price_source: Option<FeeList>,
    /// The payment to undo, and where it can go instead.
    undo: Option<String>,
    move_to: Vec<String>,
    /// The document on the right side.
    page_pdf: Option<Arc<Vec<u8>>>,
    /// It is the reminder of this level, not the invoice.
    shown_reminder: Option<u8>,
    page_gen: u64,
    timer: slint::Timer,
    /// The tab „Für die Steuer“.
    pub export: export_ui::BookAccounts,
}

pub fn with_session<R>(f: impl FnOnce(&mut Session, &mut BillingState) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s, &mut app.billing)),
        _ => None,
    })
}

pub fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    Rc::new(VecModel::from(rows)).into()
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

pub fn wire(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            b.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $($arg:ident),+) => {{
            let w = ui.as_weak();
            b.$set(move |$($arg),+| $f(&w.unwrap(), $($arg),+));
        }};
    }
    on!(
        on_load,
        |ui: &AppWindow, tab: SharedString| load(ui, &tab),
        tab
    );
    on!(on_refresh, refresh);
    on!(on_open, open_row, i);
    on!(on_write_for, write_row, i);
    on!(
        on_goto_page,
        |ui: &AppWindow, page: i32| show_page(ui, usize::try_from(page - 1).unwrap_or(0)),
        page
    );

    on!(on_choose_service, choose_service, i, on);
    on!(on_choose_diagnosis, choose_diagnosis, i, on);
    on!(on_add_diagnosis, add_diagnosis);
    on!(on_changed, changed);
    on!(on_save_draft, |ui: &AppWindow| load(ui, "unbilled"));
    on!(on_discard_draft, discard_draft);
    on!(on_issue, issue);

    on!(
        on_start,
        |ui: &AppWindow, action: SharedString| start(ui, &action),
        action
    );
    on!(on_back, |ui: &AppWindow| {
        let tab = ui.global::<Billing>().get_tab();
        load(ui, &tab);
    });
    on!(on_open_card, |ui: &AppWindow| {
        let patient = with_app(|app| app.billing.view.as_ref().map(|v| v.invoice.patient_id));
        if let Some(id) = patient {
            patients_ui::open_patient(ui, id);
        }
    });
    on!(on_print, print);
    on!(on_show_reminder, show_reminder, i);
    on!(on_show_invoice, show_invoice);
    on!(on_pay, pay);
    on!(on_start_undo, start_undo, i);
    on!(on_undo, undo);
    on!(on_close, |ui: &AppWindow| {
        let b = ui.global::<Billing>();
        let closing = if b.get_waive() {
            Closing::Waived(b.get_waive_reason().into())
        } else {
            Closing::Settled
        };
        act(ui, "Als erledigt markiert.", |s, id| {
            s.set_closing(id, Some(&closing))
        });
    });
    on!(on_reopen, |ui: &AppWindow| act(
        ui,
        "Die Rechnung ist wieder offen.",
        |s, id| { s.set_closing(id, None) }
    ));
    on!(on_cancel, cancel);
    on!(on_remind, remind);
    on!(on_save, save_pdf);

    on!(on_bank_read, |ui: &AppWindow| {
        message(ui, "", false);
        read_statement(ui);
    });
    on!(on_bank_changed, bank_changed);
    on!(on_bank_filter, show_statement);
    on!(on_bank_book, book_statement);
    on!(on_bank_other_income, other_income, i);
    on!(on_debit_book, bank_debits_ui::book, i);

    on!(on_price_start, price_start, i);
    on!(on_price_changed, price_hint);
    on!(on_price_save, price_save);
    on!(on_list_search, list_search);
    on!(on_list_take, list_take, i);
    on!(on_import_list, import_list);
    on!(on_import_chosen, |ui: &AppWindow| propose_name(ui));
    on!(on_import_replace, import_replace);
    on!(
        on_list_edit_start,
        |ui: &AppWindow, i: i32, action: SharedString| list_edit(ui, i, &action),
        i,
        action
    );
    on!(on_list_rename, list_rename);
    on!(on_list_replace, list_replace);
    on!(on_list_delete, list_delete);
    on!(on_print_prices, print_prices);

    on!(on_save_settings, save_settings);
    on!(on_save_number, save_number);
}

pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    let b = ui.global::<Billing>();
    let role = s.user().role;
    b.set_allowed(role.allows(Permission::Billing));
    b.set_can_manage(role.allows(Permission::ManagePractice));
}

/// Forgets everything (lock).
pub fn clear(ui: &AppWindow) {
    with_app(|app| {
        let page_gen = app.billing.page_gen + 1;
        app.billing = BillingState {
            page_gen,
            ..Default::default()
        };
    });
    let b = ui.global::<Billing>();
    b.set_allowed(false);
    b.set_can_manage(false);
    b.set_tab("open".into());
    for set in [
        Billing::set_summary,
        Billing::set_filter,
        Billing::set_page_note,
        Billing::set_patient,
        Billing::set_recipient,
        Billing::set_other_diagnosis,
        Billing::set_intro,
        Billing::set_closing,
        Billing::set_hints,
        Billing::set_iban_warning,
        Billing::set_total,
        Billing::set_draft_info,
        Billing::set_error,
        Billing::set_title,
        Billing::set_state,
        Billing::set_facts,
        Billing::set_remind_info,
        Billing::set_message,
        Billing::set_pay_day,
        Billing::set_pay_amount,
        Billing::set_pay_reference,
        Billing::set_waive_reason,
        Billing::set_save_path,
        Billing::set_save_title,
        Billing::set_import_path,
        Billing::set_import_name,
        Billing::set_import_conflict,
        Billing::set_list_new_name,
        Billing::set_list_path,
        Billing::set_list_error,
        Billing::set_list_action,
        Billing::set_import_status,
        Billing::set_list_query,
        Billing::set_list_info,
        Billing::set_address,
        Billing::set_tax_number,
        Billing::set_profession,
        Billing::set_iban,
        Billing::set_bank_password,
        Billing::set_bic,
        Billing::set_bank,
        Billing::set_default_intro,
        Billing::set_default_closing,
        Billing::set_settings_status,
        Billing::set_small_business_from,
        Billing::set_small_business_until,
        Billing::set_new_number,
        Billing::set_number_reason,
        Billing::set_number_hints,
        Billing::set_bank_path,
        Billing::set_bank_warning,
        Billing::set_bank_button,
        Billing::set_debit_summary,
    ] {
        set(&b, SharedString::new());
    }
    b.set_action("".into());
    b.set_confirm_issue(false);
    b.set_bank_confirm(false);
    b.set_show_document(false);
    b.set_price_open(false);
    b.set_bank_loaded(false);
    b.set_bank_show_others(false);
    b.set_bank_rows(ModelRc::default());
    b.set_bank_side(0);
    b.set_debits_allowed(false);
    b.set_debit_rows(ModelRc::default());
    b.set_rows(ModelRc::default());
    b.set_unbilled(ModelRc::default());
    b.set_services(ModelRc::default());
    b.set_diagnoses(ModelRc::default());
    b.set_sums(ModelRc::default());
    b.set_payments(ModelRc::default());
    b.set_reminders(ModelRc::default());
    b.set_move_targets(ModelRc::default());
    b.set_prices(ModelRc::default());
    b.set_list_rows(ModelRc::default());
    b.set_list_names(ModelRc::default());
    b.set_own_lists(ModelRc::default());
    b.set_list_index(0);
    b.set_list_edit(-1);
    b.set_page_image(slint::Image::default());
    b.set_pages(0);
}

pub fn message(ui: &AppWindow, text: impl Into<SharedString>, error: bool) {
    let b = ui.global::<Billing>();
    b.set_message(text.into());
    b.set_message_is_error(error);
}

// --- Lists ------------------------------------------------------------------

fn load(ui: &AppWindow, tab: &str) {
    let error = leave_form(ui);
    // So that the next look at an invoice is one, also in the access log.
    with_app(|app| forget_document(&mut app.billing));
    let b = ui.global::<Billing>();
    b.set_tab(tab.into());
    message(ui, error.clone().unwrap_or_default(), error.is_some());
    if tab == "all" {
        let result = with_session(|s, state| {
            state.years = s.invoice_years()?;
            let now = today().year();
            if !state.years.contains(&now) {
                state.years.insert(0, now);
            }
            Ok::<_, AppError>(state.years.iter().map(|y| y.to_string().into()).collect())
        });
        if let Some(Ok(years)) = result {
            b.set_years(model::<SharedString>(years));
            b.set_year_index(b.get_year_index().max(0));
        }
    }
    if tab == "prices" {
        b.set_price_open(false);
        b.set_list_edit(-1);
        b.set_import_conflict("".into());
        b.set_import_status("".into());
        show_lists(ui, chosen_list(ui));
    }
    refresh(ui);
    ui.set_page("billing".into());
}

fn state_text(i: &Invoice, day: Date) -> (String, bool) {
    if i.kind == InvoiceKind::Cancellation {
        let what = i.cancels.map(|n| format!(" zu {n}")).unwrap_or_default();
        return (format!("Storno{what}"), false);
    }
    let state = i.state(day);
    let open = i.open();
    if open < Cents::ZERO {
        let back = Cents::ZERO - open;
        return (format!("{}, {back} zurückzuzahlen", state.label()), true);
    }
    let text = match state {
        InvoiceState::Overdue => format!("{open} offen, fällig seit {}", german(i.due())),
        InvoiceState::Open => format!("Offen bis {}", german(i.due())),
        InvoiceState::PartlyPaid => format!("{open} offen bis {}", german(i.due())),
        InvoiceState::Cancelled => i.cancelled_by.map_or_else(
            || state.label().to_owned(),
            |n| format!("Storniert mit {n}"),
        ),
        InvoiceState::Closed => match &i.closing {
            Some(Closing::Waived(_)) => "Erlassen".to_owned(),
            _ => state.label().to_owned(),
        },
        InvoiceState::Paid => state.label().to_owned(),
    };
    (text, state == InvoiceState::Overdue)
}

fn invoice_row(i: &Invoice, day: Date) -> InvoiceRow {
    let (state, alert) = state_text(i, day);
    let reminder = i
        .reminder
        .map(|(level, _)| format!(" · {level}. Mahnschreiben"))
        .unwrap_or_default();
    InvoiceRow {
        patient: i.patient_name.clone().into(),
        amount: i.gross.to_string().into(),
        info: format!("{} · {}{reminder}", i.number, german(i.issued_on)).into(),
        state: state.into(),
        alert,
    }
}

/// Fills the list of the current tab.
fn refresh(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let tab = b.get_tab();
    match tab.as_str() {
        "unbilled" => show_unbilled(ui),
        "bank" => reload_statement(ui),
        "export" => export_ui::load(ui),
        "prices" => show_prices(ui),
        "settings" => load_settings(ui),
        _ => show_invoices(ui, tab == "open"),
    }
}

fn show_invoices(ui: &AppWindow, only_open: bool) {
    let b = ui.global::<Billing>();
    let words = search_key(&b.get_filter());
    let year = usize::try_from(b.get_year_index()).unwrap_or(0);
    let day = today();
    let result = with_session(|s, state| {
        let mut list = s.invoices(&InvoiceFilter {
            year: state.years.get(year).copied().filter(|_| !only_open),
            only_open,
            ..Default::default()
        })?;
        if only_open {
            list.sort_by_key(|i| (i.due(), i.number)); // longest overdue first
        }
        list.retain(|i| {
            let hay = search_key(&format!("{} {}", i.patient_name, i.recipient));
            words
                .split(' ')
                .all(|w| hay.contains(w) || i.number.to_string().contains(w))
        });
        state.invoices = list;
        Ok::<_, AppError>(())
    });
    if let Some(Err(e)) = result {
        return message(ui, e.to_string(), true);
    }
    let (rows, summary) = with_app(|app| {
        let list = &app.billing.invoices;
        let rows: Vec<InvoiceRow> = list.iter().map(|i| invoice_row(i, day)).collect();
        let sum = |f: &dyn Fn(&Invoice) -> Cents| list.iter().fold(Cents::ZERO, |s, i| s + f(i));
        let n = list.len();
        let summary = if only_open {
            let open = sum(&|i| i.open().max(Cents::ZERO));
            let late = list
                .iter()
                .filter(|i| i.state(day) == InvoiceState::Overdue)
                .count();
            match n {
                0 => "Keine offenen Rechnungen.".to_owned(),
                1 => format!("Eine Rechnung, {open} offen, {late} überfällig."),
                _ => format!("{n} Rechnungen, zusammen {open} offen, {late} überfällig."),
            }
        } else {
            match n {
                0 => "Keine Rechnungen gefunden.".to_owned(),
                1 => format!("Ein Beleg über {}.", sum(&|i| i.gross)),
                _ => format!(
                    "{n} Belege, zusammen {} (Stornorechnungen abgezogen).",
                    sum(&|i| i.gross)
                ),
            }
        };
        (rows, summary)
    });
    b.set_rows(model(rows));
    b.set_summary(summary.into());
}

fn show_unbilled(ui: &AppWindow) {
    let result = with_session(|s, state| {
        state.unbilled = s.unbilled()?;
        Ok::<_, AppError>(state.unbilled.clone())
    });
    let b = ui.global::<Billing>();
    match result {
        Some(Ok(list)) => {
            let sum = list.iter().fold(Cents::ZERO, |sum, u| sum + u.sum);
            b.set_summary(
                match list.len() {
                    0 => "Alle erfassten Leistungen stehen auf einer Rechnung.".to_owned(),
                    n => format!(
                        "{n} {} mit Leistungen ohne Rechnung, zusammen {sum}. Auswählen, um die \
                         Rechnung zu schreiben.",
                        if n == 1 { "Person" } else { "Personen" }
                    ),
                }
                .into(),
            );
            b.set_unbilled(model(
                list.iter()
                    .map(|u| UnbilledRow {
                        patient: u.patient_name.clone().into(),
                        sum: u.sum.to_string().into(),
                        info: format!(
                            "{} {} seit {}",
                            u.services,
                            if u.services == 1 {
                                "Leistung"
                            } else {
                                "Leistungen"
                            },
                            german(u.oldest)
                        )
                        .into(),
                    })
                    .collect(),
            ));
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn open_row(ui: &AppWindow, i: i32) {
    let id = with_app(|app| {
        let i = usize::try_from(i).ok()?;
        app.billing.invoices.get(i).map(|i| i.id.clone())
    });
    if let Some(id) = id {
        message(ui, "", false);
        open(ui, &id);
    }
}

fn write_row(ui: &AppWindow, i: i32) {
    let patient = with_app(|app| {
        let i = usize::try_from(i).ok()?;
        app.billing.unbilled.get(i).map(|u| u.patient_id)
    });
    if let Some(patient) = patient {
        write_for(ui, patient);
    }
}

// --- Bank statement ---------------------------------------------------------

/// Reads the file and shows what fits.
fn read_statement(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let path = b.get_bank_path().trim().to_owned();
    b.set_bank_loaded(false);
    b.set_bank_warning("".into());
    let before = with_app(|app| app.billing.statement.take());
    if path.is_empty() {
        return message(ui, "Bitte die Datei des Kontoauszugs auswählen.", true);
    }
    let Some(result) = with_session(|s, _| s.read_bank_statement(Path::new(&path))) else {
        return;
    };
    let mut import = match result {
        Ok(import) => import,
        Err(e) => return message(ui, e.to_string(), true),
    };
    // What needs no thought comes first, what is of no interest last.
    import.entries.sort_by_key(|e| match e.fit {
        Fit::Sure => 0,
        Fit::Check => 1,
        Fit::Nothing => 2,
    });
    if let Some(account) = &import.other_account {
        b.set_bank_warning(
            format!(
                "Der Auszug gehört zum Konto {account}, auf Ihren Rechnungen steht ein anderes. \
                 Bitte prüfen, ob es die richtige Datei ist."
            )
            .into(),
        );
    }
    let choices: Vec<Vec<Vec<Part>>> = import
        .entries
        .iter()
        .map(|e| {
            let mut list = vec![Vec::new()];
            if !e.parts.is_empty() {
                list.push(e.parts.clone());
            }
            let (named, others): (Vec<_>, Vec<_>) = import
                .invoices
                .iter()
                .partition(|i| e.named.contains(&i.id));
            for i in named.into_iter().chain(others) {
                let whole = vec![(i.id.clone(), e.credit.amount)];
                if whole != e.parts {
                    list.push(whole);
                }
            }
            list
        })
        .collect();
    let picks = import
        .entries
        .iter()
        .zip(&choices)
        .map(|(e, choices)| {
            let same = before.as_ref().and_then(|b| b.chosen_before(e, choices));
            same.unwrap_or((e.fit == Fit::Sure, usize::from(!e.parts.is_empty())))
        })
        .collect();
    let count_of = |fit| import.entries.iter().filter(|e| e.fit == fit).count();
    b.set_bank_others(count(count_of(Fit::Nothing)));
    b.set_summary(statement_summary(&import).into());
    with_app(|app| {
        app.billing.statement = Some(Statement {
            import,
            picks,
            choices,
            shown: Vec::new(),
        });
    });
    show_debits(ui);
    b.set_bank_loaded(true);
    show_statement(ui);
}

/// Looks at the statement that is being checked.
pub fn with_statement<R>(f: impl FnOnce(&BankImport) -> Option<R>) -> Option<R> {
    with_app(|app| f(&app.billing.statement.as_ref()?.import))
}

/// The other side of the statement, for those who enter expenses.
fn show_debits(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let shown = with_statement(|import| {
        let debits = import.paid_out.as_ref()?;
        Some((
            bank_debits_ui::rows(debits),
            bank_debits_ui::summary(debits),
        ))
    });
    b.set_debits_allowed(shown.is_some());
    let (rows, summary) = shown.unwrap_or_default();
    b.set_debit_rows(model(rows));
    b.set_debit_summary(summary.into());
}

/// Books an entry that is no payment of an invoice.
fn other_income(ui: &AppWindow, i: i32) {
    let payment = with_app(|app| {
        let st = app.billing.statement.as_ref()?;
        let n = *st.shown.get(usize::try_from(i).ok()?)?;
        let credit = &st.import.entries.get(n)?.credit;
        Some(Payment {
            day: credit.day,
            entry: credit.entry_ref()?,
            receipt: None,
        })
    });
    if let Some(payment) = payment {
        bank_debits_ui::open(ui, &payment);
    }
}

/// Something was booked and the statement was read again.
pub fn said_after_reading(ui: &AppWindow, said: &str) {
    if said.is_empty() {
        return;
    }
    let b = ui.global::<Billing>();
    // It is booked, even if the file is gone by now.
    let text = if b.get_message_is_error() {
        format!(
            "{said} Der Auszug ließ sich nicht noch einmal lesen: {}",
            b.get_message()
        )
    } else {
        said.to_owned()
    };
    message(ui, text, false);
}

/// Back on the tab: invoices may have changed, so the file is read again.
fn reload_statement(ui: &AppWindow) {
    if with_app(|app| app.billing.statement.is_some()) {
        read_statement(ui);
    }
}

fn statement_summary(import: &BankImport) -> String {
    let count_of = |fit| import.entries.iter().filter(|e| e.fit == fit).count();
    let mut text = match import.entries.len() {
        0 => "Keine neuen Zahlungseingänge.".to_owned(),
        n => format!(
            "{n} {}: {} zugeordnet, {} zu prüfen, {} ohne passende Rechnung.",
            if n == 1 {
                "Zahlungseingang"
            } else {
                "Zahlungseingänge"
            },
            count_of(Fit::Sure),
            count_of(Fit::Check),
            count_of(Fit::Nothing)
        ),
    };
    // For those who can book them they have a list of their own.
    let debits = if import.paid_out.is_some() {
        0
    } else {
        import.debits
    };
    let left_out: Vec<String> = [
        (import.booked, "schon gebucht", "schon gebucht"),
        (debits, "Abbuchung", "Abbuchungen"),
        (import.returned, "Rückgabe der Bank", "Rückgaben der Bank"),
        (import.foreign, "in fremder Währung", "in fremder Währung"),
        (
            import.repeated,
            "in mehreren Dateien gleich",
            "in mehreren Dateien gleich",
        ),
        (
            import.later,
            "mit Buchungstag in der Zukunft",
            "mit Buchungstag in der Zukunft",
        ),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many)| format!("{n} {}", if n == 1 { one } else { many }))
    .collect();
    if !left_out.is_empty() {
        text = format!("{text} Ausgelassen: {}.", left_out.join(", "));
    }
    if import.returned > 0 {
        text += " Bei einer Rückgabe nehmen Sie die Zahlung bitte auf der Rechnung zurück.";
    }
    text
}

fn choice_label(parts: &[Part], invoices: &[Invoice]) -> SharedString {
    let find = |id: &str| invoices.iter().find(|i| i.id == id);
    match parts {
        [] => "– keine Rechnung –".into(),
        [(id, _)] => find(id)
            .map(|i| {
                let open = i.open();
                let state = if open > Cents::ZERO {
                    format!("{open} offen")
                } else {
                    i.state(today()).label().to_owned()
                };
                format!("{} · {} · {state}", i.number, i.patient_name)
            })
            .unwrap_or_default()
            .into(),
        parts => parts
            .iter()
            .filter_map(|(id, amount)| find(id).map(|i| format!("{}: {amount}", i.number)))
            .collect::<Vec<_>>()
            .join(" + ")
            .into(),
    }
}

fn show_statement(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let others = b.get_bank_show_others();
    let rows = with_app(|app| {
        let Some(st) = &mut app.billing.statement else {
            return Vec::new();
        };
        let entries = &st.import.entries;
        // One that was matched by hand stays visible.
        st.shown = (0..entries.len())
            .filter(|&n| others || entries[n].fit != Fit::Nothing || st.picks[n].1 > 0)
            .collect();
        st.shown
            .iter()
            .map(|&n| {
                let e = &entries[n];
                let c = &e.credit;
                let info = if c.reference.is_empty() {
                    german(c.day)
                } else {
                    format!("{} · {}", german(c.day), c.reference)
                };
                let payer = if c.payer.is_empty() {
                    "Ohne Namen"
                } else {
                    &c.payer
                };
                let labels = st.choices[n]
                    .iter()
                    .map(|p| choice_label(p, &st.import.invoices))
                    .collect();
                BankRow {
                    payer: payer.into(),
                    amount: c.amount.to_string().into(),
                    info: info.into(),
                    note: e.note.clone().into(),
                    check: e.fit == Fit::Check,
                    chosen: st.picks[n].0,
                    choices: model(labels),
                    choice: count(st.picks[n].1),
                    other: st.import.paid_out.is_some() && c.entry_ref().is_some(),
                }
            })
            .collect()
    });
    b.set_bank_rows(model(rows));
    bank_changed(ui);
}

/// Takes over what was chosen on the screen.
fn bank_changed(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let rows: Vec<BankRow> = b.get_bank_rows().iter().collect();
    let (n, sum) = with_app(|app| {
        let Some(st) = &mut app.billing.statement else {
            return (0, Cents::ZERO);
        };
        for (&entry, row) in st.shown.iter().zip(&rows) {
            let choice = usize::try_from(row.choice).unwrap_or(0);
            st.picks[entry] = (row.chosen && choice > 0, choice);
        }
        let chosen = st
            .import
            .entries
            .iter()
            .zip(&st.picks)
            .filter(|(_, (chosen, _))| *chosen);
        chosen.fold((0, Cents::ZERO), |(n, sum), (e, _)| {
            (n + 1, sum + e.credit.amount)
        })
    });
    b.set_bank_can_book(n > 0);
    b.set_bank_button(
        match n {
            0 => "Nichts ausgewählt".to_owned(),
            1 => format!("Eine Zahlung buchen ({sum})"),
            _ => format!("{n} Zahlungen buchen ({sum})"),
        }
        .into(),
    );
}

fn book_statement(ui: &AppWindow) {
    bank_changed(ui);
    let result = with_session(|s, state| {
        let Some(st) = &state.statement else {
            return Ok((0, Cents::ZERO));
        };
        let chosen: Vec<_> = st
            .import
            .entries
            .iter()
            .zip(&st.picks)
            .zip(&st.choices)
            .filter(|((_, (chosen, _)), _)| *chosen)
            .map(|((e, (_, choice)), choices)| (e.credit.clone(), choices[*choice].clone()))
            .collect();
        s.book_bank_entries(&chosen)?;
        let sum = chosen
            .iter()
            .fold(Cents::ZERO, |sum, (c, _)| sum + c.amount);
        Ok::<_, AppError>((chosen.len(), sum))
    });
    match result {
        Some(Ok((n, sum))) => {
            read_statement(ui); // what is left
            let text = if n == 1 {
                format!("Eine Zahlung über {sum} gebucht.")
            } else {
                format!("{n} Zahlungen über zusammen {sum} gebucht.")
            };
            said_after_reading(ui, &text);
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

// --- Page images ------------------------------------------------------------

/// Shows a document on the right side.
fn show_document(ui: &AppWindow, pdf: Vec<u8>, reminder: Option<u8>) {
    with_app(|app| {
        app.billing.page_pdf = Some(Arc::new(pdf));
        app.billing.shown_reminder = reminder;
    });
    show_page(ui, 0);
}

fn next_page_gen() -> u64 {
    with_app(|app| {
        app.billing.page_gen += 1;
        app.billing.page_gen
    })
}

type PageResult = Result<(Arc<Vec<u8>>, preview::PageImage), String>;

fn render_page(pdf: Arc<Vec<u8>>, index: usize) -> PageResult {
    let page = preview::render_pdf_page(&pdf, index, PAGE_SIZE).map_err(|e| e.to_string())?;
    Ok((pdf, page))
}

/// Puts a finished page on the screen, unless something newer was asked for.
fn page_ready(ui: &AppWindow, generation: u64, index: usize, result: PageResult) {
    if with_app(|app| app.billing.page_gen) != generation {
        return;
    }
    let b = ui.global::<Billing>();
    match result {
        Ok((pdf, page)) => {
            with_app(|app| app.billing.page_pdf = Some(pdf));
            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                &page.rgba,
                page.width,
                page.height,
            );
            b.set_page_image(slint::Image::from_rgba8(buf));
            b.set_pages(count(page.page_count));
            b.set_page(count(index + 1));
            b.set_page_note("".into());
        }
        Err(e) => {
            b.set_pages(0);
            b.set_page_note(e.into());
        }
    }
}

/// The document on the right side.
#[cfg(test)]
pub fn document_on_screen() -> Option<Arc<Vec<u8>>> {
    with_app(|app| app.billing.page_pdf.clone())
}

fn show_page(ui: &AppWindow, index: usize) {
    let Some(pdf) = with_app(|app| app.billing.page_pdf.clone()) else {
        return;
    };
    let generation = next_page_gen();
    let weak = ui.as_weak();
    crate::background(
        move || render_page(pdf, index),
        move |result| {
            if let Some(ui) = weak.upgrade() {
                page_ready(&ui, generation, index, result);
            }
        },
    );
}

// --- Writing an invoice -----------------------------------------------------

/// Ends writing an invoice. The preview still to come belongs to that page
/// only: it must never appear under the invoice of someone else.
fn leave_form(ui: &AppWindow) -> Option<String> {
    let error = flush(ui);
    with_app(|app| {
        let b = &mut app.billing;
        if b.writing.take().is_some() {
            b.timer.stop();
            b.page_gen += 1;
            b.page_pdf = None;
        }
    });
    error
}

/// Nothing is shown on the right side any more.
fn forget_document(b: &mut BillingState) {
    b.view = None;
    b.page_pdf = None;
    b.shown_reminder = None;
    b.undo = None;
}

/// Opens the page „Rechnung schreiben“ for a patient.
pub fn write_for(ui: &AppWindow, patient: PatientId) {
    leave_form(ui);
    let b = ui.global::<Billing>();
    let result = with_session(|s, _| {
        let p = s.invoice_proposal(patient)?;
        let name = s.patient_name(patient)?;
        let missing = s.missing_for_invoices()?;
        Ok::<_, AppError>((p, name, missing))
    });
    let (p, name, missing) = match result {
        Some(Ok(p)) => p,
        Some(Err(e)) => {
            message(ui, e.to_string(), true);
            ui.set_page("billing".into());
            return;
        }
        None => return,
    };
    let chosen: Vec<bool> = p
        .services
        .iter()
        .map(|s| p.draft.services.contains(&s.id))
        .collect();
    let mut diagnoses: Vec<(String, bool)> = p
        .diagnoses
        .iter()
        .map(|d| (d.clone(), p.draft.diagnoses.contains(d)))
        .collect();
    for d in &p.draft.diagnoses {
        if !p.diagnoses.contains(d) {
            diagnoses.push((d.clone(), true)); // typed by hand
        }
    }
    b.set_services(model(
        p.services
            .iter()
            .zip(&chosen)
            .map(|(s, chosen)| ChoiceRow {
                text: format!("{} {}", s.data.number, s.data.title).trim().into(),
                info: format!("{} · {}", german(s.data.day), s.data.amount()).into(),
                chosen: *chosen,
            })
            .collect(),
    ));
    b.set_patient(name.into());
    b.set_recipient(p.draft.recipient.into());
    b.set_payment_days(p.draft.payment_days.into());
    b.set_intro(p.draft.intro.into());
    b.set_closing(p.draft.closing.into());
    b.set_other_diagnosis("".into());
    let mut hints = p.hints;
    if !missing.is_empty() {
        hints.insert(
            0,
            format!(
                "Für Rechnungen fehlt noch: {}. Das ergänzt die Inhaberin oder der Inhaber unter „Rechnungen“, „Angaben“.",
                missing.join(", ")
            ),
        );
    }
    b.set_hints(hints.join("\n").into());
    b.set_iban_warning(p.iban_warning.into());
    b.set_draft_info(
        if p.resumed {
            "Fortsetzung eines gespeicherten Entwurfs."
        } else {
            ""
        }
        .into(),
    );
    b.set_confirm_issue(false);
    b.set_show_document(false);
    b.set_page_image(slint::Image::default());
    b.set_pages(0);
    b.set_page_note("Vorschau wird erstellt …".into());
    with_app(|app| {
        forget_document(&mut app.billing);
        app.billing.writing = Some(Writing {
            patient,
            services: p.services,
            chosen,
            diagnoses,
            dirty: false,
        });
    });
    show_diagnoses(ui);
    ui.set_page("invoice-edit".into());
    update_preview(ui);
}

fn show_diagnoses(ui: &AppWindow) {
    let rows = with_app(|app| {
        let list = app.billing.writing.as_ref().map(|w| &w.diagnoses);
        list.into_iter()
            .flatten()
            .map(|(text, chosen)| ChoiceRow {
                text: text.clone().into(),
                info: "".into(),
                chosen: *chosen,
            })
            .collect()
    });
    ui.global::<Billing>().set_diagnoses(model(rows));
}

fn choose_service(ui: &AppWindow, i: i32, on: bool) {
    with_app(|app| {
        if let (Ok(i), Some(w)) = (usize::try_from(i), &mut app.billing.writing)
            && let Some(c) = w.chosen.get_mut(i)
        {
            *c = on;
        }
    });
    changed(ui);
}

fn choose_diagnosis(ui: &AppWindow, i: i32, on: bool) {
    with_app(|app| {
        if let (Ok(i), Some(w)) = (usize::try_from(i), &mut app.billing.writing)
            && let Some(d) = w.diagnoses.get_mut(i)
        {
            d.1 = on;
        }
    });
    changed(ui);
}

fn add_diagnosis(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let text = b.get_other_diagnosis().trim().to_owned();
    if text.is_empty() {
        return;
    }
    with_app(|app| {
        if let Some(w) = &mut app.billing.writing {
            if let Some(known) = w.diagnoses.iter_mut().find(|(t, _)| *t == text) {
                known.1 = true;
            } else {
                w.diagnoses.push((text, true));
            }
        }
    });
    b.set_other_diagnosis("".into());
    show_diagnoses(ui);
    changed(ui);
}

/// The draft as it is on the screen.
fn draft(ui: &AppWindow) -> Option<(PatientId, InvoiceDraft)> {
    let b = ui.global::<Billing>();
    with_app(|app| {
        let w = app.billing.writing.as_ref()?;
        let draft = InvoiceDraft {
            recipient: b.get_recipient().into(),
            services: w
                .services
                .iter()
                .zip(&w.chosen)
                .filter(|(_, chosen)| **chosen)
                .map(|(s, _)| s.id.clone())
                .collect(),
            diagnoses: w
                .diagnoses
                .iter()
                .filter(|(_, chosen)| *chosen)
                .map(|(text, _)| text.clone())
                .collect(),
            payment_days: b.get_payment_days().try_into().unwrap_or(14),
            intro: b.get_intro().into(),
            closing: b.get_closing().into(),
        };
        Some((w.patient, draft))
    })
}

/// Something on the form changed: save and show it after a pause.
fn changed(ui: &AppWindow) {
    ui.global::<Billing>().set_confirm_issue(false);
    let weak = ui.as_weak();
    with_app(|app| {
        if let Some(w) = &mut app.billing.writing {
            w.dirty = true;
        }
        app.billing
            .timer
            .start(slint::TimerMode::SingleShot, PREVIEW_DELAY, move || {
                if let Some(ui) = weak.upgrade() {
                    flush(&ui);
                    update_preview(&ui);
                }
            });
    });
}

/// Saves the draft if it was changed. Also before locking: nothing typed is
/// lost. Returns what went wrong.
pub fn flush(ui: &AppWindow) -> Option<String> {
    let dirty = with_app(|app| app.billing.writing.as_ref().is_some_and(|w| w.dirty));
    if !dirty {
        return None;
    }
    let (patient, draft) = draft(ui)?;
    // Without a session (busy elsewhere) it stays unsaved and is tried again.
    let result = with_session(|s, state| {
        s.save_invoice_draft(patient, &draft)?;
        if let Some(w) = &mut state.writing {
            w.dirty = false;
        }
        Ok::<_, AppError>(())
    });
    let e = result?.err()?;
    ui.global::<Billing>().set_error(e.to_string().into());
    Some(format!("Der Entwurf wurde nicht gespeichert: {e}"))
}

fn update_preview(ui: &AppWindow) {
    let Some((patient, draft)) = draft(ui) else {
        return;
    };
    let b = ui.global::<Billing>();
    let generation = next_page_gen();
    match with_session(|s, _| s.preview_invoice(patient, &draft)) {
        Some(Ok(p)) => {
            b.set_error("".into());
            b.set_total(p.total.to_string().into());
            let page = usize::try_from(b.get_page() - 1).unwrap_or(0);
            render_preview(ui, p, page, generation);
        }
        Some(Err(e)) => {
            b.set_error(e.to_string().into());
            b.set_total("–".into());
            b.set_pages(0);
            b.set_page_note("Keine Vorschau: Es fehlen Angaben.".into());
        }
        None => {}
    }
}

fn render_preview(ui: &AppWindow, p: InvoicePreview, page: usize, generation: u64) {
    let weak = ui.as_weak();
    crate::background(
        move || {
            let pdf = Arc::new(p.pdf().map_err(|e| e.to_string())?);
            // The page shown before may be gone now.
            render_page(pdf.clone(), page)
                .map(|r| (page, r))
                .or_else(|_| render_page(pdf, 0).map(|r| (0, r)))
        },
        move |result: Result<_, String>| {
            let Some(ui) = weak.upgrade() else { return };
            match result {
                Ok((page, r)) => page_ready(&ui, generation, page, Ok(r)),
                Err(e) => page_ready(&ui, generation, 0, Err(e)),
            }
        },
    );
}

fn discard_draft(ui: &AppWindow) {
    let patient = with_app(|app| app.billing.writing.take().map(|w| w.patient));
    if let Some(patient) = patient {
        let result = with_session(|s, _| s.delete_invoice_draft(patient));
        load(ui, "unbilled");
        if let Some(Err(e)) = result {
            message(ui, e.to_string(), true);
        }
    }
}

fn issue(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    b.set_confirm_issue(false);
    let Some((patient, draft)) = draft(ui) else {
        return;
    };
    match with_session(|s, _| s.issue_invoice(patient, &draft)) {
        Some(Ok(invoice)) => {
            with_app(|app| {
                app.billing.timer.stop();
                app.billing.writing = None;
            });
            b.set_tab("open".into());
            message(
                ui,
                format!("Die Rechnung {} ist ausgestellt.", invoice.number),
                false,
            );
            open(ui, &invoice.id);
        }
        Some(Err(e)) => b.set_error(e.to_string().into()),
        None => {}
    }
}

// --- One invoice ------------------------------------------------------------

/// Shows an invoice; the document is read again only if another one is open.
pub fn open(ui: &AppWindow, id: &str) {
    leave_form(ui);
    let result = with_session(|s, state| {
        let v = s.invoice(id)?;
        let new =
            state.view.as_ref().is_none_or(|old| old.invoice.id != id) || state.page_pdf.is_none();
        // Reading it is logged, so only when it is shown.
        let pdf = new.then(|| s.invoice_document(id)).transpose()?;
        let remind = s.reminder_proposal(id).err().map(|e| e.to_string());
        state.view = Some(v.clone());
        state.undo = None;
        Ok::<_, AppError>((v, pdf, remind))
    });
    match result {
        Some(Ok((v, pdf, remind))) => {
            show_view(ui, &v, remind.unwrap_or_default());
            if let Some(pdf) = pdf {
                let b = ui.global::<Billing>();
                b.set_page_image(slint::Image::default());
                b.set_pages(0);
                b.set_page_note("Rechnung wird geladen …".into());
                show_document(ui, pdf, None);
                b.set_show_document(false);
            }
            ui.global::<Billing>().set_action("".into());
            ui.set_page("invoice".into());
        }
        Some(Err(e)) => {
            message(ui, e.to_string(), true);
            ui.set_page("billing".into());
        }
        None => {}
    }
}

fn show_view(ui: &AppWindow, v: &InvoiceView, remind_info: String) {
    let b = ui.global::<Billing>();
    let i = &v.invoice;
    let day = today();
    let storno = i.kind == InvoiceKind::Cancellation;
    b.set_title(
        format!(
            "{} {}",
            if storno { "Stornorechnung" } else { "Rechnung" },
            i.number
        )
        .into(),
    );
    let (state, alert) = state_text(i, day);
    let reason = match &i.closing {
        Some(Closing::Waived(reason)) => format!(" ({reason})"),
        _ => String::new(),
    };
    b.set_state(format!("{state}{reason}").into());
    b.set_state_alert(alert);
    let mut facts = vec![i.patient_name.clone()];
    if !storno {
        facts.push(format!("an {}", i.recipient));
    }
    facts.push(format!("vom {}", german(i.issued_on)));
    facts.push(match v.lines.len() {
        1 => "eine Leistung".to_owned(),
        n => format!("{n} Leistungen"),
    });
    b.set_facts(facts.join(" · ").into());
    let open = i.open();
    let mut sums = vec![("Betrag", i.gross)];
    if i.paid != Cents::ZERO {
        sums.push(("Eingegangen", i.paid));
    }
    if i.is_open(day) {
        sums.push(("Offen", open));
    } else if open < Cents::ZERO {
        sums.push(("Zurückzuzahlen", Cents::ZERO - open));
    }
    if i.charges != Cents::ZERO {
        sums.push(("Mahnkosten und Zinsen (gesondert)", i.charges));
    }
    b.set_sums(model(
        sums.into_iter()
            .map(|(label, amount)| SumLine {
                label: label.into(),
                amount: amount.to_string().into(),
            })
            .collect(),
    ));
    b.set_payments(model(
        v.payments
            .iter()
            .map(|p| {
                let what = if p.reverses.is_some() {
                    "Zurückgenommen: "
                } else if p.amount < Cents::ZERO {
                    "Rückzahlung: "
                } else {
                    ""
                };
                let mut text = format!("{what}{}, {}", german(p.day), p.way.label());
                if !p.reference.is_empty() {
                    text = format!("{text}, {}", p.reference);
                }
                PaymentRow {
                    text: text.into(),
                    amount: p.amount.to_string().into(),
                    can_undo: p.reverses.is_none() && !p.reversed,
                }
            })
            .collect(),
    ));
    b.set_reminders(model(
        v.reminders
            .iter()
            .map(|r| {
                format!(
                    "{} vom {}, zahlbar bis {}",
                    reminder_name(r.level),
                    german(r.issued_on),
                    german(r.due_on)
                )
                .into()
            })
            .collect::<Vec<SharedString>>(),
    ));
    b.set_is_open(i.is_open(day));
    b.set_is_closed(i.closing.is_some() && i.cancelled_by.is_none());
    b.set_pay_back(open < Cents::ZERO);
    b.set_can_pay(i.is_open(day) || open < Cents::ZERO);
    b.set_can_cancel(!storno && i.cancelled_by.is_none());
    b.set_remind_info(remind_info.into());
}

const fn reminder_name(level: u8) -> &'static str {
    match level {
        1 => "Zahlungserinnerung",
        2 => "Mahnung",
        _ => "Letzte Mahnung",
    }
}

fn current() -> Option<InvoiceView> {
    with_app(|app| app.billing.view.clone())
}

/// Does something with the open invoice and shows it again.
fn act(ui: &AppWindow, done: &str, f: impl FnOnce(&mut Session, &str) -> Result<(), AppError>) {
    let Some(v) = current() else { return };
    match with_session(|s, _| f(s, &v.invoice.id)) {
        Some(Ok(())) => {
            message(ui, done, false);
            open(ui, &v.invoice.id);
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

/// Opens one of the forms with the usual values.
fn start(ui: &AppWindow, action: &str) {
    let b = ui.global::<Billing>();
    let Some(v) = current() else { return };
    message(ui, "", false);
    let open = v.invoice.open();
    match action {
        "pay" => {
            b.set_pay_day(german(today()).into());
            let due = if open < Cents::ZERO {
                Cents::ZERO - open
            } else {
                open
            };
            b.set_pay_amount(due.plain().into());
            b.set_pay_reference("".into());
            b.set_pay_way(0);
        }
        "close" => {
            b.set_waive(false);
            b.set_waive_reason("".into());
        }
        "cancel" => b.set_cancel_again(true),
        "save" => {
            let dir = directories::UserDirs::new()
                .and_then(|u| u.document_dir().map(Path::to_path_buf))
                .unwrap_or_default();
            // The number, not the name: the file name reveals nothing.
            let what = match (with_app(|app| app.billing.shown_reminder), v.invoice.kind) {
                (Some(level), _) => reminder_name(level),
                (None, InvoiceKind::Invoice) => "Rechnung",
                (None, InvoiceKind::Cancellation) => "Stornorechnung",
            };
            b.set_save_title(format!("{what} als PDF speichern").into());
            let what = what.replace(' ', "-");
            let file = dir.join(format!("{what}-{}.pdf", v.invoice.number));
            b.set_save_path(file.to_string_lossy().into_owned().into());
        }
        "remind" => match with_session(|s, _| s.reminder_proposal(&v.invoice.id)) {
            Some(Ok(p)) => {
                b.set_remind_title(format!("{} erstellen", reminder_name(p.level)).into());
                b.set_remind_due(german(p.due_on).into());
                b.set_remind_has_fee(p.level > 1);
                b.set_iban_warning(p.iban_warning.into());
                b.set_remind_fee(p.fee.plain().into());
                b.set_remind_interest(false);
                b.set_remind_interest_text(
                    p.interest
                        .filter(|i| *i >= SMALLEST_INTEREST)
                        .map(|i| format!("Verzugszinsen von {i} verlangen"))
                        .unwrap_or_default()
                        .into(),
                );
            }
            Some(Err(e)) => return message(ui, e.to_string(), true),
            None => return,
        },
        _ => {}
    }
    b.set_action(action.into());
}

fn parse_day(ui: &AppWindow, text: &str) -> Option<Date> {
    let day = parse_german_date(text.trim());
    if day.is_none() {
        message(ui, "Bitte das Datum als TT.MM.JJJJ angeben.", true);
    }
    day
}

fn pay(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let Some(day) = parse_day(ui, &b.get_pay_day()) else {
        return;
    };
    let Some(amount) = Cents::parse_german(&b.get_pay_amount()).filter(|a| *a > Cents::ZERO) else {
        return message(ui, "Bitte einen Betrag angeben, zum Beispiel 47,40.", true);
    };
    let way = usize::try_from(b.get_pay_way())
        .ok()
        .and_then(|i| PaymentWay::ALL.get(i))
        .copied()
        .unwrap_or(PaymentWay::Transfer);
    let payment = NewPayment {
        day,
        amount: if b.get_pay_back() {
            Cents::ZERO - amount
        } else {
            amount
        },
        way,
        reference: b.get_pay_reference().into(),
        bank_key: String::new(),
    };
    act(ui, "Die Zahlung ist erfasst.", |s, id| {
        s.add_payment(id, &payment)
    });
}

fn start_undo(ui: &AppWindow, i: i32) {
    let Some(v) = current() else { return };
    let Some(payment) = usize::try_from(i).ok().and_then(|i| v.payments.get(i)) else {
        return;
    };
    // The money may belong to another invoice of the same person, such as the
    // corrected one.
    let others: Vec<Invoice> = with_session(|s, _| {
        s.invoices(&InvoiceFilter {
            patient: Some(v.invoice.patient_id),
            ..Default::default()
        })
    })
    .and_then(Result::ok)
    .unwrap_or_default()
    .into_iter()
    .filter(|i| i.id != v.invoice.id && i.is_open(today()))
    .collect();
    let mut targets: Vec<SharedString> = vec!["nichts weiter".into()];
    targets.extend(
        others
            .iter()
            .map(|i| format!("auf Rechnung {} übertragen ({} offen)", i.number, i.open()).into()),
    );
    with_app(|app| {
        app.billing.undo = Some(payment.id.clone());
        app.billing.move_to = others.into_iter().map(|i| i.id).collect();
    });
    let b = ui.global::<Billing>();
    b.set_move_targets(model(targets));
    b.set_move_index(0);
    b.set_action("undo".into());
    message(ui, "", false);
}

fn undo(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let target = usize::try_from(b.get_move_index() - 1).ok();
    let (payment, target) = with_app(|app| {
        let target = target.and_then(|i| app.billing.move_to.get(i).cloned());
        // Kept until it worked, so that a second try is possible.
        (app.billing.undo.clone(), target)
    });
    let Some(payment) = payment else { return };
    match target {
        Some(to) => act(ui, "Die Zahlung ist übertragen.", |s, _| {
            s.move_payment(&payment, &to)
        }),
        None => act(ui, "Die Zahlung ist zurückgenommen.", |s, _| {
            s.reverse_payment(&payment)
        }),
    }
}

fn cancel(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let Some(v) = current() else { return };
    let again = b.get_cancel_again();
    match with_session(|s, _| s.cancel_invoice(&v.invoice.id, again)) {
        Some(Ok(storno)) => {
            if v.invoice.paid > Cents::ZERO {
                // The money is still booked on the old invoice.
                message(
                    ui,
                    format!(
                        "Storniert mit {}. Es ist noch eine Zahlung erfasst: bitte zurückzahlen oder \
                         später auf die neue Rechnung übertragen.",
                        storno.number
                    ),
                    false,
                );
                open(ui, &v.invoice.id);
            } else {
                message(ui, format!("Storniert mit {}.", storno.number), false);
                open(ui, &storno.id);
            }
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn remind(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let Some(v) = current() else { return };
    let Some(due) = parse_day(ui, &b.get_remind_due()) else {
        return;
    };
    let fee = if b.get_remind_has_fee() {
        Cents::parse_german(&b.get_remind_fee())
    } else {
        Some(Cents::ZERO)
    };
    let Some(fee) = fee else {
        return message(ui, "Bitte die Mahnkosten als Betrag angeben.", true);
    };
    let with_interest = b.get_remind_interest();
    let result = with_session(|s, _| {
        let interest = if with_interest {
            s.reminder_proposal(&v.invoice.id)?.interest
        } else {
            None
        };
        s.remind(&v.invoice.id, due, fee, interest.unwrap_or(Cents::ZERO))
    });
    match result {
        Some(Ok(level)) => {
            message(
                ui,
                "Das Schreiben ist erstellt. Bitte ausdrucken und verschicken.",
                false,
            );
            open(ui, &v.invoice.id);
            show_reminder(ui, i32::from(level) - 1);
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn show_reminder(ui: &AppWindow, i: i32) {
    let Some(v) = current() else { return };
    let Some(level) = usize::try_from(i)
        .ok()
        .and_then(|i| v.reminders.get(i))
        .map(|r| r.level)
    else {
        return;
    };
    match with_session(|s, _| s.reminder_document(&v.invoice.id, level)) {
        Some(Ok(pdf)) => {
            show_document(ui, pdf, Some(level));
            ui.global::<Billing>().set_show_document(true);
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn show_invoice(ui: &AppWindow) {
    let Some(v) = current() else { return };
    match with_session(|s, _| s.invoice_document(&v.invoice.id)) {
        Some(Ok(pdf)) => {
            show_document(ui, pdf, None);
            ui.global::<Billing>().set_show_document(true);
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

/// Opens the document on the right side in the PDF viewer for printing.
fn print(ui: &AppWindow) {
    let Some(pdf) = with_app(|app| app.billing.page_pdf.clone()) else {
        return;
    };
    let result = crate::printing::print_pdf(&pdf);
    match result {
        Ok(()) => message(ui, crate::printing::NOTE, false),
        Err(e) => message(ui, e, true),
    }
}

fn print_prices(ui: &AppWindow) {
    let Some(pdf) = with_session(|s, _| s.price_list_pdf()) else {
        return;
    };
    let result = pdf
        .map_err(|e| e.to_string())
        .and_then(|pdf| crate::printing::print_pdf(&pdf));
    match result {
        Ok(()) => message(ui, crate::printing::NOTE, false),
        Err(e) => message(ui, e, true),
    }
}

fn save_pdf(ui: &AppWindow) {
    let dest = ui.global::<Billing>().get_save_path().trim().to_owned();
    if dest.is_empty() {
        return message(ui, "Bitte eine Zieldatei angeben.", true);
    }
    // What is on the screen is what is saved.
    let reminder = with_app(|app| app.billing.shown_reminder);
    act(ui, &format!("Gespeichert: {dest}"), |s, id| {
        let dest = Path::new(&dest);
        match reminder {
            Some(level) => s.save_reminder_document(id, level, dest),
            None => s.save_invoice_document(id, dest),
        }
    });
}

// --- Price list -------------------------------------------------------------

const VAT: [VatKind; 3] = VatKind::FOR_SERVICES;

fn show_prices(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let all = b.get_price_inactive();
    let result = with_session(|s, state| {
        state.prices = s.services(all)?;
        Ok::<_, AppError>(state.prices.clone())
    });
    match result {
        Some(Ok(list)) => b.set_prices(model(
            list.iter()
                .map(|p| {
                    let d = &p.data;
                    let mut info = Vec::new();
                    if d.vat != VatKind::Healing {
                        info.push(d.vat.label());
                    }
                    if !d.active {
                        info.push("nicht mehr angeboten");
                    }
                    PriceRow {
                        number: d.number.clone().into(),
                        title: d.title.clone().into(),
                        fee: d.fee.to_string().into(),
                        info: info.join(" · ").into(),
                        active: d.active,
                    }
                })
                .collect(),
        )),
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn price_form(ui: &AppWindow, id: Option<String>, d: &ServiceData) {
    let b = ui.global::<Billing>();
    b.set_price_new(id.is_none());
    with_app(|app| {
        app.billing.price_id = id;
        app.billing.price_source = None;
    });
    b.set_price_number(d.number.clone().into());
    b.set_price_title(d.title.clone().into());
    b.set_price_fee(
        if d.title.is_empty() {
            String::new()
        } else {
            d.fee.plain()
        }
        .into(),
    );
    b.set_price_vat(count(VAT.iter().position(|v| *v == d.vat).unwrap_or(0)));
    b.set_price_active(d.active);
    b.set_price_error("".into());
    b.set_price_open(true);
    price_hint(ui);
}

fn price_start(ui: &AppWindow, i: i32) {
    let known = with_app(|app| {
        let i = usize::try_from(i).ok()?;
        app.billing.prices.get(i).cloned()
    });
    match known {
        Some(p) => price_form(ui, Some(p.id), &p.data),
        None => price_form(
            ui,
            None,
            &ServiceData {
                number: String::new(),
                title: String::new(),
                fee: Cents::ZERO,
                vat: VatKind::Healing,
                active: true,
            },
        ),
    }
}

fn price_hint(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let number = b.get_price_number().trim().to_owned();
    let hints = Cents::parse_german(&b.get_price_fee())
        .and_then(|fee| {
            with_session(|s, state| s.fee_hints(state.price_source.as_ref(), &number, fee))
        })
        .and_then(Result::ok)
        .unwrap_or_default();
    b.set_price_hint(hints.join(" ").into());
}

fn price_save(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let Some(fee) = Cents::parse_german(&b.get_price_fee()) else {
        return b.set_price_error("Bitte einen Preis angeben, zum Beispiel 26,00.".into());
    };
    let data = ServiceData {
        number: b.get_price_number().trim().to_owned(),
        // One paragraph: it goes into a table on the invoice.
        title: b
            .get_price_title()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        fee,
        vat: usize::try_from(b.get_price_vat())
            .ok()
            .and_then(|i| VAT.get(i))
            .copied()
            .unwrap_or(VatKind::Healing),
        active: b.get_price_active() || b.get_price_new(),
    };
    let id = with_app(|app| app.billing.price_id.clone());
    match with_session(|s, _| s.save_service(id.as_deref(), &data)) {
        Some(Ok(_)) => {
            b.set_price_open(false);
            show_prices(ui);
        }
        Some(Err(e)) => b.set_price_error(e.to_string().into()),
        None => {}
    }
}

fn chosen_list(ui: &AppWindow) -> FeeList {
    let index = ui.global::<Billing>().get_list_index();
    with_app(|app| {
        usize::try_from(index)
            .ok()
            .and_then(|i| app.billing.lists.get(i.checked_sub(1)?))
            .map_or(FeeList::Beihilfe, |l| FeeList::Imported(l.id.clone()))
    })
}

/// Reads the imported lists anew and shows them; `choice` stays chosen if it is
/// still there.
fn show_lists(ui: &AppWindow, choice: FeeList) {
    let b = ui.global::<Billing>();
    let result = with_session(|s, state| {
        state.lists = s.fee_lists()?;
        Ok::<_, AppError>(state.lists.clone())
    });
    let lists = match result {
        Some(Ok(lists)) => lists,
        Some(Err(e)) => return message(ui, e.to_string(), true),
        None => return,
    };
    let names = std::iter::once("Beihilfe des Bundes".into())
        .chain(lists.iter().map(|l| l.name.clone().into()))
        .collect::<Vec<SharedString>>();
    b.set_list_names(model(names));
    let index = match choice {
        FeeList::Beihilfe => 0,
        FeeList::Imported(id) => lists.iter().position(|l| l.id == id).map_or(0, |i| i + 1),
    };
    b.set_list_index(count(index));
    b.set_own_lists(model(
        lists
            .iter()
            .map(|l| FeeListRow {
                name: l.name.clone().into(),
                info: list_facts(l).into(),
            })
            .collect(),
    ));
    list_search(ui);
}

fn services_read(n: usize) -> String {
    if n == 1 {
        "1 Leistung".to_owned()
    } else {
        format!("{n} Leistungen")
    }
}

fn list_facts(l: &FeeListInfo) -> String {
    let n = services_read(l.items);
    // Not known for a list from before there were names.
    if l.imported_at.is_empty() {
        n
    } else {
        format!("{n} · eingelesen am {}", local_day(&l.imported_at))
    }
}

fn list_search(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let list = chosen_list(ui);
    let query = b.get_list_query();
    let result = with_session(|s, state| {
        let all = s.fee_list(&list)?;
        let total = all.len();
        let mut hits: Vec<(u8, FeeItem)> = all
            .into_iter()
            .filter_map(|i| {
                let text = format!("{} {}", i.heading, i.text);
                Some((rank(&query, &i.number, &text)?, i))
            })
            .collect();
        hits.sort_by_key(|(rank, _)| *rank);
        state.list = hits.into_iter().map(|(_, i)| i).take(LIST_LIMIT).collect();
        Ok::<_, AppError>((total, state.list.clone()))
    });
    match result {
        Some(Ok((total, hits))) => {
            b.set_list_info(
                match list {
                    FeeList::Beihilfe => format!(
                        "Höchstbeträge der Beihilfe des Bundes, Stand {}. Das ist nicht das GebüH: \
                         Ziffern, Texte und Beträge weichen stellenweise ab. Der Preis lässt sich \
                         beim Übernehmen ändern.",
                        openprax_app::BEIHILFE_AS_OF
                    ),
                    FeeList::Imported(_) => format!("{} eingelesen.", services_read(total)),
                }
                .into(),
            );
            b.set_list_rows(model(
                hits.iter()
                    .map(|i| PriceRow {
                        number: i.number.clone().into(),
                        title: i.title().into(),
                        fee: fee_range(i).into(),
                        info: i.note.clone().into(),
                        active: true,
                    })
                    .collect(),
            ));
        }
        Some(Err(e)) => b.set_list_info(e.to_string().into()),
        None => {}
    }
}

/// Fills the form with an entry of the list; nothing is saved yet.
fn list_take(ui: &AppWindow, i: i32) {
    let source = chosen_list(ui);
    let item = with_app(|app| {
        let i = usize::try_from(i).ok()?;
        app.billing.list.get(i).cloned()
    });
    if let Some(item) = item {
        price_form(
            ui,
            None,
            &ServiceData {
                number: item.number.clone(),
                title: item.title(),
                fee: item.max.or(item.min).unwrap_or(Cents::ZERO),
                vat: VatKind::Healing,
                active: true,
            },
        );
        with_app(|app| app.billing.price_source = Some(source));
        price_hint(ui);
    }
}

/// The bytes of a chosen file, or why there are none.
fn read_file(path: &str) -> Result<Vec<u8>, String> {
    if path.is_empty() {
        return Err("Bitte eine Datei auswählen.".into());
    }
    std::fs::read(path).map_err(|e| format!("Datei nicht lesbar: {e}"))
}

/// Without a name, the file's is proposed.
fn propose_name(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    b.set_import_conflict("".into());
    b.set_import_status("".into());
    if !b.get_import_name().trim().is_empty() {
        return;
    }
    let stem = Path::new(b.get_import_path().trim())
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name: String = stem.chars().take(MAX_FEE_LIST_NAME_LEN).collect();
    b.set_import_name(name.trim().into());
}

fn import_list(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    if b.get_import_name().trim().is_empty() {
        propose_name(ui);
    }
    b.set_import_conflict("".into());
    let name = b.get_import_name().trim().to_owned();
    let result = read_file(b.get_import_path().trim()).and_then(|bytes| {
        with_session(|s, _| {
            if let Some(list) = s.fee_list_named(&name)? {
                return Ok((Some(list.name), 0));
            }
            let n = s.import_fee_list(&name, &bytes)?;
            Ok((None, n))
        })
        .unwrap_or(Err(AppError::Locked))
        .map_err(|e: AppError| e.to_string())
    });
    match result {
        Ok((Some(existing), _)) => {
            b.set_import_status("".into());
            b.set_import_conflict(existing.into());
        }
        Ok((None, n)) => imported(ui, &name, n),
        Err(e) => b.set_import_status(e.into()),
    }
}

/// The content of the list that has this name already is replaced.
fn import_replace(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let name = b.get_import_conflict().to_string();
    let result = read_file(b.get_import_path().trim()).and_then(|bytes| {
        with_session(|s, _| {
            let list = s.fee_list_named(&name)?;
            // Deleted meanwhile: then it is a new one.
            match list {
                Some(list) => s.replace_fee_list(&list.id, &bytes),
                None => s.import_fee_list(&name, &bytes),
            }
        })
        .unwrap_or(Err(AppError::Locked))
        .map_err(|e| e.to_string())
    });
    b.set_import_conflict("".into());
    match result {
        Ok(n) => imported(ui, &name, n),
        Err(e) => b.set_import_status(e.into()),
    }
}

fn imported(ui: &AppWindow, name: &str, n: usize) {
    let b = ui.global::<Billing>();
    b.set_import_status(format!("„{name}“: {} eingelesen.", services_read(n)).into());
    b.set_import_name("".into());
    b.set_import_path("".into());
    b.set_list_edit(-1);
    let id = with_session(|s, _| s.fee_list_named(name))
        .and_then(Result::ok)
        .flatten()
        .map(|l| l.id);
    show_lists(ui, id.map_or(FeeList::Beihilfe, FeeList::Imported));
}

fn list_edit(ui: &AppWindow, i: i32, action: &str) {
    let b = ui.global::<Billing>();
    let name = with_app(|app| {
        let i = usize::try_from(i).ok()?;
        app.billing.lists.get(i).map(|l| l.name.clone())
    });
    b.set_list_new_name(name.unwrap_or_default().into());
    b.set_list_path("".into());
    b.set_list_error("".into());
    b.set_list_action(action.into());
    b.set_list_edit(i);
}

/// Does something with the list being edited; on success the editor closes.
fn change_list(
    ui: &AppWindow,
    f: impl FnOnce(&mut Session, &str) -> Result<(), String>,
) -> Option<()> {
    let b = ui.global::<Billing>();
    let i = usize::try_from(b.get_list_edit()).ok()?;
    let id = with_app(|app| app.billing.lists.get(i).map(|l| l.id.clone()))?;
    let choice = chosen_list(ui);
    match with_session(|s, _| f(s, &id))? {
        Ok(()) => {
            b.set_list_edit(-1);
            b.set_import_status("".into());
            b.set_import_conflict("".into());
            show_lists(ui, choice);
        }
        Err(e) => b.set_list_error(e.into()),
    }
    Some(())
}

fn list_rename(ui: &AppWindow) {
    let name = ui.global::<Billing>().get_list_new_name().to_string();
    change_list(ui, |s, id| {
        s.rename_fee_list(id, &name).map_err(|e| e.to_string())
    });
}

fn list_replace(ui: &AppWindow) {
    let path = ui.global::<Billing>().get_list_path().trim().to_owned();
    change_list(ui, |s, id| {
        let bytes = read_file(&path)?;
        s.replace_fee_list(id, &bytes)
            .map(|_| ())
            .map_err(|e| e.to_string())
    });
}

fn list_delete(ui: &AppWindow) {
    change_list(ui, |s, id| s.delete_fee_list(id).map_err(|e| e.to_string()));
}

// --- Settings ---------------------------------------------------------------

fn settings_status(ui: &AppWindow, text: impl Into<SharedString>, error: bool) {
    let b = ui.global::<Billing>();
    b.set_settings_status(text.into());
    b.set_settings_error(error);
}

fn load_settings(ui: &AppWindow) {
    let result = with_session(|s, _| {
        Ok::<_, AppError>((
            s.practice()?,
            s.billing_settings()?,
            s.next_invoice_number()?,
            s.number_hints()?,
        ))
    });
    let b = ui.global::<Billing>();
    match result {
        Some(Ok((p, s, next, hints))) => {
            b.set_address(p.address.into());
            b.set_tax_number(p.tax_number.into());
            b.set_profession(s.profession.into());
            b.set_iban(s.iban.into());
            b.set_bic(s.bic.into());
            b.set_bank(s.bank.into());
            b.set_small_business(s.small_business);
            let day = |d: Option<Date>| d.map(german).unwrap_or_default().into();
            b.set_small_business_from(day(s.small_business_from));
            b.set_small_business_until(day(s.small_business_until));
            b.set_default_days(s.payment_days.into());
            b.set_default_intro(s.intro.into());
            b.set_default_closing(s.closing.into());
            b.set_reminder_days(s.reminder_days.into());
            b.set_reminder_fee(s.reminder_fee.plain().into());
            b.set_next_number(next.to_string().into());
            b.set_new_number("".into());
            b.set_number_reason("".into());
            b.set_number_hints(hints.join("\n").into());
            b.set_bank_confirm(false);
            b.set_bank_password("".into());
            settings_status(ui, "", false);
        }
        Some(Err(e)) => settings_status(ui, e.to_string(), true),
        None => {}
    }
}

fn save_settings(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let Some(reminder_fee) = Cents::parse_german(&b.get_reminder_fee()) else {
        return settings_status(
            ui,
            "Bitte die Mahnkosten als Betrag angeben, zum Beispiel 1,10.",
            true,
        );
    };
    let day = |text: SharedString| match text.trim() {
        "" => Ok(None),
        text => parse_german_date(text).map(Some).ok_or(()),
    };
    let (Ok(from), Ok(until)) = (
        day(b.get_small_business_from()),
        day(b.get_small_business_until()),
    ) else {
        return settings_status(
            ui,
            "Bitte bei „Kleinunternehmer“ das Datum als TT.MM.JJJJ angeben oder leer lassen.",
            true,
        );
    };
    let settings = BillingSettings {
        profession: b.get_profession().trim().to_owned(),
        iban: b.get_iban().into(),
        bic: b.get_bic().into(),
        bank: b.get_bank().trim().to_owned(),
        small_business: b.get_small_business(),
        small_business_from: from,
        small_business_until: until,
        payment_days: b.get_default_days().try_into().unwrap_or(14),
        intro: b.get_default_intro().into(),
        closing: b.get_default_closing().into(),
        reminder_days: b.get_reminder_days().try_into().unwrap_or(14),
        reminder_fee,
    };
    let address = b.get_address().trim().to_owned();
    let tax_number = b.get_tax_number().trim().to_owned();
    let save = move |s: &mut Session| {
        s.set_billing_settings(&settings)?;
        let old = s.practice()?;
        let new = PracticeInfo {
            address,
            tax_number,
            ..old.clone()
        };
        if new != old {
            s.update_practice(&new)?;
        }
        Ok::<_, AppError>(())
    };
    let password = b.get_bank_password();
    if b.get_bank_confirm() && !password.is_empty() {
        // Checking it takes about a second.
        crate::with_session_in_background(ui, move |s| s.with_password(&password, save), saved);
    } else if let Some(result) = with_session(|s, _| save(s)) {
        saved(ui, result);
    }
}

fn saved(ui: &AppWindow, result: Result<(), AppError>) {
    let b = ui.global::<Billing>();
    b.set_bank_password("".into());
    match result {
        Ok(()) => {
            load_settings(ui);
            settings_status(ui, "Gespeichert.", false);
        }
        Err(e) => {
            // The form says what is needed; it stays open after a wrong one.
            let asked = matches!(e, AppError::PasswordNeeded) && !b.get_bank_confirm();
            if matches!(e, AppError::PasswordNeeded | AppError::WrongPassword) {
                b.set_bank_confirm(true);
            }
            let text = if asked { String::new() } else { e.to_string() };
            settings_status(ui, text, true);
        }
    }
}

fn save_number(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let no = b.get_new_number().trim().parse::<u32>().ok();
    let Some(no) = no.filter(|n| (1..=99_999).contains(n)) else {
        return settings_status(ui, "Bitte eine Zahl von 1 bis 99999 angeben.", true);
    };
    match with_session(|s, _| s.set_next_invoice_number(no, &b.get_number_reason())) {
        Some(Ok(())) => {
            load_settings(ui);
            settings_status(ui, "Die nächste Nummer ist festgelegt.", false);
        }
        Some(Err(e)) => settings_status(ui, e.to_string(), true),
        None => {}
    }
}
