//! Settings in the settings file. Plugins declare theirs, which the user sets under
//! `[plugins.<name>]`: a built-in plugin through `Plugin::settings`, an external one in
//! `[[setting]]` tables. The launcher's own, such as its hotkeys, are described the same way, so
//! one description gives the settings window its form and the file its defaults.

use std::collections::BTreeMap;
use std::fmt;

use crate::Hotkey;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    /// Its name in the plugin's table, such as `org`.
    pub key: String,
    pub title: String,
    pub description: String,
    pub kind: SettingKind,
    pub former: Former,
}

/// What earlier versions called a setting, for bringing a config file written for one up to date.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Former {
    pub keys: Vec<String>,
    /// Each choice as it was, with what it's called now.
    pub choices: BTreeMap<String, String>,
}

/// What a setting takes, with its default.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingKind {
    Bool {
        default: bool,
    },
    String {
        default: String,
    },
    Integer {
        default: i64,
        min: Option<i64>,
        max: Option<i64>,
    },
    /// One of `choices`.
    Choice {
        default: String,
        choices: Vec<String>,
    },
    /// A hotkey, written as `ctrl+alt+left`; an `optional` one also takes `none`, for no hotkey.
    Hotkey {
        default: Hotkey,
        optional: bool,
    },
    /// Text, in order.
    List {
        default: Vec<String>,
    },
    /// Text such as an API token, kept in the platform's secret store rather than the settings
    /// file. A plugin works without an `optional` one.
    Secret {
        optional: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingValue {
    Bool(bool),
    /// Text, a choice or a hotkey.
    String(String),
    Integer(i64),
    List(Vec<String>),
}

impl Setting {
    /// What a row says below a secret that's missing.
    pub const HOW_TO_STORE: &str = if cfg!(target_os = "linux") {
        "Set it in settings (Ctrl+,)"
    } else {
        "Set it in settings (⌘,)"
    };
    /// What it says below a secret that's wrong.
    pub const HOW_TO_REPLACE: &str = if cfg!(target_os = "linux") {
        "Replace it in settings (Ctrl+,)"
    } else {
        "Replace it in settings (⌘,)"
    };

    /// The key every table with a toggle has it under, which no plugin's own setting can use.
    pub const ENABLED: &str = "enabled";

    /// One that was never called anything else.
    pub fn new(key: &str, title: &str, description: &str, kind: SettingKind) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            description: description.into(),
            kind,
            former: Former::default(),
        }
    }

    /// The toggle of a table that's on by default.
    pub fn enabled(description: &str) -> Self {
        let kind = SettingKind::Bool { default: true };
        Self::new(Self::ENABLED, "On", description, kind)
    }

    pub fn is_secret(&self) -> bool {
        matches!(self.kind, SettingKind::Secret { .. })
    }

    /// The name of `plugin`'s secret `key` in the secret store.
    pub fn secret_name(plugin: &str, key: &str) -> String {
        format!("{plugin}.{key}")
    }

    /// `None` for a secret, which has none.
    pub fn default(&self) -> Option<SettingValue> {
        Some(match &self.kind {
            SettingKind::Bool { default } => SettingValue::Bool(*default),
            SettingKind::String { default } | SettingKind::Choice { default, .. } => {
                SettingValue::String(default.clone())
            }
            SettingKind::Integer { default, .. } => SettingValue::Integer(*default),
            SettingKind::Hotkey { default, .. } => SettingValue::String(default.to_string()),
            SettingKind::List { default } => SettingValue::List(default.clone()),
            SettingKind::Secret { .. } => return None,
        })
    }

    /// `value`, if this setting takes it; else why not, naming the setting.
    pub fn check(&self, value: SettingValue) -> Result<SettingValue, String> {
        let key = &self.key;
        match (&self.kind, &value) {
            (SettingKind::Bool { .. }, SettingValue::Bool(_))
            | (SettingKind::String { .. }, SettingValue::String(_))
            | (SettingKind::List { .. }, SettingValue::List(_)) => Ok(value),
            (SettingKind::Hotkey { optional, .. }, SettingValue::String(text)) => {
                if *optional && text == "none" {
                    return Ok(value);
                }
                text.parse::<Hotkey>()
                    .map_err(|problem| format!("`{key}`: {problem}"))?;
                Ok(value)
            }
            (SettingKind::Integer { min, max, .. }, SettingValue::Integer(number)) => {
                if min.is_some_and(|min| *number < min) || max.is_some_and(|max| *number > max) {
                    return Err(format!("`{key}` is {number}: use {}", range(*min, *max)));
                }
                Ok(value)
            }
            (SettingKind::Choice { choices, .. }, SettingValue::String(choice)) => {
                if !choices.contains(choice) {
                    return Err(format!(
                        "`{key}` is \"{choice}\": use {}",
                        one_of(choices.iter().map(|choice| format!("\"{choice}\"")))
                    ));
                }
                Ok(value)
            }
            (SettingKind::Secret { .. }, _) => Err(format!(
                "`{key}` is a secret, which `Launcher secret set` stores, not config.toml"
            )),
            _ => Err(self.wrong_type()),
        }
    }

    /// `given` when this setting takes it, else its default; `None` for a secret.
    pub fn value_or_default(&self, given: Option<SettingValue>) -> Option<SettingValue> {
        given
            .and_then(|value| self.check(value).ok())
            .or_else(|| self.default())
    }

    /// The value typed as `text`, as the settings window takes it, if this setting takes it: a
    /// list as comma-separated items.
    pub fn parse(&self, text: &str) -> Result<SettingValue, String> {
        let value = match &self.kind {
            SettingKind::Bool { .. } => {
                SettingValue::Bool(text.trim().parse().map_err(|_| self.wrong_type())?)
            }
            SettingKind::Integer { .. } => {
                SettingValue::Integer(text.trim().parse().map_err(|_| self.wrong_type())?)
            }
            SettingKind::List { .. } => SettingValue::List(
                text.split(',')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(String::from)
                    .collect(),
            ),
            SettingKind::String { .. }
            | SettingKind::Choice { .. }
            | SettingKind::Hotkey { .. }
            | SettingKind::Secret { .. } => SettingValue::String(text.into()),
        };
        self.check(value)
    }

    /// Why a value of another type won't do.
    pub fn wrong_type(&self) -> String {
        format!("`{}` takes {}", self.key, self.kind.takes())
    }
}

/// The value as `Setting::parse` reads it back.
impl fmt::Display for SettingValue {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Bool(value) => write!(formatter, "{value}"),
            Self::String(value) => formatter.write_str(value),
            Self::Integer(value) => write!(formatter, "{value}"),
            Self::List(values) => formatter.write_str(&values.join(", ")),
        }
    }
}

impl SettingKind {
    /// What a value must be, as a message ends: "`count` takes a whole number".
    fn takes(&self) -> &'static str {
        match self {
            Self::Bool { .. } => "true or false",
            Self::String { .. } => "text",
            Self::Integer { .. } => "a whole number",
            Self::Choice { .. } => "one of its choices, in quotes",
            Self::Hotkey { .. } => "a hotkey, in quotes",
            Self::List { .. } => "a list of text",
            Self::Secret { .. } => "text, in the secret store",
        }
    }
}

fn range(min: Option<i64>, max: Option<i64>) -> String {
    match (min, max) {
        (Some(min), Some(max)) => format!("{min} to {max}"),
        (Some(min), None) => format!("{min} or more"),
        (None, Some(max)) => format!("{max} or less"),
        (None, None) => "any whole number".into(),
    }
}

/// `a, b or c`.
fn one_of(mut items: impl DoubleEndedIterator<Item = String>) -> String {
    let Some(last) = items.next_back() else {
        return String::new();
    };
    let rest: Vec<String> = items.collect();
    if rest.is_empty() {
        last
    } else {
        format!("{} or {last}", rest.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(kind: SettingKind) -> Setting {
        Setting::new("it", "It", "", kind)
    }

    #[test]
    fn a_value_is_checked_against_its_kind_range_and_choices() {
        let count = setting(SettingKind::Integer {
            default: 3,
            min: Some(1),
            max: Some(5),
        });
        assert_eq!(count.default(), Some(SettingValue::Integer(3)));
        assert_eq!(
            count.check(SettingValue::Integer(5)),
            Ok(SettingValue::Integer(5))
        );
        assert_eq!(
            count.check(SettingValue::Integer(6)),
            Err("`it` is 6: use 1 to 5".into())
        );
        assert_eq!(
            count.check(SettingValue::String("6".into())),
            Err("`it` takes a whole number".into())
        );
        let site = setting(SettingKind::Choice {
            default: "github".into(),
            choices: vec!["github".into(), "gitlab".into(), "codeberg".into()],
        });
        assert_eq!(
            site.check(SettingValue::String("sourcehut".into())),
            Err("`it` is \"sourcehut\": use \"github\", \"gitlab\" or \"codeberg\"".into())
        );
        assert_eq!(
            setting(SettingKind::Bool { default: false }).check(SettingValue::Integer(1)),
            Err("`it` takes true or false".into())
        );
    }

    #[test]
    fn a_secret_takes_no_value_and_its_mistake_doesnt_show_it() {
        let secret = setting(SettingKind::Secret { optional: false });
        assert_eq!(secret.default(), None);
        assert_eq!(
            secret.parse("hunter2"),
            Err("`it` is a secret, which `Launcher secret set` stores, not config.toml".into())
        );
        let given = Some(SettingValue::String("hunter2".into()));
        assert_eq!(secret.value_or_default(given), None);
    }

    #[test]
    fn typed_text_parses_by_kind_and_reads_back_the_same() {
        let count = setting(SettingKind::Integer {
            default: 3,
            min: Some(1),
            max: Some(5),
        });
        assert_eq!(count.parse(" 4 "), Ok(SettingValue::Integer(4)));
        assert_eq!(count.parse("4a"), Err("`it` takes a whole number".into()));
        assert_eq!(count.parse("9"), Err("`it` is 9: use 1 to 5".into()));
        let on = setting(SettingKind::Bool { default: false });
        assert_eq!(on.parse("true"), Ok(SettingValue::Bool(true)));
        assert_eq!(on.parse("yes"), Err("`it` takes true or false".into()));
        let list = setting(SettingKind::List {
            default: Vec::new(),
        });
        let parsed = list.parse(" kagi, ,gh.search ");
        assert_eq!(
            parsed,
            Ok(SettingValue::List(vec!["kagi".into(), "gh.search".into()]))
        );
        assert_eq!(
            parsed.map(|value| value.to_string()),
            Ok("kagi, gh.search".into())
        );
        assert_eq!(list.parse(""), Ok(SettingValue::List(Vec::new())));
    }

    #[test]
    fn a_hotkey_parses_and_only_an_optional_one_takes_none() {
        let hotkey = |optional| {
            setting(SettingKind::Hotkey {
                default: Hotkey {
                    key: crate::Key::Space,
                    control: false,
                    option: true,
                    command: false,
                    shift: false,
                },
                optional,
            })
        };
        assert_eq!(
            hotkey(false).default(),
            Some(SettingValue::String("alt+space".into()))
        );
        let none = SettingValue::String("none".into());
        assert_eq!(hotkey(true).check(none.clone()), Ok(none.clone()));
        assert!(hotkey(false).check(none).is_err());
        assert_eq!(
            hotkey(false).check(SettingValue::String("shift+space".into())),
            Err(format!(
                "`it`: `shift+space` needs ctrl, alt or {}, so it doesn't take over typing",
                Hotkey::COMMAND
            ))
        );
    }
}
