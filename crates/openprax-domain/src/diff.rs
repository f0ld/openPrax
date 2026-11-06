//! Word-level diff for the history view (P2-10).

/// One piece of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change<'a> {
    Same(&'a str),
    Removed(&'a str),
    Added(&'a str),
}

/// Longest-common-subsequence diff over whitespace-separated words. Inputs
/// longer than `MAX_WORDS` fall back to "all removed, all added".
#[must_use]
pub fn diff_words<'a>(old: &'a str, new: &'a str) -> Vec<Change<'a>> {
    const MAX_WORDS: usize = 2_000;
    let a: Vec<&str> = old.split_whitespace().collect();
    let b: Vec<&str> = new.split_whitespace().collect();
    if a.len() > MAX_WORDS || b.len() > MAX_WORDS {
        return a
            .into_iter()
            .map(Change::Removed)
            .chain(b.into_iter().map(Change::Added))
            .collect();
    }
    // lcs[i][j] = LCS length of a[i..] and b[j..]
    let mut lcs = vec![vec![0u16; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push(Change::Same(a[i]));
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            out.push(Change::Removed(a[i]));
            i += 1;
        } else {
            out.push(Change::Added(b[j]));
            j += 1;
        }
    }
    out.extend(a[i..].iter().copied().map(Change::Removed));
    out.extend(b[j..].iter().copied().map(Change::Added));
    out
}

/// A compact summary for display: `−alt +neu` for each changed run.
#[must_use]
pub fn summary(old: &str, new: &str) -> String {
    let mut parts = Vec::new();
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    let mut flush = |removed: &mut Vec<&str>, added: &mut Vec<&str>| {
        if !removed.is_empty() {
            parts.push(format!("−„{}“", removed.join(" ")));
        }
        if !added.is_empty() {
            parts.push(format!("+„{}“", added.join(" ")));
        }
        removed.clear();
        added.clear();
    };
    for c in diff_words(old, new) {
        match c {
            Change::Same(_) => flush(&mut removed, &mut added),
            Change::Removed(w) => removed.push(w),
            Change::Added(w) => added.push(w),
        }
    }
    flush(&mut removed, &mut added);
    parts.join("  ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_diff() {
        assert_eq!(
            diff_words("RR 120/80 mmHg", "RR 130/80 mmHg"),
            vec![
                Change::Same("RR"),
                Change::Removed("120/80"),
                Change::Added("130/80"),
                Change::Same("mmHg")
            ]
        );
        assert_eq!(
            summary("RR 120/80 mmHg", "RR 130/80 mmHg"),
            "−„120/80“  +„130/80“"
        );
        assert_eq!(summary("a b", "a b c"), "+„c“");
        assert_eq!(summary("gleich", "gleich"), "");
    }
}
