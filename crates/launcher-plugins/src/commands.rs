//! The launcher's own commands, such as opening its settings window, which are always on.

use launcher_core::fuzzy::Matcher;
use launcher_core::{Action, Icon, Item, Plugin};

pub const NAME: &str = "Launcher";

/// The names "Settings" also answers to, so "launcher settings" finds it too.
const SETTINGS_NAMES: [&str; 2] = ["Settings", "Launcher Settings"];

pub struct Commands;

impl Plugin for Commands {
    fn name(&self) -> &str {
        NAME
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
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
            icon: Icon::Launcher,
            action: Action::OpenSettings,
            has_detail: false,
            relevance: matcher.relevance(score),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_opens_the_settings_window() {
        for query in ["settings", "sett", "launcher settings"] {
            let items = Commands.query(query);
            let [item] = items.as_slice() else {
                panic!("{query}: expected one row, got {}", items.len());
            };
            assert_eq!(item.title, "Settings");
            assert_eq!(item.action, Action::OpenSettings);
        }
        let mut matcher = Matcher::new("settings");
        let system_settings = matcher
            .score("System Settings")
            .map(|score| matcher.relevance(score));
        assert!(
            Commands
                .query("settings")
                .first()
                .map(|item| item.relevance)
                > system_settings,
            "it comes before the System Settings app"
        );
        assert!(Commands.query("calendar").is_empty());
    }
}
