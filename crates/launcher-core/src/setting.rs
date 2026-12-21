//! Settings a plugin declares, which the user sets under `[plugins.<name>]` in the settings
//! file: a built-in plugin through `Plugin::settings`, an external one in `[[setting]]` tables.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    /// Its name in the plugin's table, such as `org`.
    pub key: String,
    pub title: String,
    pub description: String,
    pub kind: SettingKind,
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingValue {
    Bool(bool),
    String(String),
    Integer(i64),
}

impl Setting {
    pub fn default(&self) -> SettingValue {
        match &self.kind {
            SettingKind::Bool { default } => SettingValue::Bool(*default),
            SettingKind::String { default } | SettingKind::Choice { default, .. } => {
                SettingValue::String(default.clone())
            }
            SettingKind::Integer { default, .. } => SettingValue::Integer(*default),
        }
    }

    /// `value`, if this setting takes it; else why not, naming the setting.
    pub fn check(&self, value: SettingValue) -> Result<SettingValue, String> {
        let key = &self.key;
        match (&self.kind, &value) {
            (SettingKind::Bool { .. }, SettingValue::Bool(_))
            | (SettingKind::String { .. }, SettingValue::String(_)) => Ok(value),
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
            _ => Err(self.wrong_type()),
        }
    }

    /// Why a value of another type won't do.
    pub fn wrong_type(&self) -> String {
        format!("`{}` takes {}", self.key, self.kind.takes())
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
        Setting {
            key: "it".into(),
            title: "It".into(),
            description: String::new(),
            kind,
        }
    }

    #[test]
    fn a_value_is_checked_against_its_kind_range_and_choices() {
        let count = setting(SettingKind::Integer {
            default: 3,
            min: Some(1),
            max: Some(5),
        });
        assert_eq!(count.default(), SettingValue::Integer(3));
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
}
