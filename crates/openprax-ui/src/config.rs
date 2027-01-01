//! Per-machine settings. Contains no patient data: paths and display
//! preferences only. Stored as JSON in the OS config directory, or at
//! `OPENPRAX_CONFIG` if set (used by tests and portable installs). Then the
//! practice and its backups lie beside that file unless it says otherwise, so
//! that a test never ends up in the folders of a real practice.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use jiff::civil::Date;
use semver::Version;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one line of the file and one switch in the settings"
)]
pub struct Config {
    pub data_dir: PathBuf,
    pub backup_dir: PathBuf,
    pub dark: bool,
    pub font_scale: f32,
    /// The window fills the screen at the start.
    pub maximized: bool,
    pub idle_minutes: u32,
    /// Set once the Inhaber has re-typed the recovery key (spec 7.1).
    pub recovery_confirmed: bool,
    /// Shown on the unlock screen, before the database can be read.
    pub practice_name: String,
    /// Hour of the daily backup (P3-32).
    pub backup_hour: u32,
    /// Backups in the target that do not fit the audit log and have been
    /// mentioned already (file names).
    pub reported_backups: Vec<String>,
    /// Folder the scanner writes into (Scan-Eingang); none if empty.
    pub scan_dir: Option<PathBuf>,
    /// Folder for receipts of the accounting; none if empty.
    pub receipt_dir: Option<PathBuf>,
    /// Search for new versions once a week (P3-19); off unless chosen.
    pub update_check: bool,
    pub update_checked_on: Option<Date>,
    /// Newest version seen in the last successful search.
    pub update_known: Option<Version>,
    /// The calendar shows initials (threat T40).
    pub hide_names: bool,
    /// The calendar file that is written again after every change (P5-19).
    pub calendar_file: Option<CalendarFile>,
    /// The Inhaber has said whether openPrax may search.
    pub update_asked: bool,
    /// Version that was about to take the place of this one: the next start
    /// says whether it worked.
    pub update_started: Option<Version>,
}

/// The times of one practitioner, by the ID in the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarFile {
    pub person: String,
    pub path: PathBuf,
    /// The file on disk holds names. Set before a file with names is written
    /// and cleared only after one without names was; so it is never wrong in
    /// the harmless direction only. Files of before this existed have none.
    #[serde(default)]
    pub holds_names: bool,
}

impl Default for Config {
    fn default() -> Self {
        let data = directories::ProjectDirs::from("org", "openprax", "openPrax").map_or_else(
            || PathBuf::from("openprax-daten"),
            // Not the roaming profile: Windows would copy the open database
            // to a server when signing out.
            |d| d.data_local_dir().to_owned(),
        );
        Self {
            data_dir: data.join("praxis"),
            backup_dir: data.join("sicherungen"),
            dark: false,
            font_scale: 1.0,
            maximized: true,
            idle_minutes: 5,
            recovery_confirmed: false,
            practice_name: String::new(),
            backup_hour: 12,
            reported_backups: Vec::new(),
            scan_dir: None,
            receipt_dir: None,
            update_check: false,
            update_checked_on: None,
            update_known: None,
            hide_names: false,
            calendar_file: None,
            update_asked: false,
            update_started: None,
        }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        std::env::var_os("OPENPRAX_CONFIG").map_or_else(Self::usual_path, PathBuf::from)
    }

    fn usual_path() -> PathBuf {
        directories::ProjectDirs::from("org", "openprax", "openPrax").map_or_else(
            || PathBuf::from("openprax.json"),
            |d| d.config_dir().join("config.json"),
        )
    }

    /// The defaults for a config file at `path`.
    fn defaults(path: &Path) -> Self {
        let mut c = Self::default();
        if path != Self::usual_path() {
            let folder = path.parent().unwrap_or(Path::new(""));
            c.data_dir = folder.join("praxis");
            c.backup_dir = folder.join("sicherungen");
        }
        c
    }

    /// Loads the config; what is missing, or the whole file, gets the defaults.
    pub fn load(path: &Path) -> Result<Self> {
        let defaults = Self::defaults(path);
        match fs::read(path) {
            Ok(data) => {
                let mut given: serde_json::Map<String, serde_json::Value> =
                    serde_json::from_slice(&data)
                        .with_context(|| format!("{} ist ungültig", path.display()))?;
                for (key, folder) in [
                    ("data_dir", &defaults.data_dir),
                    ("backup_dir", &defaults.backup_dir),
                ] {
                    if !given.contains_key(key) {
                        given.insert(key.into(), serde_json::to_value(folder)?);
                    }
                }
                serde_json::from_value(given.into())
                    .with_context(|| format!("{} ist ungültig", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(defaults),
            Err(e) => Err(e).with_context(|| format!("{} nicht lesbar", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn backup_hour(&self) -> i8 {
        i8::try_from(self.backup_hour.min(23)).unwrap_or(12)
    }

    /// Font scale clamped to the supported 100–200 % (spec 4).
    pub fn clamped_font_scale(&self) -> f32 {
        self.font_scale.clamp(1.0, 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_gives_defaults_and_round_trips() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("sub/config.json");
        let mut c = Config::load(&path).unwrap();
        assert_eq!(c.idle_minutes, Config::default().idle_minutes);
        c.dark = true;
        c.font_scale = 1.5;
        c.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), c);
    }

    /// A kept calendar file of before the names existed holds none.
    #[test]
    fn an_old_kept_calendar_file_holds_no_names() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("c.json");
        let old = br#"{"calendar_file": {"person": "p", "path": "/a/praxis.ics"}}"#;
        fs::write(&path, old).unwrap();
        let file = Config::load(&path).unwrap().calendar_file.unwrap();
        assert!(!file.holds_names);
        let mut c = Config::load(&path).unwrap();
        c.calendar_file.as_mut().unwrap().holds_names = true;
        c.save(&path).unwrap();
        assert!(
            Config::load(&path)
                .unwrap()
                .calendar_file
                .unwrap()
                .holds_names
        );
    }

    /// A config of its own never leads to the folders of the real practice.
    #[test]
    fn another_config_file_has_folders_of_its_own() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("c.json");
        let c = Config::load(&path).unwrap();
        assert_eq!(c.data_dir, tmp.path().join("praxis"));
        assert_eq!(c.backup_dir, tmp.path().join("sicherungen"));
        // Also if the file names only one of them.
        fs::write(&path, br#"{"data_dir": "/anderswo"}"#).unwrap();
        let c = Config::load(&path).unwrap();
        assert_eq!(c.data_dir, Path::new("/anderswo"));
        assert_eq!(c.backup_dir, tmp.path().join("sicherungen"));
        let usual = Config::defaults(&Config::usual_path());
        assert_eq!(usual, Config::default());
    }

    #[test]
    fn partial_file_keeps_defaults() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("c.json");
        fs::write(&path, br#"{"dark": true, "font_scale": 9.0}"#).unwrap();
        let c = Config::load(&path).unwrap();
        assert!(c.dark);
        assert_eq!(c.idle_minutes, 5);
        assert!((c.clamped_font_scale() - 2.0).abs() < f32::EPSILON);
    }
}
