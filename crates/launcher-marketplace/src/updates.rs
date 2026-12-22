//! Which installed plugins the registry has a newer version of, or has revoked: checked in a
//! process of its own, and kept in the cache folder for the running launcher to read.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use launcher_core::{log, write_whole};
use launcher_ext::RECEIPT_FILE;
use serde::{Deserialize, Serialize};

use crate::{Index, Installed, Marketplace, Pin};

pub(crate) const UPDATES_FILE: &str = "plugin-updates.json";
const LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

/// A plugin to update or remove.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct Update {
    pub name: String,
    /// The version installed, so this no longer counts once another is.
    sha256: String,
    /// Why the registry revoked that version, if it did.
    pub revoked: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Checked {
    /// The config folder checked, as `LAUNCHER_CONFIG_DIR` may give another.
    directory: PathBuf,
    updates: Vec<Update>,
}

/// What the empty panel says about the plugins installed.
#[derive(Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    /// Whether a plugin was revoked, rather than only out of date.
    pub warns: bool,
}

impl Marketplace {
    /// Asks the registry which plugins to update or remove, and keeps the answer for `notice`.
    pub fn check_updates(&self) -> Result<Vec<Update>, String> {
        let locked = self.locked()?;
        let mut updates = Vec::new();
        if !locked.is_empty() {
            let index = self.index()?;
            for pin in &locked {
                updates.extend(self.update(pin, &index)?);
            }
        }
        let checked = Checked {
            directory: self.directory.clone(),
            updates,
        };
        let kept = serde_json::to_string(&checked)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                write_whole(&self.updates_path, &text).map_err(|error| error.to_string())
            });
        if let Err(error) = kept {
            log!("can't write {}: {error}", self.updates_path.display());
        }
        Ok(checked.updates)
    }

    fn update(&self, pin: &Pin, index: &Index) -> Result<Option<Update>, String> {
        let (sha256, replaceable) = match self.installed(&pin.name)? {
            Installed::Managed(hash) => (hash, true),
            Installed::Edited => (pin.sha256.clone(), false),
            Installed::Missing | Installed::Local => return Ok(None),
        };
        let revoked = index.revoked(&pin.name, &sha256).map(str::to_owned);
        let newer = replaceable
            && index.plugins.iter().any(|entry| {
                entry.pin.name == pin.name
                    && entry.pin.sha256 != sha256
                    && entry.later_launcher().is_none()
            });
        Ok((newer || revoked.is_some()).then(|| Update {
            name: pin.name.clone(),
            sha256,
            revoked,
        }))
    }

    /// Whether a plugin is installed and the last check was over a day ago.
    pub fn check_due(&self) -> bool {
        let fresh = self.checked().is_some()
            && fs::metadata(&self.updates_path)
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age < LIFETIME));
        // `plugin list` says why a lockfile can't be read.
        !fresh && self.locked().is_ok_and(|locked| !locked.is_empty())
    }

    /// What the last check found that still holds.
    pub fn notice(&self) -> Option<Notice> {
        let mut updates = self.checked()?.updates;
        updates.retain(|update| {
            fs::read_to_string(self.plugins().join(&update.name).join(RECEIPT_FILE))
                .is_ok_and(|receipt| receipt == update.sha256)
        });
        let revoked = updates
            .iter()
            .filter(|update| update.revoked.is_some())
            .count();
        let text = match (revoked, updates.len()) {
            (0, 0) => return None,
            (0, 1) => "1 update".into(),
            (0, count) => format!("{count} updates"),
            (1, _) => "1 plugin revoked".into(),
            (count, _) => format!("{count} plugins revoked"),
        };
        Some(Notice {
            text,
            warns: revoked > 0,
        })
    }

    /// `None` when there's no check of this config folder to read, so the next one is due.
    fn checked(&self) -> Option<Checked> {
        let text = fs::read_to_string(&self.updates_path).ok()?;
        serde_json::from_str(&text)
            .ok()
            .filter(|checked: &Checked| checked.directory == self.directory)
    }
}
