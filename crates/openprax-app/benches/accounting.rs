//! Budgets of the accounting (section 8 of `docs/spec/phase-7-accounting.md`),
//! through the session. Exits non-zero when one is exceeded.
//!
//! `cargo bench -p openprax-app --bench accounting`
//!
//! 50,000 bookings with 60,000 lines, 5,000 of them in the last year, 40,000
//! receipts, 500 assets. The pages of the phase are not measured yet.

use std::time::{Duration, Instant};

use jiff::civil::{Date, date};
use openprax_app::camt::read_statement;
use openprax_app::einvoice::read_einvoice;
use openprax_app::{
    Added, BookedAsset, DataDir, NewBooking, PracticeInfo, ReceiptFilter, Session, SetupRequest,
    setup_practice, today,
};
use openprax_catalogs::euer;
use openprax_crypto::KdfParams;
use openprax_domain::Cents;
use openprax_domain::accounting::AssetKind;
use openprax_domain::assets::AssetData;
use openprax_domain::booking::{BankEntryRef, BookingData, BookingWay, LineData};
use openprax_domain::depreciation::Method;
use openprax_domain::tax_year::YearAnswers;

fn measure(runs: usize, mut f: impl FnMut()) -> Duration {
    let mut times: Vec<Duration> = (0..runs)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    times.sort();
    times[runs / 2]
}

fn line(key: &str, cents: i64) -> LineData {
    let category = euer::category(key).unwrap();
    LineData::new(category, Cents(cents), 19, 0, &YearAnswers::default())
}

fn booking(i: usize, day: Date) -> BookingData {
    let cents = 1_000 + i64::try_from(i % 9_000).unwrap();
    let mut lines = vec![line("supplies", cents)];
    if i.is_multiple_of(5) {
        lines.push(line("telecom", 100));
    }
    let gross = lines.iter().fold(Cents::ZERO, |sum, l| sum + l.gross);
    BookingData {
        day,
        recurrence: None,
        party: format!("Lieferant {}", i % 400),
        text: "Rechnung".into(),
        way: BookingWay::Transfer,
        bank: Some(BankEntryRef {
            key: format!("{i:064}"),
            amount: gross,
            name: format!("LIEFERANT {}", i % 400),
            reference: format!("RG {i}"),
        }),
        lines,
    }
}

fn add(s: &mut Session, data: &BookingData, receipts: &[String]) {
    let new = NewBooking {
        data,
        receipts,
        assets: &[],
        draft: None,
    };
    s.add_booking(&new).unwrap();
}

fn receipt(s: &mut Session, name: &str, data: &[u8]) -> String {
    match s.add_receipt(name, data, false, today()).unwrap() {
        Added::New(r) => r.id,
        Added::Known(r) => panic!("known: {}", r.number),
    }
}

/// Most in 2025, which nobody reads, 5,000 in 2026; 200 receipts wait.
fn fill(s: &mut Session) {
    let day = |i: usize| {
        let month = i8::try_from(1 + i % 11).unwrap();
        let day = i8::try_from(1 + i % 28).unwrap();
        date(if i < 45_000 { 2025 } else { 2026 }, month, day)
    };
    for i in 0..40_200 {
        let file = format!("%PDF-1.7 Beleg {i}");
        let id = receipt(s, "beleg.pdf", file.as_bytes());
        if i < 40_000 {
            add(s, &booking(i, day(i + 10_000)), &[id]);
        }
    }
    for i in 40_000..50_000 {
        add(s, &booking(i, day(i - 40_000)), &[]);
    }
    for i in 0..500 {
        let couch = AssetData {
            name: format!("Liege {i}"),
            note: String::new(),
            kind: AssetKind::Other,
            electric: false,
            acquired_on: date(2025, 3, 1),
            cost: Cents(120_000),
            net: Cents(100_000),
            pieces: 1,
            method: Method::Linear { months: 120 },
            opening: None,
        };
        let data = BookingData {
            lines: vec![line("asset", 120_000)],
            bank: None,
            ..booking(i, date(2025, 3, 1))
        };
        let new = NewBooking {
            data: &data,
            receipts: &[],
            assets: &[(0, BookedAsset::New(couch))],
            draft: None,
        };
        s.add_booking(&new).unwrap();
    }
}

/// 500 credits and 500 debits.
fn statement() -> String {
    let entry = |i: usize, way: &str| {
        format!(
            "<Ntry><Amt Ccy=\"EUR\">{i}.50</Amt><CdtDbtInd>{way}</CdtDbtInd><Sts>BOOK</Sts>\
             <BookgDt><Dt>2026-11-02</Dt></BookgDt><NtryDtls><TxDtls><RltdPties>\
             <Dbtr><Nm>Lieferant {i}</Nm></Dbtr><Cdtr><Nm>Lieferant {i}</Nm></Cdtr></RltdPties>\
             <RmtInf><Ustrd>RG {i}</Ustrd></RmtInf></TxDtls></NtryDtls></Ntry>"
        )
    };
    let entries: String = (1..=500)
        .flat_map(|i| [entry(i, "CRDT"), entry(i, "DBIT")])
        .collect();
    format!("<Document><BkToCstmrStmt><Stmt>{entries}</Stmt></BkToCstmrStmt></Document>")
}

fn main() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = DataDir::new(tmp.path().join("praxis"));
    let request = SetupRequest {
        practice: PracticeInfo::default(),
        owner_login: "bench".into(),
        owner_name: "Bench".into(),
        owner_password: "referenz-passwort-123".into(),
    };
    let (mut s, _) = setup_practice(&dir, &request, KdfParams::insecure_for_tests()).unwrap();
    let t = Instant::now();
    fill(&mut s);
    eprintln!("setup: {:.1} s", t.elapsed().as_secs_f64());

    let mut failed = false;
    let mut check = |name: &str, budget: u64, time: Duration| {
        let over = time > Duration::from_millis(budget);
        failed |= over;
        let mark = if over { "OVER" } else { "ok" };
        let ms = time.as_secs_f64() * 1000.0;
        println!("{name:<48} {ms:>9.1} ms  < {budget} ms  {mark}");
    };

    let time = measure(9, || {
        assert_eq!(s.receipts(ReceiptFilter::Open).unwrap().len(), 200);
    });
    check("Receipts not booked yet (200 of 40,200)", 200, time);
    let mut count = 0;
    let time = measure(9, || count = s.year_bookings(2026).unwrap().len());
    check(&format!("Journal of a year ({count} bookings)"), 200, time);

    let mut i = 50_000;
    let time = measure(25, || {
        i += 1;
        add(&mut s, &booking(i, date(2026, 12, 1)), &[]);
    });
    check("Save a booking", 30, time);
    let last = s.last_booking_with("Lieferant 7").unwrap().unwrap().id;
    let time = measure(1, || {
        s.reverse_booking(&last, "Tippfehler", false).unwrap();
    });
    check("Undo a booking", 30, time);
    let time = measure(9, || {
        assert!(s.last_booking_with("LIEFERANT 12").unwrap().is_some());
    });
    check("Last booking of a payee", 30, time);
    let time = measure(9, || {
        let assets = s.assets(false).unwrap();
        assert_eq!(assets.len(), 500);
        for a in &assets {
            a.schedule().unwrap();
        }
    });
    check("500 assets with their depreciation", 200, time);

    let time = measure(9, || {
        let sheet = s.year_sheet(2026, today()).unwrap();
        assert!(sheet.lines.len() > 5);
    });
    check("Year sheet (5,000 bookings, 500 assets)", 500, time);

    let mut scan = b"%PDF-1.7 ".to_vec();
    scan.resize(5 * 1024 * 1024, 7);
    let time = measure(5, || {
        scan[100] += 1;
        receipt(&mut s, "scan.pdf", &scan);
    });
    check("Add a receipt of 5 MB", 300, time);
    let xml = include_bytes!("../tests/fixtures/einvoice/cii-invoice.xml");
    let time = measure(9, || {
        read_einvoice(xml).unwrap().proposal().unwrap();
    });
    check("Read an e-invoice", 200, time);
    let xml = statement();
    let time = measure(9, || {
        let statement = read_statement(xml.as_bytes()).unwrap();
        assert_eq!(statement.credits.len(), 500);
        for d in &statement.paid_out.entries {
            s.last_booking_with(&d.payee).unwrap();
        }
    });
    check("Read 500 credits, 500 debits, with proposals", 1_000, time);

    if failed {
        eprintln!("\nA budget was exceeded.");
        std::process::exit(1);
    }
}
