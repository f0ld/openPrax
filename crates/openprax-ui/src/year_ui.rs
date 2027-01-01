//! Tab „Jahr“ (P7-19): the questions of a year, the lines of the form with
//! what is behind them, the yearly amounts, and printing, locking and closing.
//! The UI adds up nothing: every figure comes from the app layer.

use std::path::Path;

use jiff::civil::{Date, date};
use openprax_app::{
    AppError, CASH, CASH_BOOK, CASH_NOTE, ClosedValue, Difference, ELSTER_NOTE, Finding, NO_CASH,
    PREVIEW_NOTE, Place, RowSource, Session, SheetRow, StoredYearItem, YearFile, YearSheet,
    time_of, today,
};
use openprax_catalogs::euer::{Form as EuerForm, Sign};
use openprax_domain::accounting::{VatRegime, YearItemKind};
use openprax_domain::tax_year::{FIRST_YEAR, SmallAssets, YearAnswers};
use openprax_domain::typed::{Towards, month_name, parse_day};
use openprax_domain::year_items::Basis;
use slint::{ComponentHandle, Model as _, ModelRc, SharedString, VecModel};

use crate::accounting_ui::{focus, message, with_session, with_state};
use crate::billing_ui::model;
use crate::services_ui::german;
use crate::year_input::{self as input, ItemInput};
use crate::{
    AppWindow, FindingRow, ItemRow, MealRow, SheetRowView, SourceRow, WayRow, Year, assets_ui,
    journal_ui,
};

/// What the rows on screen stand for.
#[derive(Default)]
pub struct YearState {
    findings: Vec<Finding>,
    /// The rows behind each line, in the order of the lines.
    behind: Vec<Vec<SheetRow>>,
    /// Like `sources` on screen.
    sources: Vec<RowSource>,
    /// Ids of the yearly amounts and of the totals of months.
    items: Vec<String>,
    cash: Vec<String>,
    cash_months: Vec<i8>,
    /// Like the list of files.
    files: Vec<YearFile>,
    lock_until: Option<Date>,
}

#[cfg(test)]
impl YearState {
    /// Nothing of the sheet is kept.
    pub fn is_empty(&self) -> bool {
        self.findings.is_empty() && self.behind.is_empty() && self.sources.is_empty()
    }
}

pub fn wire(ui: &AppWindow) {
    let y = ui.global::<Year>();
    y.set_preview_note(PREVIEW_NOTE.into());
    y.set_elster_note(ELSTER_NOTE.into());
    y.set_cash_note(CASH_NOTE.into());
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            y.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $arg:ident) => {{
            let w = ui.as_weak();
            y.$set(move |$arg| $f(&w.unwrap(), $arg));
        }};
    }
    on!(on_year_chosen, |ui: &AppWindow| {
        message(ui, "", false);
        reset(ui);
        fill(ui);
    });
    on!(on_show_section, show_section, name);
    on!(on_solve, solve, i);
    on!(on_toggle_line, toggle_line, i);
    on!(on_show_source, show_source, i);
    on!(on_save_answers, save_answers);
    on!(on_undo_item, undo_item, i);
    on!(on_kind_chosen, kind_chosen);
    on!(on_add_meal, add_meal);
    on!(on_remove_meal, remove_meal, i);
    on!(on_add_way, add_way);
    on!(on_remove_way, remove_way, i);
    on!(on_add_item, add_item);
    on!(on_add_cash, add_cash);
    on!(on_undo_cash, undo_cash, i);
    on!(on_print, print);
    on!(on_save_file, save_file);
    on!(on_start_lock, start_lock);
    on!(on_lock_now, lock_now);
    on!(on_reopen, reopen);
    on!(on_start_close, start_close);
    on!(on_close_now, close_now);
    on!(on_cancel, cancel);
}

/// The years that can be chosen, newest first.
fn years() -> Vec<i16> {
    (FIRST_YEAR..=today().year()).rev().collect()
}

pub fn chosen(ui: &AppWindow) -> i16 {
    let i = usize::try_from(ui.global::<Year>().get_year_index()).unwrap_or(0);
    years().get(i).copied().unwrap_or_else(|| today().year())
}

fn texts(all: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    model(all.into_iter().map(SharedString::from).collect())
}

/// Opens the tab on a year, from another page.
pub fn open(ui: &AppWindow, year: i16) {
    crate::accounting_ui::load(ui, "year");
    let at = years().iter().position(|y| *y == year);
    let Some(at) = at.and_then(|i| i32::try_from(i).ok()) else {
        return;
    };
    // Refused without the accounting.
    if ui.global::<crate::Books>().get_tab() == "year" {
        let y = ui.global::<Year>();
        y.set_year_index(at);
        y.invoke_year_chosen();
    }
}

/// Shows the tab, on the year and section it was left on.
pub fn load(ui: &AppWindow) {
    let y = ui.global::<Year>();
    y.set_years(texts(years().iter().map(ToString::to_string)));
    y.set_regimes(texts(
        [
            "noch nicht beantwortet",
            "Ja, Kleinunternehmerin",
            "Nein, Umsatzsteuer wie üblich",
        ]
        .map(str::to_owned),
    ));
    y.set_input_taxes(texts(
        ["noch nicht beantwortet", "Ja", "Nein"].map(str::to_owned),
    ));
    y.set_small_assets(texts(
        ["noch nicht beantwortet", "Sofort", "Sammelposten"].map(str::to_owned),
    ));
    y.set_cash_answers(texts(
        [
            "noch nicht beantwortet",
            "Nein",
            "Ja, ich trage die Monatssummen ein",
        ]
        .map(str::to_owned),
    ));
    y.set_kinds(texts(
        std::iter::once("bitte wählen".to_owned())
            .chain(input::kinds().map(|k| k.label().to_owned())),
    ));
    y.set_month_names(texts(
        (1..=12).map(|m| month_name(date(FIRST_YEAR, m, 1)).to_owned()),
    ));
    y.set_aways(texts(
        [
            "ganzer Tag (24 Stunden)",
            "über 8 Stunden oder An-/Abreisetag",
        ]
        .map(str::to_owned),
    ));
    y.set_print_note(crate::printing::NOTE.into());
    clear_item(ui);
    clear_cash(ui);
    fill(ui);
    load_answers(ui);
}

/// What was opened or typed for the year shown before.
fn reset(ui: &AppWindow) {
    let y = ui.global::<Year>();
    y.set_opened(-1);
    y.set_sources(ModelRc::default());
    y.set_confirm("".into());
    y.set_differences(ModelRc::default());
    for set in [
        Year::set_e_answers,
        Year::set_e_item,
        Year::set_e_cash,
        Year::set_e_lock,
        Year::set_e_reopen,
        Year::set_e_reopen_until,
        Year::set_e_close,
        Year::set_file_status,
        Year::set_path,
        Year::set_lock_until,
        Year::set_reopen_until,
        Year::set_reopen_reason,
    ] {
        set(&y, SharedString::new());
    }
    y.set_file(0);
    clear_item(ui);
    clear_cash(ui);
    load_answers(ui);
}

fn finding_row(f: &Finding) -> FindingRow {
    FindingRow {
        text: f.text().into(),
        button: match f.place() {
            Place::Answers => "Zu den Angaben",
            Place::Bookings => "Zu den Buchungen",
            Place::Receipts => "Zu den Belegen",
            Place::Assets => "Zu den Anlagen",
            Place::YearItems => "Zu den Beträgen zum Jahr",
            Place::Elsewhere => "",
        }
        .into(),
    }
}

/// The lines in the order of the form, with the rows behind each.
fn lines(sheet: &YearSheet) -> (Vec<SheetRowView>, Vec<Vec<SheetRow>>) {
    let mut views = Vec::new();
    let mut behind = Vec::new();
    let mut form = None;
    for l in &sheet.lines {
        let heading = if form == Some(l.field.form) {
            ""
        } else if l.field.form == EuerForm::Euer {
            "Anlage EÜR"
        } else {
            "Anlage AVEÜR (Anlageverzeichnis)"
        };
        form = Some(l.field.form);
        let no = l.no.map(|n| format!("Zeile {n} · ")).unwrap_or_default();
        let minus = if l.sign == Sign::Minus {
            " (wird abgezogen)"
        } else {
            ""
        };
        views.push(SheetRowView {
            heading: heading.into(),
            head: format!("{no}Kz {}", l.field.kz).into(),
            label: format!("{}{minus}", l.label).into(),
            value: ClosedValue::from(l.value).to_string().into(),
            sum: l.sign == Sign::Sum,
        });
        behind.push(l.rows.clone());
    }
    if !sheet.income_without_line.is_empty() {
        views.push(SheetRowView {
            heading: "Noch ohne Zeile".into(),
            head: "Keine Zeile".into(),
            label: "Einnahmen, deren Zeile von den Angaben zum Jahr abhängt".into(),
            value: "offen".into(),
            sum: false,
        });
        behind.push(sheet.income_without_line.clone());
    }
    (views, behind)
}

fn detail_of(basis: &Basis) -> String {
    let days = |n: u32| {
        if n == 1 {
            "1 Tag".into()
        } else {
            format!("{n} Tage")
        }
    };
    match basis {
        Basis::HomeOfficeYear { months } => months
            .iter()
            .map(|m| month_name(date(FIRST_YEAR, *m, 1)))
            .collect::<Vec<_>>()
            .join(", "),
        Basis::HomeOfficeDays { days: n } => days(*n),
        Basis::Meals { days: all } => days(u32::try_from(all.len()).unwrap_or(u32::MAX)),
        Basis::PrivateCar { kilometres } => format!("{kilometres} km"),
        Basis::Commuting { ways } => ways
            .iter()
            .map(|w| {
                let car = if w.own_car { ", mit Auto" } else { "" };
                format!("{}, {} km{car}", days(w.days), w.distance)
            })
            .collect::<Vec<_>>()
            .join("; "),
        Basis::Cash(c) => [
            ("Heilbehandlungen", c.healing),
            ("mit 19 %", c.standard),
            ("mit 7 %", c.reduced),
        ]
        .iter()
        .filter(|(_, sum)| sum.0 != 0)
        .map(|(what, sum)| format!("{what} {sum}"))
        .collect::<Vec<_>>()
        .join(", "),
        Basis::ByHand { .. } => String::new(),
    }
}

fn item_row(i: &StoredYearItem) -> ItemRow {
    let detail = [detail_of(&i.data.basis), i.data.note.clone()]
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let title = match &i.data.basis {
        Basis::Cash(c) => month_name(date(i.year, c.month, 1)).to_owned(),
        basis => basis.kind().label().to_owned(),
    };
    ItemRow {
        title: title.into(),
        detail: detail.into(),
        amount: i.amount.to_string().into(),
    }
}

fn difference(d: &Difference) -> String {
    let value = |v: Option<ClosedValue>| v.map_or_else(|| "–".to_owned(), |v| v.to_string());
    let no = d.no.map(|n| format!("Zeile {n}, ")).unwrap_or_default();
    format!(
        "{no}{}: im letzten Abschluss {}, jetzt {}",
        d.label,
        value(d.before),
        value(d.now)
    )
}

/// Everything about a year that is stored or computed.
struct Loaded {
    sheet: YearSheet,
    items: Vec<StoredYearItem>,
    cash_on: bool,
    locked: Option<Date>,
    closings: Vec<openprax_app::YearClosing>,
    locks: Vec<openprax_app::PeriodLock>,
}

fn read(s: &Session, year: i16) -> Result<Loaded, AppError> {
    Ok(Loaded {
        sheet: s.year_sheet(year, today())?,
        items: s.year_items(year)?,
        cash_on: s
            .year_answers(year)?
            .other
            .get(CASH)
            .is_some_and(|a| a == CASH_BOOK),
        locked: s.locked_until()?,
        closings: s.year_closings(year)?,
        locks: s.period_locks()?,
    })
}

/// Reads the year again and shows it.
pub fn fill(ui: &AppWindow) {
    let year = chosen(ui);
    let loaded = match with_session(|s, _| read(s, year)) {
        Some(Ok(l)) => l,
        Some(Err(e)) => return message(ui, e.to_string(), true),
        None => return,
    };
    let y = ui.global::<Year>();
    y.set_findings(model(
        loaded.sheet.findings.iter().map(finding_row).collect(),
    ));
    let (views, behind) = lines(&loaded.sheet);
    y.set_lines(model(views));
    y.set_profit(
        loaded
            .sheet
            .profit()
            .map_or_else(|| "offen".into(), |p| p.to_string())
            .into(),
    );
    let (cash, items): (Vec<_>, Vec<_>) = loaded
        .items
        .iter()
        .partition(|i| matches!(i.data.basis, Basis::Cash(_)));
    y.set_items(model(items.iter().map(|i| item_row(i)).collect()));
    y.set_cash_items(model(cash.iter().map(|i| item_row(i)).collect()));
    let months = open_months(year, &cash);
    show_cash(&y, loaded.cash_on, &months);
    let files = show_files(&y, &loaded);
    show_lock(&y, year, &loaded);
    let item_ids = items.iter().map(|i| i.id.clone()).collect();
    let cash_ids = cash.iter().map(|i| i.id.clone()).collect();
    with_state(|a| {
        let state = &mut a.year;
        state.findings = loaded.sheet.findings;
        state.behind = behind;
        state.items = item_ids;
        state.cash = cash_ids;
        state.cash_months = months;
        state.files = files;
    });
    // The line that was open stays open, with what is behind it now.
    let open = y.get_opened();
    if open >= 0 {
        y.set_opened(-1);
        toggle_line(ui, open);
    }
}

/// The months that are over and have no total yet.
fn open_months(year: i16, entered: &[&StoredYearItem]) -> Vec<i8> {
    let now = today();
    (1..=12)
        .filter(|m| (year, *m) < (now.year(), now.month()))
        .filter(|m| {
            !entered
                .iter()
                .any(|i| matches!(&i.data.basis, Basis::Cash(c) if c.month == *m))
        })
        .collect()
}

fn show_cash(y: &Year, cash_on: bool, months: &[i8]) {
    y.set_cash_entry(cash_on && !months.is_empty());
    y.set_cash_off(
        if !cash_on {
            "Monatssummen tragen Sie ein, wenn Sie unter „Angaben zum Jahr“ bei „Bargeld“ „Ja“ \
             wählen und speichern."
        } else if months.is_empty() {
            "Zurzeit gibt es keinen abgeschlossenen Monat ohne Summe."
        } else {
            ""
        }
        .into(),
    );
    let names = months
        .iter()
        .map(|m| month_name(date(FIRST_YEAR, *m, 1)).to_owned());
    y.set_cash_months(texts(
        std::iter::once("bitte wählen".to_owned()).chain(names),
    ));
    y.set_cash_month(0);
}

fn show_files(y: &Year, loaded: &Loaded) -> Vec<YearFile> {
    let mut files = vec![YearFile::Sheet, YearFile::Journal, YearFile::Register];
    let mut names = vec![
        "Ausfüllhilfe, Stand jetzt (PDF)".to_owned(),
        "Alle Posten, Stand jetzt (CSV)".to_owned(),
        "Anlageverzeichnis, Stand jetzt (CSV)".to_owned(),
    ];
    for c in &loaded.closings {
        files.push(YearFile::ClosedSheet(c.version));
        names.push(format!("Abschluss Nr. {}: Ausfüllhilfe (PDF)", c.version));
        files.push(YearFile::ClosedJournal(c.version));
        names.push(format!("Abschluss Nr. {}: alle Posten (CSV)", c.version));
    }
    y.set_files(texts(names));
    files
}

fn show_lock(y: &Year, year: i16, loaded: &Loaded) {
    y.set_locked(
        loaded
            .locked
            .map_or_else(
                || "Zurzeit ist nichts festgeschrieben.".to_owned(),
                |d| format!("Festgeschrieben bis einschließlich {}.", german(d)),
            )
            .into(),
    );
    let over = year < today().year();
    y.set_can_close(over);
    y.set_close_hint(
        if over {
            "Beim Abschluss friert openPrax die Zahlen, alle Posten und die Ausfüllhilfe ein und \
             schreibt das Jahr fest."
        } else {
            "Abschließen lässt sich ein Jahr erst, wenn es vorbei ist."
        }
        .into(),
    );
    let closings = loaded.closings.iter().map(|c| {
        format!(
            "Abschluss Nr. {} am {} von {}.",
            c.version,
            time_of(&c.created_at),
            c.author_name
        )
    });
    let locks = loaded.locks.iter().map(|l| {
        let what = match l.until {
            Some(d) => format!("festgeschrieben bis {}", german(d)),
            None => "alles geöffnet".to_owned(),
        };
        let reason = if l.reason.is_empty() {
            String::new()
        } else {
            format!(" Begründung: {}", l.reason)
        };
        format!(
            "{}, {}: {what}.{reason}",
            time_of(&l.created_at),
            l.author_name
        )
    });
    y.set_history(texts(closings.chain(locks)));
}

fn load_answers(ui: &AppWindow) {
    let year = chosen(ui);
    let Some(Ok(a)) = with_session(|s, _| s.year_answers(year)) else {
        return;
    };
    let y = ui.global::<Year>();
    y.set_regime(match a.vat_regime {
        None => 0,
        Some(VatRegime::SmallBusiness) => 1,
        Some(VatRegime::Regular) => 2,
    });
    y.set_input_tax(match a.input_tax {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    });
    y.set_small_asset(match a.small_assets {
        None => 0,
        Some(SmallAssets::AtOnce) => 1,
        Some(SmallAssets::Pool) => 2,
    });
    y.set_cash_answer(match a.other.get(CASH).map(String::as_str) {
        Some(NO_CASH) => 1,
        Some(CASH_BOOK) => 2,
        _ => 0,
    });
}

fn show_section(ui: &AppWindow, name: SharedString) {
    let y = ui.global::<Year>();
    message(ui, "", false);
    y.set_confirm("".into());
    y.set_e_answers("".into());
    // What was typed and not saved does not stay behind.
    if name == "answers" {
        load_answers(ui);
    }
    focus(ui, &format!("section-{name}"));
    y.set_section(name);
}

fn solve(ui: &AppWindow, i: i32) {
    let found = with_state(|a| {
        usize::try_from(i)
            .ok()
            .and_then(|i| a.year.findings.get(i).cloned())
    });
    let Some(finding) = found else { return };
    let y = ui.global::<Year>();
    match finding.place() {
        Place::Answers => {
            show_section(ui, "answers".into());
            focus(
                ui,
                match finding {
                    Finding::InputTaxOpen => "input-tax",
                    Finding::Cash => "cash",
                    _ => "regime",
                },
            );
        }
        Place::YearItems => {
            show_section(ui, "items".into());
            if matches!(finding, Finding::CashMonths(_)) && y.get_cash_entry() {
                focus(ui, "cash-month");
            } else {
                focus(ui, "item-kind");
            }
        }
        Place::Bookings => journal_ui::open_year(ui, chosen(ui)),
        Place::Receipts => crate::accounting_ui::load(ui, "receipts"),
        Place::Assets => crate::accounting_ui::load(ui, "assets"),
        Place::Elsewhere => {}
    }
}

fn source_row(r: &SheetRow) -> SourceRow {
    let day = r
        .day
        .map(|d| format!("{} · ", german(d)))
        .unwrap_or_default();
    SourceRow {
        text: format!("{day}{}", r.text).into(),
        amount: r.amount.to_string().into(),
    }
}

/// Opens a line, or closes the open one. Only its rows are on the screen.
fn toggle_line(ui: &AppWindow, i: i32) {
    let y = ui.global::<Year>();
    let rows = if y.get_opened() == i {
        None
    } else {
        with_state(|a| {
            usize::try_from(i)
                .ok()
                .and_then(|i| a.year.behind.get(i).cloned())
        })
    };
    let Some(rows) = rows else {
        y.set_opened(-1);
        y.set_sources(ModelRc::default());
        with_state(|a| a.year.sources.clear());
        return;
    };
    y.set_sources(model(rows.iter().map(source_row).collect()));
    with_state(|a| a.year.sources = rows.into_iter().map(|r| r.source).collect());
    y.set_opened(i);
}

fn show_source(ui: &AppWindow, i: i32) {
    let found = with_state(|a| {
        usize::try_from(i)
            .ok()
            .and_then(|i| a.year.sources.get(i).cloned())
    });
    match found {
        Some(RowSource::Payment { invoice }) => crate::billing_ui::open(ui, &invoice),
        Some(RowSource::Booking { id }) => journal_ui::open_booking(ui, &id),
        Some(RowSource::Asset { id }) => assets_ui::open_by_id(ui, &id),
        Some(RowSource::YearItem { .. }) => {
            show_section(ui, "items".into());
        }
        None => {}
    }
}

fn save_answers(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let year = chosen(ui);
    let answers = |old: YearAnswers| {
        let mut other = old.other;
        match y.get_cash_answer() {
            1 => other.insert(CASH.into(), NO_CASH.into()),
            2 => other.insert(CASH.into(), CASH_BOOK.into()),
            _ => other.remove(CASH),
        };
        YearAnswers {
            vat_regime: match y.get_regime() {
                1 => Some(VatRegime::SmallBusiness),
                2 => Some(VatRegime::Regular),
                _ => None,
            },
            input_tax: match y.get_input_tax() {
                1 => Some(true),
                2 => Some(false),
                _ => None,
            },
            small_assets: match y.get_small_asset() {
                1 => Some(SmallAssets::AtOnce),
                2 => Some(SmallAssets::Pool),
                _ => None,
            },
            other,
        }
    };
    let done = with_session(|s, _| {
        let old = s.year_answers(year)?;
        s.save_year_answers(year, &answers(old))
    });
    match done {
        Some(Ok(())) => {
            y.set_e_answers("".into());
            fill(ui);
            load_answers(ui);
            message(ui, format!("Angaben für {year} gespeichert."), false);
            focus(ui, "section-answers");
        }
        Some(Err(e)) => y.set_e_answers(e.to_string().into()),
        None => {}
    }
}

fn kind_of(y: &Year) -> Option<YearItemKind> {
    let i = usize::try_from(y.get_kind()).ok()?.checked_sub(1)?;
    input::kinds().nth(i)
}

fn kind_chosen(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let kind = kind_of(&y);
    y.set_e_item("".into());
    y.set_asks(input::asks(kind).into());
    y.set_kind_hint(input::hint(kind).into());
    y.set_note_label(input::note_label(kind).into());
}

/// The fields of a new yearly amount, empty.
fn clear_item(ui: &AppWindow) {
    let y = ui.global::<Year>();
    y.set_kind(0);
    y.set_months(ModelRc::new(VecModel::from(vec![false; 12])));
    y.set_meals(ModelRc::new(VecModel::from(vec![MealRow::default()])));
    y.set_ways(ModelRc::new(VecModel::from(vec![WayRow::default()])));
    for set in [
        Year::set_days,
        Year::set_kilometres,
        Year::set_amount,
        Year::set_note,
    ] {
        set(&y, SharedString::new());
    }
    kind_chosen(ui);
}

fn clear_cash(ui: &AppWindow) {
    let y = ui.global::<Year>();
    for set in [
        Year::set_cash_healing,
        Year::set_cash_standard,
        Year::set_cash_reduced,
    ] {
        set(&y, SharedString::new());
    }
}

fn rows<T: Clone + 'static>(m: &ModelRc<T>) -> Vec<T> {
    m.iter().collect()
}

fn add_meal(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let mut all = rows(&y.get_meals());
    all.push(MealRow::default());
    y.set_meals(ModelRc::new(VecModel::from(all)));
}

fn remove_meal(ui: &AppWindow, i: i32) {
    let y = ui.global::<Year>();
    let mut all = rows(&y.get_meals());
    if let Ok(i) = usize::try_from(i)
        && i < all.len()
    {
        all.remove(i);
    }
    y.set_meals(ModelRc::new(VecModel::from(all)));
    focus(ui, "item-note");
}

fn add_way(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let mut all = rows(&y.get_ways());
    all.push(WayRow::default());
    y.set_ways(ModelRc::new(VecModel::from(all)));
}

fn remove_way(ui: &AppWindow, i: i32) {
    let y = ui.global::<Year>();
    let mut all = rows(&y.get_ways());
    if let Ok(i) = usize::try_from(i)
        && i < all.len()
    {
        all.remove(i);
    }
    y.set_ways(ModelRc::new(VecModel::from(all)));
    focus(ui, "item-note");
}

fn item_input(y: &Year) -> ItemInput {
    ItemInput {
        months: rows(&y.get_months()),
        days: y.get_days().into(),
        kilometres: y.get_kilometres().into(),
        meals: y
            .get_meals()
            .iter()
            .map(|d| {
                let away = usize::try_from(d.away).unwrap_or(0);
                (away, d.breakfast, d.lunch, d.dinner)
            })
            .collect(),
        ways: y
            .get_ways()
            .iter()
            .map(|w| (w.days.into(), w.distance.into(), w.own_car))
            .collect(),
        amount: y.get_amount().into(),
        note: y.get_note().into(),
    }
}

fn add_item(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let Some(kind) = kind_of(&y) else { return };
    let year = chosen(ui);
    let done = input::build(kind, &item_input(&y)).and_then(|data| {
        match with_session(|s, _| s.add_year_item(year, &data)) {
            Some(r) => r.map_err(|e| e.to_string()),
            None => Err(String::new()),
        }
    });
    match done {
        Ok(item) => {
            clear_item(ui);
            fill(ui);
            message(
                ui,
                format!("Eingetragen: {}, {}.", kind.label(), item.amount),
                false,
            );
            focus(ui, "item-kind");
        }
        Err(e) => y.set_e_item(e.into()),
    }
}

fn add_cash(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let year = chosen(ui);
    let month = with_state(|a| {
        let i = usize::try_from(y.get_cash_month()).ok()?.checked_sub(1)?;
        a.year.cash_months.get(i).copied()
    });
    let Some(month) = month else {
        y.set_e_cash("Bitte den Monat wählen.".into());
        return focus(ui, "cash-month");
    };
    let data = input::cash(
        month,
        [
            &y.get_cash_healing(),
            &y.get_cash_standard(),
            &y.get_cash_reduced(),
        ],
    );
    let done = data.and_then(
        |data| match with_session(|s, _| s.add_year_item(year, &data)) {
            Some(r) => r.map_err(|e| e.to_string()),
            None => Err(String::new()),
        },
    );
    match done {
        Ok(_) => {
            y.set_e_cash("".into());
            clear_cash(ui);
            fill(ui);
            message(ui, "Monatssumme eingetragen.", false);
            focus(ui, "cash-month");
        }
        Err(e) => {
            y.set_e_cash(e.into());
            focus(ui, "cash-healing");
        }
    }
}

fn undo(ui: &AppWindow, id: Option<String>) {
    let Some(id) = id else { return };
    let year = chosen(ui);
    match with_session(|s, _| s.undo_year_item(year, &id)) {
        Some(Ok(())) => {
            fill(ui);
            message(ui, "Zurückgenommen.", false);
            focus(ui, "section-items");
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn undo_item(ui: &AppWindow, i: i32) {
    let id = with_state(|a| {
        usize::try_from(i)
            .ok()
            .and_then(|i| a.year.items.get(i).cloned())
    });
    undo(ui, id);
}

fn undo_cash(ui: &AppWindow, i: i32) {
    let id = with_state(|a| {
        usize::try_from(i)
            .ok()
            .and_then(|i| a.year.cash.get(i).cloned())
    });
    undo(ui, id);
}

fn chosen_file(y: &Year) -> YearFile {
    let i = usize::try_from(y.get_file()).unwrap_or(0);
    with_state(|a| a.year.files.get(i).copied()).unwrap_or(YearFile::Sheet)
}

/// A table is not printed: the sheet it belongs to is, of the same closing.
fn printed(file: YearFile) -> YearFile {
    match file {
        YearFile::ClosedSheet(v) | YearFile::ClosedJournal(v) => YearFile::ClosedSheet(v),
        YearFile::Sheet | YearFile::Journal | YearFile::Register => YearFile::Sheet,
    }
}

fn print(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let year = chosen(ui);
    let file = printed(chosen_file(&y));
    let result = match with_session(|s, _| s.year_file(year, file, today())) {
        Some(Ok(pdf)) => crate::printing::print_pdf(&pdf),
        Some(Err(e)) => Err(e.to_string()),
        None => return,
    };
    match result {
        Ok(()) => y.set_file_status("Zum Drucken geöffnet.".into()),
        Err(e) => y.set_file_status(e.into()),
    }
}

fn save_file(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let year = chosen(ui);
    let dest = y.get_path().trim().to_owned();
    if dest.is_empty() {
        return y.set_file_status("Bitte eine Zieldatei angeben.".into());
    }
    let file = chosen_file(&y);
    match with_session(|s, _| s.export_year_file(year, file, today(), Path::new(&dest))) {
        Some(Ok(())) => y.set_file_status(format!("Gespeichert: {dest}").into()),
        Some(Err(e)) => y.set_file_status(e.to_string().into()),
        None => {}
    }
}

fn start_lock(ui: &AppWindow) {
    let y = ui.global::<Year>();
    // Not guessed: it decides what can still be booked.
    match parse_day(&y.get_lock_until(), today(), Towards::Past) {
        Ok(day) => {
            with_state(|a| a.year.lock_until = Some(day));
            y.set_e_lock("".into());
            y.set_confirm_text(
                format!(
                    "Die Buchhaltung bis einschließlich {} festschreiben? Bis dahin lässt sich dann \
                     nichts mehr buchen oder ändern, bis Sie sie mit einer Begründung wieder öffnen.",
                    german(day)
                )
                .into(),
            );
            y.set_confirm("lock".into());
            // Not on the button: Enter alone must not do it.
            focus(ui, "confirm");
        }
        Err(e) => {
            y.set_e_lock(e.into());
            focus(ui, "lock-until");
        }
    }
}

fn lock_now(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let Some(day) = with_state(|a| a.year.lock_until.take()) else {
        return;
    };
    y.set_confirm("".into());
    match with_session(|s, _| s.lock_books(day)) {
        Some(Ok(())) => {
            y.set_lock_until("".into());
            fill(ui);
            message(ui, format!("Festgeschrieben bis {}.", german(day)), false);
            focus(ui, "section-close");
        }
        Some(Err(e)) => {
            y.set_e_lock(e.to_string().into());
            focus(ui, "lock-until");
        }
        None => {}
    }
}

fn reopen(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let typed = y.get_reopen_until();
    let until = if typed.trim().is_empty() {
        None
    } else {
        match parse_day(&typed, today(), Towards::Past) {
            Ok(day) => Some(day),
            Err(e) => {
                y.set_e_reopen_until(e.into());
                return focus(ui, "reopen-until");
            }
        }
    };
    y.set_e_reopen_until("".into());
    let reason = y.get_reopen_reason();
    match with_session(|s, _| s.reopen_books(until, &reason)) {
        Some(Ok(())) => {
            y.set_e_reopen("".into());
            y.set_reopen_reason("".into());
            y.set_reopen_until("".into());
            fill(ui);
            message(ui, "Wieder geöffnet.", false);
            focus(ui, "section-close");
        }
        Some(Err(e)) => {
            y.set_e_reopen(e.to_string().into());
            focus(ui, "reopen-reason");
        }
        None => {}
    }
}

fn start_close(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let year = chosen(ui);
    y.set_e_close("".into());
    let found = with_session(|s, _| {
        Ok::<_, AppError>((
            s.year_sheet(year, today())?,
            s.year_differences(year, today())?,
        ))
    });
    let (sheet, differences) = match found {
        Some(Ok(found)) => found,
        Some(Err(e)) => return y.set_e_close(e.to_string().into()),
        None => return,
    };
    if let Some(open) = sheet.findings.iter().find(|f| f.place() == Place::Answers) {
        y.set_e_close(
            format!(
                "Vor dem Abschluss bitte die Fragen zum Jahr beantworten. {}",
                open.text()
            )
            .into(),
        );
        return;
    }
    let open = match sheet.findings.len() {
        0 => String::new(),
        1 => " Ein Punkt ist noch offen; er steht im Abschluss.".to_owned(),
        n => format!(" {n} Punkte sind noch offen; sie stehen im Abschluss."),
    };
    y.set_confirm_text(
        format!(
            "Das Jahr {year} abschließen? Ein Abschluss lässt sich nicht löschen. Das Jahr ist \
             danach festgeschrieben; öffnen Sie es mit einer Begründung wieder, entsteht beim \
             nächsten Abschluss ein weiterer.{open}"
        )
        .into(),
    );
    y.set_differences(texts(differences.iter().map(difference)));
    y.set_confirm("close".into());
    focus(ui, "confirm");
}

fn close_now(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let year = chosen(ui);
    y.set_confirm("".into());
    match with_session(|s, _| s.close_year(year, today())) {
        Some(Ok(c)) => {
            fill(ui);
            message(
                ui,
                format!("Abschluss Nr. {} für {year} gespeichert.", c.version),
                false,
            );
            focus(ui, "section-close");
        }
        Some(Err(e)) => y.set_e_close(e.to_string().into()),
        None => {}
    }
}

/// Esc, or „Nicht …“.
pub fn cancel(ui: &AppWindow) {
    let y = ui.global::<Year>();
    y.set_confirm("".into());
    y.set_differences(ModelRc::default());
    with_state(|a| a.year.lock_until = None);
    focus(ui, "section-close");
}

/// Drops the sheet. The chosen year and section stay until the lock.
pub fn clear(ui: &AppWindow) {
    let y = ui.global::<Year>();
    y.set_findings(ModelRc::default());
    y.set_lines(ModelRc::default());
    y.set_sources(ModelRc::default());
    y.set_opened(-1);
    y.set_items(ModelRc::default());
    y.set_cash_items(ModelRc::default());
    y.set_history(ModelRc::default());
    y.set_differences(ModelRc::default());
    y.set_files(ModelRc::default());
    y.set_profit("".into());
    y.set_locked("".into());
    y.set_confirm("".into());
    y.set_confirm_text("".into());
    for set in [
        Year::set_e_answers,
        Year::set_e_item,
        Year::set_e_cash,
        Year::set_e_lock,
        Year::set_e_reopen,
        Year::set_e_reopen_until,
        Year::set_e_close,
        Year::set_file_status,
        Year::set_path,
        Year::set_lock_until,
        Year::set_reopen_until,
        Year::set_reopen_reason,
    ] {
        set(&y, SharedString::new());
    }
    y.set_file(0);
    clear_item(ui);
    clear_cash(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_printed_belongs_to_what_is_chosen() {
        for (chosen, sheet) in [
            (YearFile::Sheet, YearFile::Sheet),
            (YearFile::Journal, YearFile::Sheet),
            (YearFile::Register, YearFile::Sheet),
            (YearFile::ClosedSheet(2), YearFile::ClosedSheet(2)),
            (YearFile::ClosedJournal(2), YearFile::ClosedSheet(2)),
        ] {
            assert_eq!(printed(chosen), sheet);
        }
    }
}
