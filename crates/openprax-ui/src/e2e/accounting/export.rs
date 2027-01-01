//! What the accounting adds to the files for the tax adviser and for audits
//! (P7-22). All data is invented.

use super::*;
use crate::Billing;

const BOOKS: &str = "Auch Ausgaben und andere Einnahmen aus der Buchhaltung";
const AUDIT: &str = "Mit Buchungen, Belegliste und Anlagen aus der Buchhaltung";
const FILES: &str = "Mit den Dateien der Belege";

async fn open(ui: &AppWindow, kind: i32) {
    let b = ui.global::<Billing>();
    b.invoke_load("export".into());
    b.set_export_kind(kind);
    b.invoke_export_changed();
    sleep(Duration::from_millis(30)).await;
}

/// The accounts asked for, and their numbers.
fn accounts(ui: &AppWindow) -> Vec<(String, String)> {
    let rows = ui.global::<Billing>().get_datev_book_accounts();
    rows.iter()
        .map(|r| (r.label.into(), r.account.into()))
        .collect()
}

fn save(ui: &AppWindow, file: &Path) -> String {
    let b = ui.global::<Billing>();
    b.set_export_path(file.to_string_lossy().into_owned().into());
    press(ui, "Speichern");
    b.get_message().into()
}

pub async fn all(ui: &AppWindow, dir: &Path) {
    let b = ui.global::<Billing>();
    open(ui, 2).await;
    b.set_datev_consultant("1001".into());
    b.set_datev_client("1".into());
    assert!(!b.get_datev_books() && accounts(ui).is_empty());
    press(ui, BOOKS);
    let asked = accounts(ui);
    let wanted = "Laufende EDV-Kosten";
    assert!(asked.iter().any(|(label, _)| label == wanted), "{asked:?}");
    assert!(
        asked.iter().all(|(_, n)| n.is_empty()),
        "nothing is guessed"
    );

    let file = dir.join("EXTF_mit_Ausgaben.csv");
    let said = save(ui, &file);
    assert!(b.get_message_is_error() && said.contains(wanted), "{said}");
    assert!(!file.exists());
    ui.set_font_scale(2.0);
    for (n, (label, _)) in asked.iter().enumerate() {
        fill(ui, &format!("Konto {label}"), &format!("{}", 4600 + n));
    }
    let said = save(ui, &file);
    assert!(!b.get_message_is_error(), "{said}");
    assert!(said.contains(" der Buchhaltung."), "{said}");
    ui.set_font_scale(1.0);
    // Written in the character set of Windows.
    let text = std::fs::read(&file).unwrap();
    let text = String::from_utf8_lossy(&text);
    assert!(text.starts_with("\"EXTF\";700;21;"));
    assert!(text.contains("Stadtwerke Beispiel"), "{text}");
    let account = asked.iter().position(|(label, _)| label == wanted);
    // Against the bank account of the settings.
    let row = format!(";{};1800;", 4600 + account.unwrap());
    assert!(text.contains(&row), "{row} in {text}");

    // Kept for next time, also what a period does not need.
    open(ui, 2).await;
    assert!(b.get_datev_books());
    let kept = accounts(ui);
    assert_eq!(kept.len(), asked.len());
    assert_eq!(kept[0].1, "4600");
    fill(ui, &format!("Konto {}", kept[0].0), "46x");
    let said = save(ui, &dir.join("EXTF_falsch.csv"));
    assert!(said.contains(&format!("„{}“ nur Ziffern", kept[0].0)));
    b.set_datev_books(false);

    open(ui, 3).await;
    assert!(b.get_export_books(), "complete unless somebody says no");
    press(ui, FILES);
    let file = dir.join("pruefung-mit-belegen.zip");
    let said = save(ui, &file);
    assert!(!b.get_message_is_error(), "{said}");
    let zip = std::fs::read(&file).unwrap();
    let names = |zip: &[u8], part: &[u8]| zip.windows(part.len()).any(|w| w == part);
    assert!(names(&zip, b"Buchungen.csv") && names(&zip, b"Belege/B"));
    press(ui, AUDIT);
    assert!(find(ui, FILES).is_none());
    let file = dir.join("pruefung-ohne-buchhaltung.zip");
    let said = save(ui, &file);
    assert!(!said.contains("Buchhaltung"), "{said}");
    let zip = std::fs::read(&file).unwrap();
    assert!(!names(&zip, b"Buchungen.csv") && !names(&zip, b"Belege/B"));
    b.set_export_kind(0);
}

/// Whoever only writes invoices cannot hand out the accounting.
pub async fn as_billing(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    open(ui, 2).await;
    assert!(!shows(ui, BOOKS) && !b.get_datev_books());
    open(ui, 3).await;
    assert!(!shows(ui, AUDIT) && !shows(ui, FILES));
    el_containing(ui, "Diese Datei enthält sie nicht.");
    b.set_export_kind(0);
}
