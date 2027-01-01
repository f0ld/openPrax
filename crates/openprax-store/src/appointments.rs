//! Appointments, persons without a record, and the automatic deletion of both
//! (P5-04, P5-07, P5-09, ADR-012).
//!
//! An appointment is never changed: a new version is written, and the newest
//! counts. The history lives no longer than the appointment itself, which is
//! deleted some months after its day. It is not part of the treatment record
//! (section 3.2 of the specification), so it does not move the deadline of the
//! record either.

use std::collections::HashMap;

use jiff::Timestamp;
use jiff::civil::Date;
use openprax_domain::calendar::{AppointmentState, MAX_SERIES, TimeRange};
use openprax_domain::planning::Booking;
use openprax_domain::{PatientId, UserId};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::audit::{self, Op};
use crate::services::{bad_column, date_at, invalid};
use crate::{Store, StoreError, now};

/// Longest organisational note (assumption A-34).
pub const MAX_NOTE_LEN: usize = 200;
const MAX_TITLE_LEN: usize = 100;
const MAX_NAME_LEN: usize = 100;
const MAX_PHONE_LEN: usize = 40;

/// What the user enters about an appointment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppointmentData {
    /// The practitioner.
    pub person: String,
    pub room: Option<String>,
    pub day: Date,
    pub time: TimeRange,
    pub type_id: Option<String>,
    /// Name of the type when it was booked, or of a blocked time.
    pub title: String,
    /// Organisational only, nothing about health.
    pub note: String,
}

/// Name and phone of someone without a record, and nothing else (REQ-CAL-8).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContactData {
    pub name: String,
    pub phone: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub id: String,
    pub data: ContactData,
}

/// Someone without a record, with everything that is stored about them besides
/// their appointments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactRecord {
    pub data: ContactData,
    /// Who entered it last, and when.
    pub author: String,
    pub changed_at: String,
}

/// The patient of an appointment, for lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppointmentPatient {
    pub id: PatientId,
    /// The record is blocked: the name must not be shown (REQ-CAL-10).
    pub blocked: bool,
    pub patient_no: u32,
    pub display_name: String,
    pub birth_date: Option<Date>,
}

/// Whom the time is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attendee {
    /// Nobody: blocked time („Sperrzeit“).
    Nobody,
    Patient(AppointmentPatient),
    Contact(Contact),
}

/// Whom to book for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewAttendee {
    Nobody,
    Patient(PatientId),
    /// Someone who already has another appointment.
    Contact(String),
    NewContact(ContactData),
}

/// One version of an appointment; the newest one unless said otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appointment {
    pub id: String,
    pub version: u32,
    /// Common to those booked together.
    pub series: Option<String>,
    pub attendee: Attendee,
    pub data: AppointmentData,
    pub state: AppointmentState,
    /// When the patient cancelled, as the user says.
    pub cancelled_at: Option<Timestamp>,
    /// Kept for a claim, not deleted with the others.
    pub held: bool,
    /// Who wrote this version, and when.
    pub author: String,
    pub changed_at: String,
}

/// How many appointments there are on a day, without names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayCount {
    pub day: Date,
    pub appointments: u32,
}

/// What the automatic deletion removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CleanUpReport {
    pub appointments: usize,
    pub contacts: usize,
    pub absences: usize,
    pub work_hours: usize,
}

fn shorter_than(text: &str, max: usize, what: &str) -> Result<(), StoreError> {
    if text.chars().count() > max {
        return Err(invalid(format!(
            "{what} ist zu lang (höchstens {max} Zeichen)."
        )));
    }
    Ok(())
}

impl AppointmentData {
    fn checked(&self) -> Result<Self, StoreError> {
        let data = Self {
            title: self.title.trim().to_owned(),
            note: self.note.trim().to_owned(),
            ..self.clone()
        };
        shorter_than(&data.title, MAX_TITLE_LEN, "Die Bezeichnung")?;
        shorter_than(&data.note, MAX_NOTE_LEN, "Die Notiz")?;
        Ok(data)
    }
}

impl ContactData {
    fn checked(&self) -> Result<Self, StoreError> {
        let data = Self {
            name: self.name.trim().to_owned(),
            phone: self.phone.trim().to_owned(),
        };
        if data.name.is_empty() {
            return Err(invalid("Bitte einen Namen angeben."));
        }
        shorter_than(&data.name, MAX_NAME_LEN, "Der Name")?;
        shorter_than(&data.phone, MAX_PHONE_LEN, "Die Telefonnummer")?;
        Ok(data)
    }
}

const APPOINTMENT: &str = "SELECT v.appointment_id, v.version, v.series_id, v.person_id, v.room_id, \
     v.day, v.start_min, v.duration_min, v.type_id, v.title, v.note, v.status, v.notice_at, v.hold, \
     u.display_name, v.valid_from, v.patient_id, coalesce(c.hidden, 1), c.patient_no, \
     c.display_name, c.birth_date, v.contact_id, k.name, k.phone \
     FROM appointment_version v JOIN user u ON u.id = v.author_id \
     LEFT JOIN patient_current c ON c.patient_id = v.patient_id \
     LEFT JOIN appointment_contact k ON k.id = v.contact_id";

/// Restricts [`APPOINTMENT`] to the version that counts.
const NEWEST: &str = "NOT EXISTS (SELECT 1 FROM appointment_version n \
     WHERE n.appointment_id = v.appointment_id AND n.version > v.version)";

/// The patients with an appointment today or later that was not called off, as
/// a set for a statement. Asked anew each time, so nothing of it is left when
/// the appointments are deleted (REQ-CAL-7).
pub(crate) fn expected_patients(today: Date) -> String {
    format!(
        "(SELECT v.patient_id FROM appointment_version v WHERE v.day >= '{today}' \
         AND v.patient_id IS NOT NULL AND v.status IN ('planned', 'arrived', 'done') AND {NEWEST})"
    )
}

/// Restricts [`APPOINTMENT`] to those before a day that nobody said anything
/// about, and those that are done without a service on their day.
const UNFINISHED: &str = "v.day < ?1 AND (v.contact_id IS NOT NULL OR c.hidden = 0) \
     AND (v.status IN ('planned', 'arrived') OR (v.status = 'done' AND NOT EXISTS \
       (SELECT 1 FROM performed_service p \
        JOIN performed_service_version w ON w.performed_id = p.id \
        WHERE p.patient_id = v.patient_id AND w.day = v.day AND w.withdrawn = 0 \
        AND NOT EXISTS (SELECT 1 FROM performed_service_version x \
          WHERE x.performed_id = w.performed_id AND x.version > w.version))))";

/// What [`Store::each_unfinished`] says of an appointment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnfinishedRow {
    pub person: String,
    pub day: Date,
    /// Done, but without a service; otherwise nobody said anything about it.
    pub done: bool,
    /// `None` is somebody without a record.
    pub patient: Option<PatientId>,
}

fn unknown(column: usize, what: &str) -> rusqlite::Error {
    bad_column(column, std::io::Error::other(what.to_owned()))
}

fn time_at(r: &Row<'_>, column: usize) -> rusqlite::Result<TimeRange> {
    TimeRange::lasting(r.get(column)?, r.get(column + 1)?).ok_or_else(|| unknown(column, "time"))
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<Appointment> {
    let state: String = r.get(11)?;
    let cancelled_at: Option<String> = r.get(12)?;
    let patient: Option<String> = r.get(16)?;
    let contact: Option<String> = r.get(21)?;
    let attendee = match (patient, contact) {
        (Some(id), _) => Attendee::Patient(AppointmentPatient {
            id: id.parse().map_err(|e| bad_column(16, e))?,
            blocked: r.get(17)?,
            patient_no: r.get::<_, Option<u32>>(18)?.unwrap_or_default(),
            display_name: r.get::<_, Option<String>>(19)?.unwrap_or_default(),
            birth_date: r
                .get::<_, Option<String>>(20)?
                .map(|d| d.parse().map_err(|e| bad_column(20, e)))
                .transpose()?,
        }),
        (None, Some(id)) => Attendee::Contact(Contact {
            id,
            data: ContactData {
                name: r.get(22)?,
                phone: r.get(23)?,
            },
        }),
        (None, None) => Attendee::Nobody,
    };
    Ok(Appointment {
        id: r.get(0)?,
        version: r.get(1)?,
        series: r.get(2)?,
        attendee,
        data: AppointmentData {
            person: r.get(3)?,
            room: r.get(4)?,
            day: date_at(r, 5)?,
            time: time_at(r, 6)?,
            type_id: r.get(8)?,
            title: r.get(9)?,
            note: r.get(10)?,
        },
        state: AppointmentState::from_code(&state).ok_or_else(|| unknown(11, "state"))?,
        cancelled_at: cancelled_at
            .map(|t| t.parse().map_err(|e| bad_column(12, e)))
            .transpose()?,
        held: r.get(13)?,
        author: r.get(14)?,
        changed_at: r.get(15)?,
    })
}

fn list(
    conn: &Connection,
    filter: &str,
    p: impl rusqlite::Params,
) -> Result<Vec<Appointment>, StoreError> {
    let mut stmt = conn.prepare_cached(&format!("{APPOINTMENT} WHERE {filter}"))?;
    Ok(stmt.query_map(p, from_row)?.collect::<Result<_, _>>()?)
}

/// Writes `a` as a version of its own, with its audit event. Author and time
/// of the change are those of now, not those in `a`.
fn insert_version(tx: &Transaction<'_>, actor: UserId, a: &Appointment) -> Result<(), StoreError> {
    let (patient, contact) = match &a.attendee {
        Attendee::Nobody => (None, None),
        Attendee::Patient(p) => (Some(p.id.to_string()), None),
        Attendee::Contact(c) => (None, Some(c.id.as_str())),
    };
    let d = &a.data;
    tx.prepare_cached(
        "INSERT INTO appointment_version (appointment_id, version, series_id, patient_id, \
         contact_id, person_id, room_id, day, start_min, duration_min, type_id, title, note, \
         status, notice_at, hold, valid_from, author_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
    )?
    .execute(params![
        a.id,
        a.version,
        a.series,
        patient,
        contact,
        d.person,
        d.room,
        d.day.to_string(),
        d.time.start(),
        d.time.minutes(),
        d.type_id,
        d.title,
        d.note,
        a.state.code(),
        a.cancelled_at.map(|t| t.to_string()),
        a.held,
        now(),
        actor.to_string()
    ])?;
    let key = format!("{}:{}", a.id, a.version);
    audit::record_row(tx, Some(actor), "appointment_version", &key, Op::Insert)?;
    Ok(())
}

/// A practitioner or room that was chosen now must be in use. One that has been
/// switched off since stays with the appointments it has.
fn check_in_use(tx: &Transaction<'_>, id: &str, before: Option<&str>) -> Result<(), StoreError> {
    if before == Some(id) {
        return Ok(());
    }
    let active: Option<bool> = tx
        .prepare_cached("SELECT active FROM calendar_resource WHERE id = ?1")?
        .query_row([id], |r| r.get(0))
        .optional()?;
    if active == Some(true) {
        Ok(())
    } else {
        Err(invalid(
            "Diese Person oder dieser Raum steht im Kalender nicht mehr zur Auswahl.",
        ))
    }
}

fn check_choice(
    tx: &Transaction<'_>,
    new: &AppointmentData,
    old: Option<&AppointmentData>,
) -> Result<(), StoreError> {
    check_in_use(tx, &new.person, old.map(|o| o.person.as_str()))?;
    if let Some(room) = &new.room {
        check_in_use(tx, room, old.and_then(|o| o.room.as_deref()))?;
    }
    Ok(())
}

fn insert_contact(
    tx: &Transaction<'_>,
    actor: UserId,
    data: &ContactData,
) -> Result<Contact, StoreError> {
    let id = uuid::Uuid::now_v7().to_string();
    tx.execute(
        "INSERT INTO appointment_contact (id, name, phone, updated_at, author_id) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, data.name, data.phone, now(), actor.to_string()],
    )?;
    audit::record_row(tx, Some(actor), "appointment_contact", &id, Op::Insert)?;
    Ok(Contact {
        id,
        data: data.clone(),
    })
}

/// Only the ID matters for writing; the rest is looked up when reading.
fn patient_of(id: PatientId) -> Attendee {
    Attendee::Patient(AppointmentPatient {
        id,
        blocked: false,
        patient_no: 0,
        display_name: String::new(),
        birth_date: None,
    })
}

impl Store {
    /// The appointments of these days (both included) in their order, without
    /// those booked by mistake.
    pub fn appointments(&self, from: Date, to: Date) -> Result<Vec<Appointment>, StoreError> {
        list(
            self.conn(),
            &format!(
                "v.day BETWEEN ?1 AND ?2 AND v.status <> 'withdrawn' AND {NEWEST} \
                 ORDER BY v.day, v.start_min, v.appointment_id"
            ),
            [from.to_string(), to.to_string()],
        )
    }

    /// The time taken on these days (both included), without any name.
    pub fn bookings(&self, from: Date, to: Date) -> Result<Vec<Booking>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT v.appointment_id, v.day, v.start_min, v.duration_min, v.person_id, v.room_id, \
             v.patient_id FROM appointment_version v WHERE v.day BETWEEN ?1 AND ?2 \
             AND v.status IN ('planned', 'arrived', 'done') AND {NEWEST}"
        ))?;
        Ok(stmt
            .query_map([from.to_string(), to.to_string()], |r| {
                Ok(Booking {
                    id: r.get(0)?,
                    day: date_at(r, 1)?,
                    time: time_at(r, 2)?,
                    person: r.get(4)?,
                    room: r.get(5)?,
                    patient: r
                        .get::<_, Option<String>>(6)?
                        .map(|p| p.parse().map_err(|e| bad_column(6, e)))
                        .transpose()?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// How many appointments there are per day; not counted are blocked times
    /// and what was cancelled. Days without any are left out.
    pub fn appointment_counts(&self, from: Date, to: Date) -> Result<Vec<DayCount>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT v.day, count(*) FROM appointment_version v WHERE v.day BETWEEN ?1 AND ?2 \
             AND v.status IN ('planned', 'arrived', 'done', 'missed') \
             AND coalesce(v.patient_id, v.contact_id) IS NOT NULL AND {NEWEST} \
             GROUP BY v.day ORDER BY v.day"
        ))?;
        Ok(stmt
            .query_map([from.to_string(), to.to_string()], |r| {
                Ok(DayCount {
                    day: date_at(r, 0)?,
                    appointments: r.get(1)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// The newest version, also of one booked by mistake.
    pub fn appointment(&self, id: &str) -> Result<Option<Appointment>, StoreError> {
        let mut found = list(
            self.conn(),
            "v.appointment_id = ?1 ORDER BY v.version DESC LIMIT 1",
            [id],
        )?;
        Ok(found.pop())
    }

    /// Every version, oldest first.
    pub fn appointment_history(&self, id: &str) -> Result<Vec<Appointment>, StoreError> {
        list(
            self.conn(),
            "v.appointment_id = ?1 ORDER BY v.version",
            [id],
        )
    }

    /// The appointments of a patient that are not deleted yet, oldest first.
    pub fn patient_appointments(&self, patient: PatientId) -> Result<Vec<Appointment>, StoreError> {
        list(
            self.conn(),
            &format!(
                "v.patient_id = ?1 AND v.status <> 'withdrawn' AND {NEWEST} \
                 ORDER BY v.day, v.start_min, v.appointment_id"
            ),
            [patient.to_string()],
        )
    }

    /// Every appointment of a series, in time, without those booked by mistake.
    pub fn series_appointments(&self, series: &str) -> Result<Vec<Appointment>, StoreError> {
        list(
            self.conn(),
            &format!(
                "v.series_id = ?1 AND v.status <> 'withdrawn' AND {NEWEST} \
                 ORDER BY v.day, v.start_min, v.appointment_id"
            ),
            [series],
        )
    }

    /// Why a record cannot be deleted yet because of its appointments, if so.
    pub fn appointments_keep_record(
        &self,
        patient: PatientId,
        today: Date,
    ) -> Result<Option<&'static str>, StoreError> {
        keeps_record(self.conn(), patient, today)
    }

    /// The appointments of someone without a record, oldest first. Unlike those
    /// of a patient also those booked by mistake: there is no other place that
    /// would show them.
    pub fn contact_appointments(&self, contact: &str) -> Result<Vec<Appointment>, StoreError> {
        list(
            self.conn(),
            &format!(
                "v.contact_id = ?1 AND {NEWEST} ORDER BY v.day, v.start_min, v.appointment_id"
            ),
            [contact],
        )
    }

    /// Appointments before a day that nobody said anything about, and those that
    /// are done without a service on their day; by day and time (REQ-CAL-12).
    /// Blocked records are left out: nothing may be added to them.
    pub fn unfinished_appointments(&self, before: Date) -> Result<Vec<Appointment>, StoreError> {
        list(
            self.conn(),
            &format!("{UNFINISHED} AND {NEWEST} ORDER BY v.day, v.start_min, v.appointment_id"),
            [before.to_string()],
        )
    }

    /// The same ones, for counting: one after the other instead of all at once,
    /// and only what decides whether something is missing. There can be
    /// thousands, and the start page asks after every unlock.
    pub fn each_unfinished(
        &self,
        before: Date,
        mut f: impl FnMut(UnfinishedRow) -> Result<(), StoreError>,
    ) -> Result<(), StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT v.person_id, v.day, v.status, v.patient_id FROM appointment_version v \
             LEFT JOIN patient_current c ON c.patient_id = v.patient_id \
             WHERE {UNFINISHED} AND {NEWEST}"
        ))?;
        let mut rows = stmt.query([before.to_string()])?;
        while let Some(r) = rows.next()? {
            f(UnfinishedRow {
                person: r.get(0)?,
                day: date_at(r, 1)?,
                done: r.get::<_, String>(2)? == "done",
                patient: r
                    .get::<_, Option<String>>(3)?
                    .map(|p| p.parse().map_err(|e| bad_column(3, e)))
                    .transpose()?,
            })?;
        }
        Ok(())
    }

    /// Appointments that the patient missed or cancelled, the newest first,
    /// each with the moment it was booked for this day and time: the write of
    /// the first version of the last run that did not change the day or the
    /// start. Everything comes from two queries, not one per row.
    pub fn missed_appointments(&self) -> Result<Vec<(Appointment, String)>, StoreError> {
        let newest_missed = format!(
            "SELECT v.appointment_id FROM appointment_version v \
             WHERE v.status IN ('missed', 'cancelled_patient') AND {NEWEST}"
        );
        let missed = list(
            self.conn(),
            &format!(
                "v.status IN ('missed', 'cancelled_patient') AND {NEWEST} \
                 ORDER BY v.day DESC, v.start_min DESC, v.appointment_id"
            ),
            [],
        )?;
        let mut booked: HashMap<String, (i64, String, String)> = HashMap::new();
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT h.appointment_id, h.start_min, h.day, h.valid_from \
             FROM appointment_version h WHERE h.appointment_id IN ({newest_missed}) \
             ORDER BY h.appointment_id, h.version"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (id, start, day, at) = row?;
            // A run goes on while day and start stay the same.
            match booked.get_mut(&id) {
                Some(run) if run.0 == start && run.1 == day => {}
                _ => {
                    booked.insert(id, (start, day, at));
                }
            }
        }
        Ok(missed
            .into_iter()
            .filter_map(|a| {
                let at = booked.remove(&a.id)?.2;
                Some((a, at))
            })
            .collect())
    }

    /// Whether the record has an entry of this time, the end excluded.
    pub fn has_entry_between(
        &self,
        patient: PatientId,
        from: Timestamp,
        to: Timestamp,
    ) -> Result<bool, StoreError> {
        // Without the „Z“: „…:00.5Z“ sorts before „…:00Z“.
        let bound = |at: Timestamp| at.to_string().trim_end_matches('Z').to_owned();
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM entry \
                 WHERE patient_id = ?1 AND created_at >= ?2 AND created_at < ?3)",
            )?
            .query_row(params![patient.to_string(), bound(from), bound(to)], |r| {
                r.get(0)
            })?)
    }

    /// Persons without a record who still have appointments, by name.
    pub fn contacts(&self) -> Result<Vec<Contact>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT k.id, k.name, k.phone FROM appointment_contact k \
             WHERE EXISTS (SELECT 1 FROM appointment_version v WHERE v.contact_id = k.id AND {NEWEST}) \
             ORDER BY k.name COLLATE NOCASE, k.id"
        ))?;
        Ok(stmt
            .query_map([], |r| {
                Ok(Contact {
                    id: r.get(0)?,
                    data: ContactData {
                        name: r.get(1)?,
                        phone: r.get(2)?,
                    },
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    pub fn contact(&self, id: &str) -> Result<Option<ContactRecord>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                "SELECT k.name, k.phone, u.display_name, k.updated_at \
                 FROM appointment_contact k JOIN user u ON u.id = k.author_id WHERE k.id = ?1",
                [id],
                |r| {
                    Ok(ContactRecord {
                        data: ContactData {
                            name: r.get(0)?,
                            phone: r.get(1)?,
                        },
                        author: r.get(2)?,
                        changed_at: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// Books appointments, all or none; more than one become a series. Returns
    /// their IDs in the same order.
    pub fn book_appointments(
        &mut self,
        actor: UserId,
        attendee: &NewAttendee,
        appointments: &[AppointmentData],
    ) -> Result<Vec<String>, StoreError> {
        if appointments.is_empty() || appointments.len() > MAX_SERIES {
            return Err(invalid(format!(
                "Auf einmal lassen sich 1 bis {MAX_SERIES} Termine eintragen."
            )));
        }
        let appointments = appointments
            .iter()
            .map(AppointmentData::checked)
            .collect::<Result<Vec<_>, _>>()?;
        let new_contact = match attendee {
            NewAttendee::NewContact(data) => Some(data.checked()?),
            _ => None,
        };
        if let NewAttendee::Patient(id) = attendee {
            self.check_patient(*id)?;
        }
        self.write(Some(actor), |tx| {
            let attendee = match (attendee, &new_contact) {
                (_, Some(data)) => Attendee::Contact(insert_contact(tx, actor, data)?),
                (NewAttendee::Patient(id), _) => patient_of(*id),
                (NewAttendee::Contact(id), _) => Attendee::Contact(
                    contact(tx, id)?.ok_or_else(|| invalid("Person nicht gefunden"))?,
                ),
                _ => Attendee::Nobody,
            };
            let series = (appointments.len() > 1).then(|| uuid::Uuid::now_v7().to_string());
            appointments
                .into_iter()
                .map(|data| {
                    check_choice(tx, &data, None)?;
                    let a = Appointment {
                        id: uuid::Uuid::now_v7().to_string(),
                        version: 1,
                        series: series.clone(),
                        attendee: attendee.clone(),
                        data,
                        state: AppointmentState::Planned,
                        cancelled_at: None,
                        held: false,
                        author: String::new(),
                        changed_at: String::new(),
                    };
                    insert_version(tx, actor, &a)?;
                    Ok(a.id)
                })
                .collect()
        })
    }

    /// Of a deleted record the ID is still there, but nothing can be booked.
    fn check_patient(&self, id: PatientId) -> Result<(), StoreError> {
        match self.patient(id)? {
            Some(_) => Ok(()),
            None => Err(invalid("Patient nicht gefunden")),
        }
    }

    /// Writes changed appointments as new versions, all or none. Each must have
    /// been changed from its newest version. Series and person stay as they are.
    pub fn change_appointments(
        &mut self,
        actor: UserId,
        changed: &[Appointment],
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            for a in changed {
                let old = list(tx, &format!("v.appointment_id = ?1 AND {NEWEST}"), [&a.id])?
                    .pop()
                    .ok_or_else(|| invalid("Termin nicht gefunden"))?;
                if old.version != a.version {
                    return Err(invalid("Der Termin wurde inzwischen geändert."));
                }
                let data = a.data.checked()?;
                check_choice(tx, &data, Some(&old.data))?;
                let next = Appointment {
                    version: old.version + 1,
                    series: old.series,
                    attendee: old.attendee,
                    data,
                    ..a.clone()
                };
                insert_version(tx, actor, &next)?;
            }
            Ok(())
        })
    }

    /// Corrects name or phone of someone without a record.
    pub fn save_contact(
        &mut self,
        actor: UserId,
        id: &str,
        data: &ContactData,
    ) -> Result<(), StoreError> {
        let data = data.checked()?;
        let old = self
            .contact(id)?
            .ok_or_else(|| invalid("Person nicht gefunden"))?;
        if old.data == data {
            return Ok(());
        }
        self.write(Some(actor), |tx| {
            tx.execute(
                "UPDATE appointment_contact SET name = ?2, phone = ?3, updated_at = ?4, \
                 author_id = ?5 WHERE id = ?1",
                params![id, data.name, data.phone, now(), actor.to_string()],
            )?;
            audit::record_row(tx, Some(actor), "appointment_contact", id, Op::Update)?;
            Ok(())
        })
    }

    /// Someone without a record has become a patient: all their appointments
    /// move to the record. Name and phone go with the old versions.
    pub fn contact_to_patient(
        &mut self,
        actor: UserId,
        contact: &str,
        patient: PatientId,
    ) -> Result<usize, StoreError> {
        self.check_patient(patient)?;
        self.write(Some(actor), |tx| {
            let moved = list(tx, &format!("v.contact_id = ?1 AND {NEWEST}"), [contact])?;
            if moved.is_empty() {
                return Err(invalid("Person nicht gefunden"));
            }
            for a in &moved {
                let next = Appointment {
                    version: a.version + 1,
                    attendee: patient_of(patient),
                    ..a.clone()
                };
                insert_version(tx, actor, &next)?;
            }
            Ok(moved.len())
        })
    }

    // --- Automatic deletion (P5-09, REQ-CAL-7) ------------------------------

    /// The day of the last automatic deletion, or the day somebody confirmed.
    pub fn last_clean_up(&self) -> Result<Option<Date>, StoreError> {
        let day: Option<String> = self
            .conn()
            .query_row(
                // `+seq`: otherwise the whole log is read backwards.
                "SELECT row_id FROM audit_event WHERE tbl = ?1 ORDER BY +seq DESC LIMIT 1",
                [audit::CALENDAR_CLEAN_UP],
                |r| r.get(0),
            )
            .optional()?;
        day.map(|d| {
            d.parse()
                .map_err(|e| invalid(format!("Löschlauf des Kalenders: {e}")))
        })
        .transpose()
    }

    /// Notes that the clock was plausible today, without deleting anything.
    /// `actor` is the user who said so.
    pub fn note_clean_up(&mut self, actor: Option<UserId>, today: Date) -> Result<(), StoreError> {
        self.write(actor, |tx| note_clean_up(tx, actor, today))
    }

    /// How many appointments [`Store::clean_up_calendar`] would delete.
    pub fn count_deletable(&self, cutoff: Date, claims: Date) -> Result<usize, StoreError> {
        Ok(deletable(self.conn(), cutoff, claims)?.len())
    }

    /// Deletes for good, in one transaction: appointments before `cutoff` with
    /// all versions, those kept for a claim before `claims`, persons who then
    /// have none left, and absences and working hours nobody needs any more.
    /// What the newest version says counts. The caller has checked the clock.
    pub fn clean_up_calendar(
        &mut self,
        cutoff: Date,
        claims: Date,
        today: Date,
    ) -> Result<CleanUpReport, StoreError> {
        let report = self.write(None, |tx| {
            let ids = deletable(tx, cutoff, claims)?;
            purge_appointments(tx, None, &ids)?;
            let contacts = purge_unused_contacts(tx, None)?;
            let (absences, work_hours) = crate::calendar::purge_outdated(tx, cutoff)?;
            note_clean_up(tx, None, today)?;
            Ok(CleanUpReport {
                appointments: ids.len(),
                contacts,
                absences,
                work_hours,
            })
        })?;
        if report != CleanUpReport::default() {
            // Move the freed (zeroed) pages out of the WAL into the database.
            self.conn()
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
            tracing::info!(
                appointments = report.appointments,
                contacts = report.contacts,
                "Alte Termine gelöscht"
            );
        }
        Ok(report)
    }
}

fn contact(conn: &Connection, id: &str) -> Result<Option<Contact>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT id, name, phone FROM appointment_contact WHERE id = ?1",
            [id],
            |r| {
                Ok(Contact {
                    id: r.get(0)?,
                    data: ContactData {
                        name: r.get(1)?,
                        phone: r.get(2)?,
                    },
                })
            },
        )
        .optional()?)
}

fn note_clean_up(
    tx: &Transaction<'_>,
    actor: Option<UserId>,
    today: Date,
) -> Result<(), StoreError> {
    let payload: &[u8] = if actor.is_some() { b"confirmed" } else { b"" };
    audit::record_system(
        tx,
        actor,
        audit::CALENDAR_CLEAN_UP,
        &today.to_string(),
        payload,
    )?;
    Ok(())
}

fn deletable(conn: &Connection, cutoff: Date, claims: Date) -> Result<Vec<String>, StoreError> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT v.appointment_id FROM appointment_version v \
         WHERE v.day < ?1 AND (v.hold = 0 OR v.day < ?2) AND {NEWEST}"
    ))?;
    Ok(stmt
        .query_map([cutoff.to_string(), claims.to_string()], |r| r.get(0))?
        .collect::<Result<_, _>>()?)
}

/// Deletes appointments with all their versions, one purge event each.
fn purge_appointments(
    tx: &Transaction<'_>,
    actor: Option<UserId>,
    ids: &[String],
) -> Result<(), StoreError> {
    let mut versions =
        tx.prepare("SELECT version FROM appointment_version WHERE appointment_id = ?1")?;
    for id in ids {
        let found: Vec<u32> = versions
            .query_map([id], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        tx.execute("INSERT INTO purge_guard (patient_id) VALUES (?1)", [id])?;
        tx.execute(
            "DELETE FROM appointment_version WHERE appointment_id = ?1",
            [id],
        )?;
        tx.execute("DELETE FROM purge_guard WHERE patient_id = ?1", [id])?;
        for version in found {
            audit::record_purge(tx, actor, "appointment_version", &format!("{id}:{version}"))?;
        }
    }
    Ok(())
}

/// Name and phone go with the last version that refers to them.
fn purge_unused_contacts(tx: &Transaction<'_>, actor: Option<UserId>) -> Result<usize, StoreError> {
    let mut stmt = tx.prepare(
        "DELETE FROM appointment_contact WHERE NOT EXISTS \
         (SELECT 1 FROM appointment_version v WHERE v.contact_id = appointment_contact.id) \
         RETURNING id",
    )?;
    let gone: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for id in &gone {
        audit::record_purge(tx, actor, "appointment_contact", id)?;
    }
    Ok(gone.len())
}

/// Why a record cannot be deleted because of its appointments, if so.
pub(crate) fn keeps_record(
    conn: &Connection,
    patient: PatientId,
    today: Date,
) -> Result<Option<&'static str>, StoreError> {
    let (coming, held): (bool, bool) = conn.query_row(
        &format!(
            "SELECT coalesce(max(v.day >= ?2 AND v.status IN ('planned', 'arrived')), 0), \
                    coalesce(max(v.hold), 0) \
             FROM appointment_version v WHERE v.patient_id = ?1 AND {NEWEST}"
        ),
        params![patient.to_string(), today.to_string()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(if coming {
        Some("Für diese Akte sind noch Termine eingetragen. Bitte die Termine zuerst absagen.")
    } else if held {
        Some(
            "Ein Termin dieser Akte wird für eine Forderung behalten. \
             Bitte das zuerst beim Termin aufheben.",
        )
    } else {
        None
    })
}

/// Part of deleting a record: its remaining appointments, and the contact the
/// patient was before.
pub(crate) fn purge_of_patient(
    tx: &Transaction<'_>,
    actor: UserId,
    patient: PatientId,
) -> Result<(), StoreError> {
    let ids: Vec<String> = tx
        .prepare("SELECT DISTINCT appointment_id FROM appointment_version WHERE patient_id = ?1")?
        .query_map([patient.to_string()], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    purge_appointments(tx, Some(actor), &ids)?;
    purge_unused_contacts(tx, Some(actor))?;
    Ok(())
}
