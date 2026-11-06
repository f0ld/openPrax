//! P2-12/P2-13: import into a real store and search.

use openprax_catalogs::icd;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::Role;
use openprax_store::{DataDir, PracticeInfo, Store};

fn codes(store: &Store, q: &str) -> Vec<String> {
    store
        .search_icd(q, 10)
        .unwrap()
        .into_iter()
        .map(|h| h.entry.code)
        .collect()
}

const CSV: &str = "M54.5;Kreuzschmerz\nM54;Rückenschmerzen\nG47.0;Ein- und Durchschlafstörungen\nR51;Kopfschmerz\nF43.2;Anpassungsstörungen\n";

#[test]
fn import_and_search() {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("p"));
    let mut store = Store::create(&dir, &MasterKey::generate(), &PracticeInfo::default())
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let user = store
        .create_user(None, "erika", "Erika", Role::Inhaber, "ein-langes-passwort")
        .unwrap()
        .id;
    let (version, n) = icd::import(&mut store, user, CSV.as_bytes(), "Testkatalog 2026").unwrap();
    assert_eq!((version.as_str(), n), ("Testkatalog 2026", 5));

    assert_eq!(codes(&store, "m54"), vec!["M54", "M54.5"]);
    assert_eq!(codes(&store, "kreuz"), vec!["M54.5"]);
    assert_eq!(codes(&store, "durchschlafstorung"), vec!["G47.0"]);
    assert_eq!(codes(&store, "rucken"), vec!["M54"]);
    assert_eq!(codes(&store, "störung"), vec!["F43.2", "G47.0"]);
    assert!(codes(&store, "xyz").is_empty());
    assert!(
        !store.search_icd("m54", 10).unwrap()[0].entry.terminal,
        "M54 has children"
    );

    // Re-import replaces; the audit chain stays valid.
    icd::import(
        &mut store,
        user,
        "R51;Kopfschmerz\n".as_bytes(),
        "Testkatalog 2026",
    )
    .unwrap();
    assert_eq!(codes(&store, "kreuz"), Vec::<String>::new());
    assert!(store.verify_chain(None).unwrap().is_ok());
}
