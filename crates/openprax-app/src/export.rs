//! Karteikarte as PDF (P2-21). Formats the record for `openprax-docs`.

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
        .map(|d| format!(", aufzubewahren bis {}", date(d)))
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

pub(crate) struct CardParts<'a> {
    pub practice: &'a PracticeInfo,
    pub record: &'a PatientRecord,
    pub retention: &'a RetentionInfo,
    pub consents: &'a [Consent],
    pub entries: &'a [TimelineEntry],
    pub printed_by: &'a str,
    pub now: jiff::Zoned,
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
                "{}: erteilt am {}{revoked}",
                c.kind.label(),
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
            note: e
                .changed_at
                .as_deref()
                .map(|c| {
                    format!(
                        "geändert am {} (Version {})",
                        local(c, "%d.%m.%Y %H:%M"),
                        e.version
                    )
                })
                .unwrap_or_default(),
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
    }
}
