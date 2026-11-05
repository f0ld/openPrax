//! Spec 4 budgets on the reference dataset size (400,000 entries):
//! open a Karteikarte (latest 50 entries) < 100 ms, save an entry < 30 ms.
//!
//! `cargo bench -p openprax-store --bench karteikarte`

use std::hint::black_box;
use std::time::Instant;

use criterion::{Criterion, criterion_group, criterion_main};
use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::{PatientId, Role};
use openprax_store::entries::NewEntry;
use openprax_store::{DataDir, PracticeInfo, Store};

fn bench(c: &mut Criterion) {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("p"));
    let mut store = Store::create(&dir, &MasterKey::generate(), &PracticeInfo::default())
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let user = store
        .create_user(None, "bench", "Bench", Role::Inhaber, "bench-passwort")
        .unwrap()
        .id;

    let t = Instant::now();
    // Letter-only names (validation rejects digits): "Aa", "Ab", ...
    let name = |i: u32| {
        let (a, b) = (
            char::from(b'a' + u8::try_from(i / 26 % 26).unwrap()),
            char::from(b'a' + u8::try_from(i % 26).unwrap()),
        );
        format!("Pat{a}{b}")
    };
    let patients: Vec<MasterData> = (0..2_000)
        .map(|i| MasterData::new("Muster", &name(i), date(1970, 1, 1)))
        .collect();
    let ids: Vec<PatientId> = store.import_patients(user, &patients).unwrap();
    // 400,000 entries: patient 0 has 2,000 (a long-term patient), the rest share the remainder.
    let start: jiff::Timestamp = "2015-01-01T08:00:00Z".parse().unwrap();
    let mut batch = Vec::with_capacity(50_000);
    for i in 0..400_000i64 {
        let p = if i < 2_000 {
            ids[0]
        } else {
            ids[1 + usize::try_from(i).unwrap() % (ids.len() - 1)]
        };
        batch.push(NewEntry {
            patient: p,
            kind: EntryKind::Verlauf,
            created_at: start + jiff::SignedDuration::from_mins(i * 7),
            body: format!("Verlauf {i}: Patientin berichtet Besserung, Therapie wird fortgesetzt."),
        });
        if batch.len() == 50_000 {
            store.import_entries(user, &batch).unwrap();
            batch.clear();
        }
    }
    eprintln!(
        "setup: 2,000 patients, 400,000 entries in {:.1} s",
        t.elapsed().as_secs_f64()
    );

    let size = |sql: &str| -> i64 { store.conn().query_row(sql, [], |r| r.get(0)).unwrap_or(-1) };
    let total = size("SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()");
    let fts = size("SELECT sum(pgsize) FROM dbstat WHERE name LIKE 'entry_fts%'");
    eprintln!(
        "database {} MB, of which full-text index {} MB",
        total / 1_000_000,
        fts / 1_000_000
    );
    let long = ids[0];
    let mut g = c.benchmark_group("karteikarte_400k");
    g.bench_function("open: latest 50 entries (patient with 2,000)", |b| {
        b.iter(|| black_box(store.timeline(long, 50, None).unwrap()));
    });
    g.bench_function("open: master data + latest 50", |b| {
        b.iter(|| {
            black_box((
                store.patient(long).unwrap(),
                store.timeline(long, 50, None).unwrap(),
            ))
        });
    });
    for q in [
        "besserung",
        "therapie fortgesetzt",
        "verlauf 39999",
        "xyzxyz",
    ] {
        g.bench_function(format!("fulltext {q:?} (newest 50 of 400,000)"), |b| {
            b.iter(|| black_box(store.fulltext_search(q, 50).unwrap()));
        });
    }
    g.sample_size(30);
    g.bench_function("save: quick entry", |b| {
        b.iter(|| {
            black_box(
                store
                    .add_entry(
                        user,
                        long,
                        EntryKind::Verlauf,
                        "Kurzer Verlaufseintrag.",
                        None,
                    )
                    .unwrap(),
            )
        });
    });
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
