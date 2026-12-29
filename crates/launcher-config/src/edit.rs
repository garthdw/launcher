//! Changes one setting in the config file's text, keeping the rest as the user wrote it: a
//! setting changed from its default is uncommented where `config init` put it, and one set back
//! to its default is commented out again, so later versions' defaults still reach it.

use std::ops::Range;

use launcher_core::SettingValue;
use toml_edit::{Document, DocumentMut, Item, Key, Table, Value};

/// The values the config file gives, as written, before any check: what the settings window
/// shows.
pub struct Written(Option<Document<String>>);

impl Written {
    /// `text`'s values; none when it isn't TOML.
    pub fn parse(text: String) -> Self {
        Self(Document::parse(text).ok())
    }

    /// The value of `key` in the table at `path`, when the file gives one a setting can take.
    pub fn get(&self, path: &[&str], key: &str) -> Option<SettingValue> {
        let document = self.0.as_ref()?;
        let value = table(document.as_table(), path)?.get(key)?.as_value()?;
        setting_value(value)
    }
}

/// `text` with `key` in the table at `path` (empty for the top level) set to `value`, or
/// commented out when `value` is `default`.
pub fn edit(
    text: &str,
    path: &[&str],
    key: &str,
    value: &SettingValue,
    default: &SettingValue,
) -> Result<String, String> {
    let document = Document::parse(text).map_err(|error| error.message().to_owned())?;
    let edited = in_place(text, &document, path, key, value, default)
        .filter(|edited| reads_back(edited, path, key, value, default));
    match edited {
        Some(edited) => Ok(edited),
        // A table written inline or with dotted keys has no lines of its own to change.
        None => rewritten(text, path, key, value, default),
    }
}

/// `text` changed only on the setting's own line; `None` when the table has no header of its
/// own to find the line under.
fn in_place(
    text: &str,
    document: &Document<&str>,
    path: &[&str],
    key: &str,
    value: &SettingValue,
    default: &SettingValue,
) -> Option<String> {
    let table = table(document.as_table(), path);
    let region = region(text, document, path)?;
    let setting = |value: &SettingValue| format!("{} = {}", Key::new(key), toml_value(value));
    let mut edited = text.to_owned();
    if let Some((written_key, written)) = table.and_then(|table| table.get_key_value(key)) {
        let start = line_start(text, written_key.span()?.start);
        let end = written.span()?.end;
        let line = if value == default {
            format!("#{}", setting(default))
        } else {
            setting(value)
        };
        edited.replace_range(start..end, &format!("{}{line}", indent(text, start)));
        return Some(edited);
    }
    if value == default {
        return Some(edited);
    }
    match commented(text, region.clone(), key) {
        Some(line) => {
            let indent = indent(text, line.start);
            edited.replace_range(line, &format!("{indent}{}", setting(value)));
        }
        None if region.start == region.end && !path.is_empty() => {
            // No such table: a new one at the end.
            let header: Vec<String> = path
                .iter()
                .map(|part| Key::new(*part).to_string())
                .collect();
            if !edited.is_empty() && !edited.ends_with('\n') {
                edited.push('\n');
            }
            edited.push_str(&format!("\n[{}]\n{}\n", header.join("."), setting(value)));
        }
        None => edited.insert_str(region.start, &format!("{}\n", setting(value))),
    }
    Some(edited)
}

/// Where each table with a header of its own starts, with its path, in the file's order.
fn headers(table: &Table, path: &mut Vec<String>) -> Vec<(usize, Vec<String>)> {
    let mut found = Vec::new();
    for (name, item) in table {
        let Item::Table(inner) = item else {
            continue;
        };
        path.push(name.to_owned());
        if let Some(span) = inner
            .span()
            .filter(|_| !inner.is_implicit() && !inner.is_dotted())
        {
            found.push((span.start, path.clone()));
        }
        found.extend(headers(inner, path));
        path.pop();
    }
    found.sort();
    found
}

/// The lines of the table at `path`, from under its header to the next header; empty at the end
/// of the file when there's no such table. The top level's start below a `#:schema` line, which
/// editors read only as the first. `None` when the table is there without a header of its own.
pub(crate) fn region(text: &str, document: &Document<&str>, path: &[&str]) -> Option<Range<usize>> {
    let headers = headers(document.as_table(), &mut Vec::new());
    let next_header = |after: usize| {
        headers
            .iter()
            .map(|(start, _)| line_start(text, *start))
            .find(|start| *start >= after)
            .unwrap_or(text.len())
    };
    let below = |start: usize| {
        text[start..]
            .find('\n')
            .map_or(text.len(), |end| start + end + 1)
    };
    if path.is_empty() {
        let start = if text.starts_with("#:") { below(0) } else { 0 };
        return Some(start..next_header(start).max(start));
    }
    match headers.iter().find(|(_, header)| header == path) {
        Some((start, _)) => {
            let body = below(*start);
            Some(body..next_header(body))
        }
        None if table(document.as_table(), path).is_some() => None,
        None => Some(text.len()..text.len()),
    }
}

/// The table at `path` in `root`, if there is one.
pub(crate) fn table<'a>(root: &'a Table, path: &[&str]) -> Option<&'a Table> {
    path.iter()
        .try_fold(root, |table, part| table.get(part)?.as_table())
}

/// The line in `region` where `config init` left the setting commented out, as `#key = …`.
fn commented(text: &str, region: Range<usize>, key: &str) -> Option<Range<usize>> {
    let mut start = region.start;
    for line in text[region.clone()].split_inclusive('\n') {
        let end = start + line.trim_end_matches('\n').len();
        let setting = line.trim_start().strip_prefix('#').map(str::trim_start);
        if setting
            .and_then(|setting| setting.strip_prefix(key))
            .is_some_and(|rest| rest.trim_start().starts_with('='))
        {
            return Some(start..end);
        }
        start += line.len();
    }
    None
}

pub(crate) fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |newline| newline + 1)
}

/// The whitespace a line starts with.
pub(crate) fn indent(text: &str, line_start: usize) -> &str {
    let line = &text[line_start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

pub(crate) fn toml_value(value: &SettingValue) -> Value {
    match value {
        SettingValue::Bool(value) => Value::from(*value),
        SettingValue::String(value) => Value::from(value.as_str()),
        SettingValue::Integer(value) => Value::from(*value),
        SettingValue::List(values) => Value::Array(values.iter().map(String::as_str).collect()),
    }
}

/// Whether `edited` gives the setting the value it should have, `value`, or none at all when
/// that's the default.
fn reads_back(
    edited: &str,
    path: &[&str],
    key: &str,
    value: &SettingValue,
    default: &SettingValue,
) -> bool {
    let Ok(document) = Document::parse(edited) else {
        return false;
    };
    let written = table(document.as_table(), path).and_then(|table| table.get(key));
    match written.and_then(Item::as_value) {
        Some(written) => value != default && setting_value(written).as_ref() == Some(value),
        None => written.is_none() && value == default,
    }
}

/// What a value in the file sets, when it's of a kind a setting takes.
pub(crate) fn setting_value(value: &Value) -> Option<SettingValue> {
    match value {
        Value::Boolean(value) => Some(SettingValue::Bool(*value.value())),
        Value::String(value) => Some(SettingValue::String(value.value().clone())),
        Value::Integer(value) => Some(SettingValue::Integer(*value.value())),
        Value::Array(values) => values
            .iter()
            .map(|value| value.as_str().map(String::from))
            .collect::<Option<_>>()
            .map(SettingValue::List),
        _ => None,
    }
}

/// `text` with the setting set through the whole document, for a table that's inline or written
/// with dotted keys: its comments stay, but a value set back to its default is removed rather
/// than commented out.
fn rewritten(
    text: &str,
    path: &[&str],
    key: &str,
    value: &SettingValue,
    default: &SettingValue,
) -> Result<String, String> {
    let mut document: DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| error.message().to_owned())?;
    let mut item = document.as_item_mut();
    for part in path {
        let table = item
            .as_table_like_mut()
            .ok_or_else(|| format!("`{part}` isn't a table"))?;
        if table.get(part).is_none() {
            table.insert(part, Item::Table(Table::new()));
        }
        item = table
            .get_mut(part)
            .ok_or_else(|| format!("`{part}` isn't a table"))?;
    }
    let table = item
        .as_table_like_mut()
        .ok_or_else(|| format!("`{}` isn't a table", path.join(".")))?;
    if value == default {
        table.remove(key);
    } else {
        table.insert(key, Item::Value(toml_value(value)));
    }
    Ok(document.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::default_file;

    fn text(value: &str) -> SettingValue {
        SettingValue::String(value.into())
    }

    fn edited(
        text: &str,
        path: &[&str],
        key: &str,
        value: SettingValue,
        default: SettingValue,
    ) -> String {
        match edit(text, path, key, &value, &default) {
            Ok(edited) => edited,
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn a_change_uncomments_the_default_line_and_the_default_comments_it_again() {
        let changed = edited(
            &default_file(),
            &["plugins", "kagi"],
            "prefix",
            text("kg"),
            text("k"),
        );
        assert!(
            changed.contains("[plugins.kagi]\n#enabled = true\n"),
            "{changed}"
        );
        assert!(changed.contains("\nprefix = \"kg\"\n"), "{changed}");
        assert!(!changed.contains("#prefix = \"k\""), "{changed}");
        assert_eq!(
            changed.lines().count(),
            default_file().lines().count(),
            "only the setting's line changes"
        );
        let back = edited(
            &changed,
            &["plugins", "kagi"],
            "prefix",
            text("k"),
            text("k"),
        );
        assert_eq!(back, default_file());
    }

    #[test]
    fn a_setting_already_set_changes_in_place_keeping_its_comment() {
        let file = "hotkey = \"cmd+space\" # mine\n\n[window]\n  left_half = \"none\"\n";
        assert_eq!(
            edited(file, &[], "hotkey", text("ctrl+space"), text("alt+space")),
            "hotkey = \"ctrl+space\" # mine\n\n[window]\n  left_half = \"none\"\n"
        );
        assert_eq!(
            edited(
                file,
                &["window"],
                "left_half",
                text("ctrl+alt+left"),
                text("ctrl+alt+left")
            ),
            "hotkey = \"cmd+space\" # mine\n\n[window]\n  #left_half = \"ctrl+alt+left\"\n"
        );
    }

    #[test]
    fn a_setting_with_no_line_of_its_own_goes_in_its_table_or_a_new_one() {
        let file = "menu_bar = true\n\n[window]\nrestore = \"none\"\n";
        assert_eq!(
            edited(
                file,
                &[],
                "fallbacks",
                SettingValue::List(vec!["web-search.duckduckgo".into()]),
                SettingValue::List(Vec::new())
            ),
            "fallbacks = [\"web-search.duckduckgo\"]\nmenu_bar = true\n\n[window]\nrestore = \"none\"\n"
        );
        assert_eq!(
            edited(
                file,
                &["window"],
                "centre",
                text("none"),
                text("ctrl+alt+c")
            ),
            "menu_bar = true\n\n[window]\ncentre = \"none\"\nrestore = \"none\"\n"
        );
        assert_eq!(
            edited(
                file,
                &["plugins", "gh prs"],
                "enabled",
                SettingValue::Bool(false),
                SettingValue::Bool(true)
            ),
            "menu_bar = true\n\n[window]\nrestore = \"none\"\n\n[plugins.\"gh prs\"]\nenabled = false\n"
        );
        assert_eq!(
            edited(
                file,
                &["plugins", "jwt"],
                "enabled",
                SettingValue::Bool(true),
                SettingValue::Bool(true)
            ),
            file,
            "the default needs no table"
        );
        assert_eq!(
            edited(
                "",
                &[],
                "menu_bar",
                SettingValue::Bool(true),
                SettingValue::Bool(false)
            ),
            "menu_bar = true\n"
        );
    }

    #[test]
    fn an_inline_or_dotted_table_is_set_through_the_document() {
        assert_eq!(
            edited(
                "[plugins]\nkagi = { prefix = \"kg\" }\n",
                &["plugins", "kagi"],
                "pause_ms",
                SettingValue::Integer(600),
                SettingValue::Integer(400)
            ),
            "[plugins]\nkagi = { prefix = \"kg\" , pause_ms = 600 }\n"
        );
        assert_eq!(
            edited(
                "plugins.kagi.prefix = \"kg\"\n",
                &["plugins", "kagi"],
                "prefix",
                text("k"),
                text("k")
            ),
            ""
        );
    }

    #[test]
    fn written_values_are_read_as_settings_take_them() {
        let written = Written::parse(
            "hotkey = \"cmd+space\"\nfallbacks = [\"a.b\"]\n[plugins.kagi]\npause_ms = 600\nprefix = 3.5\n".into(),
        );
        assert_eq!(written.get(&[], "hotkey"), Some(text("cmd+space")));
        assert_eq!(
            written.get(&[], "fallbacks"),
            Some(SettingValue::List(vec!["a.b".into()]))
        );
        assert_eq!(
            written.get(&["plugins", "kagi"], "pause_ms"),
            Some(SettingValue::Integer(600))
        );
        assert_eq!(
            written.get(&["plugins", "kagi"], "prefix"),
            None,
            "no setting takes a float"
        );
        assert_eq!(written.get(&["window"], "centre"), None);
        assert_eq!(Written::parse("hotkey = ".into()).get(&[], "hotkey"), None);
    }

    #[test]
    fn a_file_that_isnt_toml_stays_as_it_is() {
        assert!(
            edit(
                "hotkey = ",
                &[],
                "menu_bar",
                &SettingValue::Bool(true),
                &SettingValue::Bool(false)
            )
            .is_err()
        );
    }
}
