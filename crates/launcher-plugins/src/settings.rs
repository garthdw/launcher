//! Every setting in the config file, described table by table: the file's defaults are generated
//! from these descriptions, and the settings window builds its form from them, with the values
//! the file gives.

use std::collections::BTreeMap;

use launcher_config::Written;
use launcher_core::{Icon, Setting, SettingValue};
use launcher_ext::declared;

use crate::{Found, PLACES, load};

/// A table of the config file and the settings it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsSection {
    /// Where it is in the file: empty for the top level, `["plugins", "kagi"]` for Kagi's.
    pub table: Vec<String>,
    pub title: String,
    pub icon: Icon,
    pub description: String,
    pub group: SettingsGroup,
    pub settings: Vec<Setting>,
}

/// Whose settings a section holds, in the order the settings window lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SettingsGroup {
    Launcher,
    BuiltIn,
    /// An external plugin's.
    External,
}

impl SettingsSection {
    /// Built-in plugin `key`'s table, `[plugins.<key>]`: `enabled`, then the plugin's own
    /// `settings`.
    pub(crate) fn plugin(
        key: &str,
        title: &str,
        icon: Icon,
        description: &str,
        settings: Vec<Setting>,
    ) -> Self {
        let enabled = Setting::enabled("Whether the plugin answers queries.");
        Self {
            table: vec!["plugins".into(), key.into()],
            title: title.into(),
            icon,
            description: description.into(),
            group: SettingsGroup::BuiltIn,
            settings: std::iter::once(enabled).chain(settings).collect(),
        }
    }

    /// The name of the plugin's secret `key` in the secret store.
    pub fn secret_name(&self, key: &str) -> String {
        Setting::secret_name(self.table.last().map_or("", String::as_str), key)
    }
}

/// The tables of the config file without external plugins, in its order: the top level, the
/// built-in plugins' in the order their results show, then the window's.
pub fn settings_sections() -> Vec<SettingsSection> {
    let top_level = SettingsSection {
        table: Vec::new(),
        title: "General".into(),
        icon: Icon::Settings,
        description: String::new(),
        group: SettingsGroup::Launcher,
        settings: launcher_config::top_level_settings(),
    };
    let window = SettingsSection {
        table: vec!["window".into()],
        title: "Window layout".into(),
        icon: Icon::Window,
        description: "Hotkeys that lay out the frontmost window. \"none\" turns one off.".into(),
        group: SettingsGroup::Launcher,
        settings: launcher_config::window_settings(),
    };
    std::iter::once(top_level)
        .chain(PLACES.into_iter().filter_map(|place| place.section()))
        .chain(std::iter::once(window))
        .collect()
}

/// The names in the secret store of every secret a plugin declares, built-in or external.
pub(crate) fn secret_names() -> Vec<String> {
    SettingsForm::read()
        .sections
        .iter()
        .flat_map(|section| {
            section
                .settings
                .iter()
                .filter(|setting| setting.is_secret())
                .map(|setting| section.secret_name(&setting.key))
        })
        .collect()
}

/// The top-level settings this platform has no use for. The file takes them, so it can be shared.
const UNUSED: &[&str] = if cfg!(target_os = "linux") {
    &["menu_bar"]
} else {
    &["opacity"]
};

/// What the settings window shows.
pub struct SettingsForm {
    /// The tables of `settings_sections`, without what's `UNUSED`, and the external plugins', by
    /// group, and within the plugins' groups by title.
    pub sections: Vec<SettingsSection>,
    written: Written,
    /// Why the config file or an external plugin can't be used, as the launcher says it.
    pub problem: Option<String>,
    /// The external plugins' settings, which `set` checks the edited file against.
    declared: BTreeMap<String, Vec<Setting>>,
}

impl SettingsForm {
    /// The settings in the config file, and those of the external plugins in
    /// `~/.config/launcher/plugins/`.
    pub fn read() -> Self {
        let (
            Found {
                discovered,
                mut problems,
                turned_off,
            },
            loaded,
        ) = load(&BTreeMap::new());
        if let Err(problem) = loaded {
            problems.insert(0, problem);
        }
        let declared = declared(&discovered);
        let mut sections = settings_sections();
        for section in &mut sections {
            section.settings.retain(|setting| {
                !section.table.is_empty() || !UNUSED.contains(&setting.key.as_str())
            });
        }
        let external = discovered.into_iter().map(|plugin| {
            let manifest = plugin.manifest;
            let mut description = manifest.description.clone().unwrap_or_default();
            if let Some(reason) = turned_off.get(&manifest.name) {
                description = format!(
                    "Turned off, because the marketplace revoked this version: {reason}\n\n{description}"
                );
            }
            SettingsSection {
                group: SettingsGroup::External,
                ..SettingsSection::plugin(
                    &manifest.name,
                    manifest.display_name(),
                    manifest.icon(None, &plugin.directory),
                    &description,
                    manifest.settings.clone(),
                )
            }
        });
        sections.extend(external);
        // A stable sort, so the launcher's own keep the file's order.
        sections.sort_by_cached_key(|section| {
            let plugin = section.group != SettingsGroup::Launcher;
            (section.group, plugin.then(|| section.title.to_lowercase()))
        });
        Self {
            sections,
            written: launcher_config::written(),
            problem: (!problems.is_empty()).then(|| problems.join("\n")),
            declared,
        }
    }

    /// What the config file gives `setting` in `table`, or its default when that's nothing it
    /// can take; `None` for a secret.
    pub fn value(&self, table: &[String], setting: &Setting) -> Option<SettingValue> {
        let table: Vec<&str> = table.iter().map(String::as_str).collect();
        setting.value_or_default(self.written.get(&table, &setting.key))
    }

    /// Sets `key` in `table` to the value typed as `text`, as the form describes it, in the
    /// config file: commented out when it's set back to its default. The running launcher reads
    /// it on its next reload.
    pub fn set(&self, table: &[String], key: &str, text: &str) -> Result<(), String> {
        let setting = self
            .sections
            .iter()
            .filter(|section| section.table == table)
            .flat_map(|section| &section.settings)
            .find(|setting| setting.key == key)
            .ok_or_else(|| format!("no setting `{key}` in [{}]", table.join(".")))?;
        let value = setting.parse(text)?;
        let default = setting.default().ok_or_else(|| setting.wrong_type())?;
        let table: Vec<&str> = table.iter().map(String::as_str).collect();
        launcher_config::set(&table, key, &value, &default, &self.declared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(text: &str) -> SettingsForm {
        SettingsForm {
            sections: settings_sections(),
            written: Written::parse(text.into()),
            problem: None,
            declared: BTreeMap::new(),
        }
    }

    #[test]
    fn the_form_shows_what_the_file_gives_or_the_default() {
        let form = form(
            "hotkey = \"cmd+space\"\n[plugins.kagi]\nenabled = false\npause_ms = 50\n\
             [window]\nenabled = false\n",
        );
        let value = |table: &[&str], key: &str| {
            form.sections
                .iter()
                .find(|section| section.table == table)
                .and_then(|section| {
                    let setting = section.settings.iter().find(|setting| setting.key == key)?;
                    form.value(&section.table, setting)
                })
        };
        assert_eq!(
            value(&[], "hotkey"),
            Some(SettingValue::String("cmd+space".into()))
        );
        assert_eq!(
            value(&["plugins", "kagi"], "enabled"),
            Some(SettingValue::Bool(false))
        );
        assert_eq!(
            value(&["plugins", "kagi"], "pause_ms"),
            Some(SettingValue::Integer(400)),
            "a value the setting can't take shows the default; the problem says why"
        );
        assert_eq!(
            value(&["window"], "enabled"),
            Some(SettingValue::Bool(false))
        );
        assert_eq!(
            value(&["window"], "centre"),
            Some(SettingValue::String("ctrl+alt+c".into()))
        );
    }

    #[test]
    fn a_setting_the_form_doesnt_have_or_cant_take_is_refused_before_writing() {
        let form = form("");
        assert_eq!(
            form.set(&["plugins".into(), "kagi".into()], "pause_ms", "1"),
            Err("`pause_ms` is 1: use 100 to 5000".into())
        );
        assert_eq!(
            form.set(&["plugins".into(), "kagi".into()], "token", "hunter2"),
            Err("`token` is a secret, which `Launcher secret set` stores, not config.toml".into())
        );
        assert_eq!(
            form.set(&["window".into()], "nowhere", "none"),
            Err("no setting `nowhere` in [window]".into())
        );
    }
}
