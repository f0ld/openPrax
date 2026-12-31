//! P1-13: no personal data in logs (spec 9.3).
//!
//! Runs in its own test binary: `tracing` caches per-callsite interest
//! process-wide, so a scoped subscriber only reliably sees events when no
//! other test has hit the same callsites first.

use std::io::Write;
use std::sync::{Arc, Mutex};

use openprax_app::product_csv::guess_columns;
use openprax_app::{
    Added, AppointmentData, AppointmentRef, BillingSettings, BookedAsset, CalendarLink,
    ContactData, DataDir, DayListOptions, LedgerExport, ListOrder, NewAttendee, NewBooking,
    PatientList, PerformedData, PracticeDetails, PracticeInfo, ResourceData, ResourceKind, Sale,
    Session, SetupRequest, StatusFilter, setup_practice, today,
};
use openprax_catalogs::euer;
use openprax_crypto::KdfParams;
use openprax_domain::accounting::AssetKind;
use openprax_domain::assets::{AssetData, DisposalKind};
use openprax_domain::billing::VatKind;
use openprax_domain::booking::{BookingData, BookingWay, GiftTo, LineData};
use openprax_domain::calendar::{AppointmentState, TimeRange};
use openprax_domain::depreciation::Method;
use openprax_domain::patient::MasterData;
use openprax_domain::prescription::{SheetDraft, SheetItem};
use openprax_domain::product::{ProductData, SalePrice, Supply};
use openprax_domain::tax_year::YearAnswers;
use openprax_domain::{Cents, PatientId, Role};
use tempfile::TempDir;

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A patient from the first entry to the export, with an invoice and a bank
/// statement; also what goes wrong on the way.
fn treat_and_bill(s: &mut Session, dir: &std::path::Path) {
    let settings = BillingSettings {
        iban: "DE89370400440532013000".into(),
        profession: "Heilpraktikerin".into(),
        ..Default::default()
    };
    s.with_password("geheimes-passwort-1", |s| s.set_billing_settings(&settings))
        .unwrap();
    let mut data = MasterData::new("Patientin", "Paula", jiff::civil::date(1980, 3, 12));
    data.street = "Rosenweg 12".into();
    let patient = s.create_patient(&data).unwrap().id;
    s.add_quick_entry(patient, "A: Migräne seit Montag")
        .unwrap();
    s.add_attachment(patient, "Kernspin.txt", b"Befund")
        .unwrap();
    s.fulltext_search("migräne", 10).unwrap();
    s.set_deceased(patient, true).unwrap();
    let deceased = PatientList {
        status: StatusFilter::Deceased,
        order: ListOrder::Name,
        today: today(),
    };
    assert_eq!(
        s.list_patients("patientin", &deceased, 10).unwrap().total,
        1
    );
    s.set_deceased(patient, false).unwrap();
    s.record_services(
        patient,
        &[PerformedData {
            day: today(),
            service_id: None,
            number: "21.1".into(),
            title: "Eigenblut".into(),
            by_analogy: false,
            quantity: 1,
            fee: Cents(5_200),
            vat: VatKind::Healing,
        }],
    )
    .unwrap();
    let draft = s.invoice_proposal(patient).unwrap().draft;
    let invoice = s.issue_invoice(patient, &draft).unwrap();
    s.invoice_document(&invoice.id).unwrap();
    assert!(s.reminder_proposal(&invoice.id).is_err(), "not due yet");

    let xml = include_str!("fixtures/camt/camt053-v02.xml");
    let statement = dir.join("auszug.xml");
    std::fs::write(&statement, xml).unwrap();
    s.read_bank_statement(&statement).unwrap();
    std::fs::write(&statement, &xml[..xml.len() / 2]).unwrap();
    assert!(s.read_bank_statement(&statement).is_err(), "damaged");

    let everything = LedgerExport::Audit {
        names: true,
        services: true,
        accounting: true,
        files: true,
    };
    s.export_ledger(today(), today(), &everything, &dir.join("pruefung.zip"))
        .unwrap();
    prescribe(s, patient);
    apply_and_sell(s, patient, dir);
    s.export_patient(patient, &dir.join("auskunft.zip"))
        .unwrap();
}

/// Someone without a record, a patient, a cancellation, the sheet, and the
/// automatic deletion.
fn plan(s: &mut Session) {
    let person = s
        .save_calendar_resource(
            None,
            &ResourceData {
                kind: ResourceKind::Person,
                user: None,
                name: "Behandlerin Berta".into(),
                colour: 0,
                active: true,
            },
        )
        .unwrap();
    let now: jiff::Timestamp = "2027-06-15T06:00:00Z".parse().unwrap();
    let appointment = AppointmentData {
        person,
        room: None,
        day: jiff::civil::date(2027, 6, 16),
        time: TimeRange::lasting(600, 60).unwrap(),
        type_id: None,
        title: String::new(),
        note: "Hintereingang benutzen".into(),
    };
    let caller = NewAttendee::NewContact(ContactData {
        name: "Anruferin Agathe".into(),
        phone: "0761 99887".into(),
    });
    let ids = s.book_appointments(&caller, std::slice::from_ref(&appointment), now);
    let first = AppointmentRef {
        id: ids.unwrap().remove(0),
        version: 1,
    };
    let contact = s.contacts().unwrap().remove(0);
    s.contact_sheet(&contact.id, now).unwrap();
    let list = DayListOptions {
        person: None,
        contact_data: true,
    };
    s.day_list(jiff::civil::date(2027, 6, 16), &list, now)
        .unwrap();
    let person = appointment.person.clone();
    s.calendar_file(&person, now).unwrap();
    s.set_calendar_file_names(true).unwrap();
    s.calendar_file(&person, now).unwrap();
    s.write_kept_file(&person, now, false, &mut |_| Ok(()), &mut |_| Ok(()))
        .unwrap();
    let link = CalendarLink {
        resource: person.clone(),
        url: "https://cloud.example.org/dav/".into(),
        title: "Praxis Agathe".into(),
        username: "agathe@example.org".into(),
        password: "passwort-des-anbieters".to_owned().into(),
        with_names: true,
    };
    s.connect_calendar(&link).unwrap();
    s.calendar_syncs(now).unwrap();
    s.disconnect_calendar(&person).unwrap();
    s.set_appointment_state(
        std::slice::from_ref(&first),
        AppointmentState::CancelledByPatient,
        Some(now),
        now,
    )
    .unwrap();
    let stale = s.change_appointments(&[(first, appointment.clone())], now);
    assert!(stale.is_err());
    let data = MasterData::new("Patientin", "Paula", jiff::civil::date(1980, 3, 12));
    let patient = s.create_patient(&data).unwrap().id;
    s.contact_to_patient(&contact.id, patient).unwrap();
    s.check_appointments(&NewAttendee::Patient(patient), &[appointment], &[])
        .unwrap();
    for day in ["2027-10-01T06:00:00Z", "2027-10-02T06:00:00Z"] {
        s.clean_up_calendar(day.parse().unwrap()).unwrap();
    }
    assert!(s.patient_appointments(patient).unwrap().is_empty());
}

/// A sheet from the preview to its withdrawal, also refused.
fn prescribe(s: &mut Session, patient: PatientId) {
    let product = ProductData {
        name: "Quittensalbe".into(),
        instructions: "dünn auftragen".into(),
        active: true,
        ..ProductData::default()
    };
    let p = s.save_product(None, &product).unwrap();
    assert!(s.save_product(None, &product).is_err(), "twice");
    s.search_products("quitten", 5).unwrap();
    let draft = SheetDraft {
        items: vec![SheetItem::from_product(&p.id, p.version, &p.data)],
        ..SheetDraft::default()
    };
    s.save_sheet_draft(patient, &draft).unwrap();
    assert!(s.preview_sheet(patient, &draft).is_err(), "no phone");
    let details = PracticeDetails {
        phone: "0761 5550123".into(),
        ..PracticeDetails::default()
    };
    s.set_practice_details(&s.practice().unwrap(), &details)
        .unwrap();
    let preview = s.preview_sheet(patient, &draft).unwrap();
    let sheet = s.issue_sheet(&preview).unwrap();
    s.sheet_document(&sheet.id).unwrap();
    s.withdraw_sheet(&sheet.id, "Allergie bekannt").unwrap();
}

/// Wages with their receipt, an asset, a gift; also what is refused.
fn keep_books(s: &mut Session) {
    let day = jiff::civil::date(2026, 5, 4);
    let slip = s
        .add_receipt("Lohn-Gundula.pdf", b"%PDF-1.7 Lohn", true, day)
        .unwrap();
    let Added::New(slip) = slip else {
        panic!("new")
    };
    s.open_receipt(&slip.id).unwrap();
    let bill = include_bytes!("fixtures/einvoice/ubl-invoice.xml");
    for data in [&bill[..], &bill[..bill.len() / 2]] {
        let Added::New(r) = s.add_receipt("Rechnung.xml", data, false, day).unwrap() else {
            panic!("new")
        };
        let readable = s.receipt_einvoice(&r.id).is_ok();
        assert_eq!(readable, data.len() == bill.len());
    }
    let line = |key: &str, cents| {
        let answers = YearAnswers::default();
        let category = euer::category(key).unwrap();
        LineData::new(category, Cents(cents), 0, 0, &answers)
    };
    let mut data = BookingData {
        day,
        recurrence: None,
        party: "Gundula Gehalt".into(),
        text: "Lohn Mai".into(),
        way: BookingWay::Transfer,
        bank: None,
        lines: vec![line("staff", 52_000)],
    };
    let book = |s: &mut Session, data: &BookingData, receipts: &[String], assets: &[_]| {
        s.add_booking(&NewBooking {
            data,
            receipts,
            assets,
            draft: None,
        })
    };
    s.save_booking_draft(None, Some(&slip.id), "Gundula Gehalt")
        .unwrap();
    let wages = book(s, &data, std::slice::from_ref(&slip.id), &[]).unwrap();
    assert!(s.discard_receipt(&slip.id, "Gundula").is_err(), "booked");
    s.reverse_booking(&wages.id, "falscher Monat", false)
        .unwrap();
    s.last_booking_with("Gundula Gehalt").unwrap();

    data.lines = vec![line("gifts", 4_000)];
    data.lines[0].details.gifts = vec![GiftTo {
        recipient: "Doktor Dankbar".into(),
        amount: Cents(3_000),
    }];
    assert!(book(s, &data, &[], &[]).is_err(), "sums differ");
    data.lines = vec![line("asset", 120_000)];
    let car = AssetData {
        name: "Kleinwagen FR-GG 123".into(),
        note: String::new(),
        kind: AssetKind::Car,
        electric: false,
        acquired_on: day,
        cost: Cents(120_000),
        net: Cents(120_000),
        pieces: 1,
        method: Method::Linear { months: 72 },
        opening: None,
    };
    let bought = book(s, &data, &[], &[(0, BookedAsset::New(car))]).unwrap();
    let asset = &bought.assets[0].1;
    assert!(s.void_asset(asset, "Irrtum").is_err(), "paid");
    s.dispose_asset(asset, day, DisposalKind::Sold, "an Karla Käuferin")
        .unwrap();
    s.year_bookings(2026).unwrap();
}

/// A batch that was applied and sold, the search for it, and the product list
/// as a file; also what is refused.
fn apply_and_sell(s: &mut Session, patient: PatientId, dir: &std::path::Path) {
    s.set_sells_products(true).unwrap();
    let product = ProductData {
        name: "Zinkpastillen".into(),
        supply: Supply::NoMedicine,
        active: true,
        ..ProductData::default()
    };
    let p = s.save_product(None, &product).unwrap();
    let price = SalePrice {
        amount: Cents(1_290),
        vat: VatKind::Reduced,
    };
    let mut sale = Sale {
        day: today(),
        product_id: p.id.clone(),
        quantity: 2,
        batch: "CH4711X".into(),
    };
    assert!(s.record_sale(patient, &sale).is_err(), "no price yet");
    s.set_product_price(&p.id, Some(price)).unwrap();
    s.record_sale(patient, &sale).unwrap();
    sale.batch = "CH4711X".repeat(50);
    assert!(s.record_sale(patient, &sale).is_err(), "too long");
    s.add_quick_entry(patient, "M: Zinkpastillen, 2 ml, Ch.-B. CH4711X")
        .unwrap();
    assert_eq!(s.batch_search("CH4711X").unwrap().hits.len(), 2);

    let list = dir.join("produkte.csv");
    s.export_products(&list).unwrap();
    assert!(s.export_products(&list).is_err(), "never overwrites");
    std::fs::write(&list, "Name;PZN\nZinkpastillen;abc\nRingelblume;\n").unwrap();
    let table = s.read_product_list(&list).unwrap();
    let columns = guess_columns(&table.headers);
    let plan = s.plan_product_import(&table, &columns).unwrap();
    assert_eq!((plan.new.len(), plan.errors.len()), (1, 1));
    s.import_products(&plan, &[]).unwrap();
    let me = s.user().id;
    s.set_name_and_profession(me, "Erika Umbenannt", "Osteopathin")
        .unwrap();
}

#[test]
fn no_personal_data_in_logs() {
    const SECRETS: &[&str] = &[
        "Sonnenblume",
        "Mustermann",
        "erika",
        "Therapeutin Tina",
        "tina",
        "geheimes-passwort-1",
        "anderes-passwort-2",
        "Laborbefund",
        "Patientin",
        "Paula",
        "Rosenweg",
        "Migräne",
        "Kernspin",
        "Eigenblut",
        "Quittensalbe",
        "auftragen",
        "Allergie",
        "Zinkpastillen",
        "CH4711X",
        "Ringelblume",
        "Umbenannt",
        "Osteopathin",
        "5550123",
        // Bank accounts and who paid, from the statement
        "DE89370400440532013000",
        "DE89 3704",
        "DE02120300000000202051",
        "06123/45678",
        "Gartenweg",
        "Mueller",
        "Weiss & Sohn",
        "Hausverwaltung",
        // Calendar
        "Behandlerin Berta",
        "Anruferin",
        "Agathe",
        "agathe@",
        "passwort-des-anbieters",
        "0761 99887",
        "Hintereingang",
        // Accounting
        "Gundula",
        "52000",
        "Dankbar",
        "Kleinwagen",
        "Musterversand",
        "2026-4711",
        "Käuferin",
    ];
    let capture = Capture::default();
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .finish();

    let mut recovery = String::new();
    tracing::subscriber::with_default(subscriber, || {
        let tmp = TempDir::new().unwrap();
        let dir = DataDir::new(tmp.path().join("p"));
        let kdf = KdfParams::insecure_for_tests();
        let req = SetupRequest {
            practice: PracticeInfo {
                name: "Naturheilpraxis Sonnenblume".into(),
                owner: "Erika Mustermann".into(),
                address: "Gartenweg 5\n79098 Freiburg".into(),
                tax_number: "06123/45678".into(),
                ..Default::default()
            },
            owner_login: "erika".into(),
            owner_name: "Erika Mustermann".into(),
            owner_password: "geheimes-passwort-1".into(),
        };
        let (mut s, rk) = setup_practice(&dir, &req, kdf).unwrap();
        recovery = rk.display_grouped();
        s.create_user(
            "tina",
            "Therapeutin Tina",
            Role::Therapeut,
            "anderes-passwort-2",
        )
        .unwrap();
        treat_and_bill(&mut s, tmp.path());
        plan(&mut s);
        keep_books(&mut s);
        let report = s.backup(&tmp.path().join("usb")).unwrap();
        s.test_restore(&report.path).unwrap();
        let _ = s.lock();
        let _ = Session::unlock_with_kdf(&dir, "erika", "falsches-passwort", kdf);
        let _ = Session::unlock_with_kdf(&dir, "tina", "anderes-passwort-2", kdf).unwrap();
    });

    let log = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(log.lines().count() >= 3, "expected some log output:\n{log}");
    for secret in SECRETS.iter().copied().chain([recovery.as_str()]) {
        assert!(
            !log.to_lowercase().contains(&secret.to_lowercase()),
            "log contains {secret:?}:\n{log}"
        );
    }
}
