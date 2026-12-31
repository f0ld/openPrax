//! The page „Auswertung“ (P7-25). Every figure comes from the app layer; here
//! it is only put on the screen, and the bars of the charts are measured.
//!
//! Nothing is kept in Rust: what is shown lies in `Stats` alone, and goes when
//! the page is left or the session is locked.

use std::path::Path;

use openprax_app::{
    INCOME_PARTS, PUBLISHED_NOTE, PUBLISHED_NOTE_BILLING, Session, StatSection, StatisticsFile,
    StatisticsReport, Table, today,
};
use openprax_domain::typed::month_name;
use openprax_domain::{Cents, Permission};
use slint::{ComponentHandle, Model as _, ModelRc, SharedString};

use crate::accounting_ui::focus;
use crate::billing_ui::model;
use crate::{
    AppWindow, ChartBar, ChartKey, ChartSegment, Phase, StatRow, StatTable, Stats, with_app,
    year_ui,
};

const FILES: [(&str, StatisticsFile); 2] = [
    ("Auswertung (PDF)", StatisticsFile::Pdf),
    ("Auswertung (CSV)", StatisticsFile::Csv),
];
/// The patterns of `chart.slint` for a year and the one before.
const FILLED: i32 = 0;
const OUTLINE: i32 = 3;

fn with_session<R>(f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => Some(f(s)),
        _ => None,
    })
}

pub fn wire(ui: &AppWindow) {
    let s = ui.global::<Stats>();
    s.set_print_note(crate::printing::NOTE.into());
    macro_rules! on {
        ($set:ident, $f:expr) => {{
            let w = ui.as_weak();
            s.$set(move || $f(&w.unwrap()));
        }};
        ($set:ident, $f:expr, $arg:ident) => {{
            let w = ui.as_weak();
            s.$set(move |$arg| $f(&w.unwrap(), $arg));
        }};
    }
    on!(on_load, load);
    on!(on_year_chosen, |ui: &AppWindow| {
        ui.global::<Stats>().set_file_status("".into());
        fill(ui);
    });
    on!(on_show_section, show_section, name);
    on!(on_solve, solve, i);
    on!(on_save_file, save_file);
    on!(on_print, print);
}

pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    let stats = ui.global::<Stats>();
    let role = s.user().role;
    stats.set_allowed(role.allows(Permission::Billing));
    stats.set_owner(role.allows(Permission::Statistics));
}

fn texts(all: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    model(all.into_iter().map(SharedString::from).collect())
}

/// Opens the page on the current year.
fn load(ui: &AppWindow) {
    let s = ui.global::<Stats>();
    if !s.get_allowed() {
        return;
    }
    clear_figures(ui);
    ui.set_page("statistics".into());
    s.set_section("income".into());
    let years = match with_session(|s| s.years_of_statistics()) {
        Some(Ok(years)) => years,
        Some(Err(e)) => return s.set_message(e.to_string().into()),
        None => return,
    };
    let now = years.iter().position(|y| *y == today().year());
    s.set_years(texts(years.iter().map(ToString::to_string)));
    s.set_year_index(now.and_then(|i| i32::try_from(i).ok()).unwrap_or(0));
    s.set_files(texts(FILES.map(|(name, _)| name.to_owned())));
    s.set_file_note(
        if s.get_owner() {
            PUBLISHED_NOTE
        } else {
            PUBLISHED_NOTE_BILLING
        }
        .into(),
    );
    fill(ui);
    focus(ui, "statistics-year");
}

fn chosen(s: &Stats) -> Option<i16> {
    let i = usize::try_from(s.get_year_index()).ok()?;
    s.get_years().row_data(i)?.parse().ok()
}

/// Reads the chosen year and shows it.
fn fill(ui: &AppWindow) {
    let s = ui.global::<Stats>();
    let Some(year) = chosen(&s) else { return };
    let report = match with_session(|session| session.statistics_report(year, today())) {
        Some(Ok(r)) => r,
        Some(Err(e)) => return s.set_message(e.to_string().into()),
        None => return,
    };
    s.set_message("".into());
    s.set_tables(model(tables(&report.tables)));
    s.set_open_years(texts(report.open_years.iter().map(ToString::to_string)));
    s.set_month_names(texts((1..=12).map(|m| {
        let name = month_name(jiff::civil::date(year, m, 1));
        name.chars().take(3).collect()
    })));
    s.set_years_key(format!("Breite Balken: {year}. Schmale Balken: {}.", year - 1).into());
    show_income(&s, &report);
    show_invoices(&s, &report);
}

fn section_name(section: StatSection) -> &'static str {
    match section {
        StatSection::Income => "income",
        StatSection::Invoices => "invoices",
        StatSection::Open => "open",
        StatSection::Services => "services",
        StatSection::Patients => "patients",
        StatSection::Expenses => "expenses",
    }
}

fn tables(all: &[Table]) -> Vec<StatTable> {
    let mut charted = Vec::new();
    all.iter()
        .map(|t| {
            let section = section_name(t.section);
            // The chart stands with the first table of its section.
            let chart = match t.section {
                StatSection::Income if !charted.contains(&section) => 1,
                StatSection::Invoices if !charted.contains(&section) => 2,
                _ => 0,
            };
            charted.push(section);
            StatTable {
                section: section.into(),
                title: t.title.as_str().into(),
                notes: texts(t.notes.iter().cloned()),
                header: texts(t.header.iter().cloned()),
                rows: model(t.rows.iter().map(|r| stat_row(&t.header, r)).collect()),
                chart,
            }
        })
        .collect()
}

fn stat_row(header: &[String], row: &openprax_app::Row) -> StatRow {
    let cells: Vec<String> = row.cells.iter().map(openprax_app::Cell::shown).collect();
    let pairs: Vec<String> = header
        .iter()
        .zip(&cells)
        .skip(1)
        .map(|(head, cell)| format!("{head}: {cell}"))
        .collect();
    let first = cells.first().cloned().unwrap_or_default();
    StatRow {
        name: format!("{first}. {}", pairs.join(", ")).into(),
        detail: pairs.join("\n").into(),
        cells: texts(cells),
        sum: row.sum,
    }
}

/// A bar before it is measured: its parts with their drawing.
pub struct Stack {
    pub parts: Vec<(Cents, i32)>,
    pub narrow: bool,
}

/// The bars with their lengths as shares of the height, and where zero is. What
/// is below zero hangs below it.
fn measured(bars: &[Stack]) -> (Vec<ChartBar>, f32) {
    let reach = |bar: &Stack, sign: i64| -> i64 {
        let parts = bar.parts.iter().map(|(c, _)| c.0.saturating_mul(sign));
        parts.filter(|c| *c > 0).fold(0, i64::saturating_add)
    };
    let up = bars.iter().map(|b| reach(b, 1)).max().unwrap_or(0);
    let down = bars.iter().map(|b| reach(b, -1)).max().unwrap_or(0);
    let span = up.saturating_add(down);
    if span == 0 {
        let empty = |b: &Stack| ChartBar {
            segments: ModelRc::default(),
            narrow: b.narrow,
        };
        return (bars.iter().map(empty).collect(), 1.0);
    }
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    // a length on the screen
    let share = |c: i64| (c as f64 / span as f64) as f32;
    let zero = share(up);
    let bar = |b: &Stack| {
        let (mut above, mut below) = (0, 0);
        let parts = b.parts.iter().filter(|(c, _)| c.0 != 0);
        let segments = parts
            .map(|(c, pattern)| {
                let length = share(c.0.saturating_abs());
                let top = if c.0 > 0 {
                    above += c.0;
                    zero - share(above)
                } else {
                    let top = zero + share(below);
                    below += c.0.saturating_abs();
                    top
                };
                ChartSegment {
                    top,
                    length,
                    pattern: *pattern,
                }
            })
            .collect();
        ChartBar {
            segments: model(segments),
            narrow: b.narrow,
        }
    };
    (bars.iter().map(bar).collect(), zero)
}

/// The kinds of VAT that occur, each with its drawing.
fn show_income(s: &Stats, report: &StatisticsReport) {
    let used: Vec<usize> = (0..INCOME_PARTS.len())
        .filter(|n| {
            let part = INCOME_PARTS[*n].1;
            report
                .income
                .iter()
                .flatten()
                .any(|m| part(m) != Cents::ZERO)
        })
        .collect();
    let bars: Vec<Stack> = (0..12)
        .flat_map(|m| [0, 1].map(|y| (m, y)))
        .map(|(m, y)| Stack {
            parts: used
                .iter()
                .map(|n| {
                    let pattern = i32::try_from(*n).unwrap_or(0);
                    ((INCOME_PARTS[*n].1)(&report.income[y][m]), pattern)
                })
                .collect(),
            narrow: y == 0,
        })
        .collect();
    let (bars, zero) = measured(&bars);
    s.set_income_bars(model(bars));
    s.set_income_zero(zero);
    s.set_income_keys(model(
        used.iter()
            .map(|n| ChartKey {
                text: INCOME_PARTS[*n].0.into(),
                pattern: i32::try_from(*n).unwrap_or(0),
            })
            .collect(),
    ));
}

fn show_invoices(s: &Stats, report: &StatisticsReport) {
    let bars: Vec<Stack> = (0..12)
        .flat_map(|m| [0, 1].map(|y| (m, y)))
        .map(|(m, y)| Stack {
            parts: vec![(report.invoices[y][m], if y == 0 { OUTLINE } else { FILLED })],
            narrow: y == 0,
        })
        .collect();
    let (bars, zero) = measured(&bars);
    s.set_invoice_bars(model(bars));
    s.set_invoice_zero(zero);
    let key = |year: i16, pattern| ChartKey {
        text: year.to_string().into(),
        pattern,
    };
    let empty = report.invoices.iter().flatten().all(|c| *c == Cents::ZERO);
    let keys = [key(report.year, FILLED), key(report.year - 1, OUTLINE)];
    s.set_invoice_keys(model(if empty { Vec::new() } else { keys.to_vec() }));
}

fn show_section(ui: &AppWindow, name: SharedString) {
    let s = ui.global::<Stats>();
    s.set_file_status("".into());
    focus(ui, &format!("statistics-{name}"));
    s.set_section(name);
}

/// To the year in the accounting, where the open question is answered.
fn solve(ui: &AppWindow, i: i32) {
    let year = usize::try_from(i)
        .ok()
        .and_then(|i| ui.global::<Stats>().get_open_years().row_data(i))
        .and_then(|y| y.parse().ok());
    if let Some(year) = year {
        year_ui::open(ui, year);
    }
}

fn chosen_file(s: &Stats) -> StatisticsFile {
    let i = usize::try_from(s.get_file()).unwrap_or(0);
    FILES.get(i).map_or(StatisticsFile::Pdf, |(_, f)| *f)
}

fn print(ui: &AppWindow) {
    let s = ui.global::<Stats>();
    let Some(year) = chosen(&s) else { return };
    let pdf = with_session(|s| s.statistics_file(year, StatisticsFile::Pdf, today()));
    let result = match pdf {
        Some(Ok(pdf)) => crate::printing::print_pdf(&pdf),
        Some(Err(e)) => Err(e.to_string()),
        None => return,
    };
    match result {
        Ok(()) => s.set_file_status("Zum Drucken geöffnet.".into()),
        Err(e) => s.set_file_status(e.into()),
    }
}

fn save_file(ui: &AppWindow) {
    let s = ui.global::<Stats>();
    let Some(year) = chosen(&s) else { return };
    let dest = s.get_path().trim().to_owned();
    if dest.is_empty() {
        return s.set_file_status("Bitte eine Zieldatei angeben.".into());
    }
    let file = chosen_file(&s);
    match with_session(|s| s.export_statistics(year, file, today(), Path::new(&dest))) {
        Some(Ok(())) => s.set_file_status(format!("Gespeichert: {dest}").into()),
        Some(Err(e)) => s.set_file_status(e.to_string().into()),
        None => {}
    }
}

/// Every figure off the screen.
fn clear_figures(ui: &AppWindow) {
    let s = ui.global::<Stats>();
    s.set_tables(ModelRc::default());
    s.set_income_bars(ModelRc::default());
    s.set_income_keys(ModelRc::default());
    s.set_invoice_bars(ModelRc::default());
    s.set_invoice_keys(ModelRc::default());
    s.set_income_zero(1.0);
    s.set_invoice_zero(1.0);
    s.set_open_years(ModelRc::default());
    s.set_years(ModelRc::default());
    s.set_years_key("".into());
    s.set_year_index(0);
    s.set_message("".into());
    s.set_path("".into());
    s.set_file(0);
    s.set_file_status("".into());
}

/// Another page is shown.
pub fn page_changed(ui: &AppWindow) {
    if ui.get_page() != "statistics" {
        clear_figures(ui);
    }
}

/// Forgets everything (lock).
pub fn clear(ui: &AppWindow) {
    clear_figures(ui);
    let s = ui.global::<Stats>();
    s.set_section("income".into());
    s.set_allowed(false);
    s.set_owner(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(cents: &[i64]) -> Stack {
        Stack {
            parts: cents.iter().map(|c| (Cents(*c), 0)).collect(),
            narrow: false,
        }
    }

    fn lengths(bar: &ChartBar) -> Vec<(f32, f32)> {
        bar.segments.iter().map(|s| (s.top, s.length)).collect()
    }

    #[test]
    fn nothing_divides_by_zero() {
        for bars in [vec![], vec![stack(&[0, 0]), stack(&[])]] {
            let n = bars.len();
            let (shown, zero) = measured(&bars);
            assert_eq!((shown.len(), zero), (n, 1.0));
            assert!(shown.iter().all(|b| b.segments.row_count() == 0));
        }
    }

    #[test]
    fn one_bar_fills_the_height() {
        let (shown, zero) = measured(&[stack(&[500])]);
        assert_eq!(zero, 1.0);
        assert_eq!(lengths(&shown[0]), [(0.0, 1.0)]);
        // A single month below zero hangs from the top.
        let (shown, zero) = measured(&[stack(&[-500])]);
        assert_eq!(zero, 0.0);
        assert_eq!(lengths(&shown[0]), [(0.0, 1.0)]);
    }

    #[test]
    fn negative_months_hang_below_zero_and_parts_stack() {
        let (shown, zero) = measured(&[stack(&[200, 100]), stack(&[-100]), stack(&[150, -50])]);
        assert_eq!(zero, 0.75);
        assert_eq!(lengths(&shown[0]), [(0.25, 0.5), (0.0, 0.25)]);
        assert_eq!(lengths(&shown[1]), [(0.75, 0.25)]);
        assert_eq!(lengths(&shown[2]), [(0.375, 0.375), (0.75, 0.125)]);
    }
}
