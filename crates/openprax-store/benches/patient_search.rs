//! P2-04 budget: patient search < 50 ms per keystroke over 20,000 patients (spec 4).
//!
//! `cargo bench -p openprax-store --bench patient_search`

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use jiff::ToSpan;
use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::Role;
use openprax_domain::patient::MasterData;
use openprax_domain::search::PatientQuery;
use openprax_store::patients::{ListOrder, PatientList, StatusFilter};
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
    "Schmitt",
    "Werner",
    "Schmitz",
    "Krause",
    "Meier",
    "Lehmann",
    "Köhler",
    "Herrmann",
    "König",
    "Walter",
    "Mayer",
    "Huber",
    "Kaiser",
    "Fuchs",
    "Peters",
    "Lang",
    "Scholz",
    "Möller",
    "Weiß",
    "Jung",
    "Hahn",
    "Schubert",
    "Vogel",
    "Friedrich",
    "Keller",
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
    "Katharina",
    "Laura",
    "Lena",
    "Sophie",
    "Peter",
    "Michael",
    "Thomas",
    "Andreas",
    "Wolfgang",
    "Klaus",
    "Jürgen",
    "Stefan",
    "Frank",
    "Uwe",
    "Lukas",
    "Jonas",
    "Leon",
    "Felix",
    "Paul",
];

fn build(n: u32) -> (tempfile::TempDir, Store) {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("p"));
    let mut store = Store::create(&dir, &MasterKey::generate(), &PracticeInfo::default())
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let user = store
        .create_user(None, "bench", "Bench", Role::Inhaber, "bench-passwort")
        .unwrap()
        .id;
    let mut seed = 42u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(seed >> 33).unwrap()
    };
    let records: Vec<MasterData> = (0..n)
        .map(|_| {
            let y = 1930 + i16::try_from(next() % 90).unwrap();
            let m = 1 + i8::try_from(next() % 12).unwrap();
            let d = 1 + i8::try_from(next() % 28).unwrap();
            let mut md = MasterData::new(
                SURNAMES[next() % SURNAMES.len()],
                GIVEN[next() % GIVEN.len()],
                date(y, m, d),
            );
            md.phone = format!("0761 {}", 100_000 + next() % 900_000);
            md
        })
        .collect();
    let ids = store.import_patients(user, &records).unwrap();
    for id in ids.iter().step_by(7_000) {
        store.set_deceased(user, *id, true).unwrap();
    }
    (tmp, store)
}

fn bench(c: &mut Criterion) {
    let (_tmp, store) = build(20_000);
    let everybody = PatientList::everybody();
    let mut g = c.benchmark_group("patient_search_20k");
    // Each keystroke of typing "müller anna", plus the other query kinds.
    for q in [
        "m",
        "mü",
        "mül",
        "müll",
        "mülle",
        "müller",
        "müller a",
        "müller anna",
        "12.03.1980",
        "1980",
        "12.03.",
        "#4711",
        "0761 12",
        "",
    ] {
        let parsed = PatientQuery::parse(q);
        g.bench_function(format!("{q:?}"), |b| {
            b.iter(|| {
                black_box(
                    store
                        .search_patients(&parsed, &everybody, 200, false)
                        .unwrap(),
                )
            });
        });
    }
    // The status filter. Everybody was imported now: nobody is inactive
    // today, and everybody two years from now.
    let later = everybody.today.saturating_add(2.years());
    for (name, status, today) in [
        ("active", StatusFilter::Active, everybody.today),
        ("active, none", StatusFilter::Active, later),
        ("inactive, none", StatusFilter::Inactive, everybody.today),
        ("inactive, all", StatusFilter::Inactive, later),
        ("deceased, three", StatusFilter::Deceased, everybody.today),
    ] {
        for (order_name, order) in [
            ("contact", ListOrder::LastContact),
            ("name", ListOrder::Name),
        ] {
            let list = PatientList {
                status,
                order,
                today,
            };
            for q in ["", "m", "müller a"] {
                let parsed = PatientQuery::parse(q);
                g.bench_function(format!("{name} by {order_name} {q:?}"), |b| {
                    b.iter(|| {
                        black_box(store.search_patients(&parsed, &list, 200, false).unwrap())
                    });
                });
            }
        }
    }
    let by_name = PatientList {
        order: ListOrder::Name,
        ..everybody
    };
    for limit in [200, 2_000] {
        g.bench_function(format!("all by name, {limit} rows"), |b| {
            let empty = PatientQuery::default();
            b.iter(|| {
                black_box(
                    store
                        .search_patients(&empty, &by_name, limit, false)
                        .unwrap(),
                )
            });
        });
    }
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
