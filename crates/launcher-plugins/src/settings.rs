//! Every setting in the config file, described table by table: the file's defaults are generated
//! from these descriptions, and the settings window builds its form from them, with the values
//! the file gives.

use std::collections::BTreeMap;

use launcher_core::{Former, Icon, Setting, SettingKind, SettingValue};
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
        let enabled = Setting {
            key: "enabled".into(),
            title: "On".into(),
            description: "Whether the plugin answers queries.".into(),
            kind: SettingKind::Bool { default: true },
            former: Former::default(),
        };
        Self {
            table: vec!["plugins".into(), key.into()],
            title: title.into(),
            icon,
            description: description.into(),
            group: SettingsGroup::BuiltIn,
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

/// A setting as the settings window shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct FormField {
    pub setting: Setting,
    /// What the config file gives it, or its default.
    pub value: SettingValue,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormSection {
    pub table: Vec<String>,
    pub title: String,
    pub icon: Icon,
    pub description: String,
    pub group: SettingsGroup,
    pub fields: Vec<FormField>,
}

/// What the settings window shows.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsForm {
    /// The tables of `settings_sections` and the external plugins', by group, and within the
    /// plugins' groups by title.
    pub sections: Vec<FormSection>,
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
        let external = discovered.into_iter().map(|plugin| {
            let mut manifest = plugin.manifest;
            let settings = std::mem::take(&mut manifest.settings);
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
                    settings,
                )
            }
        });
        sections.extend(external);
        // A stable sort, so the launcher's own keep the file's order.
        sections.sort_by_cached_key(|section| {
            let plugin = section.group != SettingsGroup::Launcher;
            (section.group, plugin.then(|| section.title.to_lowercase()))
        });
        Self::with_values(
            sections,
            &launcher_config::written(),
            (!problems.is_empty()).then(|| problems.join("\n")),
            declared,
        )
    }

    /// `sections` with the values `written` gives them, when they can take them.
    fn with_values(
        sections: Vec<SettingsSection>,
        written: &launcher_config::Written,
        problem: Option<String>,
        declared: BTreeMap<String, Vec<Setting>>,
    ) -> Self {
        let sections = sections
            .into_iter()
            .map(|section| {
                let table: Vec<&str> = section.table.iter().map(String::as_str).collect();
                let fields = section
                    .settings
                    .into_iter()
                    .map(|setting| {
                        let value = written
                            .get(&table, &setting.key)
                            .and_then(|value| setting.check(value).ok())
                            .unwrap_or_else(|| setting.default());
                        FormField { setting, value }
                    })
                    .collect();
                FormSection {
                    table: section.table,
                    title: section.title,
                    icon: section.icon,
                    description: section.description,
                    group: section.group,
                    fields,
                }
            })
            .collect();
        Self {
            sections,
            problem,
            declared,
        }
    }

    /// Sets `key` in `table` to the value typed as `text`, as the form describes it, in the
    /// config file: commented out when it's set back to its default. The running launcher reads
    /// it on its next reload.
    pub fn set(&self, table: &[String], key: &str, text: &str) -> Result<(), String> {
        let field = self
            .sections
            .iter()
            .filter(|section| section.table == table)
            .flat_map(|section| &section.fields)
            .find(|field| field.setting.key == key)
            .ok_or_else(|| format!("no setting `{key}` in [{}]", table.join(".")))?;
        let value = field.setting.parse(text)?;
        let table: Vec<&str> = table.iter().map(String::as_str).collect();
        launcher_config::set(
            &table,
            key,
            &value,
            &field.setting.default(),
            &self.declared,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_shows_what_the_file_gives_or_the_default() {
        let written = launcher_config::Written::parse(
            "hotkey = \"cmd+space\"\n[plugins.kagi]\nenabled = false\npause_ms = 50\n\
             [window]\nenabled = false\n"
                .into(),
        );
        let form = SettingsForm::with_values(settings_sections(), &written, None, BTreeMap::new());
        let value = |table: &[&str], key: &str| {
            form.sections
                .iter()
                .find(|section| section.table == table)
                .and_then(|section| section.fields.iter().find(|field| field.setting.key == key))
                .map(|field| field.value.clone())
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
        let form = SettingsForm::with_values(
            settings_sections(),
            &launcher_config::Written::parse(String::new()),
            None,
            BTreeMap::new(),
        );
        assert_eq!(
            form.set(&["plugins".into(), "kagi".into()], "pause_ms", "1"),
            Err("`pause_ms` is 1: use 100 to 5000".into())
        );
        assert_eq!(
            form.set(&["window".into()], "nowhere", "none"),
            Err("no setting `nowhere` in [window]".into())
        );
    }
}
