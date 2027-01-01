//! Every page can be scrolled to its end, however its rows of buttons wrap.

use super::*;
use crate::scroll::cut_off;

/// The entries of the navigation, and what to press on each page.
const PAGES: [(&str, &[&str]); 11] = [
    (
        "Auswertung",
        &[
            "Einnahmen",
            "Ausgestellte Rechnungen",
            "Offene Posten und Zahlungsdauer",
            "Leistungen und Kostenträger",
            "Neue Patienten",
            "Ausgaben und Ergebnis",
            "Speichern und drucken",
        ],
    ),
    ("Buchhaltung", &["Belege", "Buchungen", "Anlagen", "Jahr"]),
    (
        "Buchhaltung",
        &[
            "Jahr",
            "Angaben zum Jahr",
            "Beträge zum Jahr",
            "Drucken und abschließen",
        ],
    ),
    (
        "Rechnungen",
        &[
            "Alle Rechnungen",
            "Nicht abgerechnet",
            "Kontoauszug",
            "Für die Steuer",
            "Preisliste",
            "Angaben",
        ],
    ),
    ("Produkte", &["Neues Produkt"]),
    ("Start", &[]),
    ("Aufbewahrung", &[]),
    ("Benutzer", &[]),
    ("Datenschutz", &[]),
    ("Einstellungen", &["Import öffnen"]),
    ("Zugriffsprotokoll", &[]),
];

/// Presses it, also if it has to be scrolled to first.
fn reach_and_press(ui: &AppWindow, label: &str) {
    if find(ui, label).is_none() {
        tab_to(ui, label);
    }
    press(ui, label);
}

pub async fn nowhere(ui: &AppWindow) {
    let size = ui.window().size();
    let mut found = Vec::new();
    for (width, height, scales) in [(1100.0, 720.0, [1.0, 1.8]), (760.0, 520.0, [1.3, 2.0])] {
        for scale in scales {
            ui.window().set_size(slint::LogicalSize::new(width, height));
            ui.set_font_scale(scale);
            for (page, tabs) in PAGES {
                reach_and_press(ui, page);
                for tab in std::iter::once(None).chain(tabs.iter().map(Some)) {
                    if let Some(tab) = tab {
                        // A form that is open from before has taken its place.
                        if *tab == "Neues Produkt" && find(ui, tab).is_none() {
                            continue;
                        }
                        reach_and_press(ui, tab);
                    }
                    // A part of a page is only made when it is looked at.
                    ui.window()
                        .set_size(slint::LogicalSize::new(width, 20_000.0));
                    assert!(find(ui, "Statusleiste").is_some());
                    sleep(Duration::from_millis(15)).await;
                    ui.window().set_size(slint::LogicalSize::new(width, height));
                    sleep(Duration::from_millis(15)).await;
                    for what in cut_off(ui) {
                        found.push(format!("{width} at {scale}, {page} {tab:?}: {what}"));
                    }
                }
            }
        }
    }
    assert!(found.is_empty(), "cut off: {found:#?}");
    ui.set_font_scale(1.0);
    ui.window().set_size(size);
    press(ui, "Start");
    sleep(Duration::from_millis(30)).await;
}
