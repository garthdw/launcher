//! Installs plugins from a curated registry into `~/.config/launcher/plugins/`, each pinned to
//! the archive of a reviewed version and the hash of its files, and records the pins in
//! `plugins.lock`. Installing never runs a plugin's code.

mod archive;
mod command;
mod listing;
mod revoked;
mod tree;
mod updates;

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use launcher_config::Migrated;
use launcher_core::{Setting, log, read_if_there, write_whole};
use launcher_ext::manifest::{MANIFEST_FILE, Manifest};
use launcher_ext::{Discovered, RECEIPT_FILE};
use serde::{Deserialize, Serialize};
use url::Url;

pub use command::{COMMANDS, changes_plugins, run_command};
pub use listing::{Listed, Listing, Order, WARNING};
pub use updates::{Checked, Notice};

/// Where the registry's index will be published, by CI from its reviewed `main`.
const INDEX_URL: &str =
    "https://raw.githubusercontent.com/garthdw/launcher-plugins/index/index.json";
const TIMEOUT: Duration = Duration::from_secs(30);
const INDEX_FILE: &str = "plugin-index.json";
const INDEX_LIMIT: u64 = 4 * 1024 * 1024;
const ARCHIVE_LIMIT: u64 = 32 * 1024 * 1024;
/// GitHub keeps a release's files on another host.
const REDIRECTS: usize = 3;
const THIS_LAUNCHER: &str = env!("CARGO_PKG_VERSION");
const STAGING_PREFIX: &str = ".installing-";

/// Exactly which files a plugin is, and where they come from.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Pin {
    pub name: String,
    /// The web page of the files at the commit reviewed.
    pub source: String,
    /// The address of the `.tar.gz` the registry published of them.
    pub archive: String,
    /// Of the files, as `tree::hash` gives it.
    pub sha256: String,
}

/// A plugin the registry lists.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Entry {
    #[serde(flatten)]
    pub pin: Pin,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub requires: Vec<String>,
    /// As text, so an index naming a permission this version doesn't know still loads.
    #[serde(default)]
    pub permissions: Vec<String>,
    /// The oldest Launcher it works with, such as `0.2.0`.
    pub launcher: Option<String>,
    /// Of every version, counted daily.
    #[serde(default)]
    pub downloads: u64,
}

impl Entry {
    /// Refuses a plugin that needs a later Launcher than this one.
    pub fn check_launcher(&self) -> Result<(), String> {
        self.later_launcher().map_or(Ok(()), |oldest| {
            Err(format!(
                "`{}` needs Launcher {oldest} or later, and this is {THIS_LAUNCHER}",
                self.pin.name
            ))
        })
    }

    /// The oldest Launcher it works with, when that's later than this one.
    pub fn later_launcher(&self) -> Option<&str> {
        let numbers = |version: &str| -> Option<Vec<u32>> {
            version.split('.').map(|part| part.parse().ok()).collect()
        };
        self.launcher.as_deref().filter(|oldest| {
            numbers(oldest).is_none_or(|oldest| Some(oldest) > numbers(THIS_LAUNCHER))
        })
    }

    /// How this version stands beside what's `installed`.
    pub fn state(&self, installed: &Installed) -> MarketplaceState {
        match installed {
            Installed::Missing => MarketplaceState::Available,
            Installed::Managed(hash) if *hash == self.pin.sha256 => MarketplaceState::Installed,
            Installed::Managed(_) => MarketplaceState::UpdateAvailable,
            Installed::Edited(_) => MarketplaceState::Edited,
            Installed::Local => MarketplaceState::Local,
        }
    }

    /// Whether it's an update to what's `installed` that this Launcher can take.
    fn updates(&self, installed: &Installed) -> bool {
        self.state(installed) == MarketplaceState::UpdateAvailable
            && self.later_launcher().is_none()
    }

    /// Whether its name, title or description contains `text`, in any case.
    pub fn matches(&self, text: &str) -> bool {
        format!("{} {} {}", self.pin.name, self.title, self.description)
            .to_lowercase()
            .contains(&text.to_lowercase())
    }
}

/// How a version the registry lists stands beside what's installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketplaceState {
    Available,
    Installed,
    /// Maybe only to a later Launcher; see `Entry::later_launcher`.
    UpdateAvailable,
    /// Installed, with files the user changed since.
    Edited,
    /// The user's own plugin has the name.
    Local,
}

/// A version downloaded and checked, for the user to confirm before it's installed.
pub struct Download {
    pin: Pin,
    archive: Vec<u8>,
    /// What installing it changes in `config.toml`, in Markdown.
    pub changes: Vec<String>,
}

#[derive(Deserialize)]
struct Index {
    version: u32,
    plugins: Vec<Entry>,
    #[serde(default)]
    revoked: Vec<Revoked>,
}

/// A version the registry no longer stands by, such as one found harmful.
#[derive(Clone, Deserialize, PartialEq, Serialize)]
struct Revoked {
    name: String,
    sha256: String,
    reason: String,
}

impl Revoked {
    fn is(&self, name: &str, sha256: &str) -> bool {
        self.name == name && self.sha256 == sha256
    }
}

impl Index {
    /// Why the version of `name` whose files hash to `sha256` was revoked, if it was.
    fn revoked(&self, name: &str, sha256: &str) -> Option<&str> {
        self.revoked
            .iter()
            .find(|revoked| revoked.is(name, sha256))
            .map(|revoked| revoked.reason.as_str())
    }
}

/// What `plugins.lock` holds.
#[derive(Default, Deserialize, Serialize)]
struct Lock {
    #[serde(default, rename = "plugin", skip_serializing_if = "Vec::is_empty")]
    plugins: Vec<Pin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    revoked: Vec<Revocation>,
}

/// A revoked version that's installed or pinned here, which is off unless the user enabled it.
#[derive(Deserialize, PartialEq, Serialize)]
struct Revocation {
    #[serde(flatten)]
    version: Revoked,
    #[serde(default)]
    enabled: bool,
}

impl Lock {
    fn revocation(&self, name: &str, sha256: &str) -> Option<&Revocation> {
        self.revoked
            .iter()
            .find(|revoked| revoked.version.is(name, sha256))
    }

    /// Why the version `pin` names mustn't be installed: `index` revokes it, or did when last seen, and the user
    /// hasn't enabled it.
    fn refusal<'lock>(&'lock self, pin: &Pin, index: Option<&'lock Index>) -> Option<&'lock str> {
        let recorded = self.revocation(&pin.name, &pin.sha256);
        if recorded.is_some_and(|recorded| recorded.enabled) {
            return None;
        }
        match index {
            Some(index) => index.revoked(&pin.name, &pin.sha256),
            None => recorded.map(|recorded| recorded.version.reason.as_str()),
        }
    }
}

/// What's in the plugins folder under a plugin's name.
#[derive(Clone, Debug, PartialEq)]
pub enum Installed {
    Missing,
    /// Not from the marketplace, so never replaced or removed.
    Local,
    /// From the marketplace, with the hash it was installed at.
    Managed(String),
    /// From the marketplace, with files changed since it was installed at this hash.
    Edited(String),
}

impl Installed {
    /// The hash the marketplace installed it at.
    fn version(&self) -> Option<&str> {
        match self {
            Self::Managed(hash) | Self::Edited(hash) => Some(hash),
            Self::Missing | Self::Local => None,
        }
    }
}

pub struct Marketplace {
    index_url: String,
    /// Holds `config.toml`, `plugins/` and `plugins.lock`.
    directory: PathBuf,
    /// Holds what can be fetched again: the last index, and what the last check for updates found.
    cache: PathBuf,
    /// Removes a secret from the platform's store; returns whether there was one.
    remove_secret: fn(&str) -> Result<bool, String>,
}

/// The last index fetched, which the registry needn't send again while it's the latest.
#[derive(Deserialize, Serialize)]
struct CachedIndex {
    url: String,
    etag: String,
    text: String,
}

struct Fetched {
    body: Vec<u8>,
    /// The server's name for this body, if it gave one.
    etag: Option<String>,
}

impl Marketplace {
    /// `LAUNCHER_REGISTRY` replaces the index's address, to try a registry before it's published.
    pub fn open() -> Result<Self, String> {
        Ok(Self {
            index_url: std::env::var("LAUNCHER_REGISTRY").unwrap_or(INDEX_URL.to_owned()),
            directory: launcher_core::config_directory().ok_or("no home folder")?,
            cache: launcher_core::cache_directory().ok_or("no home folder")?,
            remove_secret: launcher_secret::remove,
        })
    }

    fn is_local(&self) -> bool {
        Url::parse(&self.index_url).is_ok_and(|url| is_local(&url))
    }

    fn index(&self) -> Result<Index, String> {
        let allow_local = self.is_local();
        let known = self.cached_index();
        let known_etag = known.as_ref().and_then(|known| known.etag.clone());
        let fetched = fetch(&self.index_url, INDEX_LIMIT, known, allow_local)?;
        let mut index: Index = serde_json::from_slice(&fetched.body)
            .map_err(|error| format!("can't read the registry's index: {error}"))?;
        if index.version != 1 {
            return Err("the registry needs a newer version of Launcher".into());
        }
        for entry in &index.plugins {
            entry.pin.check(allow_local)?;
        }
        if fetched.etag != known_etag {
            self.cache_index(fetched);
        }
        let revoked = &index.revoked;
        index.plugins.retain(|entry| {
            !revoked
                .iter()
                .any(|revoked| revoked.is(&entry.pin.name, &entry.pin.sha256))
        });
        Ok(index)
    }

    fn cached_index(&self) -> Option<Fetched> {
        let text = fs::read_to_string(self.cache.join(INDEX_FILE)).ok()?;
        let cached: CachedIndex = serde_json::from_str(&text).ok()?;
        (cached.url == self.index_url).then(|| Fetched {
            body: cached.text.into_bytes(),
            etag: Some(cached.etag),
        })
    }

    fn cache_index(&self, fetched: Fetched) {
        if let (Some(etag), Ok(text)) = (fetched.etag, String::from_utf8(fetched.body)) {
            let url = self.index_url.clone();
            self.write_cache(INDEX_FILE, &CachedIndex { url, etag, text });
        }
    }

    fn write_cache(&self, file: &str, contents: &impl Serialize) {
        let path = self.cache.join(file);
        let written = serde_json::to_string(contents)
            .map_err(|error| error.to_string())
            .and_then(|text| write_whole(&path, &text).map_err(|error| error.to_string()));
        if let Err(error) = written {
            log!("can't write {}: {error}", path.display());
        }
    }

    /// The pins in `plugins.lock`.
    pub fn locked(&self) -> Result<Vec<Pin>, String> {
        Ok(self.lock()?.plugins)
    }

    fn lock(&self) -> Result<Lock, String> {
        let path = self.lock_path();
        let Some(text) = read_if_there(&path)? else {
            return Ok(Lock::default());
        };
        let lock: Lock = toml::from_str(&text)
            .map_err(|error| format!("{}: {}", path.display(), error.message()))?;
        let allow_local = self.is_local();
        for pin in &lock.plugins {
            pin.check(allow_local)?;
        }
        for revoked in &lock.revoked {
            check_name(&revoked.version.name)?;
        }
        Ok(lock)
    }

    fn installed_by_name<'name>(
        &self,
        names: impl Iterator<Item = &'name str>,
    ) -> Result<BTreeMap<&'name str, Installed>, String> {
        names
            .map(|name| Ok((name, self.installed(name)?)))
            .collect()
    }

    pub fn installed(&self, name: &str) -> Result<Installed, String> {
        let folder = self.plugins().join(name);
        let problem = |error: io::Error| format!("can't read {}: {error}", folder.display());
        match fs::symlink_metadata(&folder) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Ok(Installed::Local),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Installed::Missing),
            Err(error) => return Err(problem(error)),
        }
        let receipt = match fs::read_to_string(folder.join(RECEIPT_FILE)) {
            Ok(receipt) => receipt,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Installed::Local),
            Err(error) => return Err(problem(error)),
        };
        Ok(if tree::hash(&folder).map_err(problem)? == receipt {
            Installed::Managed(receipt)
        } else {
            Installed::Edited(receipt)
        })
    }

    /// Downloads the version `pin` names and checks that it can be installed.
    pub fn download(&self, pin: &Pin) -> Result<Download, String> {
        let allow_local = self.is_local();
        pin.check(allow_local)?;
        self.replaceable(&pin.name)?;
        let archive = fetch(&pin.archive, ARCHIVE_LIMIT, None, allow_local)?.body;
        let unpacked = tempfile::tempdir().map_err(|error| error.to_string())?;
        let (_, migrated) = self.unpack(pin, &archive, &unpacked.path().join("new"))?;
        Ok(Download {
            pin: pin.clone(),
            archive,
            changes: migrated.map_or_else(Vec::new, |migrated| migrated.changes),
        })
    }

    /// Installs `download`, or replaces the version installed, brings `config.toml` up to date
    /// with it and records it in `plugins.lock`.
    pub fn install(&self, download: &Download) -> Result<Manifest, String> {
        let pin = &download.pin;
        let name = &pin.name;
        let _guard = self.lock_folder()?;
        let mut lock = self.lock()?;
        let previous = self.replaceable(name)?;
        // Hidden, so a reload meanwhile doesn't load it, and beside where it goes, so a rename
        // puts it there.
        let staging = tempfile::Builder::new()
            .prefix(STAGING_PREFIX)
            .tempdir_in(self.plugins())
            .map_err(|error| format!("can't write to {}: {error}", self.plugins().display()))?;
        let new = staging.path().join("new");
        let (manifest, migrated) = self.unpack(pin, &download.archive, &new)?;

        let write = |error: io::Error| format!("can't install `{name}`: {error}");
        fs::write(new.join(RECEIPT_FILE), &pin.sha256).map_err(write)?;
        let folder = self.plugins().join(name);
        let old = staging.path().join("old");
        let put_back = || match previous {
            Installed::Missing => Ok(()),
            _ => fs::rename(&old, &folder).map_err(write),
        };
        if previous != Installed::Missing {
            fs::rename(&folder, &old).map_err(write)?;
        }
        if let Err(error) = fs::rename(&new, &folder) {
            put_back()?;
            return Err(write(error));
        }
        if let Some(migrated) = migrated
            && let Err(problem) = migrated.write_in(&self.directory)
        {
            // Else the file would be a mistake with the version now in place.
            fs::rename(&folder, &new).map_err(write)?;
            put_back()?;
            return Err(problem);
        }
        lock.plugins.retain(|locked| locked.name != *name);
        lock.plugins.push(pin.clone());
        lock.revoked.retain(|revoked| {
            revoked.version.name != *name || revoked.version.sha256 == pin.sha256
        });
        self.write_lock(lock)?;
        Ok(manifest)
    }

    /// What's installed as `name`, unless it's the user's own work.
    fn replaceable(&self, name: &str) -> Result<Installed, String> {
        match self.installed(name)? {
            Installed::Local => Err(format!(
                "`{name}` is your own plugin: move {} away first",
                self.plugins().join(name).display()
            )),
            Installed::Edited(_) => Err(self.edited(name)),
            replaceable => Ok(replaceable),
        }
    }

    /// Unpacks `archive` to `folder`, checking that it's the version `pin` names. Returns its
    /// manifest, and the config file as it takes it when that differs.
    fn unpack(
        &self,
        pin: &Pin,
        archive: &[u8],
        folder: &Path,
    ) -> Result<(Manifest, Option<Migrated>), String> {
        archive::extract(archive, folder)?;
        let hash = tree::hash(folder).map_err(|error| error.to_string())?;
        if hash != pin.sha256 {
            return Err(format!(
                "`{}` isn't the version that was reviewed: its hash is {hash}, not {}",
                pin.name, pin.sha256
            ));
        }
        self.check_manifest(&pin.name, folder)
    }

    /// Removes a plugin the marketplace installed, and its secrets, which another plugin of its
    /// name would otherwise be sent. Its table in `config.toml` and its data stay, for
    /// installing it again.
    pub fn remove(&self, name: &str) -> Result<(), String> {
        check_name(name)?;
        let _guard = self.lock_folder()?;
        let mut lock = self.lock()?;
        match self.installed(name)? {
            Installed::Local => return Err(format!("`{name}` is your own plugin")),
            Installed::Edited(_) => return Err(self.edited(name)),
            Installed::Missing if lock.plugins.iter().all(|pin| pin.name != name) => {
                return Err(format!("`{name}` isn't installed"));
            }
            Installed::Missing => {}
            Installed::Managed(_) => {
                // First, since they're found through the manifest.
                self.remove_secrets(name)?;
                fs::remove_dir_all(self.plugins().join(name))
                    .map_err(|error| format!("can't remove `{name}`: {error}"))?;
            }
        }
        lock.plugins.retain(|pin| pin.name != name);
        lock.revoked.retain(|revoked| revoked.version.name != name);
        self.write_lock(lock)
    }

    fn remove_secrets(&self, name: &str) -> Result<(), String> {
        let (plugins, _) = launcher_ext::discover(&self.plugins());
        let settings = launcher_ext::declared(&plugins)
            .remove(name)
            .unwrap_or_default();
        for secret in settings.iter().filter(|setting| setting.is_secret()) {
            (self.remove_secret)(&Setting::secret_name(name, &secret.key))?;
        }
        Ok(())
    }

    /// The fallbacks in `config.toml` that name the plugin's, which are mistakes once it's gone.
    pub fn fallbacks(&self, name: &str) -> Vec<String> {
        let (plugins, _) = launcher_ext::discover(&self.plugins());
        let mut fallbacks = self.all_fallbacks(&plugins);
        fallbacks.retain(|fallback| is_fallback_of(fallback, name));
        fallbacks
    }

    /// The fallbacks in `config.toml`, with `plugins` installed.
    fn all_fallbacks(&self, plugins: &[Discovered]) -> Vec<String> {
        // A config file that can't be read says so in the launcher.
        launcher_config::load_in(&self.directory, &launcher_ext::declared(plugins))
            .map(|config| config.fallbacks)
            .unwrap_or_default()
    }

    /// Takes the plugin's fallbacks out of `config.toml`.
    pub fn forget_fallbacks(&self, name: &str) -> Result<(), String> {
        let (plugins, _) = launcher_ext::discover(&self.plugins());
        let declared = launcher_ext::declared(&plugins);
        let mut fallbacks = launcher_config::load_in(&self.directory, &declared)?.fallbacks;
        fallbacks.retain(|fallback| !is_fallback_of(fallback, name));
        launcher_config::set_fallbacks_in(&self.directory, fallbacks, &declared)
    }

    /// The manifest in `folder`, once it's usable as the plugin `name` beside the others
    /// installed, and `config.toml` as it takes it when that differs.
    fn check_manifest(
        &self,
        name: &str,
        folder: &Path,
    ) -> Result<(Manifest, Option<Migrated>), String> {
        let text = fs::read_to_string(folder.join(MANIFEST_FILE))
            .map_err(|error| format!("`{name}` has no readable {MANIFEST_FILE}: {error}"))?;
        let manifest = launcher_ext::manifest::parse(&text)
            .map_err(|error| format!("`{name}` doesn't work with this Launcher: {error}"))?;
        if manifest.name != name {
            return Err(format!("`{name}` calls itself `{}`", manifest.name));
        }
        let (mut plugins, _) = launcher_ext::discover(&self.plugins());
        if let Some(other) = plugins.iter().find(|plugin| {
            plugin.manifest.name == name && plugin.directory != self.plugins().join(name)
        }) {
            return Err(format!(
                "{} is already called `{name}`",
                other.directory.display()
            ));
        }
        let worked =
            launcher_config::load_in(&self.directory, &launcher_ext::declared(&plugins)).is_ok();
        plugins.retain(|plugin| plugin.manifest.name != name);
        plugins.push(Discovered {
            manifest: Arc::new(manifest.clone()),
            directory: folder.to_owned(),
            data_directory: PathBuf::new(),
            receipt: None,
        });
        if !worked {
            // Not this version's doing, so it's the user's to mend.
            return Ok((manifest, None));
        }
        let kept = |fallback: &str| {
            !is_fallback_of(fallback, name)
                || manifest
                    .fallbacks
                    .iter()
                    .any(|offered| fallback == format!("{name}.{}", offered.id))
        };
        // A setting the new version dropped would make the whole of config.toml a mistake.
        let refused =
            |problem| format!("this version of `{name}` doesn't take your settings: {problem}");
        let migrated =
            launcher_config::migrate_plugin_in(&self.directory, name, &manifest.settings, kept)
                .map_err(refused)?;
        let declared = launcher_ext::declared(&plugins);
        match &migrated {
            Some(migrated) => migrated.check(&declared),
            None => launcher_config::load_in(&self.directory, &declared).map(drop),
        }
        .map_err(refused)?;
        Ok((manifest, migrated))
    }

    fn edited(&self, name: &str) -> String {
        format!(
            "`{name}` has changed since it was installed: move {} away first to keep your changes",
            self.plugins().join(name).display()
        )
    }

    fn plugins(&self) -> PathBuf {
        self.directory.join("plugins")
    }

    fn lock_path(&self) -> PathBuf {
        self.directory.join("plugins.lock")
    }

    /// Keeps two processes from installing at the same time, until it's dropped. Clears away what
    /// one that was cut short left.
    fn lock_folder(&self) -> Result<fs::File, String> {
        let plugins = self.plugins();
        let lock = || {
            fs::create_dir_all(&plugins)?;
            let file = fs::File::create(plugins.join(".lock"))?;
            file.lock()?;
            for entry in fs::read_dir(&plugins)? {
                let entry = entry?;
                if entry
                    .file_name()
                    .as_encoded_bytes()
                    .starts_with(STAGING_PREFIX.as_bytes())
                {
                    fs::remove_dir_all(entry.path())?;
                }
            }
            Ok(file)
        };
        lock().map_err(|error: io::Error| format!("can't write to {}: {error}", plugins.display()))
    }

    fn write_lock(&self, mut lock: Lock) -> Result<(), String> {
        lock.plugins.sort_by(|one, other| one.name.cmp(&other.name));
        let path = self.lock_path();
        toml::to_string(&lock)
            .map_err(|error| error.to_string())
            .and_then(|tables| {
                let text = format!(
                    "# Written by Launcher: the marketplace plugins installed.\n\n{tables}"
                );
                write_whole(&path, &text).map_err(|error| error.to_string())
            })
            .map_err(|error| format!("can't write {}: {error}", path.display()))
    }
}

impl Pin {
    /// Refuses what could lead outside the plugins folder or somewhere unsafe: an index or a
    /// lockfile comes from elsewhere.
    fn check(&self, allow_local: bool) -> Result<(), String> {
        check_name(&self.name)?;
        let address = |text: &str| {
            Url::parse(text).is_ok_and(|url| is_safe(&url, allow_local))
                && text.chars().all(|character| character.is_ascii_graphic())
        };
        let wrong = if !address(&self.source) {
            "source"
        } else if !address(&self.archive) {
            "archive"
        } else if self.sha256.len() != 64
            || !self.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            "sha256"
        } else {
            return Ok(());
        };
        Err(format!("plugin `{}` has a wrong `{wrong}`", self.name))
    }
}

fn names(pins: &[Pin]) -> impl Iterator<Item = &str> {
    pins.iter().map(|pin| pin.name.as_str())
}

/// Whether `fallback`, as `config.toml` names it, is the plugin's.
fn is_fallback_of(fallback: &str, plugin: &str) -> bool {
    fallback
        .strip_prefix(plugin)
        .is_some_and(|rest| rest.starts_with('.'))
}

fn check_name(name: &str) -> Result<(), String> {
    let fits = !name.is_empty()
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if fits {
        Ok(())
    } else {
        Err(format!(
            "`{}` can't name a plugin: use a-z, 0-9 and -",
            name.escape_debug()
        ))
    }
}

/// Whether what's at `url` can't be changed on its way here.
fn is_safe(url: &Url, allow_local: bool) -> bool {
    url.scheme() == "https" || allow_local && is_local(url)
}

/// A registry being tried on this machine.
fn is_local(url: &Url) -> bool {
    url.scheme() == "http" && url.host_str() == Some("127.0.0.1")
}

/// Fetches what's at `address`, or gives back what's `known` of it when that's still the latest.
fn fetch(
    address: &str,
    limit: u64,
    known: Option<Fetched>,
    allow_local: bool,
) -> Result<Fetched, String> {
    let problem = |error: &dyn std::fmt::Display| format!("can't fetch {address}: {error}");
    let mut url = Url::parse(address).map_err(|error| problem(&error))?;
    if !is_safe(&url, allow_local) {
        return Err(problem(&"it isn't an https address"));
    }
    for _ in 0..=REDIRECTS {
        let mut request = attohttpc::get(url.as_str())
            .timeout(TIMEOUT)
            // Followed here, where they can't leave https.
            .follow_redirects(false);
        if let Some(etag) = known.as_ref().and_then(|known| known.etag.as_deref()) {
            request = request
                .try_header("If-None-Match", etag)
                .map_err(|error| problem(&error))?;
        }
        let response = request.send().map_err(|error| problem(&error))?;
        if response.status() == attohttpc::StatusCode::NOT_MODIFIED
            && let Some(known) = known
        {
            return Ok(known);
        }
        if response.status().is_redirection() {
            let next = response
                .headers()
                .get("location")
                .and_then(|location| url.join(location.to_str().ok()?).ok())
                .filter(|next| {
                    next.scheme() == "https" || allow_local && is_local(&url) && is_local(next)
                })
                .ok_or_else(|| problem(&"it leads to no https address"))?;
            url = next;
            continue;
        }
        if !response.is_success() {
            return Err(problem(&response.status()));
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|etag| Some(etag.to_str().ok()?.to_owned()));
        let mut body = Vec::new();
        response
            .take(limit + 1)
            .read_to_end(&mut body)
            .map_err(|error| problem(&error))?;
        if body.len() as u64 > limit {
            return Err(problem(&format!("it's over {} MB", limit / 1024 / 1024)));
        }
        return Ok(Fetched { body, etag });
    }
    Err(problem(&"it redirects too often"))
}

#[cfg(test)]
mod tests;
