//! The calendar at a provider that openPrax carries the appointments of a
//! practitioner to (REQ-CAL-19). The password is in the encrypted database
//! only: not in the audit log, not in an export, not in the settings file.

use openprax_domain::UserId;
use rusqlite::{OptionalExtension, params};
use zeroize::Zeroizing;

use crate::audit::{self, Op};
use crate::{Store, StoreError, now};

#[derive(Clone, PartialEq, Eq)]
pub struct CalendarLink {
    /// The practitioner.
    pub resource: String,
    /// The calendar itself, not the server.
    pub url: String,
    /// What the calendar is called at the provider.
    pub title: String,
    pub username: String,
    pub password: Zeroizing<String>,
    /// The name of the person instead of „Belegt“.
    pub with_names: bool,
}

/// Never the password, and not who signs in where.
impl std::fmt::Debug for CalendarLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CalendarLink")
            .field("resource", &self.resource)
            .field("with_names", &self.with_names)
            .finish_non_exhaustive()
    }
}

impl Store {
    pub fn calendar_links(&self) -> Result<Vec<CalendarLink>, StoreError> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT resource_id, url, title, username, password, with_names \
             FROM calendar_link ORDER BY resource_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(CalendarLink {
                resource: r.get(0)?,
                url: r.get(1)?,
                title: r.get(2)?,
                username: r.get(3)?,
                password: Zeroizing::new(r.get(4)?),
                with_names: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Creates the link of a practitioner, or replaces it.
    pub fn save_calendar_link(
        &mut self,
        actor: UserId,
        link: &CalendarLink,
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            let known: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM calendar_link WHERE resource_id = ?1",
                    [&link.resource],
                    |r| r.get(0),
                )
                .optional()?;
            tx.execute(
                "INSERT INTO calendar_link (resource_id, url, title, username, password, \
                 with_names, updated_at, author_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                 ON CONFLICT (resource_id) DO UPDATE SET url = excluded.url, \
                 title = excluded.title, username = excluded.username, \
                 password = excluded.password, with_names = excluded.with_names, \
                 updated_at = excluded.updated_at, author_id = excluded.author_id",
                params![
                    link.resource,
                    link.url,
                    link.title,
                    link.username,
                    link.password.as_str(),
                    link.with_names,
                    now(),
                    actor.to_string()
                ],
            )?;
            let op = if known.is_some() {
                Op::Update
            } else {
                Op::Insert
            };
            audit::record_row(tx, Some(actor), "calendar_link", &link.resource, op)?;
            Ok(())
        })
    }

    /// Forgets the link and its password.
    pub fn delete_calendar_link(
        &mut self,
        actor: UserId,
        resource: &str,
    ) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            let gone = tx.execute(
                "DELETE FROM calendar_link WHERE resource_id = ?1",
                [resource],
            )?;
            if gone > 0 {
                audit::record_purge(tx, Some(actor), "calendar_link", resource)?;
            }
            Ok(())
        })
    }
}
