//! Readable labels for access-log actions (P2-20).

/// Access-log action written when the Inhaber views the log itself.
pub(crate) const VIEW_ACTION: &str = "access_log_view";

/// German label for a stored action code. Unknown codes are shown as stored.
#[must_use]
pub fn action_label(action: &str) -> String {
    let (code, detail) = action
        .split_once(": ")
        .map_or((action, None), |(c, d)| (c, Some(d)));
    let label = match code {
        "open" => "Karteikarte geöffnet",
        "open_blocked" => {
            return format!(
                "Gesperrte Akte geöffnet – Grund: {}",
                detail.unwrap_or_default()
            );
        }
        "history" => "Stammdaten-Verlauf angesehen",
        "entry_history" => "Verlauf eines Eintrags angesehen",
        "attachment_open" => "Anhang geöffnet",
        "attachment_export" => "Anhang exportiert",
        "attachment_print" => "Anhang zum Drucken geöffnet",
        "export_pdf" => "Karteikarte als PDF exportiert",
        "export_art15" => "Datenauskunft exportiert (Art. 15 DSGVO)",
        "record_import" => {
            return format!(
                "Datei aus SoliPrax übernommen (neue Einträge: {})",
                detail.unwrap_or_default()
            );
        }
        "fulltext_search" => "Volltextsuche",
        "invoice_write" => "Rechnung geschrieben (Leistungen angesehen)",
        "invoice_open" => return format!("Rechnung {} geöffnet", detail.unwrap_or_default()),
        "invoice_export" => {
            return format!(
                "Rechnung {} als PDF gespeichert",
                detail.unwrap_or_default()
            );
        }
        "reminder_open" => {
            return format!(
                "Mahnung zur Rechnung {} geöffnet",
                detail.unwrap_or_default()
            );
        }
        "reminder_export" => {
            return format!(
                "Mahnung zur Rechnung {} als PDF gespeichert",
                detail.unwrap_or_default()
            );
        }
        "sheet_open" => "Rezept oder Empfehlung geöffnet",
        "batch_search" => {
            return format!(
                "Charge gesucht, gefundene Personen: {}",
                detail.unwrap_or_default()
            );
        }
        "product_import" => {
            return format!("Produktliste importiert: {}", detail.unwrap_or_default());
        }
        "ledger_export" => {
            return format!("Buchungsdaten exportiert: {}", detail.unwrap_or_default());
        }
        "receipt_export" => {
            return format!("Beleg {} als Datei gespeichert", detail.unwrap_or_default());
        }
        "year_export" => {
            return format!(
                "Zahlen für die Anlage EÜR gespeichert: {}",
                detail.unwrap_or_default()
            );
        }
        "statistics_export" => {
            return format!("Auswertung gespeichert: {}", detail.unwrap_or_default());
        }
        "csv_import" => {
            return format!("Patienten importiert: {}", detail.unwrap_or_default());
        }
        "day_list" => return format!("Tagesliste gedruckt: {}", detail.unwrap_or_default()),
        "calendar_file" => "Kalenderdatei gespeichert (nur Zeiten)",
        "calendar_file_names" => "Kalenderdatei gespeichert (mit Namen)",
        "calendar_file_kept_names" => {
            "Kalenderdatei, die aktuell gehalten wird, enthält jetzt Namen"
        }
        "calendar_link" => "Kalender mit einem Anbieter verbunden (nur Zeiten)",
        "calendar_link_names" => "Kalender mit einem Anbieter verbunden (mit Namen)",
        "calendar_link_end" => "Verbindung des Kalenders mit einem Anbieter getrennt",
        "contact_sheet" => "Datenauskunft für eine Person ohne Akte erstellt",
        "retention_review" => "Aufbewahrungsfristen geprüft",
        VIEW_ACTION => "Zugriffsprotokoll angesehen",
        _ => return action.to_owned(),
    };
    label.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(action_label("open"), "Karteikarte geöffnet");
        assert_eq!(
            action_label("open_blocked: Auskunftsersuchen"),
            "Gesperrte Akte geöffnet – Grund: Auskunftsersuchen"
        );
        assert_eq!(
            action_label("receipt_export: B2026-0017"),
            "Beleg B2026-0017 als Datei gespeichert"
        );
        assert_eq!(
            action_label("attachment_export: 0192-abc"),
            "Anhang exportiert"
        );
        assert_eq!(
            action_label("sheet_open: 0192-abc"),
            "Rezept oder Empfehlung geöffnet"
        );
        assert_eq!(
            action_label("batch_search: 3"),
            "Charge gesucht, gefundene Personen: 3"
        );
        assert_eq!(
            action_label("day_list: 15.06.2027"),
            "Tagesliste gedruckt: 15.06.2027"
        );
        assert_eq!(action_label("etwas_neues"), "etwas_neues");
    }
}
