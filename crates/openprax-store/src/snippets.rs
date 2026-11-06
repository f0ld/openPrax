//! Textbausteine storage (P2-11). Snippets are practice-wide.

use openprax_domain::UserId;
use openprax_domain::snippet::normalize_shortcut;
use rusqlite::{OptionalExtension, params};

use crate::audit::{self, Op};
use crate::{Store, StoreError, now};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub id: String,
    pub shortcut: String,
    pub text: String,
}

impl Store {
    /// All snippets, sorted by shortcut.
    pub fn snippets(&self) -> Result<Vec<Snippet>, StoreError> {
        let mut stmt = self
            .conn()
            .prepare_cached("SELECT id, shortcut, text FROM snippet ORDER BY shortcut")?;
        let rows = stmt.query_map([], |r| {
            Ok(Snippet {
                id: r.get(0)?,
                shortcut: r.get(1)?,
                text: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The text for a shortcut (case-insensitive).
    pub fn snippet_text(&self, shortcut: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn()
            .prepare_cached("SELECT text FROM snippet WHERE shortcut = ?1")?
            .query_row([shortcut], |r| r.get(0))
            .optional()?)
    }

    /// Creates or replaces the snippet with this shortcut.
    pub fn save_snippet(
        &mut self,
        actor: UserId,
        shortcut: &str,
        text: &str,
    ) -> Result<Snippet, StoreError> {
        let shortcut = normalize_shortcut(shortcut).map_err(StoreError::Invalid)?;
        let text = text.trim().to_owned();
        if text.is_empty() {
            return Err(StoreError::Invalid("Der Textbaustein ist leer.".into()));
        }
        let existing: Option<String> = self
            .conn()
            .query_row(
                "SELECT id FROM snippet WHERE shortcut = ?1",
                [&shortcut],
                |r| r.get(0),
            )
            .optional()?;
        let id = self.write(Some(actor), |tx| {
            let (id, op) = if let Some(id) = existing {
                tx.execute("UPDATE snippet SET text = ?1, updated_at = ?2 WHERE id = ?3", params![text, now(), id])?;
                (id, Op::Update)
            } else {
                let id = uuid::Uuid::now_v7().to_string();
                tx.execute(
                    "INSERT INTO snippet (id, shortcut, text, owner_id, updated_at) VALUES (?1, ?2, ?3, NULL, ?4)",
                    params![id, shortcut, text, now()],
                )?;
                (id, Op::Insert)
            };
            audit::record_row(tx, Some(actor), "snippet", &id, op)?;
            Ok(id)
        })?;
        Ok(Snippet { id, shortcut, text })
    }

    /// Removes a snippet. Recorded as a purge in the audit log.
    pub fn delete_snippet(&mut self, actor: UserId, shortcut: &str) -> Result<(), StoreError> {
        let shortcut = normalize_shortcut(shortcut).map_err(StoreError::Invalid)?;
        self.write(Some(actor), |tx| {
            let id: Option<String> = tx
                .query_row(
                    "SELECT id FROM snippet WHERE shortcut = ?1",
                    [&shortcut],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(id) = id else { return Ok(()) };
            tx.execute("DELETE FROM snippet WHERE id = ?1", [&id])?;
            audit::record_purge(tx, Some(actor), "snippet", &id)?;
            Ok(())
        })
    }
}
