#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    /// Wrong password or recovery key, or the wrapped key was altered.
    #[error("Entschlüsselung fehlgeschlagen: falsches Passwort oder beschädigte Daten")]
    Decrypt,
    #[error("ungültige Schlüsselparameter: {0}")]
    Params(String),
    #[error("ungültiger Notfallschlüssel: {0}")]
    InvalidRecoveryKey(&'static str),
}
