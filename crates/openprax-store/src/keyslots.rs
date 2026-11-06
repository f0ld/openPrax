//! Key slots: copies of the master key wrapped under each user's password and
//! under the recovery key (spec 9.1). Stored in `keyslots.json` next to the
//! database, because they are needed before the database can be opened.
//!
//! The file contains no patient data. It reveals login names and the number of
//! users, which is accepted (ADR-002).

use std::fs;
use std::io::Write;
use std::path::Path;

use openprax_crypto::{MasterKey, RecoveryKey, WrappedKey};
use serde::{Deserialize, Serialize};

use crate::StoreError;

const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SlotKind {
    User { user_id: String, login: String },
    Recovery,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeySlot {
    #[serde(flatten)]
    pub kind: SlotKind,
    pub created_at: String,
    pub wrapped: WrappedKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeySlots {
    pub format: u32,
    pub slots: Vec<KeySlot>,
    /// The age identity that encrypts backups, sealed under the master key.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "opt_hex")]
    pub backup_identity: Option<Vec<u8>>,
}

mod opt_hex {
    use serde::{Deserialize, Deserializer, Serializer};

    #[allow(clippy::ref_option)]
    pub fn serialize<S: Serializer>(v: &Option<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(b) => s.serialize_str(&hex::encode(b)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<u8>>, D::Error> {
        Option::<String>::deserialize(d)?
            .map(|h| hex::decode(h).map_err(serde::de::Error::custom))
            .transpose()
    }
}

impl Default for KeySlots {
    fn default() -> Self {
        Self {
            format: FORMAT,
            slots: Vec::new(),
            backup_identity: None,
        }
    }
}

impl KeySlots {
    pub fn load(path: &Path) -> Result<Self, StoreError> {
        let data = fs::read(path).map_err(StoreError::io(path))?;
        let slots: Self =
            serde_json::from_slice(&data).map_err(|e| StoreError::KeySlots(e.to_string()))?;
        if slots.format != FORMAT {
            return Err(StoreError::KeySlots(format!(
                "unbekanntes Format {}",
                slots.format
            )));
        }
        Ok(slots)
    }

    /// Writes atomically: temp file, fsync, rename.
    pub fn from_json(data: &[u8]) -> Result<Self, StoreError> {
        let slots: Self =
            serde_json::from_slice(data).map_err(|e| StoreError::KeySlots(e.to_string()))?;
        if slots.format != FORMAT {
            return Err(StoreError::KeySlots(format!(
                "unbekanntes Format {}",
                slots.format
            )));
        }
        Ok(slots)
    }

    pub fn save(&self, path: &Path) -> Result<(), StoreError> {
        let tmp = path.with_extension("json.tmp");
        let data =
            serde_json::to_vec_pretty(self).map_err(|e| StoreError::KeySlots(e.to_string()))?;
        {
            let mut f = fs::File::create(&tmp).map_err(StoreError::io(&tmp))?;
            f.write_all(&data).map_err(StoreError::io(&tmp))?;
            f.sync_all().map_err(StoreError::io(&tmp))?;
        }
        fs::rename(&tmp, path).map_err(StoreError::io(path))?;
        Ok(())
    }

    fn user_slot(&self, login: &str) -> Option<&KeySlot> {
        self.slots.iter().find(
            |s| matches!(&s.kind, SlotKind::User { login: l, .. } if l.eq_ignore_ascii_case(login)),
        )
    }

    /// Unlocks with a user's password. Returns the user ID and master key.
    pub fn unlock_user(
        &self,
        login: &str,
        password: &str,
    ) -> Result<(String, MasterKey), StoreError> {
        let slot = self
            .user_slot(login)
            .ok_or_else(|| StoreError::UnknownUser(login.to_owned()))?;
        let SlotKind::User { user_id, .. } = &slot.kind else {
            unreachable!()
        };
        Ok((user_id.clone(), slot.wrapped.unwrap(password.as_bytes())?))
    }

    pub fn unlock_recovery(&self, key: &RecoveryKey) -> Result<MasterKey, StoreError> {
        let slot = self
            .slots
            .iter()
            .find(|s| s.kind == SlotKind::Recovery)
            .ok_or_else(|| StoreError::KeySlots("kein Notfallschlüssel hinterlegt".into()))?;
        Ok(slot.wrapped.unwrap(key.as_secret())?)
    }

    /// Replaces the slot of the same kind (same user, or the recovery slot).
    pub fn put(&mut self, slot: KeySlot) {
        let same = |s: &KeySlot| match (&s.kind, &slot.kind) {
            (SlotKind::User { user_id: a, .. }, SlotKind::User { user_id: b, .. }) => a == b,
            (SlotKind::Recovery, SlotKind::Recovery) => true,
            _ => false,
        };
        self.slots.retain(|s| !same(s));
        self.slots.push(slot);
    }

    pub fn remove_user(&mut self, user_id: &str) {
        self.slots
            .retain(|s| !matches!(&s.kind, SlotKind::User { user_id: u, .. } if u == user_id));
    }

    #[must_use]
    pub fn has_user(&self, user_id: &str) -> bool {
        self.slots
            .iter()
            .any(|s| matches!(&s.kind, SlotKind::User { user_id: u, .. } if u == user_id))
    }
}
