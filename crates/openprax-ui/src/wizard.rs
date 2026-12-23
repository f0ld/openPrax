//! Validation for the setup wizard, kept free of UI code so it can be tested.

use std::path::Path;

use openprax_crypto::RecoveryKey;
use openprax_store::DataDir;
use openprax_store::users::MIN_PASSWORD_LEN;

/// Step 1: practice data.
pub fn check_practice(name: &str, owner: &str) -> Result<(), String> {
    if name.trim().is_empty() || owner.trim().is_empty() {
        return Err("Bitte Praxisname und Inhaber/in angeben.".into());
    }
    Ok(())
}

/// Step 2: account.
pub fn check_account(login: &str, password: &str, repeat: &str) -> Result<(), String> {
    if login.trim().is_empty() {
        return Err("Bitte einen Anmeldenamen angeben.".into());
    }
    if login.trim().chars().any(char::is_whitespace) {
        return Err("Der Anmeldename darf keine Leerzeichen enthalten.".into());
    }
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(format!(
            "Das Passwort muss mindestens {MIN_PASSWORD_LEN} Zeichen lang sein."
        ));
    }
    if password != repeat {
        return Err("Die Passwörter stimmen nicht überein.".into());
    }
    Ok(())
}

/// Step 3: locations.
pub fn check_locations(data_dir: &str, backup_dir: &str) -> Result<(), String> {
    if data_dir.trim().is_empty() || backup_dir.trim().is_empty() {
        return Err("Bitte Datenverzeichnis und Sicherungsziel angeben.".into());
    }
    let data = Path::new(data_dir.trim());
    if DataDir::new(data).exists() {
        return Err("In diesem Verzeichnis gibt es bereits eine Praxis.".into());
    }
    check_backup_dir(&DataDir::new(data), Path::new(backup_dir.trim()))
}

/// Also used when the target is changed later (P3-32).
pub fn check_backup_dir(data: &DataDir, backup: &Path) -> Result<(), String> {
    if !backup.is_absolute() {
        return Err("Bitte den vollständigen Pfad des Sicherungsziels angeben.".into());
    }
    if backup.starts_with(data.root()) {
        return Err("Das Sicherungsziel darf nicht im Datenverzeichnis liegen.".into());
    }
    Ok(())
}

/// Step 4: the re-typed recovery key must match.
pub fn check_recovery(shown: &RecoveryKey, typed: &str) -> Result<(), String> {
    match RecoveryKey::parse(typed) {
        Ok(k) if &k == shown => Ok(()),
        _ => Err("Der eingegebene Schlüssel stimmt nicht überein. Bitte sorgfältig prüfen.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_rules() {
        assert!(check_account("erika", "lang-genug-123", "lang-genug-123").is_ok());
        assert!(check_account("", "lang-genug-123", "lang-genug-123").is_err());
        assert!(check_account("er ika", "lang-genug-123", "lang-genug-123").is_err());
        assert!(check_account("erika", "kurz", "kurz").is_err());
        assert!(check_account("erika", "lang-genug-123", "lang-genug-124").is_err());
    }

    #[test]
    fn locations_must_differ_and_be_new() {
        let tmp = tempfile::TempDir::new().unwrap();
        let d = tmp.path().join("praxis");
        let ds = d.to_string_lossy();
        assert!(check_locations(&ds, &tmp.path().join("usb").to_string_lossy()).is_ok());
        assert!(check_locations(&ds, &d.join("backups").to_string_lossy()).is_err());
        assert!(check_locations("", "x").is_err());
    }

    #[test]
    fn recovery_must_match_but_parsing_is_forgiving() {
        let k = RecoveryKey::generate();
        assert!(check_recovery(&k, &k.display_grouped().to_lowercase().replace('-', " ")).is_ok());
        assert!(check_recovery(&k, &RecoveryKey::generate().display_grouped()).is_err());
        assert!(check_recovery(&k, "").is_err());
    }
}
