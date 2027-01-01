//! The imported lists of fees, any number of them, each with a name
//! (REQ-CAT-2): for example one per insurance and one with own numbers.
//!
//! Reference data like the ICD catalogue: the items are not versioned, and
//! every import, renaming and removal is one audit event. Services, invoices
//! and the price list carry copies and never point here.

use openprax_domain::billing::FeeItem;
use openprax_domain::{Cents, PatientId, UserId};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use sha2::{Digest, Sha256};

use crate::services::invalid;
use crate::{Store, StoreError, audit, now};

pub const MAX_FEE_LIST_NAME_LEN: usize = 80;

/// Names offered beside the imported lists.
const TAKEN_NAMES: [&str; 2] = ["beihilfe des bundes", "preisliste"];

/// Which list to look up fees in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeeList {
    /// Maximum amounts of the federal Beihilfe, shipped.
    Beihilfe,
    /// One the practice has read in, by its id.
    Imported(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeeListInfo {
    pub id: String,
    pub name: String,
    /// When its content was last read in; empty if that is not known (a list
    /// from before there were names).
    pub imported_at: String,
    pub items: usize,
}

/// The highest amount one list has for a number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListMaximum {
    pub id: String,
    pub name: String,
    pub max: Cents,
}

/// The name of the list proposed for a patient, for the export; `None` is the
/// price list.
pub(crate) fn proposed_name(
    conn: &Connection,
    patient: &str,
) -> Result<Option<String>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT coalesce(l.name, 'Beihilfe des Bundes') FROM patient_fee_list p \
             LEFT JOIN fee_list l ON l.id = p.list_id WHERE p.patient_id = ?1",
            [patient],
            |r| r.get(0),
        )
        .optional()?)
}

/// What two names must not share: they would look the same in a choice.
fn name_key(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The trimmed name, if it can be used.
fn checked_name(name: &str) -> Result<String, StoreError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(invalid("Bitte dem Verzeichnis einen Namen geben."));
    }
    if name.chars().count() > MAX_FEE_LIST_NAME_LEN {
        return Err(invalid(format!(
            "Der Name ist zu lang (höchstens {MAX_FEE_LIST_NAME_LEN} Zeichen)."
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(invalid("Der Name enthält Steuerzeichen."));
    }
    if TAKEN_NAMES.contains(&name_key(name).as_str()) {
        return Err(invalid(format!(
            "„{name}“ ist schon vergeben. Bitte wählen Sie einen anderen Namen."
        )));
    }
    Ok(name.to_owned())
}

fn info_from_row(r: &Row<'_>) -> rusqlite::Result<FeeListInfo> {
    Ok(FeeListInfo {
        id: r.get(0)?,
        name: r.get(1)?,
        imported_at: r.get(2)?,
        items: usize::try_from(r.get::<_, i64>(3)?).unwrap_or_default(),
    })
}

const LISTS: &str = "SELECT l.id, l.name, l.imported_at, \
     (SELECT count(*) FROM fee_list_item i WHERE i.list_id = l.id) FROM fee_list l";

fn list(conn: &Connection, id: &str) -> Result<FeeListInfo, StoreError> {
    conn.query_row(&format!("{LISTS} WHERE l.id = ?1"), [id], info_from_row)
        .optional()?
        .ok_or_else(|| invalid("Dieses Verzeichnis gibt es nicht mehr."))
}

fn items(conn: &Connection, id: &str) -> Result<Vec<FeeItem>, StoreError> {
    let mut stmt = conn.prepare_cached(
        "SELECT number, heading, text, note, min_fee, max_fee FROM fee_list_item \
         WHERE list_id = ?1 ORDER BY position",
    )?;
    Ok(stmt
        .query_map([id], |r| {
            Ok(FeeItem {
                number: r.get(0)?,
                heading: r.get(1)?,
                text: r.get(2)?,
                note: r.get(3)?,
                min: r.get::<_, Option<i64>>(4)?.map(Cents),
                max: r.get::<_, Option<i64>>(5)?.map(Cents),
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// Refuses a name another list than `id` has.
fn check_free(conn: &Connection, name: &str, id: &str) -> Result<(), StoreError> {
    let taken: Option<String> = conn
        .query_row(
            "SELECT name FROM fee_list WHERE name_key = ?1 AND id <> ?2",
            params![name_key(name), id],
            |r| r.get(0),
        )
        .optional()?;
    match taken {
        Some(other) => Err(invalid(format!("Ein Verzeichnis „{other}“ gibt es schon."))),
        None => Ok(()),
    }
}

fn insert_items(tx: &Transaction<'_>, id: &str, items: &[FeeItem]) -> Result<(), StoreError> {
    let mut stmt = tx.prepare(
        "INSERT INTO fee_list_item (list_id, position, number, heading, text, note, min_fee, \
         max_fee) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for (i, item) in items.iter().enumerate() {
        stmt.execute(params![
            id,
            i64::try_from(i).expect("short list"),
            item.number,
            item.heading,
            item.text,
            item.note,
            item.min.map(|c| c.0),
            item.max.map(|c| c.0)
        ])?;
    }
    Ok(())
}

fn record(
    tx: &Transaction<'_>,
    actor: UserId,
    subject: &str,
    id: &str,
    name: &str,
    items: &[FeeItem],
) -> Result<(), StoreError> {
    let mut hash = Sha256::new();
    hash.update(format!("{name}\n"));
    for item in items {
        hash.update(format!("{item:?}\n"));
    }
    audit::record_system(tx, Some(actor), subject, id, &hash.finalize())?;
    Ok(())
}

impl Store {
    /// The imported lists, ordered by name.
    pub fn fee_lists(&self) -> Result<Vec<FeeListInfo>, StoreError> {
        let mut stmt = self.conn().prepare_cached(LISTS)?;
        let mut all = stmt
            .query_map([], info_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        // Umlauts stand with their vowel, not behind „z“.
        all.sort_by_cached_key(|l| {
            (
                openprax_domain::patient::search_key(&l.name),
                l.name.clone(),
            )
        });
        Ok(all)
    }

    /// The list that already has this name, in whatever case.
    pub fn fee_list_named(&self, name: &str) -> Result<Option<FeeListInfo>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                &format!("{LISTS} WHERE l.name_key = ?1"),
                [name_key(name)],
                info_from_row,
            )
            .optional()?)
    }

    /// The items of one list, in the order of the file.
    pub fn fee_list_items(&self, id: &str) -> Result<Vec<FeeItem>, StoreError> {
        list(self.conn(), id)?;
        items(self.conn(), id)
    }

    /// For every imported list that has the number: its highest amount, in the
    /// order of the names.
    pub fn fee_list_maxima(&self, number: &str) -> Result<Vec<ListMaximum>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT l.id, l.name, max(coalesce(i.max_fee, i.min_fee)) FROM fee_list_item i \
             JOIN fee_list l ON l.id = i.list_id WHERE i.number = ?1 GROUP BY l.id ORDER BY l.name_key",
        )?;
        let found = stmt
            .query_map([number], |r| {
                Ok(match r.get::<_, Option<i64>>(2)? {
                    Some(max) => Some(ListMaximum {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        max: Cents(max),
                    }),
                    None => None,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(found.into_iter().flatten().collect())
    }

    /// Reads in a new list under its own name; returns its id.
    pub fn add_fee_list(
        &mut self,
        actor: UserId,
        name: &str,
        items: &[FeeItem],
    ) -> Result<String, StoreError> {
        let name = checked_name(name)?;
        let id = uuid::Uuid::now_v7().to_string();
        self.write(Some(actor), |tx| {
            check_free(tx, &name, &id)?;
            tx.execute(
                "INSERT INTO fee_list (id, name, name_key, imported_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, name, name_key(&name), now()],
            )?;
            insert_items(tx, &id, items)?;
            record(tx, actor, "fee_list_import", &id, &name, items)
        })?;
        Ok(id)
    }

    /// Replaces the content of a list; it keeps its name.
    pub fn replace_fee_list(
        &mut self,
        actor: UserId,
        id: &str,
        items: &[FeeItem],
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            let name = list(tx, id)?.name;
            tx.execute("DELETE FROM fee_list_item WHERE list_id = ?1", [id])?;
            insert_items(tx, id, items)?;
            tx.execute(
                "UPDATE fee_list SET imported_at = ?2 WHERE id = ?1",
                params![id, now()],
            )?;
            record(tx, actor, "fee_list_import", id, &name, items)
        })
    }

    pub fn rename_fee_list(
        &mut self,
        actor: UserId,
        id: &str,
        name: &str,
    ) -> Result<(), StoreError> {
        let name = checked_name(name)?;
        self.write(Some(actor), |tx| {
            if list(tx, id)?.name == name {
                return Ok(());
            }
            check_free(tx, &name, id)?;
            tx.execute(
                "UPDATE fee_list SET name = ?2, name_key = ?3 WHERE id = ?1",
                params![id, name, name_key(&name)],
            )?;
            record(tx, actor, "fee_list_rename", id, &name, &items(tx, id)?)
        })
    }

    pub fn delete_fee_list(&mut self, actor: UserId, id: &str) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            let name = list(tx, id)?.name;
            let gone = items(tx, id)?;
            // For these patients the price list is proposed again.
            tx.execute("DELETE FROM patient_fee_list WHERE list_id = ?1", [id])?;
            tx.execute("DELETE FROM fee_list_item WHERE list_id = ?1", [id])?;
            tx.execute("DELETE FROM fee_list WHERE id = ?1", [id])?;
            record(tx, actor, "fee_list_delete", id, &name, &gone)
        })
    }

    /// Keeps which list was used for a patient, to propose it the next time;
    /// `None` is the price list. One that is gone is not kept.
    pub fn remember_fee_list(
        &mut self,
        patient: PatientId,
        list: Option<&FeeList>,
    ) -> Result<(), StoreError> {
        let patient = patient.to_string();
        self.write(None, |tx| {
            tx.execute(
                "DELETE FROM patient_fee_list WHERE patient_id = ?1",
                [&patient],
            )?;
            match list {
                None => 0,
                Some(FeeList::Beihilfe) => tx.execute(
                    "INSERT INTO patient_fee_list (patient_id, list_id) VALUES (?1, NULL)",
                    [&patient],
                )?,
                Some(FeeList::Imported(id)) => tx.execute(
                    "INSERT INTO patient_fee_list (patient_id, list_id) \
                     SELECT ?1, id FROM fee_list WHERE id = ?2",
                    [&patient, id],
                )?,
            };
            Ok(())
        })
    }

    /// The list that was used for a patient the last time; `None` is the price
    /// list.
    pub fn proposed_fee_list(&self, patient: PatientId) -> Result<Option<FeeList>, StoreError> {
        let found: Option<Option<String>> = self
            .conn()
            .query_row(
                "SELECT list_id FROM patient_fee_list WHERE patient_id = ?1",
                [patient.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.map(|id| id.map_or(FeeList::Beihilfe, FeeList::Imported)))
    }
}
