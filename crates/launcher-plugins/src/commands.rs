//! The launcher's own commands, such as opening its settings window, which are always on.

use launcher_core::fuzzy::Matcher;
use launcher_core::{Action, Icon, Item, Plugin, SettingsPage};

pub const NAME: &str = "Launcher";

struct Command {
    title: &'static str,
    subtitle: &'static str,
    /// Another name it answers to.
    alias: &'static str,
    action: Action,
}

const COMMANDS: [Command; 2] = [
    Command {
        title: "Settings",
        subtitle: "Opens the launcher's settings window",
        alias: "Launcher Settings",
        action: Action::OpenSettings(SettingsPage::General),
    },
    Command {
        title: "Update Plugins",
        subtitle: if cfg!(target_os = "linux") {
            "Says how, with `launcher plugin`"
        } else {
            "Opens the marketplace in the settings window"
        },
        alias: "Browse Plugins",
        action: Action::OpenSettings(SettingsPage::Plugins),
    },
];

pub struct Commands;

impl Plugin for Commands {
    fn name(&self) -> &str {
        NAME
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        let mut matcher = Matcher::new(query);
        COMMANDS
            .into_iter()
            .filter_map(|command| {
                let score = matcher
                    .score(command.title)
                    .max(matcher.score(command.alias))?;
                Some(Item {
                    title: command.title.into(),
                    subtitle: command.subtitle.into(),
                    icon: Icon::Launcher,
                    action: command.action,
                    has_detail: false,
                    relevance: matcher.relevance(score),
                })
            })
            .collect()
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
            assert_eq!(item.action, Action::OpenSettings(SettingsPage::General));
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

    #[test]
    fn plugins_are_updated_from_the_marketplace_page() {
        for query in ["update plugins", "browse plug"] {
            let items = Commands.query(query);
            let actions: Vec<_> = items.iter().map(|item| &item.action).collect();
            assert_eq!(
                actions,
                [&Action::OpenSettings(SettingsPage::Plugins)],
                "{query}"
            );
        }
    }
}
