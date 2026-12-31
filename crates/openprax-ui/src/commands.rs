//! Command palette (Ctrl+K) and shortcut map (P2-17, spec 4 UX 2).
//!
//! One table of actions feeds both the palette and the F1 shortcut overview.

use openprax_domain::patient::search_key;
use openprax_domain::{Permission, Role};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Patients,
    NewPatient,
    Fulltext,
    Diagnosis,
    RecordServices,
    WriteInvoice,
    OpenInvoices,
    Unbilled,
    PriceList,
    RecordExpense,
    AddReceipt,
    Bookings,
    Assets,
    YearOverview,
    Statistics,
    Calendar,
    NewAppointment,
    NewSeries,
    FreeTime,
    FollowUp,
    CalendarSetup,
    WritePrescription,
    ApplyProduct,
    Products,
    FindBatch,
    RetentionReview,
    AccessLog,
    Documents,
    Import,
    Backup,
    RestoreTest,
    Settings,
    Shortcuts,
    Lock,
}

/// Context deciding which actions are offered.
#[derive(Debug, Clone, Copy)]
pub struct Context {
    pub role: Role,
    pub card_open: bool,
}

impl Context {
    fn can(self, p: Permission) -> bool {
        self.role.allows(p)
    }
}

impl Action {
    pub const ALL: [Action; 34] = [
        Action::Patients,
        Action::NewPatient,
        Action::Fulltext,
        Action::Diagnosis,
        Action::RecordServices,
        Action::WriteInvoice,
        Action::OpenInvoices,
        Action::Unbilled,
        Action::PriceList,
        Action::RecordExpense,
        Action::AddReceipt,
        Action::Bookings,
        Action::Assets,
        Action::YearOverview,
        Action::Statistics,
        Action::Calendar,
        Action::NewAppointment,
        Action::NewSeries,
        Action::FreeTime,
        Action::FollowUp,
        Action::CalendarSetup,
        Action::WritePrescription,
        Action::ApplyProduct,
        Action::Products,
        Action::FindBatch,
        Action::RetentionReview,
        Action::AccessLog,
        Action::Documents,
        Action::Import,
        Action::Backup,
        Action::RestoreTest,
        Action::Settings,
        Action::Shortcuts,
        Action::Lock,
    ];

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Action::Patients => "Patientenliste",
            Action::NewPatient => "Neuer Patient",
            Action::Fulltext => "Volltextsuche",
            Action::Diagnosis => "Diagnose erfassen",
            Action::RecordServices => "Leistungen erfassen",
            Action::WriteInvoice => "Rechnung schreiben",
            Action::OpenInvoices => "Offene Rechnungen",
            Action::Unbilled => "Nicht abgerechnete Leistungen",
            Action::PriceList => "Preisliste",
            Action::RecordExpense => "Ausgabe buchen",
            Action::AddReceipt => "Beleg hinzufügen",
            Action::Bookings => "Buchungen",
            Action::Assets => "Anlagen",
            Action::YearOverview => "Jahresübersicht",
            Action::Statistics => "Auswertung",
            Action::Calendar => "Kalender",
            Action::NewAppointment => "Neuer Termin",
            Action::NewSeries => "Terminserie anlegen",
            Action::FreeTime => "Freie Zeit suchen",
            Action::FollowUp => "Termine nachbereiten",
            Action::CalendarSetup => "Kalender einrichten",
            Action::WritePrescription => "Rezept schreiben",
            Action::ApplyProduct => "Mittel angewendet",
            Action::Products => "Produkte",
            Action::FindBatch => "Charge suchen",
            Action::RetentionReview => "Aufbewahrung prüfen",
            Action::AccessLog => "Zugriffsprotokoll",
            Action::Documents => "Datenschutz-Unterlagen",
            Action::Import => {
                "Patienten und Karteikarten importieren (SoliPrax, Excel, CSV, Access)"
            }
            Action::Backup => "Jetzt sichern",
            Action::RestoreTest => "Wiederherstellung testen",
            Action::Settings => "Einstellungen",
            Action::Shortcuts => "Tastenkürzel anzeigen",
            Action::Lock => "Sperren",
        }
    }

    /// Extra words the action can be found by.
    const fn keywords(self) -> &'static str {
        match self {
            Action::Patients => "suche liste patienten",
            Action::NewPatient => "anlegen aufnehmen",
            Action::Fulltext => "suchen einträge text",
            Action::Diagnosis => "icd kode",
            Action::RecordServices => "gebüh ziffer behandlung abrechnen",
            Action::WriteInvoice => "abrechnen abrechnung",
            Action::OpenInvoices => "zahlung mahnung erinnerung überfällig storno",
            Action::Unbilled => "abrechnung rechnung offen",
            Action::PriceList => "gebührenverzeichnis gebüh beihilfe honorar",
            Action::RecordExpense => "buchhaltung beleg kosten bezahlt",
            Action::AddReceipt => "buchhaltung quittung scan datei",
            Action::Bookings => "buchhaltung journal einnahme zurücknehmen storno ausgaben",
            Action::Assets => "buchhaltung anlagevermögen abschreibung anlageverzeichnis",
            Action::YearOverview => "buchhaltung jahr eür abschluss festschreiben steuer",
            Action::Statistics => "statistik einnahmen umsatz offene posten leistungen diagramm",
            Action::Calendar => "termine woche tag heute",
            Action::NewAppointment => "vereinbaren buchen kalender",
            Action::NewSeries => "wiederholen serie regelmäßig wöchentlich vorschau",
            Action::FreeTime => "nächster freier termin lücke suchen frei",
            Action::FollowUp => "offen erledigt nicht erschienen versäumt abgesagt forderung",
            Action::CalendarSetup => {
                "behandler räume arbeitszeiten urlaub abwesenheit terminarten feiertage bundesland"
            }
            Action::WritePrescription => "privatrezept empfehlung verordnung mittel",
            Action::ApplyProduct => "injektion infusion charge medikation präparat",
            Action::Products => "mittel präparate pzn arzneimittel",
            Action::FindBatch => "rückruf chargennummer",
            Action::RetentionReview => "fristen löschen löschbar akten gesperrt",
            Action::AccessLog => "wer geöffnet protokoll zugriffe datenschutz",
            Action::Documents => {
                "patienteninformation verzeichnis tom dsfa verfahrensdokumentation gobd dsgvo vorlagen"
            }
            Action::Import => "übernehmen datenübernahme excel tabelle",
            Action::Backup => "sicherung backup",
            Action::RestoreTest => "sicherung backup prüfen",
            Action::Settings => "optionen design schrift textbausteine",
            Action::Shortcuts => "hilfe tastatur",
            Action::Lock => "abmelden pause",
        }
    }

    #[must_use]
    pub const fn shortcut(self) -> &'static str {
        match self {
            Action::NewPatient => "Strg+N",
            Action::Fulltext => "Strg+Umschalt+F",
            Action::Diagnosis => "Strg+D",
            Action::RecordServices => "Strg+G",
            Action::Calendar => "Strg+T",
            Action::NewAppointment => "Strg+Umschalt+T",
            Action::WritePrescription => "Strg+R",
            Action::RecordExpense => "Strg+Umschalt+E",
            Action::ApplyProduct => "Strg+M",
            Action::Patients
            | Action::WriteInvoice
            | Action::OpenInvoices
            | Action::Unbilled
            | Action::PriceList
            | Action::AddReceipt
            | Action::Bookings
            | Action::Assets
            | Action::YearOverview
            | Action::Statistics
            | Action::FollowUp
            | Action::NewSeries
            | Action::FreeTime
            | Action::CalendarSetup
            | Action::FindBatch
            | Action::Products
            | Action::RetentionReview
            | Action::AccessLog
            | Action::Import
            | Action::Backup
            | Action::Documents
            | Action::RestoreTest
            | Action::Settings => "",
            Action::Shortcuts => "F1",
            Action::Lock => "Strg+L",
        }
    }

    fn available(self, ctx: Context) -> bool {
        match self {
            Action::NewPatient => ctx.can(Permission::WriteMasterData),
            Action::Fulltext | Action::FindBatch => ctx.can(Permission::ReadClinical),
            Action::Diagnosis => ctx.card_open && ctx.can(Permission::WriteClinical),
            Action::RecordServices => ctx.card_open && ctx.can(Permission::RecordServices),
            Action::WriteInvoice => ctx.card_open && ctx.can(Permission::Billing),
            Action::OpenInvoices | Action::Unbilled | Action::PriceList => {
                ctx.can(Permission::Billing)
            }
            Action::RecordExpense | Action::AddReceipt | Action::Bookings => {
                ctx.can(Permission::RecordExpenses)
            }
            Action::Assets | Action::YearOverview => ctx.can(Permission::Accounting),
            Action::Statistics => ctx.can(Permission::Billing),
            Action::Calendar | Action::FollowUp => ctx.can(Permission::ReadCalendar),
            Action::NewAppointment | Action::NewSeries | Action::FreeTime => {
                ctx.can(Permission::WriteAppointments)
            }
            Action::WritePrescription | Action::ApplyProduct => {
                ctx.card_open && ctx.can(Permission::WriteClinical)
            }
            Action::Products => {
                ctx.can(Permission::ReadClinical) || ctx.can(Permission::RecordServices)
            }
            Action::RetentionReview => ctx.can(Permission::DeleteRecords),
            Action::AccessLog => ctx.can(Permission::ViewAccessLog),
            Action::CalendarSetup | Action::Import | Action::Documents => {
                ctx.can(Permission::ManagePractice)
            }
            Action::Backup | Action::RestoreTest => ctx.can(Permission::RunBackup),
            Action::Patients => ctx.can(Permission::ReadMasterData),
            Action::Settings | Action::Shortcuts | Action::Lock => true,
        }
    }
}

/// Actions matching `query`: every query word must occur in the title or
/// keywords (folded, so umlauts and case do not matter). Empty query: all.
#[must_use]
pub fn matching(query: &str, ctx: Context) -> Vec<Action> {
    let words: Vec<String> = search_key(query)
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    Action::ALL
        .into_iter()
        .filter(|a| a.available(ctx))
        .filter(|a| {
            let hay = search_key(&format!("{} {}", a.title(), a.keywords()));
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect()
}

/// Every shortcut, for the F1 overview: (keys, what it does).
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Strg+K", "Befehlspalette: Aktionen und Patienten suchen"),
    ("F1", "Diese Übersicht der Tastenkürzel"),
    ("Strg+N", "Neuer Patient"),
    ("Strg+Umschalt+F", "Volltextsuche in allen Einträgen"),
    ("Strg+L", "Sperren"),
    (
        "Tab / Umschalt+Tab",
        "Zum nächsten bzw. vorigen Bedienelement (auch Listeneinträge)",
    ),
    (
        "Enter oder Leertaste",
        "Ausgewähltes Element öffnen oder auslösen",
    ),
    (
        "↑ / ↓ und Enter",
        "Patientenliste und Befehlspalette: auswählen und öffnen",
    ),
    (
        "Strg+Enter",
        "Karteikarte: Eintrag, Korrektur, Diagnosen oder Leistungen speichern; Rezept ausstellen; Buchhaltung: buchen",
    ),
    ("Strg+D", "Karteikarte: Diagnose erfassen"),
    ("Strg+Umschalt+E", "Ausgabe buchen (Buchhaltung)"),
    ("Strg+G", "Karteikarte: Leistungen erfassen"),
    ("Strg+M", "Karteikarte: angewendetes Mittel eintragen"),
    ("Strg+R", "Karteikarte: Rezept oder Empfehlung schreiben"),
    (
        "A: B: D: T: M: N:",
        "Schnelleintrag: Anamnese, Befund, Diagnose, Therapie, Medikation, Notiz",
    ),
    ("#kürzel + Leertaste", "Textbaustein einsetzen"),
    ("Strg+T", "Kalender; ein zweites Mal: heute"),
    ("Strg+Umschalt+T", "Neuer Termin"),
    (
        "Pfeiltasten, Bild ↑ / ↓, Pos1",
        "Kalender: Zeit und Tag wählen, eine Woche weiter, heute",
    ),
    (
        "Enter",
        "Kalender: Karteikarte öffnen, bei freier Zeit einen Termin eintragen",
    ),
    (
        "Einfg oder +",
        "Kalender: Termin eintragen, auch wo schon einer ist",
    ),
    ("T W M L", "Kalender: Tag, Woche, Monat, Liste"),
    (
        "A E V Entf",
        "Kalender: angekommen, erledigt, verschieben, absagen",
    ),
    ("N", "Kalender: Namen verbergen oder zeigen"),
    ("Esc", "Schließen bzw. zurück"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_is_folded_and_word_based() {
        let ctx = Context {
            role: Role::Inhaber,
            card_open: false,
        };
        assert_eq!(
            matching("neu", ctx),
            vec![Action::NewPatient, Action::NewAppointment]
        );
        assert_eq!(
            matching("SICHER", ctx),
            vec![Action::Backup, Action::RestoreTest]
        );
        assert_eq!(matching("tastenkurzel", ctx), vec![Action::Shortcuts]);
        assert_eq!(matching("sicherung prüfen", ctx), vec![Action::RestoreTest]);
        assert!(matching("xyz", ctx).is_empty());
        assert!(
            !matching("", ctx).contains(&Action::Diagnosis),
            "only on an open card"
        );
        assert!(
            matching(
                "",
                Context {
                    role: Role::Inhaber,
                    card_open: true
                }
            )
            .contains(&Action::Diagnosis)
        );
    }

    #[test]
    fn roles_limit_actions() {
        let ctx = Context {
            role: Role::Empfang,
            card_open: true,
        };
        let offered = matching("", ctx);
        assert!(offered.contains(&Action::NewPatient) && offered.contains(&Action::Lock));
        assert!(!offered.contains(&Action::Fulltext) && !offered.contains(&Action::Diagnosis));
        assert!(
            !offered.contains(&Action::RecordServices) && !offered.contains(&Action::OpenInvoices)
        );
        assert!(
            !offered.contains(&Action::Backup)
                && !offered.contains(&Action::RetentionReview)
                && !offered.contains(&Action::AccessLog)
        );
    }

    #[test]
    fn every_action_shortcut_is_documented() {
        for a in Action::ALL {
            let s = a.shortcut();
            assert!(
                s.is_empty() || SHORTCUTS.iter().any(|(k, _)| *k == s),
                "{s}"
            );
        }
    }
}
