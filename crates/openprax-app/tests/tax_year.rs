//! P7-30: a tax year of a small practice from the first invoice to the
//! deletion ten years later, as the user interface calls it. All data is
//! invented; the sums were added up by hand.

use std::path::Path;

use jiff::civil::{Date, date};
use openprax_app::{
    Added, BillingSettings, BookYear, BookedAsset, CASH, CASH_BOOK, DataDir, Finding, LedgerExport,
    NewBooking, NewPayment, OwnReceipt, PerformedData, PracticeInfo, RowSource, Session,
    SetupRequest, SheetValue, YearFile, YearSheet, setup_practice,
};
use openprax_catalogs::euer::{self, Field};
use openprax_crypto::KdfParams;
use openprax_domain::accounting::{AssetKind, VatRegime};
use openprax_domain::assets::AssetData;
use openprax_domain::billing::{PaymentWay, VatKind};
use openprax_domain::booking::{BankEntryRef, BookingData, BookingWay, LineData, Recurrence};
use openprax_domain::depreciation::Method;
use openprax_domain::patient::MasterData;
use openprax_domain::tax_year::YearAnswers;
use openprax_domain::year_items::{Basis, CashMonth, YearItemData};
use openprax_domain::{Cents, PatientId};

const PASSWORD: &str = "ein-langes-passwort";
/// Over by the clock of the computer as well: no other year can be closed.
const YEAR: i16 = 2025;
/// When the practice looks at the year that is over.
const JANUARY: Date = date(YEAR + 1, 1, 10);

fn practice(dir: &Path) -> Session {
    let request = SetupRequest {
        practice: PracticeInfo {
            name: "Naturheilpraxis Beispiel".into(),
            owner: "Erika Beispiel".into(),
            address: "Weg 1\n12345 Musterstadt".into(),
            tax_number: "12/345/67890".into(),
            ..PracticeInfo::default()
        },
        owner_login: "erika".into(),
        owner_name: "Erika Beispiel".into(),
        owner_password: PASSWORD.into(),
    };
    let dir = DataDir::new(dir.join("praxis"));
    let (mut s, _) = setup_practice(&dir, &request, KdfParams::insecure_for_tests()).unwrap();
    let settings = BillingSettings {
        profession: "Heilpraktikerin".into(),
        iban: "DE89370400440532013000".into(),
        small_business: true,
        ..BillingSettings::default()
    };
    s.with_password(PASSWORD, |s| s.set_billing_settings(&settings))
        .unwrap();
    s
}

/// One service, billed and, on the day given, paid.
fn earned(s: &mut Session, who: PatientId, cents: i64, vat: VatKind, paid: Option<Date>) {
    let done = PerformedData {
        day: date(YEAR - 1, 12, 1),
        service_id: None,
        number: String::new(),
        title: "Behandlung".into(),
        by_analogy: false,
        quantity: 1,
        fee: Cents(cents),
        vat,
    };
    s.record_services(who, &[done]).unwrap();
    let draft = s.invoice_proposal(who).unwrap().draft;
    let invoice = s.issue_invoice(who, &draft).unwrap();
    let Some(day) = paid else {
        return;
    };
    let payment = NewPayment {
        day,
        amount: Cents(cents),
        way: PaymentWay::Transfer,
        reference: String::new(),
        bank_key: String::new(),
    };
    s.add_payment(&invoice.id, &payment).unwrap();
}

fn answers() -> YearAnswers {
    YearAnswers {
        vat_regime: Some(VatRegime::SmallBusiness),
        other: [(CASH.to_owned(), CASH_BOOK.to_owned())].into(),
        ..YearAnswers::default()
    }
}

fn paid(day: Date, party: &str, key: &str, cents: i64, private: u8) -> BookingData {
    let category = euer::category(key).unwrap();
    BookingData {
        day,
        recurrence: None,
        party: party.into(),
        text: String::new(),
        way: BookingWay::Transfer,
        bank: None,
        lines: vec![LineData::new(
            category,
            Cents(cents),
            0,
            private,
            &answers(),
        )],
    }
}

fn book(s: &mut Session, data: &BookingData, receipts: &[String]) -> String {
    let new = NewBooking {
        data,
        receipts,
        assets: &[],
        draft: None,
    };
    s.add_booking(&new).unwrap().id
}

fn receipt(s: &mut Session, name: &str, data: &[u8]) -> String {
    match s
        .add_receipt(name, data, false, openprax_app::today())
        .unwrap()
    {
        Added::New(r) => r.id,
        Added::Known(r) => panic!("known: {}", r.number),
    }
}

/// The bill of the laboratory comes as an e-invoice and is found again on the
/// statement of the bank.
fn laboratory(s: &mut Session, dir: &Path) {
    let xml = include_str!("fixtures/einvoice/cii-invoice.xml");
    let xml = xml.replace("2026", &YEAR.to_string());
    let bill = receipt(s, "labor.xml", xml.as_bytes());
    let read = s.receipt_einvoice(&bill).unwrap().unwrap();
    assert_eq!(read.gross, Cents(26_488));
    let entry = |amount: &str, name: &str, text: &str| {
        format!(
            "<Ntry><Amt Ccy=\"EUR\">{amount}</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>BOOK</Sts>\
             <BookgDt><Dt>{YEAR}-05-20</Dt></BookgDt><NtryDtls><TxDtls><RltdPties>\
             <Cdtr><Nm>{name}</Nm></Cdtr></RltdPties>\
             <RmtInf><Ustrd>{text}</Ustrd></RmtInf></TxDtls></NtryDtls></Ntry>"
        )
    };
    let xml = format!(
        "<Document><BkToCstmrStmt><Stmt>{}{}</Stmt></BkToCstmrStmt></Document>",
        entry("264.88", "Labor Beispiel GbR", &format!("L-{YEAR}/088")),
        entry("39.90", "Buchladen Muster", "Urlaubslektüre"),
    );
    let file = dir.join("auszug.xml");
    std::fs::write(&file, xml).unwrap();
    let read = s.read_bank_statement(&file).unwrap().paid_out.unwrap();
    assert_eq!(read.entries.len(), 2);
    let mut found = read.entries.iter().filter(|e| e.receipt.is_some());
    let debit = found.next().expect("the bill belongs to a debit");
    assert!(found.next().is_none());
    assert_eq!(debit.receipt.as_ref().unwrap().0, bill);
    let bank: BankEntryRef = debit.debit.entry_ref();
    let data = BookingData {
        bank: Some(bank),
        ..paid(
            date(YEAR, 5, 20),
            "Labor Beispiel GbR",
            "services",
            26_488,
            0,
        )
    };
    book(s, &data, &[bill]);
    // The other one is private: it is neither booked nor kept.
    let read = s.read_bank_statement(&file).unwrap().paid_out.unwrap();
    assert_eq!((read.entries.len(), read.booked), (1, 1));
}

fn expenses(s: &mut Session, dir: &Path) {
    // The rent for January was paid in the old year, a few days before.
    for month in 1..=12 {
        let mut rent = paid(date(YEAR, month, 1), "Vermietung Muster", "rent", 50_000, 0);
        if month == 1 {
            rent.day = date(YEAR - 1, 12, 29);
            rent.recurrence = Some(Recurrence {
                due_on: date(YEAR, 1, 1),
                belongs_to: YEAR,
            });
        }
        book(s, &rent, &[]);
    }
    laboratory(s, dir);
    let phone = paid(
        date(YEAR, 3, 3),
        "Telefon Beispiel AG",
        "telecom",
        5_000,
        30,
    );
    book(s, &phone, &[]);
    let bill = receipt(s, "fortbildung.pdf", b"%PDF-1.7 Fortbildung");
    let course = paid(date(YEAR, 9, 7), "Akademie Beispiel", "training", 20_000, 0);
    book(s, &course, &[bill]);

    let own = OwnReceipt {
        day: date(YEAR, 6, 2),
        party: "Parkhaus Musterstadt".into(),
        text: "Parken beim Hausbesuch".into(),
        amount: Cents(450),
        reason: "Der Automat gibt keine Quittung.".into(),
    };
    let own = s.create_own_receipt(&own).unwrap().id;
    let mut parking = paid(date(YEAR, 6, 2), "Parkhaus Musterstadt", "supplies", 450, 0);
    parking.way = BookingWay::Private;
    book(s, &parking, &[own]);

    let typo = paid(date(YEAR, 8, 1), "Büro Muster", "supplies", 99_900, 0);
    let typo = book(s, &typo, &[]);
    s.reverse_booking(&typo, "Falscher Betrag", false).unwrap();

    let couch = AssetData {
        name: "Behandlungsliege".into(),
        note: String::new(),
        kind: AssetKind::Other,
        electric: false,
        acquired_on: date(YEAR, 4, 15),
        cost: Cents(120_000),
        net: Cents(120_000),
        pieces: 1,
        method: Method::Linear { months: 120 },
        opening: None,
    };
    let bought = paid(
        date(YEAR, 4, 15),
        "Praxisbedarf Muster",
        "asset",
        120_000,
        0,
    );
    let new = NewBooking {
        data: &bought,
        receipts: &[],
        assets: &[(0, BookedAsset::New(couch))],
        draft: None,
    };
    s.add_booking(&new).unwrap();
}

/// What is entered once a year, and the months of the cash book.
fn yearly(s: &mut Session) {
    s.save_year_answers(YEAR, &answers()).unwrap();
    let mut add = |basis, note: &str| {
        let note = note.into();
        let data = YearItemData { basis, note };
        s.add_year_item(YEAR, &data).unwrap();
    };
    add(Basis::PrivateCar { kilometres: 240 }, "Hausbesuche");
    for month in 1..=11 {
        let cash = CashMonth {
            month,
            healing: Cents(1_000),
            standard: Cents::ZERO,
            reduced: Cents::ZERO,
        };
        add(Basis::Cash(cash), "");
    }
}

fn amount(sheet: &YearSheet, field: Field) -> Option<i64> {
    match sheet.line(field)?.value {
        SheetValue::Amount(sum) => Some(sum.0),
        _ => None,
    }
}

/// The line of a category.
fn line_of(key: &str) -> Field {
    let targets = euer::targets(key, VatRegime::SmallBusiness).unwrap();
    targets.main.unwrap()
}

fn whole(s: &Session) {
    let (_, problems) = s.verify(None).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn a_year_from_the_first_invoice_to_its_deletion() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = practice(tmp.path());
    let mut data = MasterData::new("Testfall", "Ada", date(1980, 3, 12));
    data.street = "Rosenweg 12".into();
    data.postcode = "12345".into();
    data.city = "Musterstadt".into();
    let who = s.create_patient(&data).unwrap().id;

    // Eleven months, and one invoice that nobody has paid yet.
    for month in 1..=11 {
        let day = Some(date(YEAR, month, 20));
        earned(&mut s, who, 10_000, VatKind::Healing, day);
    }
    earned(&mut s, who, 10_000, VatKind::Healing, None);
    // The day of the payment counts, on both sides of the new year.
    let before = date(YEAR - 1, 12, 30);
    earned(&mut s, who, 8_000, VatKind::Healing, Some(before));
    let after = date(YEAR, 1, 5);
    earned(&mut s, who, 7_000, VatKind::Healing, Some(after));
    earned(&mut s, who, 5_950, VatKind::Standard, Some(after));
    expenses(&mut s, tmp.path());
    yearly(&mut s);

    let sheet = s.year_sheet(YEAR, JANUARY).unwrap();
    for (field, sum) in [
        // 11 × 100 + 70 + 59.50, and 11 × 10 in cash.
        (euer::SMALL_BUSINESS_INCOME, 133_950),
        (euer::SMALL_BUSINESS_EXEMPT, 128_000),
        (euer::INCOME_SUM, 133_950),
        // 6,000 + 264.88 + 35 + 200 + 4.50 + 90 + 72
        (euer::EXPENSE_SUM, 666_638),
        (euer::DEPRECIATION_SUM, 9_000),
        (euer::WITHDRAWALS, 1_500),
        (euer::DEPOSITS, 450),
    ] {
        assert_eq!(amount(&sheet, field), Some(sum), "{field:?}");
    }
    for (key, sum) in [
        ("rent", 600_000),
        ("services", 26_488),
        ("telecom", 3_500),
        ("training", 20_000),
        ("supplies", 450),
    ] {
        assert_eq!(amount(&sheet, line_of(key)), Some(sum), "{key}");
    }
    let profit = Cents(133_950 - 666_638);
    assert_eq!(sheet.profit(), Some(profit));
    assert!(sheet.income_without_line.is_empty());
    assert_eq!(
        sheet.findings,
        [
            Finding::CashMonths(vec![date(YEAR, 12, 1)]),
            // Twelve times rent, the telephone and the couch.
            Finding::NoReceipt(14),
        ]
    );
    let rows = &sheet.line(line_of("rent")).unwrap().rows;
    assert_eq!(rows.len(), 12);
    assert!(
        rows.iter()
            .all(|r| matches!(r.source, RowSource::Booking { .. }))
    );

    let closing = s.close_year(YEAR, JANUARY).unwrap();
    assert_eq!((closing.version, closing.sheet.profit), (1, Some(profit)));
    assert_eq!(s.locked_until().unwrap(), Some(date(YEAR, 12, 31)));
    let late = paid(date(YEAR, 12, 30), "Büro Muster", "supplies", 100, 0);
    let refused = NewBooking {
        data: &late,
        receipts: &[],
        assets: &[],
        draft: None,
    };
    assert!(s.add_booking(&refused).is_err(), "the year is locked");
    let journal = s.year_file(YEAR, YearFile::ClosedJournal(1), JANUARY);
    let journal = String::from_utf8(journal.unwrap()).unwrap();
    assert!(journal.contains("Labor Beispiel GbR"), "{journal}");
    assert!(!journal.contains("Testfall") && !journal.contains("Buchladen"));
    let files = LedgerExport::Audit {
        names: false,
        services: false,
        accounting: true,
        files: true,
    };
    let (from, to) = (date(YEAR, 1, 1), date(YEAR, 12, 31));
    let zip = tmp.path().join("pruefung.zip");
    s.export_ledger(from, to, &files, &zip).unwrap();
    assert!(zip.metadata().unwrap().len() > 0);
    whole(&s);

    gone_after_ten_years(&mut s);
}

/// Nothing of the books is left then, but the invoices are, and what is still
/// used.
fn gone_after_ten_years(s: &mut Session) {
    let year = |s: &Session| -> Option<BookYear> {
        let mut all = s.book_years().unwrap().into_iter();
        all.find(|y| y.year == YEAR)
    };
    let books = year(s).unwrap();
    // The couch is written off until March 2035 and keeps its purchase.
    assert_eq!(books.kept_by, ["Behandlungsliege"]);
    let until = books.retain_until.unwrap();
    assert_eq!(until, date(YEAR + 20, 12, 31));
    assert!(
        s.delete_book_year(YEAR, until).is_err(),
        "one day too early"
    );
    let report = s.delete_book_year(YEAR, until.tomorrow().unwrap()).unwrap();
    // Twelve times rent, laboratory, telephone, course, parking, the typo and
    // what took it back, and the couch, which stays as long as it is used.
    assert_eq!(
        (report.bookings, report.receipts, report.assets),
        (19, 3, 0)
    );
    assert_eq!(year(s), None);
    assert_eq!(s.assets(false).unwrap().len(), 1);
    assert!(s.year_bookings(YEAR).unwrap().is_empty());
    assert!(s.year_closings(YEAR).unwrap().is_empty());
    let invoices = s.invoices(&openprax_app::InvoiceFilter::default()).unwrap();
    assert_eq!(invoices.len(), 15);
    whole(s);
}
