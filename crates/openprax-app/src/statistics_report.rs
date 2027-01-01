//! The figures of the page „Auswertung“ as tables, and the files made of them
//! (P7-25). Page and files are built by the same code from different figures:
//! the page gets the exact ones, a file only what the `published` functions of
//! [`crate::statistics`] let out (REQ-STAT-3).

use std::collections::BTreeMap;
use std::path::Path;

use jiff::civil::{Date, date};
use openprax_catalogs::euer;
use openprax_docs::PracticeHeader;
use openprax_docs::statistics::{StatDoc, StatRow, StatTable, statistics_pdf};
use openprax_domain::statistics::{Figures, Published, SMALLEST_GROUP, Shown};
use openprax_domain::typed::month_name;
use openprax_domain::{Cents, Permission};

use crate::billing::write_new;
use crate::bookkeeping::{decimal, plain, sheet as csv};
use crate::calendar::invalid;
use crate::statistics::{
    BillingStatistics, Duration, Expenses, Income, PracticeStatistics, PublishedPatients,
};
use crate::{AppError, Session};

/// What cannot be shown, and why it is a dash.
const NONE: &str = "–";
const FEW: &str = "unter 5";
/// Not „unter 5“: three people can have had twelve treatments.
const FEW_PEOPLE: &str = "unter 5 Personen";
const IN_OTHERS: &str = "in „Übrige“";
const OTHERS: &str = "Übrige";

/// Why files say less than the page, next to the buttons.
pub const PUBLISHED_NOTE: &str = "In Datei und Ausdruck stehen bei Leistungen, Kostenträgern, \
     Patientenzahlen und Zahlungsdauer keine Zahlen zu weniger als 5 Personen: Dort steht \
     „unter 5 Personen“, oder der Betrag ist in der Zeile „Übrige“ enthalten, und Summen, die so eine Zahl verraten \
     würden, fehlen. Monatssummen und offene Posten stehen vollständig darin. Die Seite selbst \
     zeigt alles.";
/// The same for somebody who only sees the figures of the invoices.
pub const PUBLISHED_NOTE_BILLING: &str = "In Datei und Ausdruck steht statt der Zahlungsdauer \
     „unter 5 Personen“, wenn die bezahlten Rechnungen eines Quartals weniger Personen \
     betreffen.";

const DELETED_NOTE: &str = "Werden Akten nach Ablauf ihrer Frist gelöscht, ändern sich auch die \
     Zahlen früherer Jahre.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    Text(String),
    Count(i64),
    Money(Cents),
}

impl Cell {
    /// As on the page and on paper.
    #[must_use]
    pub fn shown(&self) -> String {
        match self {
            Self::Text(t) => t.clone(),
            Self::Count(n) => n.to_string(),
            Self::Money(sum) => sum.to_string(),
        }
    }

    fn for_spreadsheet(&self) -> String {
        match self {
            Self::Text(t) => plain(t),
            Self::Count(n) => n.to_string(),
            Self::Money(sum) => decimal(*sum),
        }
    }
}

fn text(t: impl Into<String>) -> Cell {
    Cell::Text(t.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// A sum or a result.
    pub sum: bool,
}

fn row(cells: Vec<Cell>) -> Row {
    Row { cells, sum: false }
}

fn total(cells: Vec<Cell>) -> Row {
    Row { cells, sum: true }
}

/// Which part of the page a table belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatSection {
    Income,
    Invoices,
    Open,
    Services,
    Patients,
    Expenses,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub section: StatSection,
    pub title: String,
    /// The limits of these figures.
    pub notes: Vec<String>,
    /// The first column names the row.
    pub header: Vec<String>,
    pub rows: Vec<Row>,
}

/// Everything of the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatisticsReport {
    pub year: i16,
    pub tables: Vec<Table>,
    /// Of the year before and of the chosen year, for the charts.
    pub income: [[Income; 12]; 2],
    pub invoices: [[Cents; 12]; 2],
    /// Years whose result cannot be said, because a question is open.
    pub open_years: Vec<i16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatisticsFile {
    Pdf,
    Csv,
}

/// The part of the Inhaber, exact or as it may leave the program.
struct Practice {
    services: Option<Published>,
    insurance: Option<Published>,
    patients: PublishedPatients,
    expenses: Option<Expenses>,
}

impl Practice {
    fn exact(s: &PracticeStatistics) -> Self {
        let all = |groups: &[openprax_domain::statistics::Group]| {
            groups
                .iter()
                .map(|g| (g.label.clone(), Shown::Figures(g.into())))
                .collect()
        };
        let used: Vec<_> = s
            .insurance
            .iter()
            .filter(|g| !g.patients.is_empty())
            .cloned()
            .collect();
        Self {
            services: Some(Published {
                rows: all(&s.services.0),
                others: s.services.1.as_ref().map(Figures::from),
            }),
            insurance: Some(Published {
                rows: all(&used),
                others: None,
            }),
            patients: PublishedPatients {
                new: s.patients.iter().map(|p| Some(p.new)).collect(),
                new_total: Some(s.patients.iter().map(|p| p.new).sum()),
                returning: s.patients.iter().map(|p| Some(p.returning)).collect(),
            },
            expenses: s.expenses.clone(),
        }
    }

    fn published(s: &PracticeStatistics) -> Self {
        Self {
            services: s.published_services(),
            insurance: s.published_insurance(),
            patients: s.published_patients(),
            expenses: s.expenses.clone(),
        }
    }
}

/// A year and the one before, in that order: `[before, chosen]`.
struct Figured {
    years: [i16; 2],
    billing: [BillingStatistics; 2],
    until_paid: [[Option<Duration>; 4]; 2],
    practice: Option<[Practice; 2]>,
}

fn month(m: usize) -> Cell {
    let m = i8::try_from(m + 1).expect("a month");
    text(month_name(date(2000, m, 1)))
}

fn years_header(first: &str, years: [i16; 2]) -> Vec<String> {
    std::iter::once(first.to_owned())
        .chain(years.map(|y| y.to_string()))
        .collect()
}

fn sum(all: impl Iterator<Item = Cents>) -> Cents {
    all.fold(Cents::ZERO, |sum, c| sum + c)
}

type Part = (&'static str, fn(&Income) -> Cents);

/// The parts of the income, in the order of the stacked chart.
pub const INCOME_PARTS: [Part; 5] = [
    ("Heilbehandlungen", |i| i.healing),
    ("Kleinunternehmer", |i| i.small_business),
    ("Mit 19 %", |i| i.standard),
    ("Mit 7 %", |i| i.reduced),
    ("Über die Rechnung hinaus", |i| i.other),
];

fn income_tables(f: &Figured) -> Vec<Table> {
    let years = f.years;
    let totals = |y: usize| f.billing[y].income.map(|m| m.total());
    let both = [totals(0), totals(1)];
    let mut rows: Vec<Row> = (0..12)
        .map(|m| {
            let both = both.map(|y| Cell::Money(y[m]));
            row(std::iter::once(month(m)).chain(both).collect())
        })
        .collect();
    let year = both.map(|y| Cell::Money(sum(y.into_iter())));
    rows.push(total(std::iter::once(text("Summe")).chain(year).collect()));
    let notes = vec![
        "Gezählt wird nur, was in openPrax als Zahlung auf eine Rechnung erfasst ist, am Tag der \
         Zahlung."
            .to_owned(),
        DELETED_NOTE.to_owned(),
    ];
    let mut tables = vec![Table {
        section: StatSection::Income,
        title: "Einnahmen je Monat".into(),
        notes,
        header: years_header("Monat", years),
        rows,
    }];
    let used = |y: usize| -> Vec<Part> {
        let months = &f.billing[y].income;
        INCOME_PARTS
            .into_iter()
            .filter(|(_, part)| months.iter().any(|m| part(m) != Cents::ZERO))
            .collect()
    };
    // With one kind only, the table above says it all.
    let mixed = INCOME_PARTS
        .into_iter()
        .filter(|(_, part)| {
            let all = f.billing.iter().flat_map(|b| &b.income);
            all.into_iter().any(|m| part(m) != Cents::ZERO)
        })
        .count()
        > 1;
    for y in [1, 0] {
        let parts = used(y);
        if mixed && !parts.is_empty() {
            tables.push(income_by_kind(years[y], &f.billing[y].income, &parts));
        }
    }
    tables
}

fn income_by_kind(year: i16, months: &[Income; 12], parts: &[Part]) -> Table {
    let line = |name: Cell, of: &[Income]| {
        let cells = parts
            .iter()
            .map(|(_, part)| Cell::Money(sum(of.iter().map(part))));
        let all = Cell::Money(sum(of.iter().map(Income::total)));
        std::iter::once(name).chain(cells).chain([all]).collect()
    };
    let mut rows: Vec<Row> = (0..12)
        .map(|m| row(line(month(m), &months[m..=m])))
        .collect();
    rows.push(total(line(text("Summe"), months)));
    let header = std::iter::once("Monat")
        .chain(parts.iter().map(|(label, _)| *label))
        .chain(["Summe"])
        .map(str::to_owned)
        .collect();
    Table {
        section: StatSection::Income,
        title: format!("Einnahmen nach Steuerart {year}"),
        notes: Vec::new(),
        header,
        rows,
    }
}

fn invoice_table(f: &Figured) -> Table {
    let line = |name: Cell, of: [&[crate::statistics::Amount]; 2]| {
        let cells = of.into_iter().flat_map(|months| {
            [
                Cell::Count(months.iter().map(|a| a.count).sum()),
                Cell::Money(sum(months.iter().map(|a| a.amount))),
            ]
        });
        std::iter::once(name).chain(cells).collect()
    };
    let [before, chosen] = [&f.billing[0].invoices, &f.billing[1].invoices];
    let mut rows: Vec<Row> = (0..12)
        .map(|m| row(line(month(m), [&before[m..=m], &chosen[m..=m]])))
        .collect();
    rows.push(total(line(text("Summe"), [before, chosen])));
    let header = std::iter::once("Monat".to_owned())
        .chain(
            f.years
                .iter()
                .flat_map(|y| [format!("Anzahl {y}"), format!("Betrag {y}")]),
        )
        .collect();
    Table {
        section: StatSection::Invoices,
        title: "Rechnungen je Monat".into(),
        notes: vec![
            "Ausgestellte Rechnungen weniger Stornorechnungen, jede in ihrem eigenen Monat. Ein \
             Monat kann deshalb unter null liegen."
                .into(),
        ],
        header,
        rows,
    }
}

fn open_tables(f: &Figured, today: Date) -> Vec<Table> {
    let open = &f.billing[1].open;
    let mut rows: Vec<Row> = open
        .iter()
        .map(|(age, a)| {
            row(vec![
                text(age.label()),
                Cell::Count(a.count),
                Cell::Money(a.amount),
            ])
        })
        .collect();
    rows.push(total(vec![
        text("Summe"),
        Cell::Count(open.iter().map(|(_, a)| a.count).sum()),
        Cell::Money(sum(open.iter().map(|(_, a)| a.amount))),
    ]));
    let ages = Table {
        section: StatSection::Open,
        title: "Offene Posten nach Alter".into(),
        notes: vec![format!(
            "Stand heute, {}, gleich welches Jahr gewählt ist. Gezählt ab dem Tag der Fälligkeit.",
            today.strftime("%d.%m.%Y")
        )],
        header: ["Alter", "Anzahl", "Betrag"].map(str::to_owned).into(),
        rows,
    };
    let quarter = |q: usize| {
        let both = (0..2).flat_map(|y| match f.until_paid[y][q] {
            None => [text(FEW_PEOPLE), text(NONE)],
            Some(d) => [
                Cell::Count(i64::try_from(d.invoices).unwrap_or(i64::MAX)),
                d.median_days
                    .map_or_else(|| text(NONE), |days| Cell::Count(days.into())),
            ],
        });
        row(std::iter::once(text(format!("{}. Quartal", q + 1)))
            .chain(both)
            .collect())
    };
    let header = std::iter::once("Quartal".to_owned())
        .chain(
            f.years
                .iter()
                .flat_map(|y| [format!("Rechnungen {y}"), format!("Tage {y}")]),
        )
        .collect();
    let duration = Table {
        section: StatSection::Open,
        title: "Zahlungsdauer je Quartal".into(),
        notes: vec![
            "Tage von der Rechnung bis zur vollständigen Zahlung, der mittlere Wert (Median), im \
             Quartal der Zahlung."
                .into(),
        ],
        header,
        rows: (0..4).map(quarter).collect(),
    };
    vec![ages, duration]
}

/// The row of `label`, if the year has one of its own.
fn shown_in(year: Option<&Published>, label: &str) -> Option<Shown> {
    let rows = &year?.rows;
    rows.iter().find(|(l, _)| l == label).map(|(_, s)| *s)
}

/// The names of both years. The figures of the chosen year give the order; the
/// others follow by name, because their place would tell how often they were.
fn labels(years: [Option<&Published>; 2]) -> Vec<String> {
    let mut first = Vec::new();
    let mut rest = BTreeMap::new();
    for (label, shown) in years[1].iter().flat_map(|p| &p.rows) {
        if matches!(shown, Shown::Figures(_)) {
            first.push(label.clone());
        }
    }
    for (label, _) in years.iter().flatten().flat_map(|p| &p.rows) {
        if !first.contains(label) {
            rest.insert(label.to_lowercase() + "\u{0}" + label, label.clone());
        }
    }
    first.extend(rest.into_values());
    first
}

fn count_and_amount(shown: Option<Shown>) -> [Cell; 2] {
    match shown {
        Some(Shown::Figures(f)) => [Cell::Count(f.count), Cell::Money(f.amount)],
        Some(Shown::Small) => [text(FEW_PEOPLE), text(NONE)],
        Some(Shown::WithOthers) => [text(IN_OTHERS), text(NONE)],
        None => [text(NONE), text(NONE)],
    }
}

fn amount(shown: Option<Shown>) -> Cell {
    match shown {
        Some(Shown::Figures(f)) => Cell::Money(f.amount),
        Some(Shown::Small) => text(FEW_PEOPLE),
        Some(Shown::WithOthers) => text(IN_OTHERS),
        None => text(NONE),
    }
}

/// Says which year shows nothing at all, so that dashes are not read as zero.
fn too_few(years: [i16; 2], of: [Option<&Published>; 2]) -> impl Iterator<Item = String> {
    let missing = years.into_iter().zip(of).filter(|(_, p)| p.is_none());
    missing.map(|(y, _)| {
        format!("{y}: weniger als {SMALLEST_GROUP} Patientinnen und Patienten, keine Angaben.")
    })
}

fn service_table(years: [i16; 2], p: &[Practice; 2]) -> Table {
    let of = [p[0].services.as_ref(), p[1].services.as_ref()];
    let mut rows: Vec<Row> = labels(of)
        .into_iter()
        .map(|label| {
            let cells = of.map(|y| count_and_amount(shown_in(y, &label)));
            row(std::iter::once(text(label.clone()))
                .chain(cells.into_iter().flatten())
                .collect())
        })
        .collect();
    let others = of.map(|y| y.and_then(|p| p.others));
    if others.iter().any(Option::is_some) {
        let cells = others.map(|o| count_and_amount(o.map(Shown::Figures)));
        rows.push(row(std::iter::once(text(OTHERS))
            .chain(cells.into_iter().flatten())
            .collect()));
    }
    let header = std::iter::once("Leistung".to_owned())
        .chain(
            years
                .iter()
                .flat_map(|y| [format!("Anzahl {y}"), format!("Betrag {y}")]),
        )
        .collect();
    let mut notes = vec![
        "Nach den Rechnungen des Jahres, ohne stornierte. Die 20 häufigsten; der Rest steht unter \
         „Übrige“. „–“: in diesem Jahr keine eigene Zeile."
            .to_owned(),
        DELETED_NOTE.to_owned(),
    ];
    notes.extend(too_few(years, of));
    Table {
        section: StatSection::Services,
        title: "Leistungen".into(),
        notes,
        header,
        rows,
    }
}

fn insurance_table(years: [i16; 2], p: &[Practice; 2]) -> Table {
    let of = [p[0].insurance.as_ref(), p[1].insurance.as_ref()];
    // In the usual order: it tells nothing about the figures.
    let used = openprax_domain::patient::InsuranceKind::ALL
        .into_iter()
        .map(openprax_domain::patient::InsuranceKind::label)
        .filter(|l| of.iter().any(|y| shown_in(*y, l).is_some()));
    let mut rows: Vec<Row> = used
        .map(|label| {
            let cells = of.map(|y| amount(shown_in(y, label)));
            row(std::iter::once(text(label)).chain(cells).collect())
        })
        .collect();
    let others = of.map(|y| y.and_then(|p| p.others));
    if others.iter().any(Option::is_some) {
        let cells = others.map(|o| amount(o.map(Shown::Figures)));
        rows.push(row(std::iter::once(text(OTHERS)).chain(cells).collect()));
    }
    let mut notes = vec![
        "Zahlungen des Jahres nach der Versicherungsart, die heute in der Akte steht, nicht der \
         vom Tag der Rechnung."
            .to_owned(),
    ];
    notes.extend(too_few(years, of));
    Table {
        section: StatSection::Services,
        title: "Kostenträger".into(),
        notes,
        header: years_header("Kostenträger", years),
        rows,
    }
}

fn patients(n: Option<usize>) -> Cell {
    n.map_or_else(
        || text(FEW),
        |n| Cell::Count(i64::try_from(n).unwrap_or(i64::MAX)),
    )
}

fn patient_table(years: [i16; 2], p: &[Practice; 2]) -> Table {
    let mut rows: Vec<Row> = (0..12)
        .map(|m| {
            let both = p.iter().flat_map(|y| {
                [
                    patients(y.patients.new[m]),
                    patients(y.patients.returning[m]),
                ]
            });
            row(std::iter::once(month(m)).chain(both).collect())
        })
        .collect();
    let totals = p.iter().flat_map(|y| {
        let new = y.patients.new_total;
        [
            new.map_or_else(|| text(NONE), |n| patients(Some(n))),
            text(NONE),
        ]
    });
    rows.push(total(
        std::iter::once(text("Summe")).chain(totals).collect(),
    ));
    let header = std::iter::once("Monat".to_owned())
        .chain(
            years
                .iter()
                .flat_map(|y| [format!("Neu {y}"), format!("Wiederkehrend {y}")]),
        )
        .collect();
    Table {
        section: StatSection::Patients,
        title: "Neue und wiederkehrende Patientinnen und Patienten".into(),
        notes: vec![
            "„Neu“ ist, wer in diesem Monat die erste erfasste Leistung überhaupt hatte. Nach \
             einem Import sind die ersten Monate zu hoch, weil frühere Behandlungen fehlen."
                .into(),
            "Wiederkehrende werden nicht zusammengezählt: Sie zählten sonst in jedem Monat noch \
             einmal."
                .into(),
            DELETED_NOTE.to_owned(),
        ],
        header,
        rows,
    }
}

fn expense_table(years: [i16; 2], p: &[Practice; 2]) -> Table {
    let of = [p[0].expenses.as_ref(), p[1].expenses.as_ref()];
    let spent = |e: Option<&Expenses>, label: &str| {
        e.map_or_else(
            || text(NONE),
            |e| {
                let found = e.categories.iter().find(|(l, _)| *l == label);
                Cell::Money(found.map_or(Cents::ZERO, |(_, sum)| *sum))
            },
        )
    };
    let used = euer::categories()
        .map(|c| c.label.as_str())
        .filter(|label| {
            of.iter()
                .flatten()
                .any(|e| e.categories.iter().any(|(l, _)| l == label))
        });
    let mut rows: Vec<Row> = used
        .map(|label| {
            let cells = of.map(|e| spent(e, label));
            row(std::iter::once(text(label)).chain(cells).collect())
        })
        .collect();
    let write_off = of.map(|e| e.map_or_else(|| text(NONE), |e| Cell::Money(e.depreciation)));
    rows.push(row(std::iter::once(text("Abschreibungen"))
        .chain(write_off)
        .collect()));
    let result = of.map(|e| match e {
        None => text(NONE),
        Some(e) => e.result.map_or_else(|| text("offen"), Cell::Money),
    });
    rows.push(total(
        std::iter::once(text("Vorläufiges Ergebnis"))
            .chain(result)
            .collect(),
    ));
    Table {
        section: StatSection::Expenses,
        title: "Ausgaben je Kategorie und vorläufiges Ergebnis".into(),
        notes: vec![
            "Das vorläufige Ergebnis ist nicht der steuerliche Gewinn. Es ist das der Seite \
             „Jahr“ der Buchhaltung: Einnahmen weniger Ausgaben, nur aus dem, was in openPrax \
             erfasst ist."
                .into(),
            "Ausgaben bisher gebucht, ohne private Anteile; Abschreibungen für das ganze Jahr. \
             Pauschalen stehen in keiner Kategorie, zählen aber im Ergebnis. „–“: für dieses \
             Jahr gibt es keine Buchhaltung."
                .into(),
        ],
        header: years_header("Kategorie", years),
        rows,
    }
}

fn tables(f: &Figured, today: Date) -> Vec<Table> {
    let mut all = income_tables(f);
    all.push(invoice_table(f));
    all.extend(open_tables(f, today));
    if let Some(p) = &f.practice {
        all.push(service_table(f.years, p));
        all.push(insurance_table(f.years, p));
        all.push(patient_table(f.years, p));
        all.push(expense_table(f.years, p));
    }
    all
}

/// The tables one below the other, as one sheet of a spreadsheet.
fn spreadsheet(title: &str, notes: &[String], tables: &[Table]) -> Result<Vec<u8>, AppError> {
    let width = tables.iter().map(|t| t.header.len()).max().unwrap_or(1);
    let padded = |mut cells: Vec<String>| {
        cells.resize(width, String::new());
        cells
    };
    let mut rows: Vec<Vec<String>> = notes.iter().map(|n| padded(vec![plain(n)])).collect();
    for t in tables {
        rows.push(padded(Vec::new()));
        rows.push(padded(vec![plain(&t.title)]));
        rows.push(padded(t.header.iter().map(|h| plain(h)).collect()));
        rows.extend(
            t.rows
                .iter()
                .map(|r| padded(r.cells.iter().map(Cell::for_spreadsheet).collect())),
        );
        rows.extend(t.notes.iter().map(|n| padded(vec![plain(n)])));
    }
    let header = padded(vec![title.to_owned()]);
    let header: Vec<&str> = header.iter().map(String::as_str).collect();
    csv(&header, &rows)
}

fn document_tables(tables: Vec<Table>) -> Vec<StatTable> {
    tables
        .into_iter()
        .map(|t| StatTable {
            title: t.title,
            notes: t.notes,
            header: t.header,
            rows: t
                .rows
                .into_iter()
                .map(|r| StatRow {
                    cells: r.cells.iter().map(Cell::shown).collect(),
                    sum: r.sum,
                })
                .collect(),
        })
        .collect()
}

impl Session {
    /// `published`: for paper and files.
    fn figured(&self, year: i16, today: Date, published: bool) -> Result<Figured, AppError> {
        self.require(Permission::Billing)?;
        let years = [year - 1, year];
        // Loaded once for all that needs them: they take most of the time.
        let ledgers = [self.ledger_of(years[0])?, self.ledger_of(years[1])?];
        let open = self.open_by_age(today)?;
        let billing = [
            self.billing_of(years[0], &ledgers[0], open)?,
            self.billing_of(years[1], &ledgers[1], open)?,
        ];
        let until_paid = [0, 1].map(|y| {
            if published {
                billing[y].published_until_paid()
            } else {
                billing[y].until_paid.map(Some)
            }
        });
        let practice = if self.user().role.allows(Permission::Statistics) {
            let of = |y: usize| -> Result<Practice, AppError> {
                let s = self.practice_of(years[y], &ledgers[y], today)?;
                Ok(if published {
                    Practice::published(&s)
                } else {
                    Practice::exact(&s)
                })
            };
            Some([of(0)?, of(1)?])
        } else {
            None
        };
        Ok(Figured {
            years,
            billing,
            until_paid,
            practice,
        })
    }

    /// What the page shows: a year and the one before, exact.
    pub fn statistics_report(&self, year: i16, today: Date) -> Result<StatisticsReport, AppError> {
        let f = self.figured(year, today, false)?;
        let open_years = f.practice.iter().flat_map(|p| {
            p.iter()
                .zip(f.years)
                .filter(|(p, _)| p.expenses.as_ref().is_some_and(|e| e.result.is_none()))
                .map(|(_, y)| y)
        });
        Ok(StatisticsReport {
            year,
            tables: tables(&f, today),
            income: [f.billing[0].income, f.billing[1].income],
            invoices: [0, 1].map(|y| f.billing[y].invoices.map(|a| a.amount)),
            open_years: open_years.collect(),
        })
    }

    /// The file of a year, of the published figures only (REQ-STAT-3). Without
    /// `Statistics` it has the figures of the invoices only.
    pub fn statistics_file(
        &self,
        year: i16,
        file: StatisticsFile,
        today: Date,
    ) -> Result<Vec<u8>, AppError> {
        let f = self.figured(year, today, true)?;
        let note = if f.practice.is_some() {
            PUBLISHED_NOTE
        } else {
            PUBLISHED_NOTE_BILLING
        };
        // The page is complete, the file is not: it must not say otherwise.
        let note = note.replace(" Die Seite selbst zeigt alles.", "");
        let tables = tables(&f, today);
        Ok(match file {
            StatisticsFile::Csv => {
                spreadsheet(&format!("openPrax Auswertung {year}"), &[note], &tables)?
            }
            StatisticsFile::Pdf => {
                let practice = self.practice()?;
                let doc = StatDoc {
                    practice: PracticeHeader {
                        name: practice.name,
                        owner: practice.owner,
                        address: practice.address.replace('\n', ", "),
                    },
                    year: year.to_string(),
                    before: (year - 1).to_string(),
                    notes: vec![note],
                    tables: document_tables(tables),
                    version: env!("CARGO_PKG_VERSION").into(),
                    author: self.user().display_name.clone(),
                    created: jiff::Zoned::now()
                        .strftime("%d.%m.%Y, %H:%M Uhr")
                        .to_string(),
                };
                statistics_pdf(&doc).map_err(|e| invalid(e.to_string()))?
            }
        })
    }

    /// Writes the file unencrypted to `dest`, never over another one. It is
    /// logged before the file exists.
    pub fn export_statistics(
        &mut self,
        year: i16,
        file: StatisticsFile,
        today: Date,
        dest: &Path,
    ) -> Result<(), AppError> {
        let data = self.statistics_file(year, file, today)?;
        if dest.exists() {
            return Err(invalid(format!("{} existiert bereits", dest.display())));
        }
        let me = self.me();
        self.store
            .log_access(me, None, &format!("statistics_export: {year}"))?;
        write_new(dest, &data)
    }
}

#[cfg(test)]
#[path = "statistics_report_tests.rs"]
mod tests;
