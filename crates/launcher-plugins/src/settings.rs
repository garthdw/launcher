//! Every setting in the config file, described table by table: the file's defaults and its
//! schema are generated from these descriptions.

use launcher_core::{Setting, SettingKind};

use crate::PLACES;

/// A table of the config file and the settings it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsSection {
    /// Where it is in the file: empty for the top level, `["plugins", "kagi"]` for Kagi's.
    pub table: Vec<String>,
    pub title: String,
    pub description: String,
    pub settings: Vec<Setting>,
}

impl SettingsSection {
    /// Plugin `key`'s table, `[plugins.<key>]`: `enabled`, then the plugin's own `settings`.
    pub(crate) fn plugin(
        key: &str,
        title: &str,
        description: &str,
        settings: Vec<Setting>,
    ) -> Self {
        let enabled = Setting {
            key: "enabled".into(),
            title: "On".into(),
            description: "Whether the plugin answers queries.".into(),
            kind: SettingKind::Bool { default: true },
        };
        Self {
            table: vec!["plugins".into(), key.into()],
            title: title.into(),
            description: description.into(),
            settings: std::iter::once(enabled).chain(settings).collect(),
        }
    }
}

/// The tables of the config file without external plugins, in its order: the top level, the
/// built-in plugins' in the order their results show, then the window's.
pub fn settings_sections() -> Vec<SettingsSection> {
    let top_level = SettingsSection {
        table: Vec::new(),
        title: "General".into(),
        description: String::new(),
        settings: launcher_config::top_level_settings(),
    };
    let window = SettingsSection {
        table: vec!["window".into()],
        title: "Window layout".into(),
        description: "Hotkeys that lay out the frontmost window. \"none\" turns one off.".into(),
        settings: launcher_config::window_settings(),
    };
    std::iter::once(top_level)
        .chain(PLACES.into_iter().map(|place| place.section()))
        .chain(std::iter::once(window))
        .collect()
}
