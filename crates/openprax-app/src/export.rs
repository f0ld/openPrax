//! Karteikarte as PDF (P2-21) and the complete patient export as ZIP
//! (P2-22, Art. 15/20 DSGVO).

use jiff::civil::Date;
use jiff::tz::TimeZone;
use openprax_docs::{CardDoc, EntryLine, Field, PracticeHeader};
use openprax_domain::patient::Sex;
use openprax_domain::retention::RetentionState;
use openprax_store::PracticeInfo;
use openprax_store::consents::Consent;
use openprax_store::entries::TimelineEntry;
use openprax_store::patients::PatientRecord;
use openprax_store::retention::RetentionInfo;

fn date(d: Date) -> String {
    d.strftime("%d.%m.%Y").to_string()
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

/// What else to know about an entry: taken over from another program,
/// corrected later. Empty for an ordinary entry.
#[must_use]
pub fn entry_note(e: &TimelineEntry) -> String {
    let imported = e
        .imported_from
        .as_deref()
        .map(|source| format!("importiert aus {source}"));
    let changed = e.changed_at.as_deref().map(|c| {
        format!(
            "geändert am {} (Version {})",
            local(c, "%d.%m.%Y %H:%M"),
            e.version
        )
    });
    imported
        .into_iter()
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

pub(crate) fn card_doc(p: &CardParts<'_>) -> CardDoc {
    let d = &p.record.data;
    let today = p.now.date();
    let mut facts = vec![
        format!("geb. {}", date(d.birth_date)),
        format!("{} Jahre", d.age_on(today)),
        format!("Nr. {}", p.record.patient_no),
    ];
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
            date: local(&e.created_at, "%d.%m.%Y %H:%M"),
            kind: e.kind.label().into(),
            author: e.author_name.clone(),
            body: e.body.clone(),
            note: entry_note(e),
        })
        .collect();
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
pub const EXPORT_SCHEMA: &str = include_str!("../../../schema/patient-export-v1.json");

const README: &str = "Datenauskunft aus openPrax (Art. 15 DSGVO)

Diese Datei enthält alle Daten, die in der Praxis zu dieser Person
gespeichert sind:

- karteikarte.pdf: die Karteikarte zum Lesen und Ausdrucken, jeweils in der
  aktuellen Fassung der Einträge.
- patient.json: alle gespeicherten Daten maschinenlesbar, einschließlich
  aller früheren Fassungen von Stammdaten und Einträgen (Änderungen werden in
  openPrax nie überschrieben, sondern als neue Fassung gespeichert). Der
  Aufbau ist in schema/patient-export-v1.json beschrieben (JSON Schema).
- anhaenge/: alle Dateien (Befunde, Scans, Dokumente) im Original.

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

/// Writes the export archive. `attachments` are the decrypted files in the
/// order of `export.attachments`; their paths are filled in here.
pub(crate) fn write_zip(
    out: impl std::io::Write + std::io::Seek,
    export: &mut openprax_store::export::PatientExport,
    pdf: &[u8],
    attachments: &[Vec<u8>],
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
    let width = attachments.len().to_string().len().max(2);
    for (i, a) in export.attachments.iter_mut().enumerate() {
        a.file = format!("anhaenge/{:0width$}-{}", i + 1, zip_name(&a.filename));
    }
    let mut z = zip::ZipWriter::new(out);
    z.start_file("LIESMICH.txt", opts)?;
    z.write_all(README.as_bytes())?;
    z.start_file("karteikarte.pdf", opts)?;
    z.write_all(pdf)?;
    z.start_file("patient.json", opts)?;
    z.write_all(&serde_json::to_vec_pretty(&*export).map_err(std::io::Error::other)?)?;
    z.start_file("schema/patient-export-v1.json", opts)?;
    z.write_all(EXPORT_SCHEMA.as_bytes())?;
    for (meta, data) in export.attachments.iter().zip(attachments) {
        z.start_file(meta.file.as_str(), opts)?;
        z.write_all(data)?;
    }
    z.finish()?;
    Ok(())
}
