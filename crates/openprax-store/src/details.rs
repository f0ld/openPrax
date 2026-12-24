//! Answers the practice's own documents need (P3-22): contact, supervisory
//! authority, recipients of data and so on. Every change is audited.

use openprax_domain::UserId;
use rusqlite::{OptionalExtension, params};

use crate::audit::{self, Op};
use crate::{Store, StoreError, now};

/// Facts about the practice beyond the letterhead. Empty means not answered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PracticeDetails {
    pub phone: String,
    pub email: String,
    /// Data-protection officer with contact, if there is one.
    pub officer: String,
    /// Supervisory authority with contact.
    pub authority: String,
    /// Recipients of patient data, one per line.
    pub recipients: String,
    /// Where the backups are kept.
    pub backup_place: String,
    /// Who looks after the computers.
    pub it_support: String,
    /// Which wording of the patient information was approved, and when:
    /// `<date> <SHA-256>`.
    pub notice_approval: String,
}

impl PracticeDetails {
    fn fields(&mut self) -> [(&'static str, &mut String); 8] {
        [
            ("phone", &mut self.phone),
            ("email", &mut self.email),
            ("officer", &mut self.officer),
            ("authority", &mut self.authority),
            ("recipients", &mut self.recipients),
            ("backup_place", &mut self.backup_place),
            ("it_support", &mut self.it_support),
            ("notice_approval", &mut self.notice_approval),
        ]
    }
}

impl Store {
    /// The stored values of these keys; empty if never set.
    pub fn details(&self, keys: &[&str]) -> Result<Vec<String>, StoreError> {
        let mut stmt = self
            .conn()
            .prepare_cached("SELECT value FROM practice_detail WHERE key = ?1")?;
        keys.iter()
            .map(|key| {
                let value = stmt.query_row([key], |r| r.get(0)).optional()?;
                Ok(value.unwrap_or_default())
            })
            .collect()
    }

    /// When and by whom a value was last changed; `None` if never set.
    pub fn detail_changed(&self, key: &str) -> Result<Option<(String, String)>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                "SELECT d.updated_at, u.display_name FROM practice_detail d \
                 JOIN user u ON u.id = d.author_id WHERE d.key = ?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// Saves the values that changed, each with an audit event.
    pub fn set_details(
        &mut self,
        actor: UserId,
        values: &[(&str, &str)],
    ) -> Result<(), StoreError> {
        let keys: Vec<&str> = values.iter().map(|(key, _)| *key).collect();
        let old = self.details(&keys)?;
        self.write(Some(actor), |tx| {
            for ((key, value), old) in values.iter().zip(&old) {
                let value = value.trim();
                if value == old {
                    continue;
                }
                let changed = tx.execute(
                    "UPDATE practice_detail SET value = ?2, updated_at = ?3, author_id = ?4 \
                     WHERE key = ?1",
                    params![key, value, now(), actor.to_string()],
                )?;
                let op = if changed == 0 {
                    tx.execute(
                        "INSERT INTO practice_detail (key, value, updated_at, author_id) \
                         VALUES (?1, ?2, ?3, ?4)",
                        params![key, value, now(), actor.to_string()],
                    )?;
                    Op::Insert
                } else {
                    Op::Update
                };
                audit::record_row(tx, Some(actor), "practice_detail", key, op)?;
            }
            Ok(())
        })
    }

    pub fn practice_details(&self) -> Result<PracticeDetails, StoreError> {
        let mut details = PracticeDetails::default();
        let keys = details.fields().map(|(key, _)| key);
        for ((_, field), value) in details.fields().into_iter().zip(self.details(&keys)?) {
            *field = value;
        }
        Ok(details)
    }

    /// Saves the answers that changed.
    pub fn set_practice_details(
        &mut self,
        actor: UserId,
        details: &PracticeDetails,
    ) -> Result<(), StoreError> {
        let mut details = details.clone();
        let fields = details.fields();
        let values: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.set_details(actor, &values)
    }
}
