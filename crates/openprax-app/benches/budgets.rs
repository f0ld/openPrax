//! Spec 4 budgets, end to end through the session, on the reference dataset
//! (20,000 patients, 400,000 entries, 100,000 invoices). Exits non-zero when a
//! budget is exceeded, so CI fails (spec 4, spec 10).
//!
//! `cargo bench -p openprax-app --features demo --bench budgets`
//!
//! The invoices share 1,000 PDF files. With `OPENPRAX_BUDGETS_PDFS=100000`
//! each has its own, as in a practice (4 GB, for the check and the backup).
//!
//! Budgets are checked against the median of repeated runs. Unlock uses the
//! production Argon2id parameters. Not covered here: cold start and idle
//! memory (measured on the binary with `OPENPRAX_STARTUP_PROBE`, see
//! docs/performance.md), input latency (manual), installer size (release).
//! Login for a kept dataset: `bench` / `referenz-passwort-123`.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use jiff::ToSpan;
use jiff::civil::date;
use openprax_app::{
    BackupTrigger, BillingSettings, Cancel, DatevSettings, InvoiceFilter, LedgerExport, NewPayment,
    PerformedData, Session, SetupRequest, StatisticsFile, setup_practice, today,
};
use openprax_crypto::KdfParams;
use openprax_domain::billing::{PaymentWay, VatKind};
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::{Cents, PatientId};
use openprax_store::entries::NewEntry;
use openprax_store::{DataDir, PracticeInfo, Store};

const SURNAMES: &[&str] = &[
    "Müller",
    "Schmidt",
    "Schneider",
    "Fischer",
    "Weber",
    "Meyer",
    "Wagner",
    "Becker",
    "Schulz",
    "Hoffmann",
    "Schäfer",
    "Koch",
    "Bauer",
    "Richter",
    "Klein",
    "Wolf",
    "Schröder",
    "Neumann",
    "Schwarz",
    "Zimmermann",
    "Braun",
    "Krüger",
    "Hofmann",
    "Hartmann",
    "Lange",
    "von Weizsäcker",
    "Werner",
    "Schmitz",
    "Krause",
    "Meier",
    "Lehmann",
    "Köhler",
    "Herrmann",
    "König",
    "Walter",
];
const GIVEN: &[&str] = &[
    "Anna",
    "Maria",
    "Ursula",
    "Monika",
    "Petra",
    "Sabine",
    "Claudia",
    "Susanne",
    "Andrea",
    "Birgit",
    "Julia",
    "Peter",
    "Michael",
    "Thomas",
    "Andreas",
    "Stefan",
    "Jürgen",
    "Klaus",
    "Frank",
    "Uwe",
    "Lukas",
    "Jonas",
    "Felix",
    "Zoë",
    "Renée",
    "Hans-Jürgen",
    "Ann-Kathrin",
];
const BODIES: &[&str] = &[
    "Patientin berichtet Besserung der Kopfschmerzen, Therapie wird fortgesetzt.",
    "Akupunktur, 12 Nadeln, 20 Minuten Liegezeit. Gut vertragen.",
    "Schlafstörungen seit drei Wochen, Einschlafen erschwert, Grübeln.",
    "RR 130/85 mmHg, Puls 72/min. Zunge belegt, Puls schlüpfrig.",
    "Rückenschmerzen LWS, Bewegungseinschränkung bei Rotation links.",
];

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

const INVOICES: usize = 100_000;

fn fill_billing(s: &mut Session, password: &str, ids: &[PatientId]) {
    let t = Instant::now();
    let settings = BillingSettings {
        iban: "DE89370400440532013000".into(),
        ..Default::default()
    };
    s.with_password(password, |s| s.set_billing_settings(&settings))
        .unwrap();
    let pdfs = std::env::var("OPENPRAX_BUDGETS_PDFS").map_or(1_000, |n| n.parse().unwrap());
    s.demo_invoices(ids, INVOICES, pdfs).unwrap();
    for i in 0..300 {
        s.record_services(ids[i * 7], &[service(i)]).unwrap();
    }
    eprintln!(
        "setup: {INVOICES} invoices, {pdfs} PDFs in {:.1} s",
        t.elapsed().as_secs_f64()
    );
}

fn service(i: usize) -> PerformedData {
    PerformedData {
        day: today(),
        service_id: None,
        number: "5".into(),
        title: format!("Beratung {i}"),
        by_analogy: false,
        quantity: 1,
        fee: Cents(2_050),
        vat: VatKind::Healing,
    }
}

/// A statement with a payment for each open invoice, at most 500.
fn statement(s: &Session) -> String {
    let open = s
        .invoices(&InvoiceFilter {
            only_open: true,
            limit: 500,
            ..Default::default()
        })
        .unwrap();
    let mut xml = String::from(
        "<Document><BkToCstmrStmt><Stmt><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct>",
    );
    for (n, i) in open.iter().enumerate() {
        let euros = i.open().0 / 100;
        let cents = i.open().0 % 100;
        write!(
            xml,
            "<Ntry><Amt Ccy=\"EUR\">{euros}.{cents:02}</Amt><CdtDbtInd>CRDT</CdtDbtInd>\
             <Sts>BOOK</Sts><BookgDt><Dt>{}</Dt></BookgDt><AcctSvcrRef>R{n}</AcctSvcrRef>\
             <NtryDtls><TxDtls><RltdPties><Dbtr><Nm>Zahlerin {n}</Nm></Dbtr></RltdPties>\
             <RmtInf><Ustrd>Rechnung {}</Ustrd></RmtInf></TxDtls></NtryDtls></Ntry>",
            today(),
            i.number
        )
        .unwrap();
    }
    xml.push_str("</Stmt></BkToCstmrStmt></Document>");
    xml
}

/// Everything behind the billing pages (P4-21).
fn billing(
    s: &mut Session,
    ids: &[PatientId],
    dir: &std::path::Path,
    check: &mut impl FnMut(&str, Option<u64>, Duration),
) {
    let open = InvoiceFilter {
        only_open: true,
        ..Default::default()
    };
    let m = measure(5, || drop(s.invoices(&open).unwrap()));
    check("Open invoices, list", Some(200), m);
    let year = InvoiceFilter {
        year: Some(today().year() - 1),
        ..Default::default()
    };
    let m = measure(5, || drop(s.invoices(&year).unwrap()));
    check("Invoices of a year (10,000), list", Some(200), m);
    let m = measure(5, || drop(s.unbilled().unwrap()));
    check("Services not billed yet, list", Some(200), m);
    let of_patient = InvoiceFilter {
        patient: Some(ids[0]),
        ..Default::default()
    };
    let m = measure(5, || {
        drop(s.invoices(&of_patient).unwrap());
        drop(s.performed_services(ids[0]).unwrap());
    });
    check("Billing of a long-term patient", Some(100), m);

    let id = s.invoices(&open).unwrap()[0].id.clone();
    let m = measure(9, || {
        drop(s.invoice(&id).unwrap());
        drop(s.invoice_document(&id).unwrap());
    });
    check("Open an invoice", Some(100), m);

    let mut patient = 0;
    let m = measure(9, || {
        patient += 7;
        drop(s.invoice_proposal(ids[patient]).unwrap());
    });
    check("Propose an invoice", Some(100), m);
    let draft = s.invoice_proposal(ids[7]).unwrap().draft;
    let m = measure(5, || {
        drop(s.preview_invoice(ids[7], &draft).unwrap().pdf().unwrap());
    });
    check("Preview of an invoice (PDF)", Some(300), m);
    let mut patient = 0;
    let m = measure(9, || {
        patient += 7;
        let draft = s.invoice_proposal(ids[patient]).unwrap().draft;
        drop(s.issue_invoice(ids[patient], &draft).unwrap());
    });
    check("Issue an invoice (PDF)", Some(300), m);
    let m = measure(9, || {
        let payment = NewPayment {
            day: today(),
            amount: Cents(100),
            way: PaymentWay::Transfer,
            reference: String::new(),
            bank_key: String::new(),
        };
        s.add_payment(&id, &payment).unwrap();
    });
    check("Record a payment", Some(30), m);

    let file = dir.join("auszug.xml");
    std::fs::write(&file, statement(s)).unwrap();
    let m = measure(3, || drop(s.read_bank_statement(&file).unwrap()));
    check("Bank statement with 500 payments", Some(1_000), m);

    let last_year = today().year() - 1;
    let (from, to) = (date(last_year, 1, 1), date(last_year, 12, 31));
    let audit = LedgerExport::Audit {
        names: true,
        services: true,
        accounting: true,
        files: true,
    };
    let mut n = 0;
    let mut export = |s: &mut Session, from, to, what: &LedgerExport| {
        measure(3, || {
            n += 1;
            let dest = dir.join(format!("export-{n}"));
            s.export_ledger(from, to, what, &dest).unwrap();
        })
    };
    let m = export(s, from, to, &LedgerExport::Invoices { names: true });
    check("Invoices of a year as CSV", Some(1_000), m);
    let m = export(s, from, to, &LedgerExport::Payments { names: true });
    check("Payments of a year as CSV", Some(1_000), m);
    let datev = LedgerExport::Datev(DatevSettings {
        consultant: 1001,
        client: 1,
        ..s.datev_settings().unwrap()
    });
    let m = export(s, from, to, &datev);
    check("Buchungsstapel of a year", Some(1_000), m);
    let m = export(s, from, to, &audit);
    check("Audit data of a year", Some(1_000), m);
    let start = today().checked_sub(11.years()).unwrap();
    let m = export(s, start, today(), &audit);
    check("Audit data of ten years (100,000)", None, m);
    figures(s, last_year, check);
}

/// The pages that sum up a year of invoices and payments.
fn figures(s: &Session, last_year: i16, check: &mut impl FnMut(&str, Option<u64>, Duration)) {
    let mut payments = 0;
    let m = measure(3, || {
        let sheet = s.year_sheet(last_year, today()).unwrap();
        payments = sheet.income_without_line.len();
    });
    check(&format!("Year sheet ({payments} payments)"), Some(1_000), m);
    let m = measure(3, || {
        std::hint::black_box(s.billing_statistics(last_year, today()).unwrap());
    });
    check("Statistics on billing", None, m);
    let m = measure(3, || {
        std::hint::black_box(s.practice_statistics(last_year, today()).unwrap());
    });
    check("Statistics on the practice", None, m);
    let m = measure(3, || {
        std::hint::black_box(s.statistics_report(last_year, today()).unwrap());
    });
    // Section 8 of the specification says 1 s on the reference laptop. The
    // machines of the CI need up to 1.8 times as long.
    check("Page of the statistics, two years", Some(1_800), m);
    let m = measure(3, || {
        let pdf = s.statistics_file(last_year, StatisticsFile::Pdf, today());
        std::hint::black_box(pdf.unwrap());
    });
    check("Statistics as PDF", Some(2_000), m);
}

#[allow(clippy::too_many_lines)] // a linear script
fn main() {
    // OPENPRAX_BUDGETS_DIR keeps the dataset (e.g. for the UI memory probe,
    // docs/performance.md); it must not exist yet.
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = DataDir::new(
        std::env::var_os("OPENPRAX_BUDGETS_DIR")
            .map_or_else(|| tmp.path().join("praxis"), std::path::PathBuf::from),
    );
    let password = "referenz-passwort-123";
    let t = Instant::now();
    let (session, _rk) = setup_practice(
        &dir,
        &SetupRequest {
            practice: PracticeInfo {
                name: "Referenzpraxis".into(),
                owner: "Bench".into(),
                address: "Gartenweg 5\n79098 Freiburg".into(),
                tax_number: "06123/45678".into(),
                ..Default::default()
            },
            owner_login: "bench".into(),
            owner_name: "Bench".into(),
            owner_password: password.into(),
        },
        KdfParams::default(),
    )
    .unwrap();
    let key_dir = session.lock();
    // Fill through the store for speed; the session API is measured below.
    let (user, key) = openprax_store::users::unlock(&key_dir, "bench", password).unwrap();
    let mut store = Store::open(&dir, &key).unwrap();
    let patients: Vec<MasterData> = (0..20_000usize)
        .map(|i| {
            let mut d = MasterData::new(
                SURNAMES[i % SURNAMES.len()],
                GIVEN[(i / SURNAMES.len()) % GIVEN.len()],
                date(
                    1930 + i16::try_from(i % 90).unwrap(),
                    1 + i8::try_from(i % 12).unwrap(),
                    1 + i8::try_from(i % 28).unwrap(),
                ),
            );
            d.phone = format!("0761 {:06}", i * 7 % 1_000_000);
            d.city = "Freiburg".into();
            d
        })
        .collect();
    let ids: Vec<PatientId> = store.import_patients(user, &patients).unwrap();
    let start: jiff::Timestamp = "2015-01-01T08:00:00Z".parse().unwrap();
    let mut batch = Vec::with_capacity(50_000);
    for i in 0..400_000usize {
        // Patient 0 is a long-term patient with 2,000 entries.
        let p = if i < 2_000 {
            ids[0]
        } else {
            ids[1 + i % (ids.len() - 1)]
        };
        batch.push(NewEntry {
            patient: p,
            kind: EntryKind::Verlauf,
            created_at: start + jiff::SignedDuration::from_mins(i64::try_from(i).unwrap() * 7),
            body: format!("{} ({i})", BODIES[i % BODIES.len()]),
        });
        if batch.len() == 50_000 {
            store.import_entries(user, &batch).unwrap();
            batch.clear();
        }
    }
    for i in 0..2_000usize {
        store
            .log_access(user, Some(&ids[i % ids.len()].to_string()), "open")
            .unwrap();
    }
    drop(store);
    eprintln!(
        "setup: 20,000 patients, 400,000 entries in {:.1} s",
        t.elapsed().as_secs_f64()
    );

    let mut failed = false;
    println!("\n{:<44} {:>12} {:>10}", "Metric", "Median", "Budget");
    let mut check = |name: &str, budget: Option<u64>, median: Duration| {
        let over = budget.is_some_and(|b| median > Duration::from_millis(b));
        failed |= over;
        println!(
            "{name:<44} {:>9.2} ms {:>10} {}",
            median.as_secs_f64() * 1000.0,
            budget.map_or("–".to_owned(), |b| format!("{b} ms")),
            if over { "ÜBERSCHRITTEN" } else { "" }
        );
    };

    let unlock = measure(3, || {
        drop(Session::unlock(&dir, "bench", password).unwrap());
    });
    check("Unlock (Argon2id + DB open)", Some(1_500), unlock);

    let mut s = Session::unlock(&dir, "bench", password).unwrap();
    fill_billing(&mut s, password, &ids);
    let keystrokes = [
        "m",
        "mü",
        "mül",
        "müll",
        "mülle",
        "müller",
        "müller a",
        "12.03",
        "1975",
        "0761 0",
    ];
    let search = keystrokes
        .iter()
        .map(|q| measure(5, || drop(s.search_patients(q, 50).unwrap())))
        .max()
        .unwrap();
    check("Patient search, slowest keystroke", Some(50), search);

    let open = measure(9, || {
        s.open_patient(ids[0], None).unwrap();
        drop(s.timeline(ids[0], 50, None).unwrap());
    });
    check("Open a Karteikarte (latest 50 of 2,000)", Some(100), open);

    let save = measure(9, || {
        drop(
            s.add_quick_entry(ids[1], "V: Kontrolle, Befinden gut.")
                .unwrap(),
        );
    });
    check("Save an entry", Some(30), save);

    let fulltext = ["kopfschmerz", "akupunktur nadeln", "lws", "zzzz"]
        .iter()
        .map(|q| measure(5, || drop(s.fulltext_search(q, 100).unwrap())))
        .max()
        .unwrap();
    check("Full-text search, slowest query", Some(300), fulltext);

    // Not budgeted in spec 4; reported so regressions are visible.
    let pdf = measure(3, || drop(s.card_pdf(ids[0], true).unwrap()));
    check("Karteikarte PDF, 2,000 entries", None, pdf);
    let export_dir = tempfile::TempDir::new().unwrap();
    let mut n = 0;
    let export = measure(3, || {
        n += 1;
        s.export_patient(ids[0], &export_dir.path().join(format!("{n}.zip")))
            .unwrap();
    });
    check("Art. 15 export, 2,000 entries", None, export);
    billing(&mut s, &ids, export_dir.path(), &mut check);
    let log = measure(5, || drop(s.access_log(None, None, 500).unwrap()));
    check("Access log, newest 500", None, log);
    let review = measure(5, || {
        drop(s.retention_review(jiff::Zoned::now().date()).unwrap());
    });
    check("Retention review list", None, review);
    // The check after the start and the automatic backup run next to the user
    // (P3-31, P3-32); searching and saving must stay within budget meanwhile.
    let cancel = Cancel::default();
    let job = s.prepare_check(&cancel).unwrap();
    let begin = Instant::now();
    let worker = std::thread::spawn(move || (job.run().unwrap(), begin.elapsed()));
    let search = measure(5, || drop(s.search_patients("schm", 50).unwrap()));
    let save = measure(9, || {
        drop(s.add_quick_entry(ids[1], "V: Kontrolle.").unwrap());
    });
    let (report, elapsed) = worker.join().unwrap();
    assert!(report.is_ok(), "{:?}", report.problems);
    check("Patient search during the check", Some(50), search);
    check("Save an entry during the check", Some(30), save);
    check("Check after the start, in the background", None, elapsed);
    let job = s
        .prepare_backup(BackupTrigger::Automatic, export_dir.path(), &cancel)
        .unwrap();
    let begin = Instant::now();
    let worker = std::thread::spawn(move || (job.run().unwrap(), begin.elapsed()));
    let save = measure(9, || {
        drop(s.add_quick_entry(ids[1], "V: Kontrolle.").unwrap());
    });
    let (report, elapsed) = worker.join().unwrap();
    assert!(report.is_ok(), "{:?}", report.problems);
    check("Save an entry during a backup", Some(30), save);
    check("Automatic backup, in the background", None, elapsed);

    if failed {
        eprintln!("\nBudget exceeded (spec 4).");
        std::process::exit(1);
    }
}
