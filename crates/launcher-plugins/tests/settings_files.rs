//! The plugin sections of the config file `config init` writes and of its schema are generated
//! from the settings the built-in plugins describe. Out of date, this test writes them afresh
//! and fails, so the new files show in the diff.

use std::fs;
use std::path::{Path, PathBuf};

use launcher_core::{Setting, SettingKind, SettingValue};
use launcher_plugins::{PluginSection, plugin_sections};
use serde_json::{Value, json};

/// Where the generated part of `default.toml` starts and ends.
const PLUGINS_START: &str = "# Plugins, each in a table of its own.";
const PLUGINS_END: &str = "# Lay out the frontmost window.";
/// The width `default.toml`'s comments wrap at.
const WIDTH: usize = 96;

const PLUGINS: &str = "Plugins, each in a table of its own. `enabled = false` turns one off. \
    External plugins in ~/.config/launcher/plugins/ have one too, by their name, with \
    `enabled` and the settings their plugin.toml declares.";
const ENABLED: &str = "Whether the plugin answers queries.";

fn config_crate() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../launcher-config")
}

/// `text` as `# ` comments of at most `WIDTH` characters.
fn comment(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= WIDTH => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(format!("# {word}")),
        }
    }
    lines.iter().map(|line| format!("{line}\n")).collect()
}

fn json_value(value: SettingValue) -> Value {
    match value {
        SettingValue::Bool(value) => value.into(),
        SettingValue::String(value) => value.into(),
        SettingValue::Integer(value) => value.into(),
    }
}

/// The plugins' tables in `default.toml`, every setting commented out at its default.
fn default_file_plugins(sections: &[PluginSection]) -> String {
    let mut text = comment(PLUGINS);
    text.push_str("# For example:\n# [plugins.my-plugin]\n# enabled = false\n");
    for section in sections {
        text.push('\n');
        text.push_str(&comment(section.description));
        text.push_str(&format!("[plugins.{}]\n#enabled = true\n", section.key));
        for setting in &section.settings {
            let range = match setting.kind {
                SettingKind::Integer {
                    min: Some(min),
                    max: Some(max),
                    ..
                } => format!(" From {min} to {max}."),
                _ => String::new(),
            };
            text.push_str(&comment(&format!("{}{range}", setting.description)));
            text.push_str(&format!(
                "#{} = {}\n",
                setting.key,
                // JSON's escapes are TOML's, for the text a setting takes.
                json_value(setting.default())
            ));
        }
    }
    text.push('\n');
    text
}

fn setting_schema(setting: &Setting) -> Value {
    let mut schema = json!({
        "title": setting.title,
        "description": setting.description,
    });
    let extra = match &setting.kind {
        SettingKind::Bool { .. } => json!({ "type": "boolean" }),
        SettingKind::String { .. } => json!({ "type": "string" }),
        SettingKind::Integer { min, max, .. } => {
            let mut integer = json!({ "type": "integer" });
            if let Some(min) = min {
                integer["minimum"] = json!(min);
            }
            if let Some(max) = max {
                integer["maximum"] = json!(max);
            }
            integer
        }
        SettingKind::Choice { choices, .. } => json!({ "type": "string", "enum": choices }),
    };
    if let (Some(schema), Value::Object(extra)) = (schema.as_object_mut(), extra) {
        schema.extend(extra);
    }
    schema["default"] = json_value(setting.default());
    schema
}

/// The schema's `plugins` property.
fn schema_plugins(sections: &[PluginSection]) -> Value {
    let enabled = json!({
        "type": "boolean",
        "description": ENABLED,
        "default": true,
    });
    let tables: serde_json::Map<String, Value> = sections
        .iter()
        .map(|section| {
            let properties: serde_json::Map<String, Value> =
                std::iter::once(("enabled".to_owned(), enabled.clone()))
                    .chain(
                        section
                            .settings
                            .iter()
                            .map(|setting| (setting.key.clone(), setting_schema(setting))),
                    )
                    .collect();
            let table = json!({
                "description": section.description,
                "type": "object",
                "additionalProperties": false,
                "properties": properties,
            });
            (section.key.to_owned(), table)
        })
        .collect();
    json!({
        "description": PLUGINS,
        "type": "object",
        "additionalProperties": {
            "type": "object",
            "properties": { "enabled": enabled },
        },
        "properties": tables,
    })
}

/// Writes `expected` to `path` when it isn't already there; returns whether it was.
fn up_to_date(path: &Path, expected: &str) -> Result<bool, Box<dyn std::error::Error>> {
    if fs::read_to_string(path)? == expected {
        return Ok(true);
    }
    fs::write(path, expected)?;
    Ok(false)
}

#[test]
fn the_plugin_settings_files_are_generated_from_the_descriptions()
-> Result<(), Box<dyn std::error::Error>> {
    let sections = plugin_sections();

    let default_path = config_crate().join("src/default.toml");
    let default_file = fs::read_to_string(&default_path)?;
    let (Some(start), Some(end)) = (
        default_file.find(PLUGINS_START),
        default_file.find(PLUGINS_END),
    ) else {
        panic!("default.toml lost `{PLUGINS_START}` or `{PLUGINS_END}`");
    };
    let mut expected_default = default_file.clone();
    expected_default.replace_range(start..end, &default_file_plugins(&sections));

    let schema_path = config_crate().join("config.schema.json");
    let mut schema: Value = serde_json::from_str(&fs::read_to_string(&schema_path)?)?;
    schema["properties"]["plugins"] = schema_plugins(&sections);
    let expected_schema = format!("{}\n", serde_json::to_string_pretty(&schema)?);

    let default_fresh = up_to_date(&default_path, &expected_default)?;
    let schema_fresh = up_to_date(&schema_path, &expected_schema)?;
    assert!(
        default_fresh && schema_fresh,
        "regenerated default.toml and config.schema.json; run the tests again"
    );
    Ok(())
}
