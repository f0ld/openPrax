//! Screenshots of the patient list with status, filter and order.

use std::path::Path;

use openprax_domain::patient::MasterData;
use slint::ComponentHandle;

use crate::demo::snapshot;
use crate::{AppWindow, Booking, Patients, Phase, with_app};

/// Many patients, one not here for years and one who has died.
fn prepare(ui: &AppWindow) {
    with_app(|app| {
        let Phase::Unlocked(s) = &mut app.phase else {
            return;
        };
        let born = jiff::civil::date(1950, 1, 2);
        let letters = || 'a'..='o';
        let names = letters().flat_map(|a| letters().map(move |b| format!("Beispiel{a}{b}")));
        for name in names {
            let data = MasterData::new(&name, "Kim", born);
            s.create_patient(&data).unwrap();
        }
        let at = crate::calendar_ui::now();
        let long_ago = at.checked_sub(jiff::Span::new().hours(24 * 800)).unwrap();
        let data = MasterData::new("Ahorn", "Uli", born);
        let old = s.create_patient(&data).unwrap().id;
        s.add_quick_entry_about(old, "V: lange her", long_ago, at)
            .unwrap();
        let data = MasterData::new("Birke", "Toni", born);
        let dead = s.create_patient(&data).unwrap().id;
        s.set_deceased(dead, true).unwrap();
    });
    ui.invoke_show_patients();
}

fn find(ui: &AppWindow, name: &str) {
    let p = ui.global::<Patients>();
    ui.invoke_show_patients();
    p.set_query(name.into());
    p.invoke_search(name.into());
}

/// One picture per tick; false when there are no more.
pub fn step(ui: &AppWindow, dir: &Path, n: u32) -> bool {
    let p = ui.global::<Patients>();
    match n {
        0 => prepare(ui),
        1 => {
            snapshot(ui, dir, "95-patienten");
            p.set_order(1);
            p.invoke_filter_changed();
        }
        2 => {
            snapshot(ui, dir, "96-patienten-alphabetisch");
            p.set_status_filter(3);
            p.invoke_filter_changed();
        }
        3 => {
            snapshot(ui, dir, "97-patienten-verstorben");
            p.set_status_filter(2);
            p.invoke_filter_changed();
        }
        4 => {
            snapshot(ui, dir, "97b-patienten-inaktiv");
            p.invoke_open(0);
        }
        5 => {
            snapshot(ui, dir, "98-karteikarte-inaktiv");
            p.set_status_filter(0);
            find(ui, "Birke");
            p.invoke_open(0);
        }
        6 => {
            snapshot(ui, dir, "98b-karteikarte-verstorben");
            p.invoke_edit();
        }
        7 => {
            snapshot(ui, dir, "99-stammdaten-verstorben");
            ui.global::<crate::Calendar>().invoke_new_appointment();
            let b = ui.global::<Booking>();
            b.set_line("morgen 10:00 birke".into());
            b.invoke_line_edited();
        }
        8 => snapshot(ui, dir, "99b-termin-verstorben"),
        _ => return false,
    }
    true
}
