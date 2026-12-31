//! Several fee lists with names, and services recorded from two of them.

use std::path::Path;

use openprax_domain::Cents;
use openprax_domain::patient::MasterData;
use slint::platform::Key;
use slint::{ComponentHandle, Model};

use super::{el_containing, fill, lock_and_unlock, press, session, shortcut, type_text};
use crate::{AppWindow, Billing, Svc};

fn names(ui: &AppWindow) -> Vec<String> {
    let lists = ui.global::<Billing>().get_own_lists();
    lists.iter().map(|l| l.name.into()).collect()
}

fn file(dir: &Path, name: &str, rows: &str) -> String {
    let path = dir.join(name);
    std::fs::write(
        &path,
        format!("Ziffer;Leistung;Betrag von;Betrag bis\n{rows}"),
    )
    .unwrap();
    path.to_string_lossy().into_owned()
}

fn read_in(ui: &AppWindow, path: &str, name: &str) {
    let b = ui.global::<Billing>();
    fill(ui, "CSV-Datei", path);
    fill(ui, "Name des Verzeichnisses", name);
    press(ui, "Einlesen");
    assert_eq!(b.get_import_name(), "", "{}", b.get_import_status());
}

fn manage(ui: &AppWindow, dir: &Path) {
    let b = ui.global::<Billing>();
    b.invoke_load("prices".into());
    let north = file(dir, "kasse-nord.csv", "1;Erstgespräch;12,00;20,50\n");
    let own = file(dir, "eigene.csv", "E1;Eigene Anwendung;;30\n");
    // Without a name, the file's is proposed.
    fill(ui, "CSV-Datei", &north);
    b.invoke_import_chosen();
    assert_eq!(b.get_import_name(), "kasse-nord");
    read_in(ui, &north, "Kasse Nord");
    read_in(ui, &own, "Eigene Ziffern");
    assert_eq!(names(ui), ["Eigene Ziffern", "Kasse Nord"]);

    // The same name is not taken twice, and nothing happens unasked.
    fill(ui, "CSV-Datei", &north);
    fill(ui, "Name des Verzeichnisses", "kasse  nord");
    press(ui, "Einlesen");
    assert_eq!(b.get_import_conflict(), "Kasse Nord");
    press(ui, "Nicht ersetzen");
    assert_eq!(names(ui).len(), 2);

    press(ui, "Umbenennen: Kasse Nord");
    fill(ui, "Neuer Name", "Eigene Ziffern");
    press(ui, "Umbenennen");
    assert!(b.get_list_error().contains("gibt es schon"));
    fill(ui, "Neuer Name", "Kasse Süd");
    press(ui, "Umbenennen");
    assert_eq!(names(ui), ["Eigene Ziffern", "Kasse Süd"]);

    let newer = file(
        dir,
        "neu.csv",
        "E1;Eigene Anwendung;;35\nAKU-30;Nadeln;;45\n",
    );
    press(ui, "Neu einlesen: Eigene Ziffern");
    fill(ui, "Neue CSV-Datei", &newer);
    press(ui, "Ersetzen");
    assert_eq!(b.get_list_edit(), -1, "{}", b.get_list_error());
    el_containing(ui, "2 Leistungen · eingelesen am");

    read_in(ui, &north, "Weg damit");
    press(ui, "Löschen: Weg damit");
    press(ui, "Verzeichnis löschen");
    assert_eq!(names(ui), ["Eigene Ziffern", "Kasse Süd"]);
}

pub(crate) async fn workflow(ui: &AppWindow, dir: &Path) {
    manage(ui, dir);
    let new = |surname: &str| {
        let data = MasterData::new(surname, "Toni", jiff::civil::date(1970, 1, 2));
        session(|s| s.create_patient(&data).unwrap().id)
    };
    let (first, second) = (new("Verzeichnis"), new("Danach"));
    crate::patients_ui::open_patient(ui, first);
    let v = ui.global::<Svc>();
    shortcut(ui, &[Key::Control], "g");
    assert_eq!(v.get_source(), 0, "the price list comes first");
    let sources: Vec<String> = v.get_sources().iter().map(Into::into).collect();
    assert_eq!(
        sources,
        [
            "Preisliste",
            "Beihilfe des Bundes",
            "Eigene Ziffern",
            "Kasse Süd"
        ]
    );
    v.invoke_choose_source(3);
    type_text(ui, "1");
    assert_eq!(v.get_hits().row_data(0).unwrap().fee, "12,00 – 20,50 €");
    shortcut(ui, &[], Key::Return);
    v.invoke_choose_source(2);
    type_text(ui, "aku");
    shortcut(ui, &[], Key::Return);
    assert_eq!(v.get_items().row_count(), 2, "{}", v.get_error());
    assert_eq!(v.get_sum(), "65,50 €");
    v.invoke_set_fee(1, "46".into());
    assert!(
        v.get_items()
            .row_data(1)
            .unwrap()
            .hint
            .contains("„Eigene Ziffern“"),
        "compared with its own list"
    );
    shortcut(ui, &[Key::Control], Key::Return);
    assert!(!v.get_open(), "{}", v.get_error());

    let mut stored: Vec<_> = session(|s| s.performed_services(first).unwrap())
        .into_iter()
        .map(|p| {
            assert_eq!(p.data.service_id, None);
            (p.data.number, p.data.title, p.data.fee)
        })
        .collect();
    stored.sort_by_key(|(number, ..)| number.clone());
    assert_eq!(
        stored,
        [
            ("1".into(), "Erstgespräch".into(), Cents(2050)),
            ("AKU-30".into(), "Nadeln".into(), Cents(4600)),
        ]
    );

    // Proposed for this patient again, and for nobody else.
    let proposed = |patient| {
        crate::patients_ui::open_patient(ui, patient);
        shortcut(ui, &[Key::Control], "g");
        let source = v.get_source();
        v.invoke_cancel();
        source
    };
    assert_eq!((proposed(second), proposed(first)), (0, 2));
    // Only looked at, not used: not kept.
    shortcut(ui, &[Key::Control], "g");
    v.invoke_choose_source(1);
    v.invoke_cancel();
    assert_eq!((proposed(second), proposed(first)), (0, 2));
    lock_and_unlock(ui).await;
    assert_eq!(proposed(first), 2, "also at the next start");
    // Used with the price list once more: that is the proposal now.
    shortcut(ui, &[Key::Control], "g");
    v.invoke_choose_source(0);
    v.set_other_title("Beratung".into());
    v.set_other_fee("20".into());
    v.invoke_add_other();
    shortcut(ui, &[Key::Control], Key::Return);
    assert!(!v.get_open(), "{}", v.get_error());
    assert_eq!((proposed(second), proposed(first)), (0, 0));
    press(ui, "Start");
}
