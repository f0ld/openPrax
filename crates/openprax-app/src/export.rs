//! Karteikarte as PDF (P2-21) and the complete patient export as ZIP
//! (P2-22, P4-19, Art. 15/20 DSGVO).

use jiff::civil::Date;
use jiff::tz::TimeZone;
use openprax_docs::{
    CardDoc, EntryLine, Field, InvoiceLine, PracticeHeader, ServiceLine, SheetLine,
};
use openprax_domain::Cents;
use openprax_domain::patient::{Sex, born};
use openprax_domain::prescription::SheetKind;
use openprax_domain::retention::RetentionState;
use openprax_store::PracticeInfo;
use openprax_store::consents::Consent;
use openprax_store::entries::TimelineEntry;
use openprax_store::export::PatientExport;
use openprax_store::invoices::Invoice;
use openprax_store::patients::PatientRecord;
use openprax_store::prescriptions::Sheet;
use openprax_store::retention::RetentionInfo;
use openprax_store::services::PerformedService;

use crate::access::action_label;

fn date(d: Date) -> String {
    d.strftime("%d.%m.%Y").to_string()
}

/// When an entry was documented, as shown. One of which only the day is known
/// stands at noon and is shown without a time: imported, or written on a later
/// day than the one it is about.
#[must_use]
pub fn entry_time(e: &TimelineEntry) -> String {
    const DAY: &str = "%F";
    if e.imported_from.is_some() || local(&e.recorded_at, DAY) != local(&e.created_at, DAY) {
        time_of(&e.created_at)
    } else {
        local(&e.created_at, "%d.%m.%Y %H:%M")
    }
}

/// The same for a time alone.
#[must_use]
pub fn time_of(created_at: &str) -> String {
    let day_only = local(created_at, "%T%.f") == "12:00:00";
    let format = if day_only {
        "%d.%m.%Y"
    } else {
        "%d.%m.%Y %H:%M"
    };
    local(created_at, format)
}

/// A stored UTC timestamp in local time, or the raw text if unparsable.
pub(crate) fn local(ts: &str, fmt: &str) -> String {
    ts.parse::<jiff::Timestamp>().map_or_else(
        |_| ts.to_owned(),
        |t| t.to_zoned(TimeZone::system()).strftime(fmt).to_string(),
    )
}

fn sex_label(s: Sex) -> &'static str {
    match s {
        Sex::Unbekannt => "",
        Sex::Weiblich => "weiblich",
        Sex::Maennlich => "männlich",
        Sex::Divers => "divers",
        Sex::OhneAngabe => "ohne Angabe",
    }
}

/// Treatment and retention status in one line.
pub(crate) fn retention_status(r: &RetentionInfo, today: Date) -> String {
    let end = r.treatment_end.map(date).unwrap_or_default();
    let until = r
        .retain_until
        .map(|d| {
            let extended = if r.is_extended() {
                " (verlängert)"
            } else {
                ""
            };
            format!(", aufzubewahren bis {}{extended}", date(d))
        })
        .unwrap_or_default();
    let blocked = if r.blocked { "Gesperrt · " } else { "" };
    match r.state(today) {
        RetentionState::Aktiv => "In Behandlung".into(),
        RetentionState::Gesperrt if r.treatment_end.is_none() => "Gesperrt".into(),
        RetentionState::Abgeschlossen | RetentionState::Gesperrt => {
            format!("{blocked}Abgeschlossen am {end}{until}")
        }
        RetentionState::Loeschbar => {
            format!("{blocked}Abgeschlossen am {end}{until} (Frist abgelaufen)")
        }
        RetentionState::Geloescht => "Gelöscht".into(),
    }
}

/// What else to know about an entry: taken over from another program, written
/// on a later day than the one it is about, corrected later. Empty for an
/// ordinary entry.
#[must_use]
pub fn entry_note(e: &TimelineEntry) -> String {
    const DAY: &str = "%d.%m.%Y";
    let imported = e
        .imported_from
        .as_deref()
        .map(|source| format!("importiert aus {source}"));
    let written = local(&e.recorded_at, DAY);
    let later = (imported.is_none() && written != local(&e.created_at, DAY))
        .then(|| format!("eingetragen am {written}"));
    let changed = e.changed_at.as_deref().map(|c| {
        format!(
            "geändert am {} (Version {})",
            local(c, "%d.%m.%Y %H:%M"),
            e.version
        )
    });
    imported
        .into_iter()
        .chain(later)
        .chain(changed)
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(crate) struct CardParts<'a> {
    pub practice: &'a PracticeInfo,
    pub record: &'a PatientRecord,
    pub retention: &'a RetentionInfo,
    pub consents: &'a [Consent],
    pub entries: &'a [TimelineEntry],
    /// Newest first, like services and invoices.
    pub sheets: &'a [Sheet],
    /// Empty if they are not wanted.
    pub services: &'a [PerformedService],
    pub invoices: &'a [Invoice],
    pub printed_by: &'a str,
    pub now: jiff::Zoned,
    /// Newest audit hash at the time of printing.
    pub chain_head: Option<openprax_store::audit::Hash>,
}

/// Labelled master-data lines; empty values are left out.
fn master_fields(p: &CardParts<'_>) -> Vec<Field> {
    let d = &p.record.data;
    let address = [
        d.street.clone(),
        format!("{} {}", d.postcode, d.city).trim().to_owned(),
        if d.country.is_empty() || d.country == "DE" {
            String::new()
        } else {
            d.country.clone()
        },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(", ");
    let insurance = if d.insurer.is_empty() {
        d.insurance_kind.label().to_owned()
    } else {
        format!("{}, {}", d.insurance_kind.label(), d.insurer)
    };
    [
        ("Anschrift", address),
        ("Telefon", d.phone.clone()),
        ("E-Mail", d.email.clone()),
        ("Versicherung", insurance),
        ("Notiz", d.notes.clone()),
        (
            "Stand",
            format!(
                "Version {}, {}",
                p.record.version,
                local(&p.record.valid_from, "%d.%m.%Y")
            ),
        ),
    ]
    .into_iter()
    .filter(|(_, v)| !v.is_empty())
    .map(|(label, value)| Field {
        label: label.into(),
        value,
    })
    .collect()
}

/// Prescriptions and recommendations, oldest first like the entries. The texts
/// stand in the entry that belongs to each.
fn sheet_lines(sheets: &[Sheet]) -> Vec<SheetLine> {
    sheets
        .iter()
        .rev()
        .map(|s| SheetLine {
            day: date(s.issued_on),
            kind: s.kind.label().into(),
            items: s
                .items
                .iter()
                .map(|i| match i.quantity {
                    Some(n) => format!("{n} x {}", i.title()),
                    None => i.title(),
                })
                .collect::<Vec<_>>()
                .join("; "),
            state: s
                .withdrawn
                .as_ref()
                .map(|w| {
                    let day = local(&w.at, "%d.%m.%Y");
                    format!("Zurückgezogen am {day}: {}", w.reason)
                })
                .unwrap_or_default(),
        })
        .collect()
}

/// Services and invoices, oldest first like the entries.
fn billing_lines(p: &CardParts<'_>) -> (Vec<ServiceLine>, Vec<InvoiceLine>) {
    let mut done: Vec<_> = p.services.iter().filter(|s| !s.withdrawn).collect();
    done.sort_by_key(|s| s.data.day);
    let services = done
        .into_iter()
        .map(|s| ServiceLine {
            day: date(s.data.day),
            number: s.data.number.clone(),
            title: if s.data.by_analogy {
                format!("{} (analog berechnet)", s.data.title)
            } else {
                s.data.title.clone()
            },
            quantity: s.data.quantity,
            amount: s.data.amount().to_string(),
            invoice: s.invoice.map(|n| n.to_string()).unwrap_or_default(),
        })
        .collect();
    let invoices = p
        .invoices
        .iter()
        .rev()
        .map(|i| InvoiceLine {
            number: i.number.to_string(),
            date: date(i.issued_on),
            recipient: i.recipient.clone(),
            amount: i.gross.to_string(),
            paid: if i.cancels.is_some() && i.paid == Cents::ZERO {
                String::new()
            } else {
                i.paid.to_string()
            },
            state: i.cancels.map_or_else(
                || i.state(p.now.date()).label().to_owned(),
                |n| format!("Storno zu {n}"),
            ),
        })
        .collect();
    (services, invoices)
}

pub(crate) fn card_doc(p: &CardParts<'_>) -> CardDoc {
    let d = &p.record.data;
    let today = p.now.date();
    let mut facts = vec![born(d.birth_date)];
    facts.extend(d.age_on(today).map(|age| format!("{age} Jahre")));
    facts.push(format!("Nr. {}", p.record.patient_no));
    if d.sex != Sex::Unbekannt {
        facts.push(sex_label(d.sex).to_owned());
    }
    let master = master_fields(p);
    let consents = p
        .consents
        .iter()
        .map(|c| {
            let revoked = c
                .revoked_at
                .map(|r| format!(", widerrufen am {}", date(r)))
                .unwrap_or_default();
            format!(
                "{}: {} {}{revoked}",
                c.kind.label(),
                c.kind.date_label(),
                date(c.granted_at)
            )
        })
        .collect();
    let entries = p
        .entries
        .iter()
        .map(|e| EntryLine {
            date: entry_time(e),
            kind: e.kind.label().into(),
            author: e.author_name.clone(),
            body: e.body.clone(),
            note: entry_note(e),
        })
        .collect();
    let (services, invoices) = billing_lines(p);
    CardDoc {
        practice: PracticeHeader {
            name: p.practice.name.clone(),
            owner: p.practice.owner.clone(),
            address: p.practice.address.clone(),
        },
        patient_name: d.display_name(),
        patient_facts: facts.join(" · "),
        warnings: d.warnings.clone(),
        master,
        status: retention_status(p.retention, today),
        consents,
        entries,
        sheets: sheet_lines(p.sheets),
        services,
        invoices,
        printed: format!(
            "Gedruckt am {} von {}",
            p.now.strftime("%d.%m.%Y, %H:%M Uhr"),
            p.printed_by
        ),
        chain_head: p.chain_head.map(hex::encode).unwrap_or_default(),
        chain_head_at: p.now.strftime("%d.%m.%Y, %H:%M Uhr").to_string(),
    }
}

/// The published schema of `patient.json`, also put into every export.
pub const EXPORT_SCHEMA: &str = include_str!("../../../schema/patient-export-v5.json");

const README: &str = "Datenauskunft aus openPrax (Art. 15 DSGVO)

Diese Datei enthält alle Daten, die in der Praxis zu dieser Person
gespeichert sind:

- karteikarte.pdf: die Karteikarte zum Lesen und Ausdrucken, jeweils in der
  aktuellen Fassung der Einträge, mit Leistungen und Rechnungen.
- anhaenge/: alle Dateien (Befunde, Scans, Dokumente) im Original.
- rechnungen/: alle Rechnungen, Stornorechnungen und Mahnungen, so wie sie
  ausgestellt wurden.
- rezepte/: alle Rezepte und Empfehlungen, so wie sie ausgestellt wurden.
- patient.json: alle gespeicherten Daten maschinenlesbar, einschließlich
  aller früheren Fassungen von Stammdaten, Einträgen und Leistungen
  (Änderungen werden in openPrax nie überschrieben, sondern als neue Fassung
  gespeichert), der Zahlungen, der noch nicht gelöschten Termine und
  unfertiger Entwürfe. Unter \"access\" steht, wann die Akte geöffnet oder
  exportiert wurde. Der Aufbau ist in schema/patient-export-v5.json
  beschrieben (JSON Schema).

Nicht jede Datei kommt immer vor: Ohne Rechnungen fehlt zum Beispiel der
Ordner rechnungen/.

Diese Datei ist NICHT verschlüsselt. Bitte nur auf sicherem Weg weitergeben.
";

/// A file name safe inside a ZIP on every system.
fn zip_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.');
    if trimmed.is_empty() {
        "datei".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Gives every file its path in the archive and the accesses a readable
/// label.
pub(crate) fn complete(export: &mut PatientExport) {
    let width = export.attachments.len().to_string().len().max(2);
    for (i, a) in export.attachments.iter_mut().enumerate() {
        a.file = format!("anhaenge/{:0width$}-{}", i + 1, zip_name(&a.filename));
    }
    for i in &mut export.invoices {
        let kind = if i.cancels.is_some() {
            "Stornorechnung"
        } else {
            "Rechnung"
        };
        i.file = format!("rechnungen/{}-{kind}.pdf", i.number);
        for r in &mut i.reminders {
            let kind = match r.level {
                1 => "Zahlungserinnerung",
                2 => "Mahnung",
                _ => "Letzte-Mahnung",
            };
            r.file = format!("rechnungen/{}-{kind}.pdf", i.number);
        }
    }
    let width = export.prescriptions.len().to_string().len().max(2);
    for (i, s) in export.prescriptions.iter_mut().enumerate() {
        let kind = SheetKind::from_code(&s.kind).map_or("Blatt", SheetKind::label);
        s.file = format!("rezepte/{:0width$}-{}-{kind}.pdf", i + 1, s.issued_on);
    }
    for a in &mut export.access {
        a.action = action_label(&a.action);
    }
}

/// Writes the export archive. `files` are the decrypted attachments, invoices,
/// reminders and prescriptions with their paths.
pub(crate) fn write_zip(
    out: impl std::io::Write + std::io::Seek,
    export: &PatientExport,
    pdf: &[u8],
    files: &[(String, Vec<u8>)],
) -> zip::result::ZipResult<()> {
    use std::io::Write as _;
    let now = jiff::Zoned::now();
    let stamp = zip::DateTime::from_date_and_time(
        u16::try_from(now.year()).unwrap_or(1980),
        u8::try_from(now.month()).unwrap_or(1),
        u8::try_from(now.day()).unwrap_or(1),
        u8::try_from(now.hour()).unwrap_or(0),
        u8::try_from(now.minute()).unwrap_or(0),
        u8::try_from(now.second()).unwrap_or(0),
    )
    .unwrap_or_default();
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(stamp);
    let mut z = zip::ZipWriter::new(out);
    z.start_file("LIESMICH.txt", opts)?;
    z.write_all(README.as_bytes())?;
    z.start_file("karteikarte.pdf", opts)?;
    z.write_all(pdf)?;
    z.start_file("patient.json", opts)?;
    z.write_all(&serde_json::to_vec_pretty(export).map_err(std::io::Error::other)?)?;
    z.start_file("schema/patient-export-v5.json", opts)?;
    z.write_all(EXPORT_SCHEMA.as_bytes())?;
    for (path, data) in files {
        z.start_file(path.as_str(), opts)?;
        z.write_all(data)?;
    }
    z.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use openprax_domain::Role;
    use openprax_domain::billing::{PaymentWay, VatKind};
    use openprax_domain::prescription::{SheetDraft, SheetItem};
    use openprax_domain::product::Supply;
    use openprax_store::invoices::{Closing, NewPayment};
    use openprax_store::retention::today;
    use serde_json::Value;

    use super::*;
    use crate::billing::tests::{KDF, issue, old_invoice, service, setup};
    use crate::prescriptions::tests::{data as product, setup as with_phone};
    use crate::{AppError, Session};

    struct Archive(zip::ZipArchive<std::fs::File>);

    impl Archive {
        fn names(&self) -> BTreeSet<String> {
            self.0
                .file_names()
                .map(|n| n.unwrap().into_owned())
                .collect()
        }

        fn read(&mut self, name: &str) -> Vec<u8> {
            let mut buf = Vec::new();
            std::io::Read::read_to_end(&mut self.0.by_name(name).unwrap(), &mut buf).unwrap();
            buf
        }

        /// `patient.json`, checked against the published schema.
        fn json(&mut self) -> Value {
            let json = serde_json::from_slice(&self.read("patient.json")).unwrap();
            let schema = serde_json::from_str(EXPORT_SCHEMA).unwrap();
            let errors: Vec<String> = jsonschema::validator_for(&schema)
                .unwrap()
                .iter_errors(&json)
                .map(|e| format!("{}: {e}", e.instance_path()))
                .collect();
            assert!(errors.is_empty(), "{errors:#?}");
            json
        }
    }

    fn export(s: &mut Session, p: openprax_domain::PatientId, dest: &std::path::Path) -> Archive {
        s.export_patient(p, dest).unwrap();
        Archive(zip::ZipArchive::new(std::fs::File::open(dest).unwrap()).unwrap())
    }

    /// P4-19: everything billing knows about a patient is in the answer to a
    /// request under Art. 15, with every version and every document.
    #[test]
    fn art15_export_contains_services_invoices_payments_and_drafts() {
        let (tmp, _dir, mut s, patient) = setup();
        let treatment = service("Neuraltherapie", 4_000, VatKind::Healing);
        s.record_services(
            patient,
            &[treatment.clone(), service("Irrtum", 100, VatKind::Healing)],
        )
        .unwrap();
        let recorded = s.performed_services(patient).unwrap();
        let mut changed = treatment;
        changed.fee = Cents(4_500);
        changed.by_analogy = true;
        s.change_service(&recorded[0].id, &changed, false).unwrap();
        s.change_service(&recorded[1].id, &recorded[1].data, true)
            .unwrap();

        // Dates of invoices never go back, so the overdue one comes first.
        let overdue = old_invoice(&mut s, patient, 60, 2_600);
        // One is paid by someone else and then cancelled …
        let first = issue(&mut s, patient);
        let paid = NewPayment {
            day: today(),
            amount: first.gross,
            way: PaymentWay::Transfer,
            reference: "Bernd Müller, Rechnung".into(),
            bank_key: "geheim".into(),
        };
        s.add_payment(&first.id, &paid).unwrap();
        let payment = s.invoice(&first.id).unwrap().payments[0].id.clone();
        s.reverse_payment(&payment).unwrap();
        let storno = s.cancel_invoice(&first.id, false).unwrap();
        // … the overdue one reminded of and given up.
        let due = today() + jiff::Span::new().days(14);
        s.remind(&overdue, due, Cents::ZERO, Cents::ZERO).unwrap();
        s.set_closing(&overdue, Some(&Closing::Waived("Härtefall".into())))
            .unwrap();
        // Unfinished work.
        let open = [service("Beratung", 2_600, VatKind::Healing)];
        s.record_services_from(patient, &open, Some(&crate::FeeList::Beihilfe))
            .unwrap();
        let draft = s.invoice_proposal(patient).unwrap().draft;
        s.save_invoice_draft(patient, &draft).unwrap();
        let draft = openprax_domain::entry::EntryDraft {
            text: "B: noch nicht".into(),
            at: None,
        };
        s.save_draft(patient, &draft).unwrap();

        let numbers = [
            first.number,
            storno.number,
            s.invoice(&overdue).unwrap().invoice.number,
        ];
        let mut zip = export(&mut s, patient, &tmp.path().join("auskunft.zip"));
        let documents: BTreeSet<String> = zip
            .names()
            .into_iter()
            .filter(|n| n.starts_with("rechnungen/"))
            .collect();
        let expected = [
            format!("rechnungen/{}-Rechnung.pdf", numbers[0]),
            format!("rechnungen/{}-Stornorechnung.pdf", numbers[1]),
            format!("rechnungen/{}-Rechnung.pdf", numbers[2]),
            format!("rechnungen/{}-Zahlungserinnerung.pdf", numbers[2]),
        ];
        assert_eq!(documents, expected.iter().cloned().collect());
        assert_eq!(
            zip.read(&expected[0]),
            s.invoice_document(&first.id).unwrap(),
            "the file that was issued"
        );
        assert!(zip.read("karteikarte.pdf").starts_with(b"%PDF-"));

        let json = zip.json();
        assert_eq!(json["patient"]["fee_list"], "Beihilfe des Bundes");
        let services = json["services"].as_array().unwrap();
        assert_eq!(services.len(), 4);
        assert_eq!(services[0]["versions"][0]["fee_cents"], 4_000);
        assert_eq!(services[0]["versions"][1]["fee_cents"], 4_500);
        assert_eq!(services[1]["versions"][1]["withdrawn"], true);

        let invoices = json["invoices"].as_array().unwrap();
        assert_eq!(invoices.len(), 3);
        // By number: early in January the older one is from the year before.
        let by_number = |n: openprax_domain::billing::InvoiceNumber| {
            let n = n.to_string();
            invoices.iter().find(|i| i["number"] == n.as_str()).unwrap()
        };
        let [first, storno, overdue] = numbers.map(by_number);
        assert_eq!(
            first["recipient"],
            serde_json::json!(["Anna Müller", "Rosenweg 12", "12345 Musterstadt"])
        );
        assert_eq!(first["lines"][0]["service_id"], services[0]["id"]);
        let payments = first["payments"].as_array().unwrap();
        assert_eq!(payments[0]["reference"], "Bernd Müller, Rechnung");
        assert_eq!(payments[1]["reverses"], payments[0]["id"]);
        assert_eq!(payments[1]["amount_cents"], -4_500);
        assert_eq!(storno["cancels"], first["number"]);
        assert_eq!(storno["gross_cents"], -4_500);
        assert_eq!(overdue["notes"][0]["reason"], "Härtefall");
        assert_eq!(overdue["reminders"][0]["file"], expected[3].as_str());

        let drafts = json["drafts"].as_array().unwrap();
        assert_eq!(drafts[0]["content"], "B: noch nicht");
        assert_eq!(
            drafts[1]["content"]["services"].as_array().unwrap().len(),
            2
        );

        // The hash for the bank statement is only of technical use.
        assert!(!json.to_string().contains("geheim"));
    }

    /// A role without billing hands out the same, but cannot print invoices
    /// with the card.
    #[test]
    fn every_role_exports_the_whole_record() {
        let (tmp, dir, mut s, patient) = setup();
        old_invoice(&mut s, patient, 60, 2_600);
        s.create_user("tom", "Tom", Role::Therapeut, "noch-ein-passwort")
            .unwrap();
        let _ = s.lock();
        let mut tom = Session::unlock_with_kdf(&dir, "tom", "noch-ein-passwort", KDF).unwrap();
        let mut zip = export(&mut tom, patient, &tmp.path().join("tom.zip"));
        assert_eq!(zip.json()["invoices"].as_array().unwrap().len(), 1);
        assert!(matches!(
            tom.card_pdf(patient, true),
            Err(AppError::Forbidden)
        ));
        assert!(tom.card_pdf(patient, false).is_ok());
    }

    /// CJEU C-579/21: when and what for, but not who.
    #[test]
    fn art15_export_lists_accesses_without_names() {
        let (tmp, _dir, mut s, patient) = setup();
        s.set_blocked(patient, true, "Widerspruch").unwrap();
        s.open_patient(patient, Some("Anfrage der Patientin"))
            .unwrap();
        s.set_blocked(patient, false, "").unwrap();
        s.card_pdf(patient, false).unwrap();
        let mut zip = export(&mut s, patient, &tmp.path().join("a.zip"));
        let json = zip.json();
        let access = json["access"].as_array().unwrap();
        let actions: Vec<_> = access
            .iter()
            .map(|a| a["action"].as_str().unwrap())
            .collect();
        assert!(
            actions.contains(&"Gesperrte Akte geöffnet – Grund: Anfrage der Patientin"),
            "{actions:?}"
        );
        assert!(actions.contains(&"Karteikarte als PDF exportiert"));
        assert!(access.iter().all(|a| a.as_object().unwrap().len() == 2));
        assert!(json.get("drafts").is_none(), "absent if there are none");
    }

    #[test]
    fn the_card_shows_what_was_charged() {
        let (_tmp, _dir, mut s, patient) = setup();
        let mut older = service("Beratung", 2_600, VatKind::Healing);
        older.day = today().yesterday().unwrap();
        older.by_analogy = true;
        s.record_services(
            patient,
            &[service("Akupunktur", 4_000, VatKind::Healing), older],
        )
        .unwrap();
        let first = issue(&mut s, patient);
        s.cancel_invoice(&first.id, false).unwrap();
        let record = s.store.patient(patient).unwrap().unwrap();
        let retention = s.store.retention(patient).unwrap().unwrap();
        let filter = openprax_store::invoices::InvoiceFilter {
            patient: Some(patient),
            ..Default::default()
        };
        let doc = card_doc(&CardParts {
            practice: &s.store.practice().unwrap(),
            record: &record,
            retention: &retention,
            consents: &[],
            entries: &[],
            sheets: &[],
            services: &s.store.performed_services(patient).unwrap(),
            invoices: &s.store.invoices(&filter).unwrap(),
            printed_by: "Erika",
            now: jiff::Zoned::now(),
            chain_head: None,
        });
        assert_eq!(doc.services[0].title, "Beratung (analog berechnet)");
        assert_eq!(doc.services[1].title, "Akupunktur");
        assert_eq!(doc.services[1].invoice, "", "free again");
        assert_eq!(doc.invoices[0].state, "Storniert");
        assert_eq!(doc.invoices[1].state, format!("Storno zu {}", first.number));
        assert_eq!(doc.invoices[1].paid, "");
    }
    /// Sheets with everything about them, what was sold, and the unfinished
    /// one.
    #[test]
    fn req_rx_17_art15_export_contains_prescriptions() {
        let (tmp, _dir, mut s, patient) = with_phone();
        let mut data = product("Mittel A", Supply::Free);
        data.maker = "Beispiel GmbH".into();
        let p = s.save_product(None, &data).unwrap();
        let mut draft = SheetDraft {
            kind: SheetKind::Recommendation,
            items: vec![
                SheetItem::from_product(&p.id, p.version, &p.data),
                SheetItem {
                    name: "Kamillentee".into(),
                    ..SheetItem::default()
                },
            ],
            note: "kühl lagern".into(),
            ..SheetDraft::default()
        };
        let preview = s.preview_sheet(patient, &draft).unwrap();
        let first = s.issue_sheet(&preview).unwrap();
        s.withdraw_sheet(&first.id, "falsches Mittel").unwrap();
        draft = s.repeat_sheet(patient, &first.id).unwrap().draft;
        draft.kind = SheetKind::Prescription;
        draft.items[1] = SheetItem {
            name: "Salbe".into(),
            composition: "Stoff X 5,0".into(),
            quantity: Some(1),
            instructions: "abends".into(),
            ..SheetItem::default()
        };
        let preview = s.preview_sheet(patient, &draft).unwrap();
        let second = s.issue_sheet(&preview).unwrap();
        s.save_sheet_draft(patient, &draft).unwrap();
        s.record_services(patient, &[service("Mittel A", 1_290, VatKind::Standard)])
            .unwrap();
        // Selling has no use case yet (P6-15), only its table.
        let sold = s.performed_services(patient).unwrap().remove(0);
        s.store
            .conn()
            .execute_batch(&format!(
                "INSERT INTO performed_product SELECT '{}', '{}', 1, '12A34', '2026-12-24', id \
                 FROM user LIMIT 1",
                sold.id, p.id
            ))
            .unwrap();

        let mut zip = export(&mut s, patient, &tmp.path().join("auskunft.zip"));
        let json = zip.json();
        let sheets = json["prescriptions"].as_array().unwrap();
        assert_eq!(sheets.len(), 2);
        let day = today();
        assert_eq!(sheets[0]["kind"], "recommendation");
        assert_eq!(sheets[0]["issued_on"], day.to_string());
        assert_eq!(sheets[0]["note"], "kühl lagern");
        assert_eq!(sheets[0]["author"], "Erika");
        assert_eq!(sheets[0]["entry_id"], first.entry_id.to_string());
        assert_eq!(sheets[0]["items"][0]["maker"], "Beispiel GmbH");
        assert_eq!(sheets[0]["items"][0]["quantity"], 1);
        assert_eq!(sheets[0]["items"][1]["quantity"], Value::Null);
        assert_eq!(sheets[0]["withdrawn"]["reason"], "falsches Mittel");
        assert_eq!(sheets[1]["withdrawn"], Value::Null);
        assert_eq!(sheets[1]["repeats"], sheets[0]["id"]);
        assert_eq!(sheets[1]["items"][1]["composition"], "Stoff X 5,0");
        for (sheet, name) in [
            (&first, "01-{day}-Empfehlung"),
            (&second, "02-{day}-Privatrezept"),
        ] {
            let file = format!("rezepte/{}.pdf", name.replace("{day}", &day.to_string()));
            assert!(sheets.iter().any(|s| s["file"] == file.as_str()), "{file}");
            assert!(zip.read(&file) == s.sheet_document(&sheet.id).unwrap());
        }
        let product = &json["services"][0]["product"];
        assert_eq!(
            (&product["name"], &product["batch"]),
            (&"Mittel A".into(), &"12A34".into())
        );
        assert_eq!(json["drafts"][0]["kind"], "prescription");
        assert_eq!(json["drafts"][0]["content"]["items"][1]["name"], "Salbe");

        // The practice's own list is not about the patient.
        assert!(!json["prescriptions"].to_string().contains(&p.id));
        let lines = sheet_lines(&s.sheets(patient, None).unwrap());
        assert_eq!(lines[0].items, "1 x Mittel A, Tropfen, 50 ml; Kamillentee");
        let withdrawn = format!("Zurückgezogen am {}: falsches Mittel", date(day));
        assert_eq!(lines[0].state, withdrawn);
        assert_eq!(
            (lines[1].kind.as_str(), lines[1].state.as_str()),
            ("Privatrezept", "")
        );
    }
}
