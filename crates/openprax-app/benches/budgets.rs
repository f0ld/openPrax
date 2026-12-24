//! Spec 4 budgets, end to end through the session, on the reference dataset
//! (20,000 patients, 400,000 entries). Exits non-zero when a budget is
//! exceeded, so CI fails (spec 4, spec 10).
//!
//! `cargo bench -p openprax-app --bench budgets`
//!
//! Budgets are checked against the median of repeated runs. Unlock uses the
//! production Argon2id parameters. Not covered here: cold start and idle
//! memory (measured on the binary with `OPENPRAX_STARTUP_PROBE`, see
//! docs/performance.md), input latency (manual), installer size (release).
//! Login for a kept dataset: `bench` / `referenz-passwort-123`.

use std::time::{Duration, Instant};

use jiff::civil::date;
use openprax_app::{BackupTrigger, Cancel, Session, SetupRequest, setup_practice};
use openprax_crypto::KdfParams;
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::{PatientId, Role};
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

struct Check {
    name: &'static str,
    budget: Option<Duration>,
    median: Duration,
}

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

    let mut checks = Vec::new();
    let mut check = |name, budget: Option<u64>, median| {
        checks.push(Check {
            name,
            budget: budget.map(Duration::from_millis),
            median,
        });
    };

    let unlock = measure(3, || {
        drop(Session::unlock(&dir, "bench", password).unwrap());
    });
    check("Unlock (Argon2id + DB open)", Some(1_500), unlock);

    let mut s = Session::unlock(&dir, "bench", password).unwrap();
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
    let _ = Role::Inhaber;

    let mut failed = false;
    println!("\n{:<44} {:>12} {:>10}", "Metric", "Median", "Budget");
    for c in &checks {
        let over = c.budget.is_some_and(|b| c.median > b);
        failed |= over;
        println!(
            "{:<44} {:>9.2} ms {:>10} {}",
            c.name,
            c.median.as_secs_f64() * 1000.0,
            c.budget
                .map_or("–".to_owned(), |b| format!("{} ms", b.as_millis())),
            if over { "ÜBERSCHRITTEN" } else { "" }
        );
    }
    if failed {
        eprintln!("\nBudget exceeded (spec 4).");
        std::process::exit(1);
    }
}
