//! Brings a table of the config file up to date with the settings a new version takes, by the
//! names and choices those settings say they had, keeping the rest as the user wrote it.

use std::collections::HashSet;
use std::ops::Range;

use launcher_core::{Setting, SettingValue};
use toml_edit::{Document, Item, Key};

use crate::edit::{indent, line_start, region, setting_value, table, toml_value};

/// `text` with the table at `path` changed to what `settings` take, and each change, in Markdown.
/// What they no longer take is commented out. A table without a header of its own, whose settings
/// may share a line, is left as it is.
pub fn migrate(
    text: &str,
    path: &[&str],
    settings: &[Setting],
) -> Result<(String, Vec<String>), String> {
    let document = Document::parse(text).map_err(|error| error.message().to_owned())?;
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut changes = Vec::new();
    if let Some(table) = table(document.as_table(), path)
        && region(text, &document, path).is_some()
    {
        let mut set: HashSet<&str> = table.iter().map(|(key, _)| key).collect();
        for (key, item) in table {
            let spans = table
                .key(key)
                .and_then(Key::span)
                .zip(item.as_value().and_then(|value| value.span()));
            let Some((key_span, value_span)) = spans.filter(|_| key != Setting::ENABLED) else {
                continue;
            };
            let current = settings.iter().find(|setting| setting.key == key);
            let setting = current.or_else(|| {
                settings.iter().find(|setting| {
                    setting.former.keys.iter().any(|former| former == key)
                        && !set.contains(setting.key.as_str())
                })
            });
            let taken = setting
                .ok_or_else(|| format!("`{key}` is gone"))
                .and_then(|setting| Ok((setting, taken(setting, item)?)));
            match taken {
                Ok((setting, renamed_choice)) => {
                    if setting.key != key {
                        set.insert(&setting.key);
                        edits.push((key_span, Key::new(&setting.key).to_string()));
                        changes.push(format!("`{key}` is now `{}`", setting.key));
                    }
                    if let Some((old, new)) = renamed_choice {
                        let value = toml_value(&SettingValue::String(new.to_owned()));
                        edits.push((value_span, value.to_string()));
                        changes.push(format!("`{}`: \"{old}\" is now \"{new}\"", setting.key));
                    }
                }
                Err(problem) => {
                    let lines = line_start(text, key_span.start)..value_span.end;
                    edits.push((lines.clone(), commented_out(&text[lines])));
                    changes.push(format!("{problem}, so it's commented out"));
                }
            }
        }
    }
    edits.sort_by_key(|(span, _)| span.start);
    let mut edited = text.to_owned();
    // From the end, so the spans before stay right.
    for (span, replacement) in edits.into_iter().rev() {
        edited.replace_range(span, &replacement);
    }
    Ok((edited, changes))
}

/// Whether `setting` takes the value of `item`: the old and the new name of its choice when that
/// was renamed, or why it doesn't.
fn taken<'a>(setting: &'a Setting, item: &Item) -> Result<Option<(String, &'a str)>, String> {
    let value = item
        .as_value()
        .and_then(setting_value)
        .ok_or_else(|| setting.wrong_type())?;
    if let SettingValue::String(old) = &value
        && let Some(new) = setting.former.choices.get(old)
    {
        return Ok(Some((old.clone(), new)));
    }
    setting.check(value).map(|_| None)
}

fn commented_out(lines: &str) -> String {
    let commented: Vec<String> = lines
        .split('\n')
        .map(|line| {
            let indent = indent(line, 0);
            format!("{indent}#{}", &line[indent.len()..])
        })
        .collect();
    commented.join("\n")
}

#[cfg(test)]
mod tests {
    use launcher_core::{Former, SettingKind};

    use super::*;

    fn setting(key: &str, kind: SettingKind, former: &[&str]) -> Setting {
        Setting {
            key: key.into(),
            title: key.into(),
            description: String::new(),
            kind,
            former: Former {
                keys: former.iter().map(ToString::to_string).collect(),
                choices: Default::default(),
            },
        }
    }

    fn text(key: &str, former: &[&str]) -> Setting {
        let default = String::new();
        setting(key, SettingKind::String { default }, former)
    }

    fn count() -> Setting {
        let kind = SettingKind::Integer {
            default: 1,
            min: None,
            max: Some(5),
        };
        setting("count", kind, &[])
    }

    fn site() -> Setting {
        let kind = SettingKind::Choice {
            default: "gh".into(),
            choices: vec!["gh".into(), "gl".into()],
        };
        let mut site = setting("site", kind, &["host"]);
        site.former.choices = [("github".into(), "gh".into())].into();
        site
    }

    fn migrated(file: &str, settings: &[Setting]) -> (String, Vec<String>) {
        match migrate(file, &["plugins", "repos"], settings) {
            Ok(migrated) => migrated,
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn names_and_choices_change_in_place_keeping_everything_else() {
        let file = "# mine\n[plugins.repos]\nenabled = false\n  org = \"acme\" # work\nhost = 'github'\n\n[plugins.other]\norg = \"x\"\n";
        let (edited, changes) = migrated(file, &[text("owner", &["team", "org"]), site()]);
        assert_eq!(
            edited,
            "# mine\n[plugins.repos]\nenabled = false\n  owner = \"acme\" # work\nsite = \"gh\"\n\n[plugins.other]\norg = \"x\"\n"
        );
        assert_eq!(
            changes,
            [
                "`org` is now `owner`",
                "`host` is now `site`",
                "`site`: \"github\" is now \"gh\""
            ]
        );
    }

    #[test]
    fn what_is_no_longer_taken_is_commented_out() {
        let file = "[plugins.repos]\n  old = \"\"\"\none\n  two\"\"\" # why\ncount = 6\nsite = \"sourcehut\"\nlast = [1, 2]";
        let (edited, changes) = migrated(file, &[count(), site(), text("last", &[])]);
        assert_eq!(
            edited,
            "[plugins.repos]\n  #old = \"\"\"\n#one\n  #two\"\"\" # why\n#count = 6\n#site = \"sourcehut\"\n#last = [1, 2]"
        );
        assert_eq!(
            changes,
            [
                "`old` is gone, so it's commented out",
                "`count` is 6: use 5 or less, so it's commented out",
                "`site` is \"sourcehut\": use \"gh\" or \"gl\", so it's commented out",
                "`last` takes text, so it's commented out",
            ]
        );
    }

    #[test]
    fn a_new_name_already_set_wins_over_the_old() {
        let owner = [text("owner", &["org", "team"])];
        let (edited, _) = migrated("[plugins.repos]\norg = \"a\"\nowner = \"b\"\n", &owner);
        assert_eq!(edited, "[plugins.repos]\n#org = \"a\"\nowner = \"b\"\n");
        let (edited, _) = migrated("[plugins.repos]\norg = \"a\"\nteam = \"b\"\n", &owner);
        assert_eq!(edited, "[plugins.repos]\nowner = \"a\"\n#team = \"b\"\n");
    }

    #[test]
    fn a_file_with_nothing_to_change_stays_as_it_is() {
        for file in [
            "",
            "[plugins.other]\norg = 1\n",
            "[plugins.repos]\ncount = 3\n#org = \"x\"\n",
            // Without a header of their own.
            "[plugins]\nrepos = { org = \"a\", count = 9 }\n",
            "plugins.repos.org = \"a\"\n",
        ] {
            assert_eq!(migrated(file, &[count()]), (file.into(), Vec::new()));
        }
    }
}
