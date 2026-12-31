use jiff::civil::date;
use openprax_domain::PatientId;
use openprax_domain::Role;
use openprax_domain::billing::{PaymentWay, VatKind};
use openprax_domain::patient::{InsuranceKind, MasterData};
use openprax_store::invoices::NewPayment;
use openprax_store::retention::today;

use super::*;
use crate::billing::tests::{KDF, issue, service, setup};

fn patient(s: &mut Session, name: &str, kind: InsuranceKind) -> PatientId {
    let mut data = MasterData::new("Beispiel", name, date(1980, 1, 1));
    data.street = "Weg 1".into();
    data.postcode = "12345".into();
    data.city = "Musterstadt".into();
    data.insurance_kind = kind;
    s.create_patient(&data).unwrap().id
}

fn pay(s: &mut Session, invoice: &str, day: Date, cents: i64) {
    let payment = NewPayment {
        day,
        amount: Cents(cents),
        way: PaymentWay::Transfer,
        reference: String::new(),
        bank_key: String::new(),
    };
    s.add_payment(invoice, &payment).unwrap();
}

fn bill(s: &mut Session, p: PatientId, title: &str, cents: i64) {
    let done = service(title, cents, VatKind::Healing);
    s.record_services(p, &[done]).unwrap();
    let id = issue(s, p).id;
    pay(s, &id, today(), cents);
}

/// Six with Beihilfe and the same treatment; one of them, and the private
/// patient, had something rare.
fn practice(s: &mut Session, private: PatientId) {
    for name in ["Ada", "Ben", "Cleo", "Dora", "Emil", "Fritz"] {
        let p = patient(s, name, InsuranceKind::Beihilfe);
        bill(s, p, "Akupunktur", 5_000);
    }
    bill(s, private, "=Seltenes", 12_300);
}

fn lines(data: Vec<u8>) -> Vec<String> {
    let text = String::from_utf8(data).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// The lines of one table of the CSV file.
fn part<'a>(file: &'a [String], title: &str) -> &'a [String] {
    let start = file
        .iter()
        .position(|l| l.split(';').next() == Some(title))
        .unwrap_or_else(|| panic!("no table „{title}“: {file:?}"));
    let len = file[start..]
        .iter()
        .position(|l| l.trim_matches(';').is_empty())
        .unwrap_or(file.len() - start);
    &file[start..start + len]
}

fn line<'a>(table: &'a [String], first: &str) -> &'a str {
    let found = table.iter().find(|l| l.split(';').next() == Some(first));
    found.unwrap_or_else(|| panic!("no row „{first}“: {table:?}"))
}

fn table<'a>(r: &'a StatisticsReport, title: &str) -> &'a Table {
    let found = r.tables.iter().find(|t| t.title == title);
    found.unwrap_or_else(|| panic!("no table „{title}“"))
}

fn cells(t: &Table, first: &str) -> Vec<String> {
    let found = t.rows.iter().find(|r| r.cells[0].shown() == first);
    let row = found.unwrap_or_else(|| panic!("no row „{first}“: {t:?}"));
    row.cells.iter().skip(1).map(Cell::shown).collect()
}

/// REQ-STAT-3: the page shows everything, the file nothing about a few.
#[test]
fn req_stat_3_the_file_holds_no_small_group() {
    let (_tmp, _dir, mut s, first) = setup();
    practice(&mut s, first);
    let day = today();
    let year = day.year();

    let page = s.statistics_report(year, day).unwrap();
    let services = table(&page, "Leistungen");
    assert_eq!(cells(services, "=Seltenes"), ["–", "–", "1", "123,00 €"]);
    assert_eq!(
        cells(table(&page, "Kostenträger"), "Privat versichert"),
        ["–", "123,00 €"]
    );

    let file = lines(s.statistics_file(year, StatisticsFile::Csv, day).unwrap());
    let services = part(&file, "Leistungen");
    assert_eq!(
        line(services, "'=Seltenes"),
        "'=Seltenes;–;–;unter 5 Personen;–"
    );
    // The other one went along: one hidden figure would be the difference.
    assert_eq!(line(services, "Akupunktur"), "Akupunktur;–;–;in „Übrige“;–");
    assert_eq!(line(services, "Übrige"), "Übrige;–;–;7;423,00");
    let insurance = part(&file, "Kostenträger");
    assert!(
        line(insurance, "Privat versichert").starts_with("Privat versichert;–;unter 5 Personen;")
    );
    assert!(line(insurance, "Übrige").starts_with("Übrige;–;423,00;"));
    // Seven new patients: shown. Nothing of the single one anywhere.
    let all = file.join("\n");
    for table in ["Leistungen", "Kostenträger"] {
        let text = part(&file, table).join("\n");
        assert!(!text.contains("123,00"), "{text}");
    }
    assert!(
        !all.contains("Beispiel") && !all.contains("Müller"),
        "{all}"
    );
    let quarter = usize::try_from(day.month() - 1).unwrap() / 3 + 1;
    let duration = part(&file, "Zahlungsdauer je Quartal");
    assert!(line(duration, &format!("{quarter}. Quartal")).ends_with(";7;0"));
    let pdf = s.statistics_file(year, StatisticsFile::Pdf, day).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
}

#[test]
fn req_stat_3_a_few_patients_show_nothing() {
    let (_tmp, _dir, mut s, p) = setup();
    bill(&mut s, p, "Seltenes", 12_300);
    let day = today();
    let month = month_name(day).to_owned();
    let file = lines(
        s.statistics_file(day.year(), StatisticsFile::Csv, day)
            .unwrap(),
    );
    let services = part(&file, "Leistungen");
    assert!(
        !services.iter().any(|l| l.starts_with("Seltenes")),
        "{services:?}"
    );
    let patients = part(&file, "Neue und wiederkehrende Patientinnen und Patienten");
    assert_eq!(line(patients, &month), format!("{month};0;0;unter 5;0"));
    // The sum would tell the hidden number.
    assert_eq!(line(patients, "Summe"), "Summe;0;–;–;–");
    let quarter = usize::try_from(day.month() - 1).unwrap() / 3 + 1;
    let duration = part(&file, "Zahlungsdauer je Quartal");
    assert!(line(duration, &format!("{quarter}. Quartal")).ends_with(";unter 5 Personen;–"));
    // People count, not their invoices.
    for _ in 0..5 {
        bill(&mut s, p, "Seltenes", 12_300);
    }
    let file = s.statistics_file(day.year(), StatisticsFile::Csv, day);
    let file = lines(file.unwrap());
    let duration = part(&file, "Zahlungsdauer je Quartal");
    assert!(line(duration, &format!("{quarter}. Quartal")).ends_with(";unter 5 Personen;–"));
    let page = s.statistics_report(day.year(), day).unwrap();
    let paid = cells(
        table(&page, "Zahlungsdauer je Quartal"),
        &format!("{quarter}. Quartal"),
    );
    assert_eq!(paid[2], "6", "the page shows it");
    let patients = table(&page, "Neue und wiederkehrende Patientinnen und Patienten");
    assert_eq!(cells(patients, &month), ["0", "0", "1", "0"]);
    assert_eq!(cells(patients, "Summe"), ["0", "–", "1", "–"]);
}

/// The place of a hidden row would say how often the service was given.
#[test]
fn hidden_services_are_listed_by_name() {
    let groups = |rows: &[(&str, bool)]| Published {
        rows: rows
            .iter()
            .map(|(label, shown)| {
                let figures = Figures {
                    count: 1,
                    amount: Cents(1),
                    patients: 5,
                };
                let shown = if *shown {
                    Shown::Figures(figures)
                } else {
                    Shown::Small
                };
                ((*label).to_owned(), shown)
            })
            .collect(),
        others: None,
    };
    let chosen = groups(&[
        ("Zett", false),
        ("Massage", true),
        ("anton", false),
        ("Bad", true),
    ]);
    let before = groups(&[("Yoga", true), ("Bad", true), ("Cetera", false)]);
    assert_eq!(
        labels([Some(&before), Some(&chosen)]),
        ["Massage", "Bad", "anton", "Cetera", "Yoga", "Zett"]
    );
}

#[test]
fn who_gets_which_file() {
    let (_tmp, dir, mut s, p) = setup();
    practice(&mut s, p);
    for (name, role) in [("tom", Role::Abrechnung), ("eva", Role::Empfang)] {
        s.create_user(name, name, role, "ein-passwort-1").unwrap();
    }
    let _ = s.lock();
    let day = today();
    let year = day.year();
    let open = |name| Session::unlock_with_kdf(&dir, name, "ein-passwort-1", KDF).unwrap();
    let folder = tempfile::tempdir().unwrap();

    let mut tom = open("tom");
    let page = tom.statistics_report(year, day).unwrap();
    let billing = [
        StatSection::Income,
        StatSection::Invoices,
        StatSection::Open,
    ];
    assert!(page.tables.iter().all(|t| billing.contains(&t.section)));
    assert!(page.open_years.is_empty());
    let dest = folder.path().join("tom.csv");
    tom.export_statistics(year, StatisticsFile::Csv, day, &dest)
        .unwrap();
    let text = std::fs::read_to_string(&dest).unwrap();
    for none in [
        "Leistungen",
        "Akupunktur",
        "Kostenträger",
        "Ergebnis",
        "Neu ",
    ] {
        assert!(!text.contains(none), "{none}: {text}");
    }
    assert!(text.contains("Rechnungen je Monat"));
    let _ = tom.lock();

    let mut eva = open("eva");
    let none = eva.statistics_report(year, day);
    assert!(matches!(none, Err(AppError::Forbidden)));
    for file in [StatisticsFile::Csv, StatisticsFile::Pdf] {
        let none = eva.statistics_file(year, file, day);
        assert!(matches!(none, Err(AppError::Forbidden)));
        let dest = folder.path().join("eva");
        let none = eva.export_statistics(year, file, day, &dest);
        assert!(matches!(none, Err(AppError::Forbidden)));
        assert!(!dest.exists());
    }
}

#[test]
fn a_file_is_logged_and_never_overwritten() {
    let (_tmp, _dir, mut s, _) = setup();
    let folder = tempfile::tempdir().unwrap();
    let dest = folder.path().join("auswertung.pdf");
    let day = today();
    let count = |s: &Session| -> i64 {
        let sql = "SELECT count(*) FROM access_log WHERE action LIKE 'statistics_export: %'";
        s.store.conn().query_row(sql, [], |r| r.get(0)).unwrap()
    };
    s.export_statistics(day.year(), StatisticsFile::Pdf, day, &dest)
        .unwrap();
    assert_eq!(count(&s), 1);
    let first = std::fs::read(&dest).unwrap();
    let again = s.export_statistics(day.year(), StatisticsFile::Csv, day, &dest);
    assert!(again.unwrap_err().to_string().contains("existiert bereits"));
    assert_eq!(std::fs::read(&dest).unwrap(), first);
    assert_eq!(count(&s), 1);
}

/// Both years stand beside each other, with their sums.
#[test]
fn the_year_before_stands_beside_it() {
    let (_tmp, _dir, mut s, p) = setup();
    let day = today();
    let done = service("Akupunktur", 6_000, VatKind::Healing);
    let other = service("Massage", 11_900, VatKind::Standard);
    s.record_services(p, &[done, other]).unwrap();
    let id = issue(&mut s, p).id;
    pay(&mut s, &id, date(day.year() - 1, 3, 2), 17_900);
    let page = s.statistics_report(day.year(), day).unwrap();
    let income = table(&page, "Einnahmen je Monat");
    assert_eq!(cells(income, "März")[0], "179,00 €");
    assert_eq!(cells(income, "Summe"), ["179,00 €", "0,00 €"]);
    let kinds = table(
        &page,
        &format!("Einnahmen nach Steuerart {}", day.year() - 1),
    );
    assert_eq!(
        kinds.header,
        ["Monat", "Heilbehandlungen", "Mit 19 %", "Summe"]
    );
    assert_eq!(cells(kinds, "März"), ["60,00 €", "119,00 €", "179,00 €"]);
    assert_eq!(page.income[0][2].total(), Cents(17_900));
    let invoices = table(&page, "Rechnungen je Monat");
    assert_eq!(cells(invoices, "Summe"), ["0", "0,00 €", "1", "179,00 €"]);
    // Nothing was answered about the year.
    assert_eq!(
        page.open_years,
        [day.year() - 1, day.year()]
            .into_iter()
            .filter(|y| *y >= openprax_domain::tax_year::FIRST_YEAR)
            .collect::<Vec<_>>()
    );
}
