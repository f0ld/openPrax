use std::fs;
use std::path::{Path, PathBuf};

use crate::StoreError;

/// The files of one practice (spec 5.3).
#[derive(Debug, Clone)]
pub struct DataDir {
    root: PathBuf,
}

impl DataDir {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn database(&self) -> PathBuf {
        self.root.join("praxis.opdb")
    }

    #[must_use]
    pub fn keyslots(&self) -> PathBuf {
        self.root.join("keyslots.json")
    }

    #[must_use]
    pub fn lock_file(&self) -> PathBuf {
        self.root.join("praxis.lock")
    }

    #[must_use]
    pub fn attachments(&self) -> PathBuf {
        self.root.join("attachments")
    }

    #[must_use]
    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }

    #[must_use]
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    #[must_use]
    pub fn exists(&self) -> bool {
        self.database().exists()
    }

    pub(crate) fn create_layout(&self) -> Result<(), StoreError> {
        for dir in [
            self.root.clone(),
            self.attachments(),
            self.backups(),
            self.logs(),
        ] {
            fs::create_dir_all(&dir).map_err(StoreError::io(&dir))?;
            restrict_to_owner(&dir)?;
        }
        Ok(())
    }
}

/// Makes a directory accessible to its owner only (mode 0700).
#[cfg(unix)]
fn restrict_to_owner(dir: &Path) -> Result<(), StoreError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(StoreError::io(dir))
}

/// On Windows the user profile ACLs already restrict access.
#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)] // same signature as the Unix version
fn restrict_to_owner(_dir: &Path) -> Result<(), StoreError> {
    Ok(())
}
