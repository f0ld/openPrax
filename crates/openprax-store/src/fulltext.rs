//! Full-text search over all entries (P2-16, spec 7.2 „Search everything“).

use openprax_domain::entry::EntryKind;
use openprax_domain::patient::search_key;
use openprax_domain::{EntryId, PatientId};
use rusqlite::{Connection, params};

use crate::{Store, StoreError};

/// Minimum length of a search word (trigram index).
pub const MIN_WORD: usize = 3;

/// One hit: the entry, its patient and a snippet of the original text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FulltextHit {
    pub entry_id: EntryId,
    pub patient_id: PatientId,
    pub patient_name: String,
    pub kind: EntryKind,
    pub created_at: String,
    pub snippet: String,
}

/// Search words: folded, at least [`MIN_WORD`] characters.
fn words(query: &str) -> Vec<String> {
    search_key(query)
        .split(' ')
        .filter(|w| w.chars().count() >= MIN_WORD)
        .map(str::to_owned)
        .collect()
}

/// (Re)indexes one entry's current text. Call in the write transaction.
pub(crate) fn index_entry(conn: &Connection, entry: EntryId, body: &str) -> Result<(), StoreError> {
    let rowid: i64 = conn.query_row(
        "SELECT rowid FROM entry WHERE id = ?1",
        [entry.to_string()],
        |r| r.get(0),
    )?;
    conn.execute("DELETE FROM entry_fts WHERE rowid = ?1", [rowid])?;
    conn.execute(
        "INSERT INTO entry_fts (rowid, text) VALUES (?1, ?2)",
        params![rowid, search_key(body)],
    )?;
    Ok(())
}

/// Rebuilds the whole index from the current entry versions (after the
/// schema upgrade that introduces it).
pub(crate) fn rebuild(conn: &Connection) -> Result<usize, StoreError> {
    conn.execute("DELETE FROM entry_fts", [])?;
    let mut read = conn.prepare(
        "SELECT e.rowid, v.body FROM entry e JOIN entry_version v ON v.entry_id = e.id \
         AND v.version = (SELECT max(version) FROM entry_version WHERE entry_id = e.id)",
    )?;
    let mut write = conn.prepare("INSERT INTO entry_fts (rowid, text) VALUES (?1, ?2)")?;
    let mut n = 0;
    let mut rows = read.query([])?;
    while let Some(r) = rows.next()? {
        let (rowid, body): (i64, String) = (r.get(0)?, r.get(1)?);
        write.execute(params![rowid, search_key(&body)])?;
        n += 1;
    }
    Ok(n)
}

/// Cuts about `width` characters of `body` around the first occurrence of
/// `word` (folded comparison), with ellipses.
#[must_use]
pub fn snippet(body: &str, word: &str, width: usize) -> String {
    // Fold char by char, remembering where each folded char came from.
    let chars: Vec<char> = body.chars().collect();
    let mut folded = String::new();
    let mut origin = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        let f = search_key(&c.to_string());
        let f = if f.is_empty() { " ".to_owned() } else { f };
        for fc in f.chars() {
            folded.push(fc);
            origin.push(i);
        }
    }
    let start_char = folded
        .find(word)
        .map(|byte| folded[..byte].chars().count())
        .and_then(|fi| origin.get(fi).copied())
        .unwrap_or(0);
    let from = start_char.saturating_sub(width / 3);
    let to = (from + width).min(chars.len());
    let mut out: String = chars[from..to]
        .iter()
        .collect::<String>()
        .replace('\n', " ");
    if from > 0 {
        out.insert(0, '…');
    }
    if to < chars.len() {
        out.push('…');
    }
    out
}

impl Store {
    /// Rebuilds the full-text index from the stored entries (runs
    /// automatically after the upgrade to schema v6; also an admin repair).
    pub fn rebuild_fulltext_index(&mut self) -> Result<usize, StoreError> {
        self.write(None, |tx| rebuild(tx))
    }

    /// Searches the current text of all entries. Every word must occur
    /// (substring, umlaut-tolerant). Most recently saved first; blocked
    /// records excluded.
    pub fn fulltext_search(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<FulltextHit>, StoreError> {
        let words = words(query);
        if words.is_empty() {
            return Err(StoreError::Invalid(format!(
                "Bitte mindestens {MIN_WORD} Zeichen eingeben."
            )));
        }
        let fts_query = words
            .iter()
            .map(|w| format!("\"{}\"", w.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" AND ");
        let lim = i64::try_from(limit).unwrap_or(i64::MAX);
        // Walk the index backwards by rowid (= save order) and stop after
        // `limit` visible hits; only those are joined with their versions.
        // Results are in save order, so a back-dated entry appears where it
        // was saved. Keeps common words fast (spec 4: < 300 ms).
        let mut stmt = self.conn().prepare_cached(
            "WITH hit AS (SELECT e.id, e.patient_id, pc.display_name, e.kind, e.created_at, f.rowid AS r \
               FROM entry_fts f JOIN entry e ON e.rowid = f.rowid \
               JOIN patient_current pc ON pc.patient_id = e.patient_id \
               WHERE entry_fts MATCH ?1 AND pc.hidden = 0 ORDER BY f.rowid DESC LIMIT ?2) \
             SELECT hit.id, hit.patient_id, hit.display_name, hit.kind, hit.created_at, v.body FROM hit \
             JOIN entry_version v ON v.entry_id = hit.id \
              AND v.version = (SELECT max(version) FROM entry_version WHERE entry_id = hit.id) \
             ORDER BY hit.r DESC",
        )?;
        let conv = |e: Box<dyn std::error::Error + Send + Sync>| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e)
        };
        let first = words[0].clone();
        let rows = stmt.query_map(params![fts_query, lim], |r| {
            let id: String = r.get(0)?;
            let patient: String = r.get(1)?;
            let kind: String = r.get(3)?;
            let body: String = r.get(5)?;
            Ok(FulltextHit {
                entry_id: id.parse().map_err(|e| conv(Box::new(e)))?,
                patient_id: patient.parse().map_err(|e| conv(Box::new(e)))?,
                patient_name: r.get(2)?,
                kind: EntryKind::from_code(&kind).unwrap_or_default(),
                created_at: r.get(4)?,
                snippet: snippet(&body, &first, 140),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_words() {
        assert_eq!(
            words("Kopf-Schmerz in Rücken"),
            vec!["kopf", "schmerz", "rucken"]
        );
        assert!(words("ab c").is_empty());
    }

    #[test]
    fn snippets_point_at_the_match() {
        let body = "Seit drei Wochen zunehmende Erschöpfung. Außerdem Kopfschmerzen am Nachmittag, Besserung durch Ruhe.";
        let s = snippet(body, "schmerz", 30);
        assert!(s.contains("Kopfschmerzen"), "{s}");
        assert!(s.starts_with('…') && s.ends_with('…'));
        let s = snippet(body, "erschopfung", 200);
        assert_eq!(s, body);
        assert!(snippet("Fußbad", "fussbad", 20).contains("Fußbad"));
    }
}
