//! Turns off the installed versions the registry revoked, which `plugins.lock` records so they stay
//! off without the registry, along with the user's choice to run one anyway.

use std::collections::BTreeMap;
use std::fs;

use launcher_ext::RECEIPT_FILE;

use crate::{Index, Lock, Marketplace, Revocation};

impl Marketplace {
    /// The plugins that are off because the version installed was revoked, each with the reason.
    pub fn turned_off(&self) -> Result<BTreeMap<String, String>, String> {
        Ok(self
            .lock()?
            .revoked
            .into_iter()
            .filter(|revoked| self.is_off(revoked))
            .map(|revoked| (revoked.version.name, revoked.version.reason))
            .collect())
    }

    fn is_off(&self, revoked: &Revocation) -> bool {
        !revoked.enabled && self.is_installed_at(&revoked.version.name, &revoked.version.sha256)
    }

    /// Whether the marketplace installed `name` at the version `sha256`, whose files the user may
    /// have changed since.
    pub(crate) fn is_installed_at(&self, name: &str, sha256: &str) -> bool {
        fs::read_to_string(self.plugins().join(name).join(RECEIPT_FILE))
            .is_ok_and(|receipt| receipt == sha256)
    }

    /// Turns a revoked plugin back on, for as long as this version is installed.
    pub fn enable(&self, name: &str) -> Result<(), String> {
        let _guard = self.lock_folder()?;
        let mut lock = self.lock()?;
        let revoked = lock
            .revoked
            .iter_mut()
            .find(|revoked| revoked.version.name == name && self.is_off(revoked))
            .ok_or_else(|| format!("`{name}` isn't turned off"))?;
        revoked.enabled = true;
        self.write_lock(lock)
    }

    /// Brings what `plugins.lock` says is revoked up to date with `index`.
    pub(crate) fn record_revoked(&self, index: &Index, lock: &Lock) -> Result<(), String> {
        if self.revocations(index, lock) == lock.revoked {
            return Ok(());
        }
        let _guard = self.lock_folder()?;
        // Another process may have installed something since.
        let mut lock = self.lock()?;
        lock.revoked = self.revocations(index, &lock);
        self.write_lock(lock)
    }

    /// The versions installed or pinned that `index` revokes, with the choices `lock` has for them.
    fn revocations(&self, index: &Index, lock: &Lock) -> Vec<Revocation> {
        index
            .revoked
            .iter()
            .filter(|revoked| {
                lock.plugins.iter().any(|pin| {
                    pin.name == revoked.name
                        && (pin.sha256 == revoked.sha256
                            || self.is_installed_at(&revoked.name, &revoked.sha256))
                })
            })
            .map(|revoked| Revocation {
                version: revoked.clone(),
                enabled: lock
                    .revocation(&revoked.name, &revoked.sha256)
                    .is_some_and(|recorded| recorded.enabled),
            })
            .collect()
    }
}
