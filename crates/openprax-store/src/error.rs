use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("Datenbankfehler: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Dateifehler bei {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Crypto(#[from] openprax_crypto::CryptoError),
    #[error(
        "Die Datenbank ist bereits auf einem anderen Arbeitsplatz oder in einem anderen Fenster geöffnet"
    )]
    Locked,
    #[error("Im Verzeichnis {0} existiert bereits eine Praxis")]
    AlreadyExists(PathBuf),
    #[error("Im Verzeichnis {0} wurde keine Praxis gefunden")]
    NotFound(PathBuf),
    #[error("Falscher Schlüssel oder beschädigte Datenbank")]
    BadKey,
    #[error("Die Datenbank hat Version {found}, diese Programmversion kennt nur bis {supported}")]
    TooNew { found: u32, supported: u32 },
    #[error("Benutzer {0} nicht gefunden oder deaktiviert")]
    UnknownUser(String),
    #[error("Ungültige Schlüsseldatei: {0}")]
    KeySlots(String),
    #[error("Sicherung: {0}")]
    Backup(String),
    #[error("Das Sicherungsziel {0} ist nicht erreichbar")]
    TargetMissing(PathBuf),
    #[error("Abgebrochen")]
    Cancelled,
    #[error("{}", .0.iter().map(|e| e.message.as_str()).collect::<Vec<_>>().join(" "))]
    Validation(Vec<openprax_domain::patient::FieldError>),
    /// A sheet is issued exactly as it was shown (REQ-RX-7).
    #[error("Seit der Vorschau hat sich etwas geändert. Bitte die neue Vorschau prüfen.")]
    PreviewOutdated,
    #[error("{0}")]
    Invalid(String),
}

impl StoreError {
    pub(crate) fn io(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.into();
        move |source| Self::Io { path, source }
    }
}

impl From<openprax_domain::booking::BookingError> for StoreError {
    fn from(e: openprax_domain::booking::BookingError) -> Self {
        Self::Invalid(match e.line {
            Some(line) => format!("Zeile {}: {}", line + 1, e.message),
            None => e.message,
        })
    }
}
