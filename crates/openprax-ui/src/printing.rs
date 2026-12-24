//! Printing through the system's PDF viewer. The viewer needs a readable file,
//! so an unencrypted copy lies in the temporary folder of the signed-in user
//! until it is deleted: with the next one, on lock and on exit.
//!
//! Deleting can fail (on Windows while the viewer still has the file open)
//! and does not happen at all after a crash. So whatever is left over is looked
//! for at the start, on lock and on exit.

use std::path::Path;

use tempfile::NamedTempFile;

use crate::with_app;

pub const NOTE: &str = "Das PDF wird im Standardprogramm geöffnet. Beim Sperren löscht openPrax die \
     Datei wieder; schließen Sie dafür das PDF-Programm.";

const DOCUMENT: &str = "openprax-druck-";
const RECOVERY: &str = "openprax-notfallschluessel-";

/// The sheet with the Notfallschlüssel, readable only for this user.
pub fn recovery_file(pdf: &[u8]) -> Result<NamedTempFile, String> {
    write(RECOVERY, pdf)
}

fn write(prefix: &str, pdf: &[u8]) -> Result<NamedTempFile, String> {
    tempfile::Builder::new()
        .prefix(prefix)
        .suffix(".pdf")
        .tempfile()
        .and_then(|file| std::fs::write(file.path(), pdf).map(|()| file))
        .map_err(|e| e.to_string())
}

/// Shows a PDF in the system's viewer, to print it from there.
pub fn print_pdf(pdf: &[u8]) -> Result<(), String> {
    let file = write(DOCUMENT, pdf)?;
    let path = file.path().to_owned();
    with_app(|app| app.printed = Some(file));
    crate::open_with_system(&path)
}

/// Deletes copies that are left over.
pub fn sweep() {
    sweep_in(&std::env::temp_dir());
}

fn sweep_in(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_str().is_some_and(is_ours);
        // Not followed: a link is not a file openPrax has written.
        if ours && entry.file_type().is_ok_and(|t| t.is_file()) {
            // Still open in the viewer? Then the next lock or start does it.
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Exactly the names [`write`] gives.
fn is_ours(name: &str) -> bool {
    [DOCUMENT, RECOVERY].iter().any(|prefix| {
        name.strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(".pdf"))
            .is_some_and(|random| {
                random.len() == 6 && random.bytes().all(|b| b.is_ascii_alphanumeric())
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_our_copies_are_recognised() {
        for prefix in [DOCUMENT, RECOVERY] {
            let file = write(prefix, b"%PDF-").unwrap();
            let name = file.path().file_name().unwrap().to_str().unwrap();
            assert!(is_ours(name), "{name}");
        }
        for name in [
            "openprax-druck-.pdf",
            "openprax-druck-mein Brief.pdf",
            "openprax-druck-abc123.docx",
            "openprax-2026-12-24.pdf",
            "abc123.pdf",
        ] {
            assert!(!is_ours(name), "{name}");
        }
    }

    #[test]
    fn only_left_over_copies_are_deleted() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "openprax-druck-abc123.pdf",
            "openprax-notfallschluessel-Xyz789.pdf",
            "openprax-druck-Rechnung.pdf",
            "Rechnung.pdf",
        ] {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        std::fs::create_dir(dir.path().join("openprax-druck-folder.pdf")).unwrap();
        sweep_in(dir.path());
        let mut left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "Rechnung.pdf",
                "openprax-druck-Rechnung.pdf",
                "openprax-druck-folder.pdf"
            ]
        );
    }
}
