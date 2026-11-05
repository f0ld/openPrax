//! ICD-10-GM catalogue storage and search (P2-12, P2-13).

use openprax_domain::UserId;
use openprax_domain::patient::search_key;
use rusqlite::params;
use sha2::{Digest, Sha256};

use crate::audit;
use crate::{Store, StoreError};

/// One catalogue entry, as imported or found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcdEntry {
    pub code: String,
    pub title: String,
    pub terminal: bool,
}

/// A search hit, with the catalogue version it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcdHit {
    pub version: String,
    pub entry: IcdEntry,
}

fn looks_like_code(q: &str) -> bool {
    let mut c = q.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic())
        && c.clone().next().is_some_and(|s| s.is_ascii_digit())
        && c.all(|ch| ch.is_ascii_digit() || ch == '.')
}

impl Store {
    /// Imports a catalogue version, replacing an earlier import of the same version.
    pub fn import_icd(
        &mut self,
        actor: UserId,
        version: &str,
        entries: &[IcdEntry],
    ) -> Result<usize, StoreError> {
        if entries.is_empty() {
            return Err(StoreError::Invalid("Der Katalog ist leer.".into()));
        }
        let mut hash = Sha256::new();
        for e in entries {
            hash.update(e.code.as_bytes());
            hash.update([0]);
            hash.update(e.title.as_bytes());
            hash.update([u8::from(e.terminal)]);
        }
        let digest = hash.finalize();
        self.write(Some(actor), |tx| {
            tx.execute("DELETE FROM icd_code WHERE version = ?1", [version])?;
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO icd_code (version, code, title, search_key, terminal) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for e in entries {
                stmt.execute(params![version, e.code, e.title, search_key(&e.title), e.terminal])?;
            }
            audit::record_system(tx, Some(actor), "icd_import", version, &digest)?;
            Ok(entries.len())
        })
    }

    /// Imported catalogue versions, newest first.
    pub fn icd_versions(&self) -> Result<Vec<String>, StoreError> {
        let mut stmt = self
            .conn()
            .prepare("SELECT DISTINCT version FROM icd_code ORDER BY version DESC")?;
        Ok(stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// Searches the newest catalogue by code prefix (`M54`, `m54.5`) or by
    /// words of the title, umlaut-tolerant (`kreuz`, `durchschlafstorung`).
    /// Terminal (codable) entries come first.
    pub fn search_icd(&self, query: &str, limit: usize) -> Result<Vec<IcdHit>, StoreError> {
        let Some(version) = self.icd_versions()?.into_iter().next() else {
            return Ok(Vec::new());
        };
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let lim = i64::try_from(limit).unwrap_or(i64::MAX);
        let map = |r: &rusqlite::Row<'_>| {
            Ok(IcdHit {
                version: version.clone(),
                entry: IcdEntry {
                    code: r.get(0)?,
                    title: r.get(1)?,
                    terminal: r.get(2)?,
                },
            })
        };
        if looks_like_code(q) {
            let prefix = q.to_ascii_uppercase();
            let mut stmt = self.conn().prepare_cached(
                "SELECT code, title, terminal FROM icd_code WHERE version = ?1 AND code >= ?2 AND code < ?3 \
                 ORDER BY code LIMIT ?4",
            )?;
            return Ok(stmt
                .query_map(
                    params![version, prefix, format!("{prefix}\u{10FFFF}"), lim],
                    map,
                )?
                .collect::<Result<_, _>>()?);
        }
        let words: Vec<String> = search_key(q)
            .split(' ')
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect();
        let conditions = (0..words.len())
            .map(|i| format!("instr(search_key, ?{}) > 0", i + 2))
            .chain(std::iter::once("version = ?1".to_owned()))
            .collect::<Vec<_>>()
            .join(" AND ");
        let sql = format!(
            "SELECT code, title, terminal FROM icd_code WHERE {conditions} \
             ORDER BY terminal DESC, length(title), code LIMIT ?{}",
            words.len() + 2
        );
        let mut values: Vec<&dyn rusqlite::ToSql> = vec![&version];
        for w in &words {
            values.push(w);
        }
        values.push(&lim);
        let mut stmt = self.conn().prepare(&sql)?;
        Ok(stmt
            .query_map(values.as_slice(), map)?
            .collect::<Result<_, _>>()?)
    }
}
