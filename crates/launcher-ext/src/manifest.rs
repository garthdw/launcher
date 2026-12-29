//! Parsing and validation of `plugin.toml` manifests for external plugins.

use std::collections::{BTreeMap, HashSet};
use std::ops::RangeInclusive;
use std::path::Path;
use std::time::Duration;

use launcher_core::{Former, Icon, Setting, SettingKind};
use serde::{Deserialize, Deserializer};

use crate::protocol::{WireConfirm, WireIcon};

pub const MANIFEST_FILE: &str = "plugin.toml";
const DEFAULT_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_PAUSE_MS: u64 = 250;
const DEFAULT_PROVIDER_MIN_CHARS: usize = 2;
const TIMEOUT_BOUNDS_MS: RangeInclusive<u64> = 100..=120_000;
const PAUSE_BOUNDS_MS: RangeInclusive<u64> = 50..=5_000;

/// Built-in plugins' tables under `[plugins]` in `config.toml`; external plugins can't reuse them.
const RESERVED_NAMES: [&str; 8] = [
    "calculator",
    "jwt",
    "cron",
    "devtools",
    "apps",
    "system_settings",
    "dictionary",
    "kagi",
];

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Unique plugin identifier, which also names its table, `[plugins.<name>]`, in `config.toml`.
    pub name: String,
    /// Optional group header shown in the panel; defaults to `name`.
    pub title: Option<String>,
    pub description: Option<String>,
    /// Shown for its rows that name no icon of their own, and beside its name in the settings
    /// window.
    pub icon: Option<WireIcon>,
    /// Executable name or path, resolved in the plugin folder first and then on the login shell's `PATH`.
    pub exec: String,
    /// Programs that must exist on the login shell's `PATH`, or the plugin stays hidden.
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub mode: Mode,
    /// What the plugin may have Launcher do beyond the actions every plugin has.
    #[serde(default)]
    pub permissions: Vec<Permission>,
    /// How long to wait for each answer to a request, in milliseconds (100 to 120000).
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    /// Debounce pause in milliseconds before dynamic queries run (50 to 5000).
    #[serde(default = "default_pause_ms")]
    pub pause_ms: u64,
    #[serde(default, rename = "command")]
    pub commands: Vec<CommandContribution>,
    #[serde(default, rename = "prefix")]
    pub prefixes: Vec<PrefixContribution>,
    #[serde(default, rename = "provider")]
    pub providers: Vec<ProviderContribution>,
    #[serde(default, rename = "fallback")]
    pub fallbacks: Vec<FallbackContribution>,
    /// What the user can set under `[plugins.<name>]` in `config.toml`, sent in each request.
    #[serde(default, rename = "setting", deserialize_with = "settings")]
    pub settings: Vec<Setting>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Oneshot,
    Persistent,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Paste into the app that was in front; without it, a `paste` action copies.
    Paste,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CommandContribution {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: Option<WireIcon>,
    /// Puts text into the query bar without running the plugin.
    pub fill: Option<String>,
    /// Contribution id sent to the plugin on Enter.
    pub invoke: Option<String>,
    /// Pastes text into the app that was in front without running the plugin.
    pub paste: Option<String>,
    /// Asks before the action runs.
    pub confirm: Option<WireConfirm>,
    /// Muted status shown while `invoke` runs; defaults to `Running…`.
    pub busy: Option<String>,
    pub timeout_ms: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PrefixContribution {
    pub id: String,
    pub prefix: String,
    /// Row title; `{arg}` is replaced with the trimmed text after `prefix`.
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: Option<WireIcon>,
    /// When `true`, sends a debounced `query` with `{arg}` and shows the returned items.
    #[serde(default)]
    pub dynamic: bool,
    /// Minimum character count of `{arg}` before a dynamic query runs.
    #[serde(default)]
    pub min_chars: usize,
    /// Muted status shown while a non-dynamic prefix `invoke` runs; defaults to `Running…`.
    pub busy: Option<String>,
    pub timeout_ms: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProviderContribution {
    pub id: String,
    #[serde(default = "default_provider_min_chars")]
    pub min_chars: usize,
    pub timeout_ms: Option<u64>,
}

/// A row offered when no plugin answers the query, if the settings list it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FallbackContribution {
    pub id: String,
    /// Row title; `{query}` is replaced with the query.
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: Option<WireIcon>,
    /// Muted status shown while the `invoke` runs; defaults to `Running…`.
    pub busy: Option<String>,
    pub timeout_ms: Option<u64>,
}

/// A `[[setting]]` table, before it's checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingTable {
    key: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(rename = "type")]
    kind: SettingType,
    default: Option<toml::Value>,
    choices: Option<Vec<String>>,
    min: Option<i64>,
    max: Option<i64>,
    optional: Option<bool>,
    #[serde(default)]
    renamed_from: Vec<String>,
    #[serde(default)]
    renamed_choices: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SettingType {
    Bool,
    String,
    Integer,
    Choice,
    Secret,
}

/// A `[[setting]]` table, checked on its own so a mistake names its line.
struct Declared(Setting);

impl<'de> Deserialize<'de> for Declared {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        SettingTable::deserialize(deserializer)?
            .into_setting()
            .map(Self)
            .map_err(serde::de::Error::custom)
    }
}

fn settings<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Setting>, D::Error> {
    let declared = Vec::<Declared>::deserialize(deserializer)?;
    Ok(declared
        .into_iter()
        .map(|Declared(setting)| setting)
        .collect())
}

impl SettingTable {
    fn into_setting(self) -> Result<Setting, String> {
        let key = self.key;
        if key.is_empty()
            || key.contains(|character: char| character.is_whitespace() || character == '.')
        {
            return Err(format!(
                "setting `{key}` needs a key without spaces or dots"
            ));
        }
        if key == Setting::ENABLED {
            return Err("`enabled` is every plugin's toggle, so no setting can use it".into());
        }
        if self.title.trim().is_empty() {
            return Err(format!("setting `{key}` must have a title"));
        }
        if self.choices.is_some() && !matches!(self.kind, SettingType::Choice) {
            return Err(format!(
                "setting `{key}` has `choices`, which only a choice takes"
            ));
        }
        if (self.min.is_some() || self.max.is_some()) && !matches!(self.kind, SettingType::Integer)
        {
            return Err(format!(
                "setting `{key}` has `min` or `max`, which only an integer takes"
            ));
        }
        let secret = matches!(self.kind, SettingType::Secret);
        if self.optional.is_some() && !secret {
            return Err(format!(
                "setting `{key}` has `optional`, which only a secret takes"
            ));
        }
        if secret && !self.renamed_from.is_empty() {
            return Err(format!(
                "secret `{key}` has `renamed_from`, which can't rename a stored secret"
            ));
        }
        let choices = self.choices.as_deref().unwrap_or_default();
        for (old, new) in &self.renamed_choices {
            if choices.contains(old) || !choices.contains(new) {
                return Err(format!(
                    "setting `{key}` has `renamed_choices` from \"{old}\" to \"{new}\": use a choice it had, and one of its `choices`"
                ));
            }
        }
        let wrong_default =
            |takes: &str| format!("setting `{key}` needs a `default` that's {takes}");
        let kind = match (self.kind, self.default) {
            (SettingType::Bool, Some(toml::Value::Boolean(default))) => {
                SettingKind::Bool { default }
            }
            (SettingType::Bool, _) => return Err(wrong_default("true or false")),
            (SettingType::String, Some(toml::Value::String(default))) => {
                SettingKind::String { default }
            }
            (SettingType::String, _) => return Err(wrong_default("text")),
            (SettingType::Integer, Some(toml::Value::Integer(default))) => {
                if let (Some(min), Some(max)) = (self.min, self.max)
                    && min > max
                {
                    return Err(format!("setting `{key}` has `min` above `max`"));
                }
                SettingKind::Integer {
                    default,
                    min: self.min,
                    max: self.max,
                }
            }
            (SettingType::Integer, _) => return Err(wrong_default("a whole number")),
            (SettingType::Choice, Some(toml::Value::String(default))) => {
                let choices = self.choices.unwrap_or_default();
                if choices.is_empty() {
                    return Err(format!("choice `{key}` needs `choices`"));
                }
                SettingKind::Choice { default, choices }
            }
            (SettingType::Choice, _) => return Err(wrong_default("one of its choices")),
            (SettingType::Secret, None) => SettingKind::Secret {
                optional: self.optional.unwrap_or_default(),
            },
            (SettingType::Secret, Some(_)) => {
                return Err(format!("secret `{key}` can't have a `default`"));
            }
        };
        let setting = Setting {
            key,
            title: self.title,
            description: self.description,
            kind,
            former: Former {
                keys: self.renamed_from,
                choices: self.renamed_choices,
            },
        };
        if let Some(default) = setting.default() {
            setting
                .check(default)
                .map_err(|problem| format!("the default of {problem}"))?;
        }
        Ok(setting)
    }
}

fn default_timeout_ms() -> u64 {
    DEFAULT_TIMEOUT_MS
}

fn default_pause_ms() -> u64 {
    DEFAULT_PAUSE_MS
}

fn default_provider_min_chars() -> usize {
    DEFAULT_PROVIDER_MIN_CHARS
}

impl Manifest {
    /// Group header shown in the launcher panel.
    pub fn display_name(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.name)
    }

    /// The icon of `contribution`, or the plugin's without one, whose images are in `directory`.
    pub fn icon(&self, contribution: Option<&WireIcon>, directory: &Path) -> Icon {
        contribution
            .or(self.icon.as_ref())
            .map_or(Icon::Plugin, |icon| icon.to_core(directory))
    }

    pub fn timeout(&self, override_ms: Option<u64>) -> Duration {
        Duration::from_millis(override_ms.unwrap_or(self.timeout_ms))
    }

    pub fn pause(&self) -> Duration {
        Duration::from_millis(self.pause_ms)
    }

    pub fn may_paste(&self) -> bool {
        self.permissions.contains(&Permission::Paste)
    }
}

/// Parses and validates a `plugin.toml` document.
pub fn parse(text: &str) -> Result<Manifest, String> {
    let manifest: Manifest = toml::from_str(text).map_err(|error| {
        let line = error
            .span()
            .and_then(|span| text.get(..span.start))
            .map(|before| before.matches('\n').count() + 1);
        match line {
            Some(line) => format!("line {line}: {}", error.message()),
            None => error.message().to_string(),
        }
    })?;
    validate(&manifest)?;
    Ok(manifest)
}

fn validate(manifest: &Manifest) -> Result<(), String> {
    let name = manifest.name.trim();
    if name.is_empty() || name != manifest.name {
        return Err("`name` must be non-empty without surrounding whitespace".into());
    }
    // It names the plugin's data folder.
    if name.starts_with('.') || name.contains('/') {
        return Err(format!(
            "`name` is \"{name}\": use one without `/` that doesn't start with `.`"
        ));
    }
    if RESERVED_NAMES.contains(&name) {
        return Err(format!("`{name}` is reserved for a built-in plugin"));
    }
    if manifest.exec.trim().is_empty() {
        return Err("`exec` must not be empty".into());
    }
    check_timeout("timeout_ms", manifest.timeout_ms)?;
    if !PAUSE_BOUNDS_MS.contains(&manifest.pause_ms) {
        return Err(format!(
            "`pause_ms` is {}: use {} to {}",
            manifest.pause_ms,
            PAUSE_BOUNDS_MS.start(),
            PAUSE_BOUNDS_MS.end()
        ));
    }
    let icons = std::iter::once(&manifest.icon)
        .chain(manifest.commands.iter().map(|command| &command.icon))
        .chain(manifest.prefixes.iter().map(|prefix| &prefix.icon))
        .chain(manifest.fallbacks.iter().map(|fallback| &fallback.icon));
    for icon in icons.flatten() {
        icon.check_shipped()?;
    }
    if manifest.commands.is_empty()
        && manifest.prefixes.is_empty()
        && manifest.providers.is_empty()
        && manifest.fallbacks.is_empty()
    {
        return Err(
            "plugin must declare at least one command, prefix, provider or fallback".into(),
        );
    }

    let mut command_ids = HashSet::new();
    for command in &manifest.commands {
        check_contribution(
            "command",
            &command.id,
            Some(&command.title),
            command.timeout_ms,
            &mut command_ids,
        )?;
        let actions = [&command.fill, &command.invoke, &command.paste];
        if actions.iter().filter(|action| action.is_some()).count() != 1 {
            return Err(format!(
                "command `{}` must set exactly one of `fill`, `invoke` or `paste`",
                command.id
            ));
        }
    }

    let mut prefix_ids = HashSet::new();
    for prefix in &manifest.prefixes {
        check_contribution(
            "prefix",
            &prefix.id,
            Some(&prefix.title),
            prefix.timeout_ms,
            &mut prefix_ids,
        )?;
        if prefix.prefix.is_empty() {
            return Err(format!(
                "prefix `{}` must have a non-empty `prefix`",
                prefix.id
            ));
        }
    }

    let mut provider_ids = HashSet::new();
    for provider in &manifest.providers {
        check_contribution(
            "provider",
            &provider.id,
            None,
            provider.timeout_ms,
            &mut provider_ids,
        )?;
        if provider.min_chars == 0 {
            return Err(format!(
                "provider `{}` must have `min_chars` of at least 1",
                provider.id
            ));
        }
    }

    let mut setting_keys = HashSet::new();
    for setting in &manifest.settings {
        if !setting_keys.insert(&setting.key) {
            return Err(format!("duplicate setting `{}`", setting.key));
        }
    }
    for former in manifest
        .settings
        .iter()
        .flat_map(|setting| &setting.former.keys)
    {
        // Its value could be meant for either.
        if former == Setting::ENABLED || !setting_keys.insert(former) {
            return Err(format!(
                "`renamed_from` lists `{former}`, which names another setting"
            ));
        }
    }

    let mut fallback_ids = HashSet::new();
    for fallback in &manifest.fallbacks {
        check_contribution(
            "fallback",
            &fallback.id,
            Some(&fallback.title),
            fallback.timeout_ms,
            &mut fallback_ids,
        )?;
    }

    Ok(())
}

/// What every `kind` of contribution needs: an id unique among that kind, a title when it has
/// one, and a timeout in bounds.
fn check_contribution<'a>(
    kind: &str,
    id: &'a str,
    title: Option<&str>,
    timeout_ms: Option<u64>,
    ids: &mut HashSet<&'a str>,
) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err(format!("{kind} `id` must not be empty"));
    }
    if !ids.insert(id) {
        return Err(format!("duplicate {kind} id `{id}`"));
    }
    if title.is_some_and(|title| title.trim().is_empty()) {
        return Err(format!("{kind} `{id}` must have a title"));
    }
    if let Some(timeout_ms) = timeout_ms {
        check_timeout(&format!("{kind} `{id}` timeout_ms"), timeout_ms)?;
    }
    Ok(())
}

fn check_timeout(label: &str, timeout_ms: u64) -> Result<(), String> {
    if !TIMEOUT_BOUNDS_MS.contains(&timeout_ms) {
        return Err(format!(
            "`{label}` is {timeout_ms}: use {} to {}",
            TIMEOUT_BOUNDS_MS.start(),
            TIMEOUT_BOUNDS_MS.end()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_manifest_parses_with_defaults() {
        let manifest = parse(
            r#"
            name = "gh-prs"
            title = "GitHub PRs"
            exec = "gh-prs"
            requires = ["gh"]

            [[command]]
            id = "open"
            title = "Open Pull Requests"
            fill = "pr "

            [[prefix]]
            id = "pr"
            prefix = "pr "
            title = "Search PRs: {arg}"
            dynamic = true

            [[provider]]
            id = "search"
            "#,
        );
        let Ok(manifest) = manifest else {
            panic!("{manifest:?}");
        };
        assert_eq!(manifest.name, "gh-prs");
        assert_eq!(manifest.display_name(), "GitHub PRs");
        assert_eq!(manifest.mode, Mode::Oneshot);
        assert_eq!(manifest.timeout_ms, 5_000);
        assert_eq!(manifest.pause_ms, 250);
        assert_eq!(manifest.providers[0].min_chars, 2);
        assert!(!manifest.may_paste());
    }

    #[test]
    fn a_plugin_may_paste_once_it_declares_the_permission() {
        let manifest = parse(
            "name = \"x\"\nexec = \"x\"\npermissions = [\"paste\"]\n[[command]]\nid = \"a\"\ntitle = \"A\"\npaste = \"p\"\n",
        );
        assert!(manifest.is_ok_and(|manifest| manifest.may_paste()));
    }

    #[test]
    fn a_fallback_alone_is_enough() {
        let manifest = parse(
            "name = \"web\"\nexec = \"web\"\n[[fallback]]\nid = \"search\"\ntitle = \"Search for {query}\"\n",
        );
        assert!(manifest.is_ok_and(|manifest| manifest.fallbacks[0].id == "search"));
        let fallback = |body: &str| parse(&format!("name = \"x\"\nexec = \"x\"\n{body}"));
        assert_eq!(
            fallback(
                "[[fallback]]\nid = \"a\"\ntitle = \"A\"\n[[fallback]]\nid = \"a\"\ntitle = \"B\"\n"
            ),
            Err("duplicate fallback id `a`".into())
        );
        assert!(fallback("[[fallback]]\nid = \"a\"\ntitle = \" \"\n").is_err());
        assert!(fallback("[[fallback]]\nid = \"a\"\ntitle = \"A\"\ntimeout_ms = 1\n").is_err());
    }

    #[test]
    fn settings_parse_with_their_kinds_and_defaults() {
        let manifest = parse(
            r#"
            name = "gh"
            exec = "gh.sh"
            [[provider]]
            id = "repos"
            [[setting]]
            key = "org"
            title = "Organisation"
            description = "Whose repositories to search."
            type = "string"
            default = ""
            [[setting]]
            key = "limit"
            title = "Limit"
            type = "integer"
            default = 10
            min = 1
            max = 50
            [[setting]]
            key = "site"
            title = "Site"
            type = "choice"
            default = "github"
            choices = ["github", "gitlab"]
            [[setting]]
            key = "drafts"
            title = "Drafts"
            type = "bool"
            default = false
            [[setting]]
            key = "token"
            title = "API token"
            type = "secret"
            [[setting]]
            key = "extra"
            title = "Extra token"
            type = "secret"
            optional = true
            "#,
        );
        let Ok(manifest) = manifest else {
            panic!("{manifest:?}");
        };
        let kinds: Vec<(&str, &SettingKind)> = manifest
            .settings
            .iter()
            .map(|setting| (setting.key.as_str(), &setting.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                (
                    "org",
                    &SettingKind::String {
                        default: String::new()
                    }
                ),
                (
                    "limit",
                    &SettingKind::Integer {
                        default: 10,
                        min: Some(1),
                        max: Some(50)
                    }
                ),
                (
                    "site",
                    &SettingKind::Choice {
                        default: "github".into(),
                        choices: vec!["github".into(), "gitlab".into()]
                    }
                ),
                ("drafts", &SettingKind::Bool { default: false }),
                ("token", &SettingKind::Secret { optional: false }),
                ("extra", &SettingKind::Secret { optional: true }),
            ]
        );
        assert_eq!(
            manifest.settings[0].description,
            "Whose repositories to search."
        );
    }

    #[test]
    fn a_setting_that_cant_be_set_is_a_mistake_naming_its_line() {
        let setting = |body: &str| {
            parse(&format!(
                "name = \"x\"\nexec = \"x\"\n[[provider]]\nid = \"a\"\n[[setting]]\nkey = \"it\"\ntitle = \"It\"\n{body}"
            ))
            .err()
            .unwrap_or_default()
        };
        assert_eq!(
            setting("type = \"integer\"\ndefault = 0\nmin = 1\n"),
            "line 5: the default of `it` is 0: use 1 or more"
        );
        assert_eq!(
            setting("type = \"integer\"\ndefault = \"0\"\n"),
            "line 5: setting `it` needs a `default` that's a whole number"
        );
        assert_eq!(
            setting("type = \"choice\"\ndefault = \"a\"\n"),
            "line 5: choice `it` needs `choices`"
        );
        assert_eq!(
            setting("type = \"choice\"\ndefault = \"c\"\nchoices = [\"a\", \"b\"]\n"),
            "line 5: the default of `it` is \"c\": use \"a\" or \"b\""
        );
        assert_eq!(
            setting("type = \"string\"\ndefault = \"\"\nmax = 3\n"),
            "line 5: setting `it` has `min` or `max`, which only an integer takes"
        );
        assert_eq!(
            setting("type = \"string\"\ndefault = \"\"\nchoices = [\"a\"]\n"),
            "line 5: setting `it` has `choices`, which only a choice takes"
        );
        assert_eq!(
            setting("type = \"string\"\n"),
            "line 5: setting `it` needs a `default` that's text"
        );
        assert_eq!(
            setting("type = \"secret\"\ndefault = \"\"\n"),
            "line 5: secret `it` can't have a `default`"
        );
        assert_eq!(
            setting("type = \"secret\"\nrenamed_from = [\"old\"]\n"),
            "line 5: secret `it` has `renamed_from`, which can't rename a stored secret"
        );
        assert_eq!(
            setting("type = \"string\"\ndefault = \"\"\noptional = true\n"),
            "line 5: setting `it` has `optional`, which only a secret takes"
        );
        assert_eq!(
            parse(
                "name = \"x\"\nexec = \"x\"\n[[provider]]\nid = \"a\"\n[[setting]]\nkey = \"enabled\"\ntitle = \"On\"\ntype = \"bool\"\ndefault = true\n"
            ),
            Err("line 5: `enabled` is every plugin's toggle, so no setting can use it".into())
        );
        let twice = "[[setting]]\nkey = \"a\"\ntitle = \"A\"\ntype = \"bool\"\ndefault = true\n";
        assert_eq!(
            parse(&format!(
                "name = \"x\"\nexec = \"x\"\n[[provider]]\nid = \"a\"\n{twice}{twice}"
            )),
            Err("duplicate setting `a`".into())
        );
    }

    #[test]
    fn a_name_that_cant_be_a_folder_is_a_mistake() {
        for name in ["../notes", "a/b", "..", ".notes"] {
            let manifest = format!("name = \"{name}\"\nexec = \"x\"\n[[provider]]\nid = \"a\"\n");
            assert_eq!(
                parse(&manifest),
                Err(format!(
                    "`name` is \"{name}\": use one without `/` that doesn't start with `.`"
                ))
            );
        }
    }

    #[test]
    fn a_manifests_images_are_pngs_or_svgs_in_the_plugins_folder() {
        let icon = |icon: &str| {
            parse(&format!(
                "name = \"x\"\nexec = \"x\"\nicon = {icon}\n[[provider]]\nid = \"a\"\n"
            ))
            .map(|manifest| manifest.icon)
        };
        assert!(matches!(icon("\"search\""), Ok(Some(_))));
        assert!(matches!(
            icon("{ image = \"icons/a.svg\", template = true }"),
            Ok(Some(_))
        ));
        assert!(matches!(icon("{ image = \"./a.PNG\" }"), Ok(Some(_))));
        for outside in ["/tmp/a.png", "../a.png", "icons/../../a.png"] {
            assert_eq!(
                icon(&format!("{{ image = \"{outside}\" }}")),
                Err(format!(
                    "icon image `{outside}` must be inside the plugin's folder"
                ))
            );
        }
        assert_eq!(
            icon("{ image = \"a.pdf\" }"),
            Err("icon image `a.pdf` must be a .png or .svg file".into())
        );
        assert!(icon("\"serach\"").is_err_and(
            |error| error.starts_with("line 3:") && error.contains("expected an icon's name")
        ));
        assert!(
            parse(
                "name = \"x\"\nexec = \"x\"\n[[fallback]]\nid = \"a\"\ntitle = \"A\"\nicon = { image = \"/a.png\" }\n"
            )
            .is_err(),
            "a contribution's icon is checked too"
        );
    }

    #[test]
    fn rejects_invalid_manifests() {
        assert!(parse("name = \"kagi\"\nexec = \"x\"\n[[provider]]\nid = \"a\"\n").is_err());
        assert!(parse("name = \"x\"\nexec = \"x\"\n").is_err());
        assert!(
            parse("name = \"x\"\nexec = \"x\"\n[[command]]\nid = \"a\"\ntitle = \"A\"\n").is_err()
        );
        assert!(
            parse(
                "name = \"x\"\nexec = \"x\"\n[[command]]\nid = \"a\"\ntitle = \"A\"\nfill = \"f\"\ninvoke = \"i\"\n"
            )
            .is_err()
        );
        assert!(
            parse(
                "name = \"x\"\nexec = \"x\"\n[[command]]\nid = \"a\"\ntitle = \"A\"\nfill = \"f\"\npaste = \"p\"\n"
            )
            .is_err()
        );
        assert!(
            parse("name = \"x\"\nexec = \"x\"\nunknown = 1\n[[provider]]\nid = \"a\"\n").is_err()
        );
        assert!(
            parse("name = \"x\"\nexec = \"x\"\npermissions = [\"network\"]\n[[provider]]\nid = \"a\"\n")
                .is_err()
        );
        assert!(
            parse("name = \"x\"\nexec = \"x\"\n[[provider]]\nid = \"a\"\nmin_chars = 0\n").is_err()
        );
    }

    #[test]
    fn a_renamed_setting_names_what_it_was_and_nothing_else() {
        let parsed = |settings: &str| {
            parse(&format!(
                "name = \"x\"\nexec = \"x\"\n[[provider]]\nid = \"a\"\n{settings}"
            ))
        };
        let site = "[[setting]]\nkey = \"site\"\ntitle = \"Site\"\ntype = \"choice\"\ndefault = \"gh\"\nchoices = [\"gh\"]\n";
        let other =
            "[[setting]]\nkey = \"other\"\ntitle = \"Other\"\ntype = \"bool\"\ndefault = true\n";
        let former = parsed(&format!(
            "{site}renamed_from = [\"host\"]\nrenamed_choices = {{ github = \"gh\" }}\n"
        ))
        .map(|manifest| manifest.settings[0].former.clone());
        assert_eq!(
            former,
            Ok(Former {
                keys: vec!["host".into()],
                choices: [("github".into(), "gh".into())].into(),
            })
        );
        for wrong in [
            format!("{site}renamed_from = [\"other\"]\n{other}"),
            format!("{site}renamed_from = [\"old\"]\n{other}renamed_from = [\"old\"]\n"),
            format!("{site}renamed_from = [\"enabled\"]\n"),
            format!("{site}renamed_choices = {{ github = \"gone\" }}\n"),
            format!("{site}renamed_choices = {{ gh = \"gh\" }}\n"),
            format!("{other}renamed_choices = {{ a = \"b\" }}\n"),
        ] {
            assert!(parsed(&wrong).is_err(), "{wrong}");
        }
    }
}
