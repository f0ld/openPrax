//! Templates for the practice's own data-protection and `GoBD` documents
//! (P3-22 to P3-24, REQ-DS-5, REQ-GOBD-5).
//!
//! The German text is in the Typst templates; the practice's data goes in as
//! JSON like everywhere else. Values that are missing are printed as lines to
//! fill in by hand, never as a sentence that looks complete.

use serde::Serialize;

use crate::{DocError, world};

/// Which document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComplianceDoc {
    /// Information for patients (Art. 13 DSGVO).
    PatientNotice,
    /// Records of processing activities (Art. 30 DSGVO).
    ProcessingRecords,
    /// Technical and organisational measures (Art. 32 DSGVO).
    Measures,
    /// Impact assessment (Art. 35 DSGVO).
    ImpactAssessment,
    /// Verfahrensdokumentation (`GoBD`).
    ProcedureDocumentation,
}

impl ComplianceDoc {
    pub const ALL: [ComplianceDoc; 5] = [
        ComplianceDoc::PatientNotice,
        ComplianceDoc::ProcessingRecords,
        ComplianceDoc::Measures,
        ComplianceDoc::ImpactAssessment,
        ComplianceDoc::ProcedureDocumentation,
    ];

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            ComplianceDoc::PatientNotice => "Informationen zum Datenschutz für Patienten",
            ComplianceDoc::ProcessingRecords => "Verzeichnis von Verarbeitungstätigkeiten",
            ComplianceDoc::Measures => "Technische und organisatorische Maßnahmen",
            ComplianceDoc::ImpactAssessment => "Datenschutz-Folgenabschätzung",
            ComplianceDoc::ProcedureDocumentation => "Verfahrensdokumentation",
        }
    }

    /// File name without date and extension.
    #[must_use]
    pub const fn file_stem(self) -> &'static str {
        match self {
            ComplianceDoc::PatientNotice => "Patienteninformation-Datenschutz",
            ComplianceDoc::ProcessingRecords => "Verarbeitungsverzeichnis",
            ComplianceDoc::Measures => "Technische-organisatorische-Massnahmen",
            ComplianceDoc::ImpactAssessment => "Datenschutz-Folgenabschaetzung",
            ComplianceDoc::ProcedureDocumentation => "Verfahrensdokumentation",
        }
    }

    const fn template(self) -> &'static str {
        match self {
            ComplianceDoc::PatientNotice => include_str!("../templates/patienteninformation.typ"),
            ComplianceDoc::ProcessingRecords => {
                include_str!("../templates/verarbeitungsverzeichnis.typ")
            }
            ComplianceDoc::Measures => include_str!("../templates/tom.typ"),
            ComplianceDoc::ImpactAssessment => include_str!("../templates/dsfa.typ"),
            ComplianceDoc::ProcedureDocumentation => {
                include_str!("../templates/verfahrensdokumentation.typ")
            }
        }
    }

    /// The template's full source. Whoever approves a text approves this
    /// wording, so a changed template needs a new approval.
    #[must_use]
    pub fn source(self) -> String {
        format!(
            "{}\n{}",
            include_str!("../templates/_vorlage.typ"),
            self.template()
        )
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Practice {
    pub name: String,
    pub owner: String,
    pub address: String,
    pub tax_number: String,
    pub permit_authority: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Account {
    pub name: String,
    pub role: String,
    pub active: bool,
}

/// A calendar at a provider that openPrax keeps up to date (REQ-CAL-19).
#[derive(Debug, Clone, Default, Serialize)]
pub struct CalendarAt {
    /// The computer at the provider.
    pub host: String,
    /// Names go there, not only times.
    pub names: bool,
}

/// Everything the templates can use. Texts are pre-formatted; empty means
/// „not known, to be filled in“.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ComplianceData {
    pub practice: Practice,
    pub phone: String,
    pub email: String,
    /// Data-protection officer with contact, if the practice has one.
    pub officer: String,
    /// Supervisory authority with contact.
    pub authority: String,
    /// One recipient of patient data per line.
    pub recipients: String,
    /// Where the backups are kept, in the practice's words.
    pub backup_place: String,
    /// Who looks after the computers.
    pub it_support: String,
    pub users: Vec<Account>,
    pub data_dir: String,
    pub backup_dir: String,
    pub backup_hour: u32,
    pub idle_minutes: u64,
    /// openPrax looks for new versions on the internet.
    pub update_check: bool,
    pub last_backup: String,
    pub last_test: String,
    pub version: String,
    pub schema: u32,
    /// "23.12.2026"
    pub date: String,
    /// Months after which past appointments are deleted (1 to 12); 0 prints a
    /// line to fill in.
    pub appointment_months: u8,
    /// Therapeuten see only the appointments in their own calendar (E-18).
    pub therapists_own_only: bool,
    /// The accounting holds receipts or bookings.
    pub books: bool,
    pub calendars: Vec<CalendarAt>,
    /// Date the practice approved the patient information; empty prints it
    /// as a draft.
    pub approved: String,
}

/// Renders one document as PDF.
pub fn pdf(doc: ComplianceDoc, data: &ComplianceData) -> Result<Vec<u8>, DocError> {
    world::render(&doc.source(), &serde_json::to_vec(data)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ComplianceData {
        ComplianceData {
            practice: Practice {
                name: "Naturheilpraxis Sonnenblume".into(),
                owner: "Erika Musterfrau, Heilpraktikerin".into(),
                address: "Lindenstraße 1, 12345 Musterstadt".into(),
                tax_number: "12/345/67890".into(),
                permit_authority: "Gesundheitsamt Musterstadt".into(),
            },
            phone: "0761 123456".into(),
            email: "praxis@example.org".into(),
            officer: String::new(),
            authority: "Landesbeauftragte für den Datenschutz Musterland, www.example.org".into(),
            // Markup and code must print literally.
            recipients: "Labor Muster GmbH\nSteuerberatung *Beispiel* #panic(\"x\")".into(),
            backup_place: "USB-Laufwerk im Tresor".into(),
            it_support: String::new(),
            users: vec![
                Account {
                    name: "Erika Musterfrau".into(),
                    role: "Inhaber".into(),
                    active: true,
                },
                Account {
                    name: "Tom Test".into(),
                    role: "Empfang".into(),
                    active: false,
                },
            ],
            data_dir: "/home/praxis/openprax".into(),
            backup_dir: "/media/usb/openprax".into(),
            backup_hour: 12,
            idle_minutes: 5,
            update_check: true,
            last_backup: "23.12.2026, 12:00 Uhr".into(),
            last_test: "noch nie".into(),
            version: "0.2.0".into(),
            schema: 12,
            date: "23.12.2026".into(),
            appointment_months: 3,
            therapists_own_only: false,
            books: true,
            calendars: Vec::new(),
            approved: "23.12.2026".into(),
        }
    }

    #[test]
    fn req_ds_5_all_documents_render() {
        for doc in ComplianceDoc::ALL {
            for (name, data) in [("", sample()), ("-leer", ComplianceData::default())] {
                let pdf = pdf(doc, &data).unwrap_or_else(|e| panic!("{doc:?}{name}: {e}"));
                assert!(pdf.starts_with(b"%PDF-"), "{doc:?}");
                // For a look at the result: OPENPRAX_DOCS_OUT=/some/dir cargo test
                if let Some(dir) = std::env::var_os("OPENPRAX_DOCS_OUT") {
                    let file = format!("{}{name}.pdf", doc.file_stem());
                    std::fs::write(std::path::Path::new(&dir).join(file), &pdf).unwrap();
                }
            }
        }
    }

    /// Legal review L-21: every template says that it is one.
    #[test]
    fn every_template_carries_the_disclaimer() {
        for doc in ComplianceDoc::ALL {
            assert!(
                doc.source().contains("Muster – keine Rechtsberatung"),
                "{doc:?}"
            );
        }
    }

    /// REQ-KASSE-3: the statement that cash payments cannot be recorded.
    #[test]
    fn req_kasse_3_no_cash_statement() {
        let text = ComplianceDoc::ProcedureDocumentation.source();
        assert!(text.contains("*keine Barzahlungen erfassen*"));
        assert!(text.contains("§ 146a der Abgabenordnung"));
    }

    /// Legal review L-04: no promise about seizure or the right to remain
    /// silent, and nobody is told that § 203 `StGB` applies.
    #[test]
    fn no_promises_about_professional_secrecy() {
        for doc in ComplianceDoc::ALL {
            let text = doc.source().to_lowercase();
            for word in ["203 stgb", "beschlagnahm", "zeugnisverweigerung"] {
                assert!(!text.contains(word), "{doc:?}: {word}");
            }
        }
    }

    /// P5-23: what the calendar does with people's data is written down where
    /// the practice has to account for it, and the calendar file is described
    /// as one that is not encrypted and holds names only on request.
    #[test]
    fn p5_23_the_calendar_is_in_the_documents() {
        let records = ComplianceDoc::ProcessingRecords.source();
        for part in [
            "A 6 Terminkalender",
            "A 7 Kalenderdatei",
            "Voreinstellung drei Monate",
            "Personen ohne Karteikarte",
            "Kopien auf Handys und in Clouds kann openPrax nicht zurückholen",
            "Namen sind Gesundheitsdaten",
        ] {
            assert!(records.contains(part), "records: {part}");
        }
        let measures = ComplianceDoc::Measures.source();
        for part in [
            "Namen verbergen",
            "nicht verschlüsselt",
            "gedruckte Tagesliste",
        ] {
            assert!(measures.contains(part), "measures: {part}");
        }
        assert!(
            ComplianceDoc::ImpactAssessment
                .source()
                .contains("Kalenderdatei verrät")
        );
        // The patient notice is handed out: appointments are named, and so is
        // their short period.
        let notice = ComplianceDoc::PatientNotice.source();
        assert!(notice.contains("Dazu kommen Termine, Rechnungen"));
        assert!(notice.contains("Termine löschen wir in der Regel #period"));
    }

    /// REQ-CAL-19: that nothing leaves the practice is said only while it is
    /// true, and where it goes is named.
    #[test]
    fn req_cal_19_a_connected_calendar_is_in_the_documents() {
        const NOTHING: &str = "überträgt keine Praxis- oder Patientendaten über das Internet";
        let text = |doc, calendars: &[(&str, bool)]| {
            let calendars = calendars.iter().map(|(host, names)| CalendarAt {
                host: (*host).into(),
                names: *names,
            });
            let data = ComplianceData {
                calendars: calendars.collect(),
                ..sample()
            };
            let pdf = pdf(doc, &data).unwrap();
            let all: Vec<String> = crate::page_text::pages(&pdf)
                .iter()
                .map(crate::page_text::PageText::text)
                .collect();
            let all = all.join(" ");
            all.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let times = [("cloud.example.org", false)];
        let names = [("caldav.example.com", true), ("cloud.example.org", false)];
        let measures = ComplianceDoc::Measures;
        assert!(text(measures, &[]).contains(NOTHING));
        let some = text(measures, &times);
        assert!(!some.contains(NOTHING));
        assert!(some.contains("cloud.example.org (nur Zeiten)"), "{some}");
        assert!(text(measures, &names).contains("caldav.example.com (mit Namen)"));
        let records = ComplianceDoc::ProcessingRecords;
        assert!(text(records, &[]).contains("Zurzeit ist kein Kalender verbunden"));
        assert!(text(records, &names).contains("caldav.example.com (mit Namen)"));
        let impact = ComplianceDoc::ImpactAssessment;
        let quiet = "es überträgt keine Patientendaten über das Internet";
        assert!(
            text(impact, &times).contains(quiet),
            "times are no patient data"
        );
        assert!(!text(impact, &names).contains(quiet));
    }

    /// P7-27: the accounting is described where the practice uses it, and the
    /// documents say so where it does not.
    #[test]
    fn p7_27_the_accounting_is_in_the_documents() {
        let text = |doc, books| {
            let data = ComplianceData { books, ..sample() };
            let pdf = pdf(doc, &data).unwrap();
            let all: Vec<String> = crate::page_text::pages(&pdf)
                .iter()
                .map(crate::page_text::PageText::text)
                .collect();
            let all = all.join(" ");
            all.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let procedure = ComplianceDoc::ProcedureDocumentation;
        let (with, without) = (text(procedure, true), text(procedure, false));
        for part in [
            "Arbeitsanweisung: Papierbelege einscannen",
            "mindestens alle zehn Tage",
            "Als Ganzes und erst nach Ablauf",
            "openPrax übermittelt nichts an das Finanzamt",
        ] {
            let part = part.to_lowercase();
            assert!(with.to_lowercase().contains(&part), "{part}: {with}");
            assert!(!without.to_lowercase().contains(&part), "{part}");
        }
        assert!(without.contains("nutzt die Praxis zurzeit nicht"));
        assert!(with.contains("„Jahr“; keine") && without.contains("Mahnungen; keine"));
        // About the program, so it stands there in any case.
        for text in [&with, &without] {
            assert!(text.contains("Einzelne Barzahlungen gehören auch in kein anderes"));
        }
        let records = ComplianceDoc::ProcessingRecords;
        assert!(text(records, true).contains("Zurzeit enthält openPrax Belege oder Buchungen"));
        assert!(text(records, false).contains("keine Belege und Buchungen"));
        assert!(text(records, false).contains("A 9 Auswertung der Praxis"));
        assert!(text(ComplianceDoc::Measures, true).contains("weniger als 5 Personen"));
        assert!(text(ComplianceDoc::ImpactAssessment, true).contains("Laborrechnungen"));
    }

    /// The patient notice stays one page, with the example answers and with
    /// nothing filled in (the version before P5-23 was one page as well).
    #[test]
    fn the_patient_notice_is_one_page() {
        for data in [sample(), ComplianceData::default()] {
            let pdf = pdf(ComplianceDoc::PatientNotice, &data).unwrap();
            let pages = crate::preview::render_pdf_page(&pdf, 0, 300).unwrap();
            assert_eq!(pages.page_count, 1);
        }
    }

    /// The period of the deletion comes from the settings, not from the
    /// template: singular and plural are right, and an unknown one is a line to
    /// fill in. The same words stand in the records of processing.
    #[test]
    fn the_deletion_period_is_the_one_that_is_set() {
        let text = |doc, months| {
            let data = ComplianceData {
                appointment_months: months,
                ..sample()
            };
            let pdf = pdf(doc, &data).unwrap();
            let all: Vec<String> = crate::page_text::pages(&pdf)
                .iter()
                .map(crate::page_text::PageText::text)
                .collect();
            all.join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        for (months, said) in [
            (1, "einen Monat nach dem Termin"),
            (3, "3 Monate nach dem Termin"),
            (12, "12 Monate nach dem Termin"),
        ] {
            assert!(
                text(ComplianceDoc::PatientNotice, months).contains(said),
                "{months}"
            );
        }
        assert!(
            text(ComplianceDoc::ProcessingRecords, 6).contains("6 Monate nach dem Tag des Termins")
        );
        assert!(text(ComplianceDoc::Measures, 1).contains("einen Monat nach dem Tag des Termins"));
        assert!(text(ComplianceDoc::PatientNotice, 0).contains("(bitte ergänzen) nach dem Termin"));
        assert!(!text(ComplianceDoc::PatientNotice, 6).contains("3 Monate"));
    }

    /// Who sees whose appointments is a setting (E-18), so the records of
    /// processing say what is set.
    #[test]
    fn the_records_say_whose_appointments_are_seen() {
        let text = |own_only| {
            let data = ComplianceData {
                therapists_own_only: own_only,
                ..sample()
            };
            let pdf = pdf(ComplianceDoc::ProcessingRecords, &data).unwrap();
            let all: Vec<String> = crate::page_text::pages(&pdf)
                .iter()
                .map(crate::page_text::PageText::text)
                .collect();
            all.join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let everybody = "Empfang und Therapeuten sehen die Termine aller";
        let own = "Therapeuten nur die im eigenen Kalender";
        assert!(text(false).contains(everybody) && !text(false).contains(own));
        assert!(text(true).contains(own) && !text(true).contains(everybody));
    }
}
