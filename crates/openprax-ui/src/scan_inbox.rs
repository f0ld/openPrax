//! Watched scan folder (P2-14): new files appear in a "Scan-Eingang" list on
//! the open card and are attached with one click. The plaintext original is
//! then deleted from the folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Size and modification time of a file at the last poll.
pub type Snapshot = HashMap<PathBuf, (u64, SystemTime)>;

fn is_candidate(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    !(name.starts_with('.')
        || name.ends_with('~')
        || [".tmp", ".part", ".crdownload", ".partial"]
            .iter()
            .any(|s| name.to_ascii_lowercase().ends_with(s)))
}

/// Lists the folder and returns the files that are *ready*: unchanged in
/// size and modification time since the previous poll, so a file the scanner
/// is still writing is not picked up. Returns the ready files (oldest first)
/// and the snapshot for the next poll.
#[must_use]
pub fn poll(dir: &Path, previous: &Snapshot) -> (Vec<PathBuf>, Snapshot) {
    let mut now = Snapshot::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let path = e.path();
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_file() && meta.len() > 0 && is_candidate(&path) {
                now.insert(
                    path,
                    (
                        meta.len(),
                        meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    ),
                );
            }
        }
    }
    let mut ready: Vec<(SystemTime, PathBuf)> = now
        .iter()
        .filter(|(p, v)| previous.get(*p) == Some(v))
        .map(|(p, (_, t))| (*t, p.clone()))
        .collect();
    ready.sort();
    (ready.into_iter().map(|(_, p)| p).collect(), now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_become_ready_when_stable() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("scan001.pdf"), b"%PDF-1.4 a").unwrap();
        std::fs::write(dir.join(".hidden"), b"x").unwrap();
        std::fs::write(dir.join("scan002.pdf.part"), b"x").unwrap();
        std::fs::write(dir.join("leer.pdf"), b"").unwrap();

        let (ready, snap) = poll(dir, &Snapshot::new());
        assert!(ready.is_empty(), "nothing is ready on first sight");
        let (ready, snap) = poll(dir, &snap);
        assert_eq!(ready, vec![dir.join("scan001.pdf")]);

        // A growing file is not ready until it stops changing.
        std::fs::write(dir.join("scan001.pdf"), b"%PDF-1.4 a, more pages").unwrap();
        let (ready, snap) = poll(dir, &snap);
        assert!(ready.is_empty());
        let (ready, _) = poll(dir, &snap);
        assert_eq!(ready.len(), 1);
    }

    #[test]
    fn missing_folder_is_empty() {
        let (ready, snap) = poll(Path::new("/nonexistent/openprax-scan"), &Snapshot::new());
        assert!(ready.is_empty() && snap.is_empty());
    }
}
