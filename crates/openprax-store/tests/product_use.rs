//! Sold and applied products, and the import of the list (P6-13 to P6-15).

use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::batch::applied_line;
use openprax_domain::billing::VatKind;
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::product::{ProductData, SalePrice, Supply};
use openprax_domain::{Cents, PatientId, Role, UserId};
use openprax_store::product_use::{BatchUse, Sale};
use openprax_store::products::{Product, ProductImport};
use openprax_store::retention::today;
use openprax_store::{DataDir, PracticeInfo, Store, StoreError};
use tempfile::TempDir;

fn setup() -> (TempDir, Store, UserId) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = DataDir::new(tmp.path().join("p"));
    let mut store = Store::create(&dir, &MasterKey::generate(), &PracticeInfo::default())
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let user = store
        .create_user(None, "erika", "Erika", Role::Inhaber, "ein-langes-passwort")
        .unwrap()
        .id;
    (tmp, store, user)
}

fn patient(store: &mut Store, user: UserId, surname: &str) -> PatientId {
    let born = jiff::civil::date(1970, 1, 1);
    let data = MasterData::new(surname, "Max", born);
    store.create_patient(user, &data).unwrap().id
}

fn data(name: &str, supply: Supply) -> ProductData {
    ProductData {
        name: name.into(),
        form: "Kapseln".into(),
        package: "60 Stück".into(),
        supply,
        active: true,
        ..ProductData::default()
    }
}

const PRICE: SalePrice = SalePrice {
    amount: Cents(1_290),
    vat: VatKind::Reduced,
};

fn for_sale(store: &mut Store, user: UserId, name: &str) -> Product {
    let p = store
        .save_product(user, None, &data(name, Supply::NoMedicine))
        .unwrap();
    store.set_product_price(user, &p.id, Some(PRICE)).unwrap()
}

fn sale(p: &Product, batch: &str) -> Sale {
    Sale {
        day: today(),
        product_id: p.id.clone(),
        quantity: 2,
        batch: batch.into(),
    }
}

#[test]
fn req_rx_15_a_sale_is_a_service_with_the_price_of_the_list() {
    let (_tmp, mut store, user) = setup();
    let max = patient(&mut store, user, "Muster");
    let p = for_sale(&mut store, user, "Mittel A");
    let id = store.record_sale(user, max, &sale(&p, " 12A34 ")).unwrap();
    let sold = store.performed_service(&id).unwrap().unwrap();
    assert_eq!(sold.data.title, "Mittel A, Kapseln, 60 Stück");
    assert_eq!(sold.data.amount(), Cents(2_580));
    assert_eq!(sold.data.vat, VatKind::Reduced);
    assert_eq!(sold.sold_batch.as_deref(), Some("12A34"));

    // Quantity and price can be corrected, what it is cannot.
    let mut fixed = sold.data.clone();
    fixed.quantity = 1;
    store
        .change_performed_service(user, &id, &fixed, false)
        .unwrap();
    for vat in [VatKind::Healing, VatKind::Standard] {
        let other = openprax_store::services::PerformedData {
            vat,
            ..fixed.clone()
        };
        let e = store.change_performed_service(user, &id, &other, false);
        assert!(e.unwrap_err().to_string().contains("bleibt ein Verkauf"));
    }
    store
        .change_performed_service(user, &id, &fixed, true)
        .unwrap();
    assert!(store.performed_service(&id).unwrap().unwrap().withdrawn);
}

#[test]
fn req_rx_15_nothing_is_sold_without_a_price() {
    let (_tmp, mut store, user) = setup();
    let max = patient(&mut store, user, "Muster");
    let plain = store
        .save_product(user, None, &data("Mittel B", Supply::NoMedicine))
        .unwrap();
    let mut off = for_sale(&mut store, user, "Mittel C");
    off.data.active = false;
    store.save_product(user, Some(&off.id), &off.data).unwrap();
    let good = for_sale(&mut store, user, "Mittel A");
    let with = |f: fn(&mut Sale)| {
        let mut s = sale(&good, "1");
        f(&mut s);
        s
    };
    for bad in [
        sale(&plain, "1"),
        sale(&off, "1"),
        with(|s| s.quantity = 0),
        with(|s| s.batch = "1".repeat(101)),
        with(|s| s.day = today().tomorrow().unwrap()),
        with(|s| s.product_id = "x".into()),
    ] {
        assert!(store.record_sale(user, max, &bad).is_err(), "{bad:?}");
    }
    assert!(store.performed_services(max).unwrap().is_empty());
}

#[test]
fn a_sale_is_recorded_as_a_whole_or_not_at_all() {
    let (_tmp, mut store, user) = setup();
    let max = patient(&mut store, user, "Muster");
    let p = for_sale(&mut store, user, "Mittel A");
    store
        .conn()
        .execute_batch(
            "CREATE TEMP TRIGGER fail BEFORE INSERT ON performed_product \
             BEGIN SELECT RAISE(ABORT, 'test'); END;",
        )
        .unwrap();
    assert!(store.record_sale(user, max, &sale(&p, "1")).is_err());
    assert!(store.performed_services(max).unwrap().is_empty());
    assert!(store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn a_sold_product_is_in_the_audit_log() {
    let (_tmp, mut store, user) = setup();
    let max = patient(&mut store, user, "Muster");
    let p = for_sale(&mut store, user, "Mittel A");
    store.record_sale(user, max, &sale(&p, "12A34")).unwrap();
    assert!(store.verify_chain(None).unwrap().is_ok());
    store
        .conn()
        .execute_batch(
            "DROP TRIGGER performed_product_no_update; \
             UPDATE performed_product SET batch = 'andere';",
        )
        .unwrap();
    assert!(!store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn req_rx_14_a_batch_is_found_sold_and_applied() {
    let (_tmp, mut store, user) = setup();
    let [adler, bauer, conrad, dorn] =
        ["Adler", "Bauer", "Conrad", "Dorn"].map(|name| patient(&mut store, user, name));
    let kind = EntryKind::Medikation;
    let line = |batch: &str| applied_line("Mittel I", "2 ml i.m.", batch);
    store
        .add_entry(
            user,
            bauer,
            kind,
            &format!("Links.\n{}", line("AB-12 34")),
            None,
        )
        .unwrap();
    store
        .add_entry(user, adler, kind, &line("ab1234"), None)
        .unwrap();
    store
        .add_entry(user, dorn, kind, &line("AB-12 345"), None)
        .unwrap();
    let p = for_sale(&mut store, user, "Mittel A");
    store
        .record_sale(user, conrad, &sale(&p, "AB1234"))
        .unwrap();
    store.record_sale(user, dorn, &sale(&p, "AB12")).unwrap();

    for typed in ["AB1234", "ab-12 34", "AB 1234"] {
        let found = store.batch_search(typed).unwrap();
        let who: Vec<_> = found.hits.iter().map(|h| (h.patient_id, h.how)).collect();
        assert_eq!(
            who,
            [
                (adler, BatchUse::Applied),
                (bauer, BatchUse::Applied),
                (conrad, BatchUse::Sold)
            ],
            "{typed}"
        );
        assert_eq!(found.hits[1].text, "Mittel I, 2 ml i.m., Ch.-B. AB-12 34");
        assert_eq!(found.blocked, 0);
    }
    assert!(store.batch_search(" - ").is_err());
    assert_eq!(store.batch_search("999").unwrap().hits, []);
}

#[test]
fn req_rx_14_only_what_is_true_now_counts() {
    let (_tmp, mut store, user) = setup();
    let [a, b] = ["Adler", "Bauer"].map(|name| patient(&mut store, user, name));
    let entry = store
        .add_entry(user, a, EntryKind::Medikation, "Mittel I, Ch.-B. 77", None)
        .unwrap();
    let p = for_sale(&mut store, user, "Mittel A");
    let sold = store.record_sale(user, a, &sale(&p, "77")).unwrap();
    store
        .add_entry(
            user,
            b,
            EntryKind::Verlauf,
            "Hat 77 kg gewogen, Nr. 4077",
            None,
        )
        .unwrap();
    let who = |store: &Store| -> Vec<_> {
        let found = store.batch_search("77").unwrap();
        found.hits.iter().map(|h| (h.patient_id, h.how)).collect()
    };
    assert_eq!(who(&store), [(a, BatchUse::Sold), (a, BatchUse::Applied)]);
    store
        .correct_entry(user, entry.id, "Mittel I, Ch.-B. 78", "")
        .unwrap();
    let sold = store.performed_service(&sold).unwrap().unwrap();
    store
        .change_performed_service(user, &sold.id, &sold.data, true)
        .unwrap();
    assert_eq!(who(&store), []);

    // Three characters are enough to look everywhere on the cards.
    store
        .add_entry(user, b, EntryKind::Verlauf, "Packung X77 mitgenommen", None)
        .unwrap();
    let found = store.batch_search("x77").unwrap();
    assert_eq!(found.hits[0].how, BatchUse::Mentioned);

    // Blocked records are not shown, but counted.
    store
        .conn()
        .execute_batch("UPDATE patient_current SET hidden = 1")
        .unwrap();
    let found = store.batch_search("x77").unwrap();
    assert_eq!((found.hits.len(), found.blocked), (0, 1));
}

fn new(d: ProductData) -> ProductImport {
    ProductImport {
        id: None,
        data: d,
        price: None,
    }
}

#[test]
fn req_rx_13_an_import_writes_versions_only_where_something_changed() {
    let (_tmp, mut store, user) = setup();
    let old = store
        .save_product(user, None, &data("Mittel A", Supply::Pharmacy))
        .unwrap();
    let known = |p: &Product, d: ProductData| ProductImport {
        id: Some((p.id.clone(), p.version)),
        data: d,
        price: p.price,
    };
    let mut changed = old.data.clone();
    changed.instructions = "3 x täglich".into();
    let list = [
        known(&old, changed.clone()),
        new(data("Mittel B", Supply::Unknown)),
    ];
    assert_eq!(store.import_products(user, &list).unwrap(), (1, 1));
    let now = store.products(true).unwrap();
    assert_eq!((now.len(), now[0].version), (2, 2));

    // The same again changes nothing.
    let same: Vec<_> = now.iter().map(|p| known(p, p.data.clone())).collect();
    assert_eq!(store.import_products(user, &same).unwrap(), (0, 0));
    assert_eq!(store.products(true).unwrap(), now);

    // Compared to a version that is not the newest any more.
    let e = store.import_products(user, &[known(&old, old.data.clone())]);
    assert!(matches!(e, Err(StoreError::PreviewOutdated)));
    assert!(store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn req_rx_13_a_wrong_line_leaves_the_list_as_it_was() {
    let (_tmp, mut store, user) = setup();
    let good = new(data("Mittel A", Supply::NoMedicine));
    let mut long = data("Mittel B", Supply::Free);
    long.maker = "x".repeat(201);
    let mut priced = new(data("Mittel C", Supply::Pharmacy));
    priced.price = Some(PRICE);
    for bad in [new(long), priced, good.clone()] {
        let list = [good.clone(), bad];
        assert!(store.import_products(user, &list).is_err(), "{list:?}");
        assert_eq!(store.products(true).unwrap(), []);
    }
}
