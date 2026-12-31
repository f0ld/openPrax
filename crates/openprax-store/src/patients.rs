//! Patients and their versioned master data (P2-03) and patient search (P2-04).
//!
//! `patient` holds the stable identity, `patient_version` every version of the
//! master data (append-only). `patient_current` and `patient_name_token` are a
//! derived search index over the newest versions, updated in the same
//! transaction and rebuildable from the version table.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use openprax_domain::patient::{
    InsuranceKind, MasterData, PatientStatus, Sex, phone_digits, search_key, surname_sort_key,
};
use openprax_domain::search::PatientQuery;
use openprax_domain::{PatientId, UserId};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::appointments::expected_patients;
use crate::audit::{self, Op};
use crate::{Store, StoreError, now};

/// One stored version of a patient's master data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatientRecord {
    pub id: PatientId,
    pub patient_no: u32,
    pub version: u32,
    pub data: MasterData,
    pub valid_from: String,
    pub author_id: UserId,
    pub reason: String,
}

/// A row of the patient list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatientHit {
    pub id: PatientId,
    pub patient_no: u32,
    pub display_name: String,
    pub birth_date: Option<Date>,
    pub city: String,
    /// The time of the last entry, the day of the last service, or the time
    /// the record was created.
    pub last_contact: String,
    pub deceased: bool,
    /// Has an appointment on the day the list was made for, or later.
    pub expected: bool,
}

impl PatientHit {
    #[must_use]
    pub fn status(&self, today: Date) -> PatientStatus {
        // Without a readable time nobody is called inactive.
        let last = contact_day(&self.last_contact).unwrap_or(today);
        PatientStatus::of(self.deceased, last, self.expected, today)
    }
}

/// The day here of a stored last contact, which is a day or a time.
fn contact_day(at: &str) -> Option<Date> {
    at.parse::<Timestamp>()
        .map(|t| t.to_zoned(TimeZone::system()).date())
        .ok()
        .or_else(|| at.parse().ok())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StatusFilter {
    #[default]
    All,
    Active,
    Inactive,
    Deceased,
}

/// The order of the list without a search text. Hits of a search are always in
/// the order of the names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ListOrder {
    #[default]
    LastContact,
    Name,
}

/// Which patients to list, and in which order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatientList {
    pub status: StatusFilter,
    pub order: ListOrder,
    /// What „inaktiv“ is measured from.
    pub today: Date,
}

impl PatientList {
    /// All patients, the last contacted first.
    #[must_use]
    pub fn everybody() -> Self {
        Self {
            status: StatusFilter::All,
            order: ListOrder::LastContact,
            today: jiff::Zoned::now().date(),
        }
    }

    /// The condition on `patient_current pc` for the status. `keep` is `+`
    /// where the index on the last contact must not be chosen.
    fn condition(self, keep: &str) -> String {
        let (compare, or_expected) = match self.status {
            StatusFilter::All => return String::new(),
            // The few who are marked are found through their own table.
            StatusFilter::Deceased => {
                return " AND pc.deceased = 1 AND pc.patient_id IN \
                        (SELECT patient_id FROM patient_deceased)"
                    .into();
            }
            StatusFilter::Active => (">=", "OR pc.patient_id IN"),
            StatusFilter::Inactive => ("<", "AND pc.patient_id NOT IN"),
        };
        // Made from a date of our own, so it can stand in the statement.
        let from = active_bound(self.today);
        let expected = expected_patients(self.today);
        format!(
            " AND pc.deceased = 0 AND \
             ({keep}pc.last_contact {compare} '{from}' {or_expected} {expected})"
        )
    }
}

/// The stored form of the first moment that still counts as active: midnight
/// here, as a time without the `Z`, so that the text comparison holds for days
/// and times alike.
fn active_bound(today: Date) -> String {
    let day = PatientStatus::active_since(today);
    let midnight = day.to_zoned(TimeZone::system()).map(|z| {
        let t = z.timestamp().to_string();
        t.trim_end_matches('Z').to_owned()
    });
    let day = day.to_string();
    midnight.map_or_else(|_| day.clone(), |m| m.min(day.clone()))
}

/// Result of a search: the first `limit` hits and the total count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub hits: Vec<PatientHit>,
    pub total: usize,
}

fn conv_err(e: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
}

fn parse_date(s: &str) -> rusqlite::Result<Date> {
    s.parse().map_err(conv_err)
}

fn bad_code(what: &str, code: &str) -> rusqlite::Error {
    conv_err(std::io::Error::other(format!("unknown {what} code {code}")))
}

/// An unknown birth date is stored as an empty text, like every other field
/// of the master data that is not known.
pub(crate) fn birth_text(d: Option<Date>) -> String {
    d.map(|d| d.to_string()).unwrap_or_default()
}

pub(crate) fn parse_birth_date(s: &str) -> rusqlite::Result<Option<Date>> {
    if s.is_empty() {
        Ok(None)
    } else {
        parse_date(s).map(Some)
    }
}

const VERSION_COLUMNS: &str = "v.patient_id, p.patient_no, v.version, v.surname, v.given_names, v.birth_date, \
    v.sex, v.street, v.postcode, v.city, v.country, v.phone, v.email, v.insurance_kind, v.insurer, \
    v.warnings, v.notes, v.valid_from, v.author_id, v.reason";

fn record_from_row(r: &Row<'_>) -> rusqlite::Result<PatientRecord> {
    let id: String = r.get(0)?;
    let sex: String = r.get(6)?;
    let kind: String = r.get(13)?;
    let author: String = r.get(18)?;
    Ok(PatientRecord {
        id: id.parse().map_err(conv_err)?,
        patient_no: r.get(1)?,
        version: r.get(2)?,
        data: MasterData {
            surname: r.get(3)?,
            given_names: r.get(4)?,
            birth_date: parse_birth_date(&r.get::<_, String>(5)?)?,
            sex: Sex::from_code(&sex).ok_or_else(|| bad_code("sex", &sex))?,
            street: r.get(7)?,
            postcode: r.get(8)?,
            city: r.get(9)?,
            country: r.get(10)?,
            phone: r.get(11)?,
            email: r.get(12)?,
            insurance_kind: InsuranceKind::from_code(&kind)
                .ok_or_else(|| bad_code("insurance", &kind))?,
            insurer: r.get(14)?,
            warnings: r.get(15)?,
            notes: r.get(16)?,
        },
        valid_from: r.get(17)?,
        author_id: author.parse().map_err(conv_err)?,
        reason: r.get(19)?,
    })
}

/// What [`candidate_from_row`] reads.
fn hit_columns(today: Date) -> String {
    format!(
        "pc.patient_id, pc.patient_no, pc.display_name, pc.birth_date, pc.city, \
         pc.last_contact, pc.surname_key, pc.given_key, pc.phone_digits, pc.deceased, \
         pc.patient_id IN {}",
        expected_patients(today)
    )
}

/// A candidate row plus the keys needed for the exact match.
struct Candidate {
    hit: PatientHit,
    surname_key: String,
    given_key: String,
    phone_digits: String,
}

fn candidate_from_row(r: &Row<'_>) -> rusqlite::Result<Candidate> {
    let id: String = r.get(0)?;
    Ok(Candidate {
        hit: PatientHit {
            id: id.parse().map_err(conv_err)?,
            patient_no: r.get(1)?,
            display_name: r.get(2)?,
            birth_date: parse_birth_date(&r.get::<_, String>(3)?)?,
            city: r.get(4)?,
            last_contact: r.get(5)?,
            deceased: r.get(9)?,
            expected: r.get(10)?,
        },
        surname_key: r.get(6)?,
        given_key: r.get(7)?,
        phone_digits: r.get(8)?,
    })
}

/// Validates and normalizes master data.
pub(crate) fn checked(data: &MasterData) -> Result<MasterData, StoreError> {
    let data = data.clone().normalized();
    let today = jiff::Zoned::now().date();
    data.validate(today).map_err(StoreError::Validation)?;
    Ok(data)
}

fn insert_version(
    tx: &Transaction<'_>,
    actor: UserId,
    id: PatientId,
    version: u32,
    d: &MasterData,
    reason: &str,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO patient_version (patient_id, version, surname, given_names, birth_date, sex, street, \
         postcode, city, country, phone, email, insurance_kind, insurer, billing_recipient_id, warnings, \
         notes, valid_from, author_id, reason) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, NULL, ?15, ?16, ?17, ?18, ?19)",
        params![
            id.to_string(), version, d.surname, d.given_names, birth_text(d.birth_date), d.sex.code(),
            d.street, d.postcode, d.city, d.country, d.phone, d.email, d.insurance_kind.code(), d.insurer,
            d.warnings, d.notes, now(), actor.to_string(), reason
        ],
    )?;
    audit::record_row(
        tx,
        Some(actor),
        "patient_version",
        &format!("{id}:{version}"),
        Op::Insert,
    )?;
    Ok(())
}

fn deceased(conn: &Connection, id: PatientId) -> Result<bool, StoreError> {
    Ok(conn
        .query_row(
            "SELECT deceased FROM patient_deceased WHERE patient_id = ?1 \
             ORDER BY version DESC LIMIT 1",
            [id.to_string()],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// Writes the search index rows for the current version of a patient.
fn index_patient(
    tx: &Transaction<'_>,
    id: PatientId,
    patient_no: u32,
    d: &MasterData,
) -> Result<(), StoreError> {
    let (sk, gk) = (search_key(&d.surname), search_key(&d.given_names));
    let sort_key = format!(
        "{} {gk} {}",
        surname_sort_key(&sk),
        birth_text(d.birth_date)
    );
    let hidden: bool = tx
        .query_row(
            "SELECT blocked = 1 OR deleted_at IS NOT NULL FROM retention WHERE patient_id = ?1",
            [id.to_string()],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false);
    let last_contact: Option<String> = tx
        .query_row(
            "SELECT last_contact FROM patient_current WHERE patient_id = ?1",
            [id.to_string()],
            |r| r.get(0),
        )
        .optional()?;
    tx.execute(
        "INSERT OR REPLACE INTO patient_current \
         (patient_id, patient_no, surname_key, given_key, birth_date, phone_digits, display_name, city, \
          last_contact, sort_key, hidden, deceased) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            id.to_string(), patient_no, sk, gk, birth_text(d.birth_date), phone_digits(&d.phone),
            d.display_name(), d.city, last_contact.unwrap_or_else(now), sort_key, hidden,
            deceased(tx, id)?
        ],
    )?;
    tx.execute(
        "DELETE FROM patient_name_token WHERE patient_id = ?1",
        [id.to_string()],
    )?;
    let mut stmt = tx.prepare_cached(
        "INSERT OR IGNORE INTO patient_name_token (token, patient_id, sort_key, hidden) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for token in sk.split(' ').chain(gk.split(' ')).filter(|t| !t.is_empty()) {
        stmt.execute(params![token, id.to_string(), sort_key, hidden])?;
    }
    Ok(())
}

pub(crate) fn create_in_tx(
    tx: &Transaction<'_>,
    actor: UserId,
    d: &MasterData,
) -> Result<(PatientId, u32), StoreError> {
    let id = PatientId::new();
    let patient_no: u32 = tx.query_row(
        "SELECT coalesce(max(patient_no), 0) + 1 FROM patient",
        [],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO patient (id, patient_no, created_at) VALUES (?1, ?2, ?3)",
        params![id.to_string(), patient_no, now()],
    )?;
    audit::record_row(tx, Some(actor), "patient", &id.to_string(), Op::Insert)?;
    insert_version(tx, actor, id, 1, d, "")?;
    tx.execute(
        "INSERT INTO retention (patient_id) VALUES (?1)",
        [id.to_string()],
    )?;
    audit::record_row(tx, Some(actor), "retention", &id.to_string(), Op::Insert)?;
    index_patient(tx, id, patient_no, d)?;
    Ok((id, patient_no))
}

/// Upper bound for a prefix range scan on BINARY-collated text.
fn prefix_end(prefix: &str) -> String {
    format!("{prefix}\u{10FFFF}")
}

impl Store {
    /// Creates a patient (spec 7.2 „Neuer Patient“). Call [`Store::find_duplicates`]
    /// first and let the user confirm.
    pub fn create_patient(
        &mut self,
        actor: UserId,
        data: &MasterData,
    ) -> Result<PatientRecord, StoreError> {
        let d = checked(data)?;
        let (id, _) = self.write(Some(actor), |tx| create_in_tx(tx, actor, &d))?;
        Ok(self.patient(id)?.expect("just created"))
    }

    /// Creates many patients in one transaction (CSV import, P2-23). All or nothing.
    pub fn import_patients(
        &mut self,
        actor: UserId,
        records: &[MasterData],
    ) -> Result<Vec<PatientId>, StoreError> {
        let checked: Vec<MasterData> = records.iter().map(checked).collect::<Result<_, _>>()?;
        self.write(Some(actor), |tx| {
            checked
                .iter()
                .map(|d| create_in_tx(tx, actor, d).map(|(id, _)| id))
                .collect()
        })
    }

    /// Saves changed master data as a new version. Unchanged data writes nothing.
    pub fn update_patient(
        &mut self,
        actor: UserId,
        id: PatientId,
        data: &MasterData,
        reason: &str,
    ) -> Result<PatientRecord, StoreError> {
        let d = checked(data)?;
        let current = self
            .patient(id)?
            .ok_or_else(|| StoreError::Invalid("Patient nicht gefunden".into()))?;
        if current.data == d {
            return Ok(current);
        }
        let version = current.version + 1;
        self.write(Some(actor), |tx| {
            insert_version(tx, actor, id, version, &d, reason.trim())?;
            index_patient(tx, id, current.patient_no, &d)
        })?;
        Ok(self.patient(id)?.expect("exists"))
    }

    /// The current version of a patient's master data.
    pub fn patient(&self, id: PatientId) -> Result<Option<PatientRecord>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                &format!(
                    "SELECT {VERSION_COLUMNS} FROM patient_version v JOIN patient p ON p.id = v.patient_id \
                     WHERE v.patient_id = ?1 ORDER BY v.version DESC LIMIT 1"
                ),
                [id.to_string()],
                record_from_row,
            )
            .optional()?)
    }

    /// Every version of a patient's master data, oldest first (spec 7.1 screen 7).
    pub fn patient_history(&self, id: PatientId) -> Result<Vec<PatientRecord>, StoreError> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {VERSION_COLUMNS} FROM patient_version v JOIN patient p ON p.id = v.patient_id \
             WHERE v.patient_id = ?1 ORDER BY v.version"
        ))?;
        Ok(stmt
            .query_map([id.to_string()], record_from_row)?
            .collect::<Result<_, _>>()?)
    }

    /// Patients with the same surname, first given name and birth date
    /// (duplicate warning, spec 7.2). If the birth date is missing here or
    /// there, the same name is enough.
    pub fn find_duplicates(&self, data: &MasterData) -> Result<Vec<PatientHit>, StoreError> {
        let given = search_key(&data.given_names);
        let first_given = given.split(' ').next().unwrap_or_default();
        let columns = hit_columns(jiff::Zoned::now().date());
        let hits = self.fetch(
            &format!(
                "SELECT {columns} FROM patient_name_token t \
                 JOIN patient_current pc ON pc.patient_id = t.patient_id \
                 WHERE t.token >= ?1 AND t.token < ?2 AND pc.surname_key = ?3 \
                 AND (?4 = '' OR pc.birth_date IN (?4, '')) \
                 GROUP BY pc.patient_id ORDER BY pc.sort_key"
            ),
            &[
                &first_given,
                &prefix_end(first_given),
                &search_key(&data.surname),
                &birth_text(data.birth_date),
            ],
        )?;
        Ok(hits.into_iter().map(|c| c.hit).collect())
    }

    /// Searches patients (spec 7.1 screen 4). Blocked records (*Gesperrt*) are
    /// left out unless `include_blocked`. Hits of a search are sorted by name;
    /// an empty query lists in the order of `list`. `total` counts all who
    /// fit, also beyond `limit`.
    pub fn search_patients(
        &self,
        q: &PatientQuery,
        list: &PatientList,
        limit: usize,
        include_blocked: bool,
    ) -> Result<SearchResult, StoreError> {
        let blocked = if include_blocked {
            ""
        } else {
            " AND pc.hidden = 0"
        };
        let only_name = q.names.len() == 1
            && PatientQuery {
                names: Vec::new(),
                ..q.clone()
            }
            .is_empty();
        if q.is_empty() {
            self.search_list(*list, limit, blocked)
        } else if only_name {
            self.search_name_prefix(&q.names[0], *list, limit, include_blocked)
        } else {
            // `+`: the criteria of the search choose the index.
            let condition = format!("{blocked}{}", list.condition("+"));
            self.search_general(q, list.today, limit, &condition)
        }
    }

    fn fetch(
        &self,
        sql: &str,
        params: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<Candidate>, StoreError> {
        let mut stmt = self.conn().prepare_cached(sql)?;
        Ok(stmt
            .query_map(params, candidate_from_row)?
            .collect::<Result<_, _>>()?)
    }

    /// Everybody of one status, without a search text.
    fn search_list(
        &self,
        list: PatientList,
        limit: usize,
        blocked: &str,
    ) -> Result<SearchResult, StoreError> {
        let lim = i64::try_from(limit).unwrap_or(i64::MAX);
        let few = list.status == StatusFilter::Deceased;
        // By name, or a few marked ones: the index on the last contact would
        // only mean sorting afterwards.
        let keep = if few || list.order == ListOrder::Name {
            "+"
        } else {
            ""
        };
        let order = match list.order {
            ListOrder::LastContact => format!("{keep}pc.last_contact DESC"),
            ListOrder::Name if few => "+pc.sort_key".into(),
            ListOrder::Name => "pc.sort_key".into(),
        };
        let hits = self.fetch(
            &format!(
                "SELECT {} FROM patient_current pc WHERE 1 = 1{blocked}{} \
                 ORDER BY {order} LIMIT ?1",
                hit_columns(list.today),
                list.condition(keep)
            ),
            &[&lim],
        )?;
        // Counting reads the table: faster than looking up row after row.
        let total: i64 = self.conn().query_row(
            &format!(
                "SELECT count(*) FROM patient_current pc WHERE 1 = 1{blocked}{}",
                list.condition("+")
            ),
            [],
            |r| r.get(0),
        )?;
        Ok(SearchResult {
            hits: hits.into_iter().map(|c| c.hit).collect(),
            total: usize::try_from(total).unwrap_or(0),
        })
    }

    /// One name prefix, the most common case while typing. The token index
    /// answers it exactly, so SQL sorts and limits and only the final page is
    /// joined with `patient_current`; a status needs the join before.
    fn search_name_prefix(
        &self,
        term: &str,
        list: PatientList,
        limit: usize,
        include_blocked: bool,
    ) -> Result<SearchResult, StoreError> {
        let lim = i64::try_from(limit).unwrap_or(i64::MAX);
        let token_hidden = if include_blocked {
            ""
        } else {
            " AND t.hidden = 0"
        };
        let join = match list.status {
            StatusFilter::All => "",
            _ => " CROSS JOIN patient_current pc ON pc.patient_id = t.patient_id",
        };
        // Narrows before anything is looked up.
        let marked = match list.status {
            StatusFilter::Deceased => {
                " AND t.patient_id IN (SELECT patient_id FROM patient_deceased)"
            }
            _ => "",
        };
        let condition = match list.status {
            StatusFilter::Deceased => " AND pc.deceased = 1".into(),
            _ => list.condition("+"),
        };
        let mut stmt = self.conn().prepare_cached(&format!(
            "WITH top AS (SELECT t.patient_id, min(t.sort_key) AS sk, count(*) OVER () AS total \
             FROM patient_name_token t{join} \
             WHERE t.token >= ?1 AND t.token < ?2{token_hidden}{marked}{condition} \
             GROUP BY t.patient_id ORDER BY sk LIMIT ?3) \
             SELECT {}, top.total FROM top JOIN patient_current pc ON pc.patient_id = top.patient_id \
             ORDER BY top.sk",
            hit_columns(list.today)
        ))?;
        let mut total = 0usize;
        let hits = stmt
            .query_map(params![term, prefix_end(term), lim], |r| {
                total = usize::try_from(r.get::<_, i64>(11)?).unwrap_or(0);
                candidate_from_row(r).map(|c| c.hit)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(SearchResult { hits, total })
    }

    /// Any other combination: narrow down with the most selective indexed
    /// criterion, then match exactly and sort in Rust (same order as `sort_key`).
    fn search_general(
        &self,
        q: &PatientQuery,
        today: Date,
        limit: usize,
        blocked: &str,
    ) -> Result<SearchResult, StoreError> {
        let columns = hit_columns(today);
        let from = format!("SELECT {columns} FROM patient_current pc WHERE");
        let candidates = if let Some(no) = q.patient_no {
            self.fetch(&format!("{from} pc.patient_no = ?1{blocked}"), &[&no])?
        } else if let Some(d) = q.birth_date {
            self.fetch(
                &format!("{from} pc.birth_date = ?1{blocked}"),
                &[&d.to_string()],
            )?
        } else if let Some(term) = q.names.iter().max_by_key(|n| n.len()) {
            self.fetch(
                &format!(
                    "SELECT {columns} FROM patient_name_token t \
                     JOIN patient_current pc ON pc.patient_id = t.patient_id \
                     WHERE t.token >= ?1 AND t.token < ?2{blocked} GROUP BY pc.patient_id"
                ),
                &[term, &prefix_end(term)],
            )?
        } else if let Some((d, m)) = q.birth_day_month {
            self.fetch(
                &format!("{from} substr(pc.birth_date, 6) = ?1{blocked}"),
                &[&format!("{m:02}-{d:02}")],
            )?
        } else if let Some(y) = q.birth_year {
            self.fetch(
                &format!("{from} pc.birth_date >= ?1 AND pc.birth_date < ?2{blocked}"),
                &[&format!("{y:04}-01-01"), &format!("{:04}-01-01", y + 1)],
            )?
        } else {
            self.fetch(&format!("{from} 1 = 1{blocked}"), &[])?
        };

        let mut hits: Vec<Candidate> = candidates
            .into_iter()
            .filter(|c| {
                q.matches(
                    c.hit.patient_no,
                    &c.surname_key,
                    &c.given_key,
                    c.hit.birth_date,
                    &c.phone_digits,
                )
            })
            .collect();
        hits.sort_by_cached_key(|c| {
            (
                surname_sort_key(&c.surname_key).to_owned(),
                c.given_key.clone(),
                c.hit.birth_date,
            )
        });
        let total = hits.len();
        hits.truncate(limit);
        Ok(SearchResult {
            hits: hits.into_iter().map(|c| c.hit).collect(),
            total,
        })
    }
}

impl Store {
    /// Everybody whose surname and given names, in this or the other order,
    /// have this search key (`search_key`), blocked ones too.
    pub fn patients_named(&self, key: &str) -> Result<Vec<PatientId>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT patient_id FROM patient_current \
                 WHERE surname_key || ' ' || given_key = ?1 OR given_key || ' ' || surname_key = ?1 \
                 ORDER BY patient_no",
        )?;
        let ids = stmt
            .query_map([key], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        ids.iter()
            .map(|id| {
                id.parse()
                    .map_err(|_| StoreError::Invalid("ungültige Patienten-ID".into()))
            })
            .collect()
    }

    /// Whether the record is blocked or purged.
    pub fn is_blocked(&self, id: PatientId) -> Result<bool, StoreError> {
        Ok(self
            .conn()
            .query_row(
                "SELECT blocked = 1 OR deleted_at IS NOT NULL FROM retention WHERE patient_id = ?1",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    /// The status of one patient, and the day of the last contact.
    pub fn patient_status(
        &self,
        id: PatientId,
        today: Date,
    ) -> Result<Option<(PatientStatus, Date)>, StoreError> {
        let found: Option<(bool, String, bool)> = self
            .conn()
            .query_row(
                &format!(
                    "SELECT deceased, last_contact, patient_id IN {} \
                     FROM patient_current WHERE patient_id = ?1",
                    expected_patients(today)
                ),
                [id.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(found.map(|(deceased, at, expected)| {
            let last = contact_day(&at).unwrap_or(today);
            (PatientStatus::of(deceased, last, expected, today), last)
        }))
    }

    /// Whether the patient has died, as somebody has said.
    pub fn is_deceased(&self, id: PatientId) -> Result<bool, StoreError> {
        deceased(self.conn(), id)
    }

    /// Records that the patient has died, or that this was a mistake. Never
    /// set by the program itself.
    pub fn set_deceased(
        &mut self,
        actor: UserId,
        id: PatientId,
        dead: bool,
    ) -> Result<(), StoreError> {
        if self.patient(id)?.is_none() {
            return Err(StoreError::Invalid("Patient nicht gefunden".into()));
        }
        self.write(Some(actor), |tx| {
            if deceased(tx, id)? == dead {
                return Ok(());
            }
            let version: i64 = tx.query_row(
                "SELECT coalesce(max(version), 0) + 1 FROM patient_deceased WHERE patient_id = ?1",
                [id.to_string()],
                |r| r.get(0),
            )?;
            tx.execute(
                "INSERT INTO patient_deceased (patient_id, version, deceased, valid_from, author_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id.to_string(), version, dead, now(), actor.to_string()],
            )?;
            audit::record_row(
                tx,
                Some(actor),
                "patient_deceased",
                &format!("{id}:{version}"),
                Op::Insert,
            )?;
            tx.execute(
                "UPDATE patient_current SET deceased = ?1 WHERE patient_id = ?2",
                params![dead, id.to_string()],
            )?;
            Ok(())
        })
    }

    /// Blocks (*Sperrung*, spec 6.3, REQ-DS-4) or unblocks a patient's record:
    /// hidden from normal lists, readable only by the Inhaber with a reason.
    pub fn set_blocked(
        &mut self,
        actor: UserId,
        id: PatientId,
        blocked: bool,
        reason: &str,
    ) -> Result<(), StoreError> {
        if blocked && reason.trim().is_empty() {
            return Err(StoreError::Invalid(
                "Bitte einen Grund für die Sperrung angeben.".into(),
            ));
        }
        self.write(Some(actor), |tx| {
            let n = tx.execute(
                "UPDATE retention SET blocked = ?1, blocked_reason = ?2 WHERE patient_id = ?3",
                params![
                    blocked,
                    if blocked { reason.trim() } else { "" },
                    id.to_string()
                ],
            )?;
            if n == 0 {
                return Err(StoreError::Invalid("Patient nicht gefunden".into()));
            }
            audit::record_row(tx, Some(actor), "retention", &id.to_string(), Op::Update)?;
            refresh_hidden(tx, id)
        })
    }
}

/// Sets the day of the last entry or service in the search index, or the day
/// the patient was created if there is neither. Appointments are left out: they
/// are deleted soon (REQ-CAL-7) and must not leave a trace here. Whether one is
/// coming is asked when it is needed, see `expected_patients`.
pub(crate) fn refresh_last_contact(tx: &Transaction<'_>, id: PatientId) -> Result<(), StoreError> {
    tx.prepare_cached(
        "UPDATE patient_current SET last_contact = coalesce( \
           (SELECT max(at) FROM ( \
              SELECT max(created_at) AS at FROM entry WHERE patient_id = ?1 \
              UNION ALL \
              SELECT max(v.day) FROM performed_service p \
              JOIN performed_service_version v ON v.performed_id = p.id \
              WHERE p.patient_id = ?1 AND v.withdrawn = 0 AND v.version = \
                (SELECT max(version) FROM performed_service_version WHERE performed_id = p.id))), \
           (SELECT created_at FROM patient WHERE id = ?1)) \
         WHERE patient_id = ?1",
    )?
    .execute([id.to_string()])?;
    Ok(())
}

/// Copies the retention state into the search index.
fn refresh_hidden(tx: &Transaction<'_>, id: PatientId) -> Result<(), StoreError> {
    let sql_hidden =
        "(SELECT blocked = 1 OR deleted_at IS NOT NULL FROM retention WHERE patient_id = ?1)";
    tx.execute(
        &format!("UPDATE patient_current SET hidden = {sql_hidden} WHERE patient_id = ?1"),
        [id.to_string()],
    )?;
    tx.execute(
        &format!("UPDATE patient_name_token SET hidden = {sql_hidden} WHERE patient_id = ?1"),
        [id.to_string()],
    )?;
    Ok(())
}
