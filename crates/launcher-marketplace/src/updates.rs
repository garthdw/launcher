//! Which installed plugins the registry has a newer version of, or has revoked: checked in a
//! process of its own, and kept in the cache folder for the running launcher to read.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use launcher_core::written_within;
use serde::{Deserialize, Serialize};

use crate::{Index, Installed, Lock, Marketplace, names};

const UPDATES_FILE: &str = "plugin-updates.json";
const LIFETIME: Duration = Duration::from_secs(3 * 60 * 60);

/// A plugin to update or remove.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Update {
    pub name: String,
    /// The version installed, so this no longer counts once another is.
    sha256: String,
    /// Whether there's a newer version that works with this Launcher.
    newer: bool,
    /// Why the registry revoked that version, if it did.
    pub revoked: Option<String>,
}

/// What a check found.
#[derive(Deserialize, Serialize)]
pub struct Checked {
    /// The config folder checked, as `LAUNCHER_CONFIG_DIR` may give another.
    directory: PathBuf,
    updates: Vec<Update>,
}

/// What the empty panel says about the plugins installed.
#[derive(Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    /// Whether a plugin was turned off, rather than only out of date.
    pub warns: bool,
}

impl Marketplace {
    /// Asks the registry which plugins to update or remove, turns off those it revoked, and keeps
    /// the answer for `notice`.
    pub(crate) fn check_updates(&self) -> Result<Vec<Update>, String> {
        let lock = self.lock()?;
        if lock.plugins.is_empty() {
            return Ok(self.keep(Vec::new()));
        }
        let index = self.index()?;
        let installed = self.installed_by_name(names(&lock.plugins))?;
        self.follow(&index, &lock, &installed)
    }

    /// Turns off what `index` revokes, and keeps which plugins to update or remove.
    pub(crate) fn follow(
        &self,
        index: &Index,
        lock: &Lock,
        installed: &BTreeMap<&str, Installed>,
    ) -> Result<Vec<Update>, String> {
        // Before keeping the answer, so a check that couldn't is tried again.
        self.record_revoked(index, lock)?;
        let updates = lock.plugins.iter().filter_map(|pin| {
            let installed = installed.get(pin.name.as_str())?;
            let version = installed.version()?;
            let revoked = index.revoked(&pin.name, version).map(str::to_owned);
            let newer = index
                .plugins
                .iter()
                .any(|entry| entry.pin.name == pin.name && entry.updates(installed));
            (newer || revoked.is_some()).then(|| Update {
                name: pin.name.clone(),
                sha256: version.to_owned(),
                newer,
                revoked,
            })
        });
        Ok(self.keep(updates.collect()))
    }

    fn keep(&self, updates: Vec<Update>) -> Vec<Update> {
        let checked = Checked {
            directory: self.directory.clone(),
            updates,
        };
        self.write_cache(UPDATES_FILE, &checked);
        checked.updates
    }

    pub(crate) fn updates_path(&self) -> PathBuf {
        self.cache.join(UPDATES_FILE)
    }

    /// Whether a plugin is installed and `last` was over three hours ago.
    pub fn check_due(&self, last: Option<&Checked>) -> bool {
        let fresh = last.is_some() && written_within(&self.updates_path(), LIFETIME);
        // `plugin list` says why a lockfile can't be read.
        !fresh && self.locked().is_ok_and(|locked| !locked.is_empty())
    }

    /// That plugins are `turned_off`, or else have updates that `last` found and aren't installed.
    pub fn notice(&self, last: Option<Checked>, turned_off: usize) -> Option<Notice> {
        let updates = last
            .iter()
            .flat_map(|last| &last.updates)
            .filter(|update| update.newer && self.is_installed_at(&update.name, &update.sha256))
            .count();
        let text = match (turned_off, updates) {
            (0, 0) => return None,
            (0, 1) => "1 update".into(),
            (0, count) => format!("{count} updates"),
            (1, _) => "1 plugin turned off".into(),
            (count, _) => format!("{count} plugins turned off"),
        };
        Some(Notice {
            text,
            warns: turned_off > 0,
        })
    }

    /// `None` when there's no check of this config folder to read, so the next one is due.
    pub fn last_check(&self) -> Option<Checked> {
        let text = fs::read_to_string(self.updates_path()).ok()?;
        serde_json::from_str(&text)
            .ok()
            .filter(|checked: &Checked| checked.directory == self.directory)
    }
}
