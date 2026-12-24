//! The pages of phase 6 in the demo: products, sheets, applied and sold
//! products. Synthetic names only; nothing here is a real product.

use std::path::Path;

use openprax_app::{Product, Session};
use openprax_domain::Cents;
use openprax_domain::billing::VatKind;
use openprax_domain::product::{ProductData, SalePrice, Supply};
use slint::ComponentHandle;

use crate::demo::{open_mueller, snapshot};
use crate::{AppWindow, Patients, Phase, Products, Rx, Sheets, Used, Users, with_app};

fn session<R>(f: impl FnOnce(&mut Session) -> R) -> R {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => f(s),
        _ => panic!("not unlocked"),
    })
}

fn product(s: &mut Session, name: &str, supply: Supply, text: &str) -> Product {
    let (form, package, pzn) = match supply {
        Supply::NoMedicine => ("Kapseln", "60 Stück", ""),
        Supply::Free => ("Tee", "100 g", ""),
        Supply::Rx => ("Tabletten 10 mg", "20 Stück", ""),
        Supply::Unknown => ("Tropfen", "50 ml", ""),
        Supply::Pharmacy => ("Tropfen", "50 ml", "01234562"),
    };
    s.save_product(
        None,
        &ProductData {
            name: name.into(),
            pzn: pzn.into(),
            maker: "Musterfirma GmbH".into(),
            form: form.into(),
            package: package.into(),
            supply,
            instructions: text.into(),
            active: true,
        },
    )
    .unwrap()
}

/// What § 2 AMVV asks of the practice, and a list to choose from.
fn prepare() {
    session(|s| {
        let practice = s.practice().unwrap();
        let mut details = s.practice_details().unwrap();
        details.phone = "01234 56789".into();
        s.set_practice_details(&practice, &details).unwrap();
        let me = s.user().id;
        s.set_user_profession(me, "Heilpraktikerin").unwrap();
        s.set_sells_products(true).unwrap();
        for (name, supply, text) in [
            (
                "Musterkraut Komplex",
                Supply::Pharmacy,
                "3 x täglich 20 Tropfen in etwas Wasser, vor dem Essen",
            ),
            ("Beispielwurzel comp.", Supply::Unknown, ""),
            (
                "Schlaftee nach Hausrezept",
                Supply::Free,
                "Abends eine Tasse",
            ),
            ("Testamin", Supply::Rx, "1 x täglich 1 Tablette"),
        ] {
            product(s, name, supply, text);
        }
        let sold = product(
            s,
            "Zinkkapseln Muster",
            Supply::NoMedicine,
            "1 x täglich 1 Kapsel",
        );
        let price = SalePrice {
            amount: Cents(1_290),
            vat: VatKind::Reduced,
        };
        s.set_product_price(&sold.id, Some(price)).unwrap();
    });
}

/// The same product with another package and text, as if the maker had
/// changed something.
fn change_product() {
    session(|s| {
        let p = s.search_products("musterkraut", 1).unwrap().remove(0);
        let data = ProductData {
            package: "100 ml".into(),
            instructions: "2 x täglich 30 Tropfen in etwas Wasser".into(),
            ..p.data
        };
        s.save_product(Some(&p.id), &data).unwrap();
    });
}

fn add(ui: &AppWindow, name: &str) {
    let r = ui.global::<Rx>();
    r.set_query(name.into());
    r.invoke_search(name.into());
    r.invoke_add(0);
}

/// One step of the walk-through; `false` after the last one.
#[allow(clippy::too_many_lines)] // a linear script of UI steps
pub fn step(ui: &AppWindow, dir: &Path, step: u32) -> bool {
    let p = ui.global::<Products>();
    let r = ui.global::<Rx>();
    let shot = |name: &str| snapshot(ui, dir, name);
    match step {
        0 => {
            ui.window().set_size(slint::PhysicalSize::new(1100, 720));
            p.invoke_load();
        }
        1 => {
            shot("93-produkte-leer");
            open_mueller(ui);
            r.invoke_start();
        }
        2 => {
            shot("94-rezept-angaben-fehlen");
            prepare();
            p.invoke_load();
        }
        3 => {
            shot("95-produkte");
            p.invoke_open(0);
            p.invoke_show_history();
        }
        4 => {
            shot("96-produkt");
            p.invoke_close_form();
            p.set_query("zink".into());
            p.invoke_refresh();
            p.invoke_open(0);
        }
        5 => {
            shot("97-produkt-preis");
            p.set_name("Zinkkapseln Muster forte".into());
            p.invoke_start_new();
        }
        6 => {
            shot("98-produkt-ungespeichert");
            p.invoke_close_form();
            p.set_query("".into());
            p.invoke_show("import".into());
            let file = dir.join("liste.csv");
            std::fs::write(
                &file,
                "Name;Darreichungsform;Packung;Hersteller;Abgabe;Einnahmetext\n\
                 Musterkraut Komplex;Tropfen;50 ml;Musterfirma GmbH;apothekenpflichtig;2 x täglich 30 Tropfen\n\
                 Testamin;Tabletten 10 mg;20 Stück;Musterfirma GmbH;freiverkäuflich;\n\
                 Neues Mittel;Globuli;10 g;Andere Firma;apothekenpflichtig;5 Globuli\n\
                 ;Salbe;;;;\n",
            )
            .unwrap();
            p.set_file(file.to_string_lossy().into_owned().into());
            p.invoke_read_file();
        }
        7 => {
            shot("99-produkte-import");
            ui.window().set_size(slint::PhysicalSize::new(1100, 1900));
        }
        8 => {
            shot("100-produkte-import-ganz");
            ui.window().set_size(slint::PhysicalSize::new(1100, 720));
            p.invoke_show("selling".into());
        }
        9 => {
            shot("101-verkauf-einschalten");
            p.invoke_show("export".into());
        }
        10 => {
            shot("102-produkte-export");
            open_mueller(ui);
            r.invoke_start();
        }
        11 => {
            shot("103-rezept-leer");
            add(ui, "musterkraut");
            add(ui, "beispiel");
            r.set_note("Bitte nicht zusammen mit Kaffee einnehmen.".into());
            r.invoke_note_edited(r.get_note());
            r.set_query("te".into());
            r.invoke_search("te".into());
        }
        13 => {
            shot("104-rezept");
            r.set_show_document(true);
        }
        14 => {
            shot("105-rezept-vorschau");
            r.set_show_document(false);
            ui.window().set_size(slint::PhysicalSize::new(1100, 1900));
        }
        15 => {
            shot("106-rezept-ganz");
            r.invoke_issue(true);
        }
        16 => {
            shot("107-rezept-nachfrage");
            r.invoke_issue(true);
        }
        17 => ui.window().set_size(slint::PhysicalSize::new(1100, 720)),
        18 => {
            shot("108-rezept-ausgestellt");
            change_product();
            r.invoke_start();
        }
        19 => {
            shot("109-rezept-wie-am");
            r.invoke_take_earlier(0);
            ui.window().set_size(slint::PhysicalSize::new(1100, 1500));
        }
        21 => {
            shot("110-rezept-geaendert");
            add(ui, "testamin");
        }
        22 => {
            shot("111-rezept-verschreibungspflichtig");
            r.invoke_remove(2);
            r.set_query("Salbe".into());
            r.invoke_add_text(true);
        }
        23 => {
            shot("112-rezeptur");
            ui.window().set_size(slint::PhysicalSize::new(1100, 720));
            r.invoke_back();
        }
        24 => {
            ui.window().set_size(slint::PhysicalSize::new(1100, 1900));
            ui.global::<Sheets>().invoke_select(0);
        }
        25 => {
            shot("113-karte-rezepte");
            ui.global::<Sheets>().set_withdrawing(true);
        }
        26 => {
            shot("114-karte-zurueckziehen");
            ui.window().set_size(slint::PhysicalSize::new(1100, 720));
            let u = ui.global::<Used>();
            u.invoke_start("apply".into());
            u.set_name("Procain-Beispiel".into());
            u.set_amount("2 ml i.c.".into());
            u.set_batch("12A34".into());
            u.invoke_add_line();
            u.set_name("Mus".into());
            u.invoke_search("mus".into());
            u.set_mixed(true);
        }
        27 => {
            shot("115-mittel-angewendet");
            let u = ui.global::<Used>();
            u.invoke_choose(0);
            u.invoke_save();
        }
        28 => {
            shot("116-mittel-im-eintrag");
            ui.global::<Patients>().invoke_save_quick_entry();
            let u = ui.global::<Used>();
            u.invoke_start("sell".into());
            u.set_name("zink".into());
            u.invoke_search("zink".into());
            u.invoke_choose(0);
            u.set_quantity("2".into());
            u.set_batch("12a34".into());
            u.invoke_edited();
        }
        29 => {
            shot("117-mittel-verkauft");
            ui.global::<Used>().invoke_save();
        }
        30 => {
            shot("118-mittel-verkauft-erfasst");
            ui.global::<Used>().invoke_cancel();
            p.invoke_load();
            p.invoke_show("batch".into());
            p.set_batch("12 A-34".into());
            p.invoke_search_batch();
        }
        31 => {
            shot("119-charge");
            ui.set_page("users".into());
            let u = ui.global::<Users>();
            u.invoke_load();
            u.invoke_edit(0);
        }
        32 => shot("120-benutzer-name-und-beruf"),
        12 | 20 => {} // the preview is drawn on another thread
        _ => return false,
    }
    true
}
