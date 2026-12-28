//! What the calendar is made of (P5-08): practitioners and rooms, kinds of
//! appointments, working hours and absences. All of it is audited; what refers
//! to days long past is deleted with the old appointments
//! ([`Store::clean_up_calendar`]).

use jiff::civil::{Date, Weekday};
use openprax_domain::UserId;
use openprax_domain::billing::MAX_QUANTITY;
use openprax_domain::calendar::{DAY_MINUTES, MIN_MINUTES, TimeRange};
use openprax_domain::planning::{Absence, WorkHours, WorkSlot, slots_overlap};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::audit::{self, Op};
use crate::services::{bad_column, date_at, invalid};
use crate::{Store, StoreError, now};

const MAX_NAME_LEN: usize = 60;
/// Colours are numbers of a palette that the user interface keeps.
pub const COLOURS: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceKind {
    /// A practitioner.
    Person,
    Room,
}

impl ResourceKind {
    const fn code(self) -> &'static str {
        match self {
            ResourceKind::Person => "person",
            ResourceKind::Room => "room",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceData {
    pub kind: ResourceKind,
    /// The account of a practitioner who has one.
    pub user: Option<UserId>,
    pub name: String,
    pub colour: u8,
    /// Offered for new appointments.
    pub active: bool,
}

/// A practitioner or a room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub id: String,
    pub data: ResourceData,
}

/// A service proposed when an appointment of this type is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeService {
    pub service_id: String,
    pub quantity: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppointmentTypeData {
    pub title: String,
    pub minutes: u16,
    pub colour: u8,
    pub active: bool,
    pub services: Vec<TypeService>,
}

/// „Erstgespräch, 90 Minuten“
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppointmentType {
    pub id: String,
    pub data: AppointmentTypeData,
}

/// An absence that is entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbsenceEntry {
    pub id: String,
    pub absence: Absence,
}

fn checked_name(name: &str) -> Result<String, StoreError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(invalid("Bitte einen Namen angeben."));
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(invalid(format!(
            "Der Name ist zu lang (höchstens {MAX_NAME_LEN} Zeichen)."
        )));
    }
    Ok(name.to_owned())
}

fn check_colour(colour: u8) -> Result<(), StoreError> {
    if colour < COLOURS {
        Ok(())
    } else {
        Err(invalid("Diese Farbe gibt es nicht."))
    }
}

fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn resource_from_row(r: &Row<'_>) -> rusqlite::Result<Resource> {
    let kind: String = r.get(1)?;
    let user: Option<String> = r.get(2)?;
    Ok(Resource {
        id: r.get(0)?,
        data: ResourceData {
            kind: if kind == ResourceKind::Room.code() {
                ResourceKind::Room
            } else {
                ResourceKind::Person
            },
            user: user
                .map(|u| u.parse().map_err(|e| bad_column(2, e)))
                .transpose()?,
            name: r.get(3)?,
            colour: r.get(4)?,
            active: r.get(5)?,
        },
    })
}

fn check_exists(tx: &Transaction<'_>, resource: Option<&str>) -> Result<(), StoreError> {
    let Some(id) = resource else {
        return Ok(());
    };
    let known: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM calendar_resource WHERE id = ?1)",
        [id],
        |r| r.get(0),
    )?;
    if known {
        Ok(())
    } else {
        Err(invalid("Behandelnde Person oder Raum nicht gefunden"))
    }
}

fn type_services(conn: &Connection, id: &str) -> Result<Vec<TypeService>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT service_id, quantity FROM appointment_type_service WHERE type_id = ?1 \
         ORDER BY position",
    )?;
    Ok(stmt
        .query_map([id], |r| {
            Ok(TypeService {
                service_id: r.get(0)?,
                quantity: r.get(1)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

impl AppointmentTypeData {
    fn checked(&self) -> Result<Self, StoreError> {
        let data = Self {
            title: checked_name(&self.title)?,
            ..self.clone()
        };
        check_colour(data.colour)?;
        if !(MIN_MINUTES..=DAY_MINUTES).contains(&data.minutes) {
            return Err(invalid(format!(
                "Ein Termin dauert mindestens {MIN_MINUTES} Minuten und höchstens einen Tag."
            )));
        }
        if data
            .services
            .iter()
            .any(|s| s.quantity == 0 || s.quantity > MAX_QUANTITY)
        {
            return Err(invalid(format!(
                "Die Anzahl muss zwischen 1 und {MAX_QUANTITY} liegen."
            )));
        }
        Ok(data)
    }
}

fn hours_id(
    conn: &Connection,
    resource: Option<&str>,
    valid_from: Date,
) -> Result<Option<String>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT id FROM work_schedule WHERE coalesce(resource_id, '') = ?1 AND valid_from = ?2",
            [resource.unwrap_or_default(), &valid_from.to_string()],
            |r| r.get(0),
        )
        .optional()?)
}

fn purge_hours(tx: &Transaction<'_>, actor: Option<UserId>, id: &str) -> Result<(), StoreError> {
    tx.execute("DELETE FROM work_slot WHERE schedule_id = ?1", [id])?;
    tx.execute("DELETE FROM work_schedule WHERE id = ?1", [id])?;
    audit::record_purge(tx, actor, "work_schedule", id)?;
    Ok(())
}

/// Deletes absences that ended before `cutoff` and hours that a later set
/// replaced by then; returns how many. The set in force on that day stays.
pub(crate) fn purge_outdated(
    tx: &Transaction<'_>,
    cutoff: Date,
) -> Result<(usize, usize), StoreError> {
    let ids = |sql: &str| -> Result<Vec<String>, StoreError> {
        Ok(tx
            .prepare(sql)?
            .query_map([cutoff.to_string()], |r| r.get(0))?
            .collect::<Result<_, _>>()?)
    };
    let absences = ids("SELECT id FROM absence WHERE to_day < ?1")?;
    for id in &absences {
        delete_absence(tx, None, id)?;
    }
    let hours = ids(
        "SELECT s.id FROM work_schedule s WHERE EXISTS (SELECT 1 FROM work_schedule n \
         WHERE n.resource_id IS s.resource_id AND n.valid_from > s.valid_from AND n.valid_from <= ?1)",
    )?;
    for id in &hours {
        purge_hours(tx, None, id)?;
    }
    Ok((absences.len(), hours.len()))
}

fn delete_absence(tx: &Transaction<'_>, actor: Option<UserId>, id: &str) -> Result<(), StoreError> {
    if tx.execute("DELETE FROM absence WHERE id = ?1", [id])? == 0 {
        return Err(invalid("Abwesenheit nicht gefunden"));
    }
    audit::record_purge(tx, actor, "absence", id)?;
    Ok(())
}

impl Store {
    // --- Practitioners and rooms --------------------------------------------

    /// Practitioners and rooms in the order the practice chose.
    pub fn calendar_resources(&self) -> Result<Vec<Resource>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT id, kind, user_id, name, colour, active FROM calendar_resource \
             ORDER BY kind, position, id",
        )?;
        Ok(stmt
            .query_map([], resource_from_row)?
            .collect::<Result<_, _>>()?)
    }

    /// Adds a practitioner or room (`id` is `None`), at the end of the list, or
    /// changes one. They are never deleted, only taken out of use (`active`).
    pub fn save_calendar_resource(
        &mut self,
        actor: UserId,
        id: Option<&str>,
        data: &ResourceData,
    ) -> Result<String, StoreError> {
        let data = ResourceData {
            name: checked_name(&data.name)?,
            ..data.clone()
        };
        check_colour(data.colour)?;
        if data.kind == ResourceKind::Room && data.user.is_some() {
            return Err(invalid("Ein Raum hat kein Benutzerkonto."));
        }
        let all = self.calendar_resources()?;
        let old = match id {
            Some(id) => Some(
                all.iter()
                    .find(|r| r.id == id)
                    .ok_or_else(|| invalid("Behandelnde Person oder Raum nicht gefunden"))?,
            ),
            None => None,
        };
        if let Some(old) = old {
            if old.data == data {
                return Ok(old.id.clone());
            }
            if old.data.kind != data.kind {
                return Err(invalid("Aus einer Person wird kein Raum."));
            }
        }
        for other in all.iter().filter(|r| Some(r.id.as_str()) != id) {
            if data.user.is_some() && other.data.user == data.user {
                return Err(invalid(format!(
                    "Dieses Benutzerkonto gehört schon zu „{}“.",
                    other.data.name
                )));
            }
            if data.active && other.data.active && other.data.name == data.name {
                return Err(invalid(format!("„{}“ gibt es schon.", data.name)));
            }
        }
        let id = id.map_or_else(new_id, str::to_owned);
        let user = data.user.map(|u| u.to_string());
        let is_new = old.is_none();
        self.write(Some(actor), |tx| {
            let op = if is_new {
                tx.execute(
                    "INSERT INTO calendar_resource (id, kind, user_id, name, colour, position, \
                     active, updated_at, author_id) VALUES (?1, ?2, ?3, ?4, ?5, \
                     (SELECT coalesce(max(position), 0) + 1 FROM calendar_resource), ?6, ?7, ?8)",
                    params![
                        id,
                        data.kind.code(),
                        user,
                        data.name,
                        data.colour,
                        data.active,
                        now(),
                        actor.to_string()
                    ],
                )?;
                Op::Insert
            } else {
                tx.execute(
                    "UPDATE calendar_resource SET user_id = ?2, name = ?3, colour = ?4, \
                     active = ?5, updated_at = ?6, author_id = ?7 WHERE id = ?1",
                    params![
                        id,
                        user,
                        data.name,
                        data.colour,
                        data.active,
                        now(),
                        actor.to_string()
                    ],
                )?;
                Op::Update
            };
            audit::record_row(tx, Some(actor), "calendar_resource", &id, op)?;
            Ok(())
        })?;
        Ok(id)
    }

    /// Puts practitioners and rooms into the order of `ids`. Those not named
    /// follow after them, in the order they had.
    pub fn order_calendar_resources(
        &mut self,
        actor: UserId,
        ids: &[String],
    ) -> Result<(), StoreError> {
        let mut order: Vec<String> = self
            .calendar_resources()?
            .into_iter()
            .map(|r| r.id)
            .collect();
        order.sort_by_key(|id| ids.iter().position(|i| i == id).unwrap_or(ids.len()));
        self.write(Some(actor), |tx| {
            for (position, id) in (1i64..).zip(&order) {
                let changed = tx.execute(
                    "UPDATE calendar_resource SET position = ?2, updated_at = ?3, author_id = ?4 \
                     WHERE id = ?1 AND position <> ?2",
                    params![id, position, now(), actor.to_string()],
                )?;
                if changed > 0 {
                    audit::record_row(tx, Some(actor), "calendar_resource", id, Op::Update)?;
                }
            }
            Ok(())
        })
    }

    // --- Types of appointments ----------------------------------------------

    /// Types by name.
    pub fn appointment_types(&self) -> Result<Vec<AppointmentType>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT id, title, duration_min, colour, active FROM appointment_type \
             ORDER BY title COLLATE NOCASE, id",
        )?;
        let mut types = stmt
            .query_map([], |r| {
                Ok(AppointmentType {
                    id: r.get(0)?,
                    data: AppointmentTypeData {
                        title: r.get(1)?,
                        minutes: r.get(2)?,
                        colour: r.get(3)?,
                        active: r.get(4)?,
                        services: Vec::new(),
                    },
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for t in &mut types {
            t.data.services = type_services(self.conn(), &t.id)?;
        }
        Ok(types)
    }

    /// Adds a type (`id` is `None`) or changes it. Appointments keep the name
    /// it had when they were booked.
    pub fn save_appointment_type(
        &mut self,
        actor: UserId,
        id: Option<&str>,
        data: &AppointmentTypeData,
    ) -> Result<String, StoreError> {
        let data = data.checked()?;
        let all = self.appointment_types()?;
        let old = match id {
            Some(id) => Some(
                all.iter()
                    .find(|t| t.id == id)
                    .ok_or_else(|| invalid("Terminart nicht gefunden"))?,
            ),
            None => None,
        };
        if let Some(old) = old
            && old.data == data
        {
            return Ok(old.id.clone());
        }
        let same_title = |t: &&AppointmentType| {
            Some(t.id.as_str()) != id && t.data.active && t.data.title == data.title
        };
        if data.active && all.iter().any(|t| same_title(&t)) {
            return Err(invalid(format!("„{}“ gibt es schon.", data.title)));
        }
        for s in &data.services {
            if self.service(&s.service_id)?.is_none() {
                return Err(invalid("Leistung nicht gefunden"));
            }
        }
        let op = if old.is_some() {
            Op::Update
        } else {
            Op::Insert
        };
        let id = id.map_or_else(new_id, str::to_owned);
        self.write(Some(actor), |tx| {
            tx.execute(
                "INSERT INTO appointment_type (id, title, duration_min, colour, active, \
                 updated_at, author_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                 ON CONFLICT (id) DO UPDATE SET title = ?2, duration_min = ?3, colour = ?4, \
                 active = ?5, updated_at = ?6, author_id = ?7",
                params![
                    id,
                    data.title,
                    data.minutes,
                    data.colour,
                    data.active,
                    now(),
                    actor.to_string()
                ],
            )?;
            tx.execute("DELETE FROM appointment_type_service WHERE type_id = ?1", [&id])?;
            for (position, s) in (1i64..).zip(&data.services) {
                tx.execute(
                    "INSERT INTO appointment_type_service (type_id, position, service_id, quantity) \
                     VALUES (?1, ?2, ?3, ?4)",
                    params![id, position, s.service_id, s.quantity],
                )?;
            }
            audit::record_row(tx, Some(actor), "appointment_type", &id, op)?;
            Ok(())
        })?;
        Ok(id)
    }

    // --- Working hours ------------------------------------------------------

    /// Every set of hours, oldest first.
    pub fn work_hours(&self) -> Result<Vec<WorkHours>, StoreError> {
        let mut slots = self.conn().prepare_cached(
            "SELECT weekday, start_min, end_min FROM work_slot WHERE schedule_id = ?1 \
             ORDER BY weekday, start_min",
        )?;
        let mut stmt = self.conn().prepare_cached(
            "SELECT id, resource_id, valid_from FROM work_schedule ORDER BY valid_from, id",
        )?;
        let sets: Vec<(String, WorkHours)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    WorkHours {
                        resource: r.get(1)?,
                        valid_from: date_at(r, 2)?,
                        slots: Vec::new(),
                    },
                ))
            })?
            .collect::<Result<_, _>>()?;
        sets.into_iter()
            .map(|(id, mut set)| {
                set.slots = slots
                    .query_map([id], |r| {
                        Ok(WorkSlot {
                            weekday: Weekday::from_monday_one_offset(r.get(0)?)
                                .map_err(|e| bad_column(0, e))?,
                            time: TimeRange::new(r.get(1)?, r.get(2)?).ok_or_else(|| {
                                bad_column(1, std::io::Error::other("working hours"))
                            })?,
                        })
                    })?
                    .collect::<Result<_, _>>()?;
                Ok(set)
            })
            .collect()
    }

    /// Saves the hours that hold from `hours.valid_from` on. A set that begins
    /// on the same day is replaced.
    pub fn set_work_hours(&mut self, actor: UserId, hours: &WorkHours) -> Result<(), StoreError> {
        if slots_overlap(&hours.slots) {
            return Err(invalid("Die Zeiten eines Wochentags überschneiden sich."));
        }
        let resource = hours.resource.as_deref();
        self.write(Some(actor), |tx| {
            check_exists(tx, resource)?;
            if let Some(old) = hours_id(tx, resource, hours.valid_from)? {
                purge_hours(tx, Some(actor), &old)?;
            }
            let id = new_id();
            tx.execute(
                "INSERT INTO work_schedule (id, resource_id, valid_from, created_at, author_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    id,
                    resource,
                    hours.valid_from.to_string(),
                    now(),
                    actor.to_string()
                ],
            )?;
            for s in &hours.slots {
                tx.execute(
                    "INSERT INTO work_slot (schedule_id, weekday, start_min, end_min) \
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        id,
                        s.weekday.to_monday_one_offset(),
                        s.time.start(),
                        s.time.end()
                    ],
                )?;
            }
            audit::record_row(tx, Some(actor), "work_schedule", &id, Op::Insert)?;
            Ok(())
        })
    }

    /// Takes back a set of hours: the one before it holds again, or for a
    /// practitioner the opening hours.
    pub fn delete_work_hours(
        &mut self,
        actor: UserId,
        resource: Option<&str>,
        valid_from: Date,
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            let id = hours_id(tx, resource, valid_from)?
                .ok_or_else(|| invalid("Arbeitszeiten nicht gefunden"))?;
            purge_hours(tx, Some(actor), &id)
        })
    }

    // --- Absences -----------------------------------------------------------

    /// Absences that touch these days (both included), oldest first.
    pub fn absences(&self, from: Date, to: Date) -> Result<Vec<AbsenceEntry>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT id, resource_id, from_day, to_day, start_min, end_min FROM absence \
             WHERE to_day >= ?1 AND from_day <= ?2 ORDER BY from_day, start_min, id",
        )?;
        Ok(stmt
            .query_map([from.to_string(), to.to_string()], |r| {
                let time = match (r.get(4)?, r.get(5)?) {
                    (Some(start), Some(end)) => TimeRange::new(start, end),
                    _ => None,
                };
                Ok(AbsenceEntry {
                    id: r.get(0)?,
                    absence: Absence {
                        resource: r.get(1)?,
                        from: date_at(r, 2)?,
                        to: date_at(r, 3)?,
                        time,
                    },
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Adds an absence (`id` is `None`) or changes it.
    pub fn save_absence(
        &mut self,
        actor: UserId,
        id: Option<&str>,
        a: &Absence,
    ) -> Result<String, StoreError> {
        if a.to < a.from {
            return Err(invalid("Das Ende liegt vor dem Beginn."));
        }
        let op = if id.is_some() { Op::Update } else { Op::Insert };
        let id = id.map_or_else(new_id, str::to_owned);
        self.write(Some(actor), |tx| {
            check_exists(tx, a.resource.as_deref())?;
            let values = params![
                id,
                a.resource,
                a.from.to_string(),
                a.to.to_string(),
                a.time.map(TimeRange::start),
                a.time.map(TimeRange::end),
                now(),
                actor.to_string()
            ];
            let sql = if op == Op::Insert {
                "INSERT INTO absence (id, resource_id, from_day, to_day, start_min, end_min, \
                 updated_at, author_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
            } else {
                "UPDATE absence SET resource_id = ?2, from_day = ?3, to_day = ?4, start_min = ?5, \
                 end_min = ?6, updated_at = ?7, author_id = ?8 WHERE id = ?1"
            };
            if tx.execute(sql, values)? == 0 {
                return Err(invalid("Abwesenheit nicht gefunden"));
            }
            audit::record_row(tx, Some(actor), "absence", &id, op)?;
            Ok(())
        })?;
        Ok(id)
    }

    pub fn delete_absence(&mut self, actor: UserId, id: &str) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| delete_absence(tx, Some(actor), id))
    }
}
