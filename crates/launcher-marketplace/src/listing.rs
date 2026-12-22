//! The registry's plugins beside what's installed, for a shell's page to browse them.

use std::cmp::Reverse;

use launcher_ext::Discovered;

use crate::{Download, Entry, Installed, Marketplace, Pin, is_fallback_of};

/// What to know before installing any plugin.
pub const WARNING: &str = "It runs without a sandbox, with your permissions and those you gave \
                           Launcher, such as Accessibility.";

#[derive(Clone, Copy)]
pub enum Order {
    /// The most downloaded first.
    Downloads,
    Title,
}

pub struct Listed {
    pub entry: Entry,
    pub installed: Installed,
    /// What `config.toml` lists of its fallbacks, which removing it takes out.
    pub fallbacks: Vec<String>,
    /// Whether the registry still lists it; else it's here only because it's installed.
    pub available: bool,
    /// Why the registry revoked the version installed, if it did.
    pub revoked: Option<String>,
}

impl Listed {
    /// Whether it's one of those the panel's notice counts.
    fn needs_attention(&self) -> bool {
        self.revoked.is_some() || self.entry.updates(&self.installed)
    }
}

/// The registry's plugins as they were when it was fetched.
pub struct Listing(Vec<Listed>);

impl Listing {
    /// Those `text` matches, in `order`, after any to update or remove.
    pub fn plugins(&self, text: &str, order: Order) -> Vec<&Listed> {
        let mut plugins: Vec<&Listed> = self
            .0
            .iter()
            .filter(|listed| listed.entry.matches(text.trim()))
            .collect();
        plugins.sort_by_cached_key(|listed| {
            let downloads = match order {
                Order::Downloads => listed.entry.downloads,
                Order::Title => 0,
            };
            (
                !listed.needs_attention(),
                Reverse(downloads),
                listed.entry.title.to_lowercase(),
            )
        });
        plugins
    }
}

impl Marketplace {
    pub fn listing(&self) -> Result<Listing, String> {
        let index = self.index()?;
        let (discovered, _) = launcher_ext::discover(&self.plugins());
        let fallbacks = self.all_fallbacks(&discovered);
        let unlisted = self.locked()?.into_iter().filter_map(|pin| {
            let folder = self.plugins().join(&pin.name);
            let plugin = discovered
                .iter()
                .find(|plugin| plugin.directory == folder)?;
            let listed = index.plugins.iter().any(|entry| entry.pin.name == pin.name);
            (!listed).then(|| (unlisted(pin, plugin), false))
        });
        index
            .plugins
            .iter()
            .map(|entry| (entry.clone(), true))
            .chain(unlisted)
            .map(|(entry, available)| {
                let name = &entry.pin.name;
                let installed = self.installed(name)?;
                Ok(Listed {
                    fallbacks: fallbacks
                        .iter()
                        .filter(|fallback| is_fallback_of(fallback, name))
                        .cloned()
                        .collect(),
                    revoked: installed
                        .version()
                        .and_then(|version| index.revoked(name, version))
                        .map(str::to_owned),
                    installed,
                    available,
                    entry,
                })
            })
            .collect::<Result<_, _>>()
            .map(Listing)
    }

    /// Downloads the version of `name` whose files hash to `sha256`, which the user was shown, or
    /// refuses once the registry lists another or none.
    pub fn download_shown(&self, name: &str, sha256: &str) -> Result<Download, String> {
        let entry = self
            .index()?
            .plugins
            .into_iter()
            .find(|entry| entry.pin.name == name && entry.pin.sha256 == sha256)
            .ok_or_else(|| format!("the registry's `{name}` has changed: look at it again"))?;
        entry.check_launcher()?;
        self.download(&entry.pin)
    }

    /// Removes a plugin, and its fallbacks from `config.toml`.
    pub fn remove_with_fallbacks(&self, name: &str) -> Result<(), String> {
        self.remove(name)?;
        if self.fallbacks(name).is_empty() {
            return Ok(());
        }
        self.forget_fallbacks(name)
    }
}

/// An installed plugin the registry dropped, as its own files describe it.
fn unlisted(mut pin: Pin, plugin: &Discovered) -> Entry {
    // The version installed, even where the lockfile was changed since, so it's no update to itself.
    if let Some(receipt) = &plugin.receipt {
        pin.sha256.clone_from(receipt);
    }
    let manifest = &plugin.manifest;
    Entry {
        title: manifest.title.clone().unwrap_or_else(|| pin.name.clone()),
        description: manifest.description.clone().unwrap_or_default(),
        requires: Vec::new(),
        permissions: Vec::new(),
        launcher: None,
        downloads: 0,
        pin,
    }
}
