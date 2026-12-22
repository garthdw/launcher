//! The registry's plugins beside what's installed, for a shell's page to browse them.

use std::cmp::Reverse;

use crate::{Download, Entry, Installed, Marketplace};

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
}

/// The registry's plugins as they were when it was fetched.
pub struct Listing(Vec<Listed>);

impl Listing {
    /// Those `text` matches, in `order`.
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
            (Reverse(downloads), listed.entry.title.to_lowercase())
        });
        plugins
    }
}

impl Marketplace {
    pub fn listing(&self) -> Result<Listing, String> {
        self.index()?
            .into_iter()
            .map(|entry| {
                let name = &entry.pin.name;
                Ok(Listed {
                    installed: self.installed(name)?,
                    fallbacks: self.fallbacks(name),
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
