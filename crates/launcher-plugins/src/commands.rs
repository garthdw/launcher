//! The launcher's own commands, such as opening its settings window, which are always on.

use std::path::{Path, PathBuf};

use launcher_core::fuzzy::Matcher;
use launcher_core::{Action, Icon, Item, Plugin, log};

pub const NAME: &str = "Launcher";

/// The names "Settings" also answers to, so "launcher settings" finds it too.
const SETTINGS_NAMES: [&str; 2] = ["Settings", "Launcher Settings"];

pub struct Commands {
    /// The settings window's app, nested in the launcher's bundle; `None` outside one.
    settings_app: Option<PathBuf>,
}

impl Commands {
    pub fn new() -> Self {
        let binary = std::env::current_exe()
            .inspect_err(|error| {
                log!("can't find the launcher's binary, so not its settings window: {error}")
            })
            .ok();
        Self {
            settings_app: binary
                .as_deref()
                .and_then(settings_app)
                .filter(|app| app.exists()),
        }
    }
}

/// Where the settings window's app is in the bundle of the launcher's `binary`.
fn settings_app(binary: &Path) -> Option<PathBuf> {
    Some(
        binary
            .parent()?
            .parent()?
            .join("Helpers/Launcher Settings.app"),
    )
}

impl Plugin for Commands {
    fn name(&self) -> &str {
        NAME
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        let Some(app) = &self.settings_app else {
            return Vec::new();
        };
        let mut matcher = Matcher::new(query);
        let Some(score) = SETTINGS_NAMES
            .iter()
            .filter_map(|name| matcher.score(name))
            .max()
        else {
            return Vec::new();
        };
        vec![Item {
            title: "Settings".into(),
            subtitle: "Opens the launcher's settings window".into(),
            icon: Icon::File(app.clone()),
            action: Action::Open(app.clone()),
            has_detail: false,
            relevance: matcher.relevance(score),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commands() -> Commands {
        Commands {
            settings_app: Some(
                "/Applications/Launcher.app/Contents/Helpers/Launcher Settings.app".into(),
            ),
        }
    }

    #[test]
    fn the_settings_window_is_in_the_launchers_bundle() {
        assert_eq!(
            settings_app(Path::new(
                "/Applications/Launcher.app/Contents/MacOS/Launcher"
            )),
            Some(PathBuf::from(
                "/Applications/Launcher.app/Contents/Helpers/Launcher Settings.app"
            ))
        );
    }

    #[test]
    fn settings_opens_the_settings_window() {
        for query in ["settings", "sett", "launcher settings"] {
            let items = commands().query(query);
            let [item] = items.as_slice() else {
                panic!("{query}: expected one row, got {}", items.len());
            };
            assert_eq!(item.title, "Settings");
            assert!(
                matches!(&item.action, Action::Open(app) if app.ends_with("Launcher Settings.app"))
            );
        }
        let mut matcher = Matcher::new("settings");
        let system_settings = matcher
            .score("System Settings")
            .map(|score| matcher.relevance(score));
        assert!(
            commands()
                .query("settings")
                .first()
                .map(|item| item.relevance)
                > system_settings,
            "it comes before the System Settings app"
        );
        assert!(commands().query("calendar").is_empty());
    }

    #[test]
    fn without_a_bundle_there_is_no_settings_window_to_open() {
        assert!(Commands { settings_app: None }.query("settings").is_empty());
    }
}
