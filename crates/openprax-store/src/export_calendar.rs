//! The appointments in the export of a record (P5-22, Art. 15 DSGVO): every
//! stored version, also of those booked by mistake, and what was noted before
//! the person had a record.

use rusqlite::Connection;
use serde::Serialize;

use crate::StoreError;
use crate::export::rows;

#[derive(Debug, Clone, Serialize)]
pub struct ExportAppointment {
    pub id: String,
    /// Common to those booked together.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    pub versions: Vec<ExportAppointmentVersion>,
}

/// Day and time are those on the clock of the practice.
#[derive(Debug, Clone, Serialize)]
pub struct ExportAppointmentVersion {
    pub version: u32,
    pub valid_from: String,
    pub author: String,
    pub day: String,
    pub start: String,
    pub minutes: u32,
    pub practitioner: String,
    pub room: Option<String>,
    pub title: String,
    pub note: String,
    pub state: String,
    /// When the patient cancelled, as the practice noted it.
    pub cancelled_at: Option<String>,
    pub kept_for_claim: bool,
    /// Name and phone from before there was a record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contact: Option<ExportContact>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportContact {
    pub name: String,
    pub phone: String,
}

pub(crate) fn appointments(
    conn: &Connection,
    patient: &str,
) -> Result<Vec<ExportAppointment>, StoreError> {
    let all = rows(
        conn,
        "SELECT v.appointment_id, v.series_id, v.version, v.valid_from, u.display_name, v.day, \
                printf('%02d:%02d', v.start_min / 60, v.start_min % 60), v.duration_min, p.name, \
                r.name, v.title, v.note, v.status, v.notice_at, v.hold, k.name, k.phone \
         FROM appointment_version v JOIN user u ON u.id = v.author_id \
         JOIN calendar_resource p ON p.id = v.person_id \
         LEFT JOIN calendar_resource r ON r.id = v.room_id \
         LEFT JOIN appointment_contact k ON k.id = v.contact_id \
         WHERE v.appointment_id IN \
           (SELECT appointment_id FROM appointment_version WHERE patient_id = ?1) \
         ORDER BY v.appointment_id, v.version",
        [patient],
        |r| {
            let contact = r.get::<_, Option<String>>(15)?;
            let phone = r.get::<_, Option<String>>(16)?;
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                ExportAppointmentVersion {
                    version: r.get(2)?,
                    valid_from: r.get(3)?,
                    author: r.get(4)?,
                    day: r.get(5)?,
                    start: r.get(6)?,
                    minutes: r.get(7)?,
                    practitioner: r.get(8)?,
                    room: r.get(9)?,
                    title: r.get(10)?,
                    note: r.get(11)?,
                    state: r.get(12)?,
                    cancelled_at: r.get(13)?,
                    kept_for_claim: r.get(14)?,
                    contact: contact
                        .zip(phone)
                        .map(|(name, phone)| ExportContact { name, phone }),
                },
            ))
        },
    )?;
    let mut out: Vec<ExportAppointment> = Vec::new();
    for (id, series, version) in all {
        match out.last_mut() {
            Some(a) if a.id == id => a.versions.push(version),
            _ => out.push(ExportAppointment {
                id,
                series,
                versions: vec![version],
            }),
        }
    }
    let day = |a: &ExportAppointment| {
        a.versions
            .last()
            .map(|v| (v.day.clone(), v.start.clone(), a.id.clone()))
    };
    out.sort_by_key(day);
    Ok(out)
}
