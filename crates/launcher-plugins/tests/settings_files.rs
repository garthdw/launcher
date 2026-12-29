//! The config file `config init` writes and its schema are generated from the descriptions of
//! every setting, `settings_sections`. Out of date, this test writes them afresh and fails, so
//! the new files show in the diff.

use std::fs;
use std::path::{Path, PathBuf};

use launcher_core::{Hotkey, Key, Setting, SettingKind};
use launcher_ext::protocol::json_value;
use launcher_plugins::{SettingsSection, settings_sections};
use serde_json::{Map, Value, json};

/// The width `default.toml`'s comments wrap at.
const WIDTH: usize = 96;

const SCHEMA_URL: &str = "https://raw.githubusercontent.com/garthdw/launcher/main/crates/launcher-config/config.schema.json";

const INTRODUCTION: &str = "Launcher settings. Every setting is commented out at its default: \
    remove the \"#\" in front of one to change it, and later versions' defaults still reach the \
    rest. The launcher reads this file again on ⌘R in its panel; a mistake keeps the settings \
    from before and says what's wrong.";

const HOTKEYS: [&str; 3] = [
    "A hotkey is modifiers and a key joined by \"+\", such as \"ctrl+alt+left\".",
    "Modifiers: ctrl, alt (or opt), cmd (or meta) and shift. Each hotkey needs ctrl, alt or cmd.",
    "Keys: a letter, a digit, left, right, up, down, return, delete or space, named by their \
    place on a US keyboard.",
];

const PLUGINS: &str = "Plugins, each in a table of its own. `enabled = false` turns one off. \
    External plugins in ~/.config/launcher/plugins/ have one too, by their name, with \
    `enabled` and the settings their plugin.toml declares.";

fn config_crate() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../launcher-config")
}

/// `text` as `# ` comments of at most `WIDTH` characters, keeping its line breaks. A list item's
/// wrapped lines are indented under its text.
fn comment(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for paragraph in text.lines() {
        let continuation = if paragraph.starts_with("- ") {
            "#  "
        } else {
            "#"
        };
        let mut line = String::from("#");
        for word in paragraph.split_whitespace() {
            if line.chars().count() + 1 + word.chars().count() > WIDTH && line.len() > 1 {
                lines.push(std::mem::replace(&mut line, continuation.into()));
            }
            line.push(' ');
            line.push_str(word);
        }
        lines.push(line);
    }
    lines.iter().map(|line| format!("{line}\n")).collect()
}

fn is_plugin(section: &SettingsSection) -> bool {
    section
        .table
        .first()
        .is_some_and(|table| table == "plugins")
}

/// What `config init` writes: every setting commented out at its default.
fn default_file(sections: &[SettingsSection]) -> String {
    let mut text = format!("#:schema {SCHEMA_URL}\n\n{}#\n", comment(INTRODUCTION));
    for (index, line) in HOTKEYS.iter().enumerate() {
        let lines = comment(line);
        // The modifiers and keys indented under the hotkey's form.
        text.push_str(&if index == 0 {
            lines
        } else {
            lines.replace("# ", "#   ")
        });
    }
    let mut plugins_introduced = false;
    for section in sections {
        // The top level's settings each start with a blank line of their own.
        if !section.table.is_empty() {
            text.push('\n');
        }
        if is_plugin(section) && !plugins_introduced {
            text.push_str(&comment(PLUGINS));
            text.push_str("# For example:\n# [plugins.my-plugin]\n# enabled = false\n\n");
            plugins_introduced = true;
        }
        if !section.table.is_empty() {
            text.push_str(&comment(&section.description));
            text.push_str(&format!("[{}]\n", section.table.join(".")));
        }
        for setting in section
            .settings
            .iter()
            .filter(|setting| !setting.is_secret())
        {
            // Every plugin's toggle, which the introduction explains.
            if setting.key != "enabled" {
                let range = match setting.kind {
                    SettingKind::Integer {
                        min: Some(min),
                        max: Some(max),
                        ..
                    } => format!(" From {min} to {max}."),
                    _ => String::new(),
                };
                if section.table.is_empty() {
                    text.push('\n');
                }
                text.push_str(&comment(&format!("{}{range}", setting.description)));
            }
            if let Some(default) = setting.default() {
                // JSON's escapes are TOML's, for the text a setting takes.
                text.push_str(&format!("#{} = {}\n", setting.key, json_value(default)));
            }
        }
    }
    text
}

fn setting_schema(setting: &Setting) -> Value {
    let kind = match &setting.kind {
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
        SettingKind::Hotkey {
            optional: false, ..
        } => json!({ "$ref": "#/$defs/hotkey" }),
        SettingKind::Hotkey { optional: true, .. } => json!({ "$ref": "#/$defs/hotkeyOrNone" }),
        SettingKind::List { .. } => json!({
            "type": "array",
            "items": { "type": "string", "minLength": 1 },
            "uniqueItems": true,
        }),
        SettingKind::Secret { .. } => unreachable!("`properties` leaves secrets out"),
    };
    let mut schema = json!({
        "title": setting.title,
        "description": setting.description,
    });
    if let (Some(schema), Value::Object(kind)) = (schema.as_object_mut(), kind) {
        schema.extend(kind);
    }
    if let Some(default) = setting.default() {
        schema["default"] = json_value(default);
    }
    schema
}

fn properties(settings: &[Setting]) -> Map<String, Value> {
    settings
        .iter()
        .filter(|setting| !setting.is_secret())
        .map(|setting| (setting.key.clone(), setting_schema(setting)))
        .collect()
}

fn table_schema(section: &SettingsSection) -> Value {
    json!({
        "title": section.title,
        "description": section.description,
        "type": "object",
        "additionalProperties": false,
        "properties": properties(&section.settings),
    })
}

/// The schema editors check the file against.
fn schema(sections: &[SettingsSection]) -> Value {
    let mut root = Map::new();
    let mut plugins = Map::new();
    let mut enabled = Value::Null;
    for section in sections {
        match section.table.as_slice() {
            [] => root.extend(properties(&section.settings)),
            [table, name] if table == "plugins" => {
                if let Some(setting) = section.settings.first() {
                    enabled = setting_schema(setting);
                }
                plugins.insert(name.clone(), table_schema(section));
            }
            [name] => {
                if !plugins.is_empty() {
                    root.insert(
                        "plugins".into(),
                        json!({
                            "description": PLUGINS,
                            "type": "object",
                            "additionalProperties": {
                                "type": "object",
                                "properties": { "enabled": enabled },
                            },
                            "properties": std::mem::take(&mut plugins),
                        }),
                    );
                }
                root.insert(name.clone(), table_schema(section));
            }
            table => panic!("no schema for a table at {table:?}"),
        }
    }
    let keys: Vec<String> = Key::NAMED.iter().map(Key::to_string).collect();
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Launcher settings",
        "description": "~/.config/launcher/config.toml. `Launcher config init` writes every setting, commented out at its default.",
        "type": "object",
        "additionalProperties": false,
        "properties": root,
        "$defs": {
            "hotkey": {
                "description": HOTKEYS.join(" "),
                "type": "string",
                "pattern": format!(
                    "^(({})\\+)+({}|[a-z0-9])$",
                    Hotkey::MODIFIERS.join("|"),
                    keys.join("|")
                ),
            },
            "hotkeyOrNone": {
                "anyOf": [
                    { "$ref": "#/$defs/hotkey" },
                    { "const": "none", "description": "No hotkey." },
                ],
            },
        },
    })
}

/// `text` with macOS's names and defaults for hotkeys, as the files are kept.
fn as_on_macos(text: &str) -> String {
    if cfg!(target_os = "macos") {
        return text.to_owned();
    }
    text.replace("\"meta+space\"", "\"alt+space\"")
        .replace("+meta+", "+cmd+")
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
fn the_settings_files_are_generated_from_the_descriptions() -> Result<(), Box<dyn std::error::Error>>
{
    let sections = settings_sections();
    let default_fresh = up_to_date(
        &config_crate().join("src/default.toml"),
        &as_on_macos(&default_file(&sections)),
    )?;
    let schema_fresh = up_to_date(
        &config_crate().join("config.schema.json"),
        &as_on_macos(&format!(
            "{}\n",
            serde_json::to_string_pretty(&schema(&sections))?
        )),
    )?;
    assert!(
        default_fresh && schema_fresh,
        "regenerated default.toml and config.schema.json; run the tests again"
    );
    Ok(())
}
