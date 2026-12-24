//! Answers the practice's own documents need (P3-22): contact, supervisory
//! authority, recipients of data and so on. Every change is audited.

use openprax_domain::UserId;
use rusqlite::params;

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
    pub fn practice_details(&self) -> Result<PracticeDetails, StoreError> {
        let mut details = PracticeDetails::default();
        let mut stmt = self
            .conn()
            .prepare_cached("SELECT key, value FROM practice_detail")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (key, value) = row?;
            for (name, field) in details.fields() {
                if name == key {
                    field.clone_from(&value);
                }
            }
        }
        Ok(details)
    }

    /// Saves the answers that changed.
    pub fn set_practice_details(
        &mut self,
        actor: UserId,
        details: &PracticeDetails,
    ) -> Result<(), StoreError> {
        let mut old = self.practice_details()?;
        let mut new = details.clone();
        self.write(Some(actor), |tx| {
            for ((key, new), (_, old)) in new.fields().into_iter().zip(old.fields()) {
                let value = new.trim();
                if value == old.as_str() {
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
}
