//! Batches („Ch.-B.“) of products that were used (P6-14, REQ-RX-14).
//!
//! What was applied is text on the card, so that correcting and searching work
//! as for every entry. Here is how such a line is written, and how a batch is
//! found again, also where somebody typed it by hand.

use crate::product::line;

/// The longest batch number.
pub const MAX_BATCH: usize = 100;

/// The batch as typed, in one line and within the limits.
pub fn checked_batch(batch: &str) -> Result<String, String> {
    line(batch, MAX_BATCH, "Die Charge")
}

/// „Mittel A, 2 ml i.m., Ch.-B. 12A34“. Amount and batch may be empty.
#[must_use]
pub fn applied_line(name: &str, amount: &str, batch: &str) -> String {
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut parts = vec![words(name), words(amount)];
    let batch = words(batch);
    if !batch.is_empty() {
        parts.push(format!("Ch.-B. {batch}"));
    }
    parts.retain(|p| !p.is_empty());
    parts.join(", ")
}

/// How a text names a batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Named {
    /// After „Ch.-B.“ or „Charge“.
    AsBatch,
    /// The same characters somewhere else.
    Somewhere,
}

/// A word of letters and digits and what stands between it and the word before.
struct Word {
    text: String,
    gap: String,
}

fn words(line: &str) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let mut gap = String::new();
    let mut inside = false;
    for c in line.chars() {
        if c.is_alphanumeric() {
            if !inside {
                out.push(Word {
                    text: String::new(),
                    gap: std::mem::take(&mut gap),
                });
                inside = true;
            }
            if let Some(word) = out.last_mut() {
                word.text.extend(c.to_lowercase());
            }
        } else {
            gap.push(c);
            inside = false;
        }
    }
    out
}

/// Letters and digits only: „ab-12 34“ is „AB1234“.
#[must_use]
pub fn batch_key(batch: &str) -> String {
    batch
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether the words begin with the batch. Whole words only: „12A3“ is not
/// found in „12A34“.
fn begins(words: &[Word], key: &str, dots: bool) -> bool {
    let mut rest = key;
    for (i, word) in words.iter().enumerate() {
        let joined = |c: char| c.is_whitespace() || "-–/_".contains(c) || (dots && c == '.');
        if i > 0 && !word.gap.chars().all(joined) {
            return false;
        }
        match rest.strip_prefix(word.text.as_str()) {
            Some("") => return true,
            Some(more) => rest = more,
            None => return false,
        }
    }
    false
}

/// The first line of `text` that names the batch, and how. Upper and lower
/// case, spaces and hyphens do not matter, because people copy them from tiny
/// print.
#[must_use]
pub fn find_batch<'a>(text: &'a str, batch: &str) -> Option<(Named, &'a str)> {
    let key = batch_key(batch);
    if key.is_empty() {
        return None;
    }
    let mut found = None;
    for line in text.lines() {
        let words = words(line);
        for at in 0..words.len() {
            let before = |n: usize| at.checked_sub(n).map(|i| words[i].text.as_str());
            // „Ch.-B. Nr. 12A34“
            let skip = usize::from(matches!(before(1), Some("nr" | "nummer")));
            let marked = matches!(
                (before(2 + skip), before(1 + skip)),
                (Some("ch"), Some("b"))
            ) || matches!(
                before(1 + skip),
                Some("charge" | "chargennr" | "chargennummer")
            );
            if marked && begins(&words[at..], &key, true) {
                return Some((Named::AsBatch, line.trim()));
            }
            if found.is_none() && begins(&words[at..], &key, batch.contains('.')) {
                found = Some((Named::Somewhere, line.trim()));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_what_how_much_and_which_batch() {
        assert_eq!(
            applied_line(" Mittel  A ", "2 ml i.m.", "12A34"),
            "Mittel A, 2 ml i.m., Ch.-B. 12A34"
        );
        assert_eq!(applied_line("Mittel A", "", " "), "Mittel A");
    }

    #[test]
    fn a_batch_is_found_however_it_was_typed() {
        let text = "Injektion links\nMittel A, 2 ml i.m., Ch.-B. AB-12 34 langsam\nMittel B";
        for batch in ["AB-12 34", "ab1234", "AB 1234", " ab-1234 "] {
            assert_eq!(
                find_batch(text, batch),
                Some((
                    Named::AsBatch,
                    "Mittel A, 2 ml i.m., Ch.-B. AB-12 34 langsam"
                )),
                "{batch}"
            );
        }
        // The line of the panel, whatever the batch looks like.
        for batch in ["12.34/5", "7", "X_9", "Lot 8 B"] {
            let text = applied_line("Mittel A", "1 Ampulle", batch);
            assert_eq!(
                find_batch(&text, batch).map(|f| f.0),
                Some(Named::AsBatch),
                "{batch}"
            );
        }
        for text in ["Charge: 12a34.", "Ch.B. 12A34", "Ch.-B. Nr. 12A34"] {
            assert_eq!(
                find_batch(text, "12A34"),
                Some((Named::AsBatch, text)),
                "{text}"
            );
        }
    }

    #[test]
    fn only_whole_batches_count() {
        let text = "Mittel A, Ch.-B. 12A34";
        for batch in ["12A3", "2A34", "12A345", "", " - "] {
            assert_eq!(find_batch(text, batch), None, "{batch}");
        }
        assert_eq!(
            find_batch("Packung 12A34 mitgegeben", "12A34"),
            Some((Named::Somewhere, "Packung 12A34 mitgegeben"))
        );
        // A day is not a batch.
        assert_eq!(find_batch("wieder am 12.11.", "1211"), None);
        // The marked one wins, although it comes later.
        let (how, line) = find_batch("Lager 777\nMittel B, Ch.-B. 777", "777").unwrap();
        assert_eq!((how, line), (Named::AsBatch, "Mittel B, Ch.-B. 777"));
    }

    #[test]
    fn a_batch_has_a_limit() {
        assert_eq!(checked_batch(" 12 \n A ").unwrap(), "12 A");
        assert!(checked_batch(&"1".repeat(MAX_BATCH + 1)).is_err());
    }
}
