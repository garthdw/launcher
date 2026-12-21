//! Parsing and validation of `plugin.toml` manifests for external plugins.

use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::time::Duration;

use serde::Deserialize;

use crate::protocol::{WireConfirm, WireIcon};

pub const MANIFEST_FILE: &str = "plugin.toml";
const DEFAULT_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_PAUSE_MS: u64 = 250;
const DEFAULT_PROVIDER_MIN_CHARS: usize = 2;
const TIMEOUT_BOUNDS_MS: RangeInclusive<u64> = 100..=120_000;
const PAUSE_BOUNDS_MS: RangeInclusive<u64> = 50..=5_000;

/// Built-in plugin names in `[plugins]` of `config.toml`; external plugins cannot reuse them.
const RESERVED_NAMES: [&str; 7] = [
    "calculator",
    "jwt",
    "cron",
    "devtools",
    "apps",
    "system_settings",
    "kagi",
];

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Unique plugin identifier, also used to toggle the plugin under `[plugins]` in `config.toml`.
    pub name: String,
    /// Optional group header shown in the panel; defaults to `name`.
    pub title: Option<String>,
    pub description: Option<String>,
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
    /// Default request timeout in milliseconds (100 to 120000).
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
        if command.id.trim().is_empty() {
            return Err("command `id` must not be empty".into());
        }
        if !command_ids.insert(command.id.as_str()) {
            return Err(format!("duplicate command id `{}`", command.id));
        }
        if command.title.trim().is_empty() {
            return Err(format!("command `{}` must have a title", command.id));
        }
        let actions = [&command.fill, &command.invoke, &command.paste];
        if actions.iter().filter(|action| action.is_some()).count() != 1 {
            return Err(format!(
                "command `{}` must set exactly one of `fill`, `invoke` or `paste`",
                command.id
            ));
        }
        if let Some(timeout_ms) = command.timeout_ms {
            check_timeout(&format!("command `{}` timeout_ms", command.id), timeout_ms)?;
        }
    }

    let mut prefix_ids = HashSet::new();
    for prefix in &manifest.prefixes {
        if prefix.id.trim().is_empty() {
            return Err("prefix `id` must not be empty".into());
        }
        if !prefix_ids.insert(prefix.id.as_str()) {
            return Err(format!("duplicate prefix id `{}`", prefix.id));
        }
        if prefix.prefix.is_empty() {
            return Err(format!(
                "prefix `{}` must have a non-empty `prefix`",
                prefix.id
            ));
        }
        if prefix.title.trim().is_empty() {
            return Err(format!("prefix `{}` must have a title", prefix.id));
        }
        if let Some(timeout_ms) = prefix.timeout_ms {
            check_timeout(&format!("prefix `{}` timeout_ms", prefix.id), timeout_ms)?;
        }
    }

    let mut provider_ids = HashSet::new();
    for provider in &manifest.providers {
        if provider.id.trim().is_empty() {
            return Err("provider `id` must not be empty".into());
        }
        if !provider_ids.insert(provider.id.as_str()) {
            return Err(format!("duplicate provider id `{}`", provider.id));
        }
        if provider.min_chars == 0 {
            return Err(format!(
                "provider `{}` must have `min_chars` of at least 1",
                provider.id
            ));
        }
        if let Some(timeout_ms) = provider.timeout_ms {
            check_timeout(
                &format!("provider `{}` timeout_ms", provider.id),
                timeout_ms,
            )?;
        }
    }

    let mut fallback_ids = HashSet::new();
    for fallback in &manifest.fallbacks {
        if fallback.id.trim().is_empty() {
            return Err("fallback `id` must not be empty".into());
        }
        if !fallback_ids.insert(fallback.id.as_str()) {
            return Err(format!("duplicate fallback id `{}`", fallback.id));
        }
        if fallback.title.trim().is_empty() {
            return Err(format!("fallback `{}` must have a title", fallback.id));
        }
        if let Some(timeout_ms) = fallback.timeout_ms {
            check_timeout(
                &format!("fallback `{}` timeout_ms", fallback.id),
                timeout_ms,
            )?;
        }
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
}
