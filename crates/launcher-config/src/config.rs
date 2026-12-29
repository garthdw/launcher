//! Settings from `~/.config/launcher/config.toml`: the hotkeys and which plugins run. Every shell
//! reads them through here, so the file means the same on every platform.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::marker::PhantomData;
use std::ops::Range;
use std::path::{Path, PathBuf};

use launcher_core::{
    Hotkey, Key, Setting, SettingKind, SettingValue, config_directory, log, read_if_there,
    write_whole,
};
use launcher_window::{Binding, DEFAULT_BINDINGS, WindowAction};
use serde::Deserialize;
use serde::de::{self, Deserializer};
use toml::Spanned;

/// What `config init` writes: every setting commented out at its default, so the file overrides
/// only what the user uncomments. Settings are commented with a bare `#`, prose with `# `.
/// Written with macOS's names and defaults for hotkeys; `default_file` has this platform's.
const DEFAULT_FILE: &str = include_str!("default.toml");

/// On Linux, KDE's KRunner has alt+space.
const DEFAULT_HOTKEY: Hotkey = Hotkey {
    key: Key::Space,
    control: false,
    option: cfg!(target_os = "macos"),
    command: !cfg!(target_os = "macos"),
    shift: false,
};

/// What `config init` writes, with this platform's names and defaults for hotkeys.
pub fn default_file() -> Cow<'static, str> {
    on_this_platform(DEFAULT_FILE)
}

fn on_this_platform(text: &str) -> Cow<'_, str> {
    if cfg!(target_os = "macos") {
        return text.into();
    }
    text.replace("\"alt+space\"", "\"meta+space\"")
        .replace("+cmd+", "+meta+")
        .into()
}

mod edit;
mod migrate;

pub use edit::Written;
use edit::edit;

const MAX_OPACITY: u8 = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Opens the launcher.
    pub hotkey: Hotkey,
    /// Shows an item in the menu bar to open the launcher or the config file, reload settings,
    /// launch at login and quit. Off by default, since showing it takes about 2 MB.
    pub menu_bar: bool,
    /// Whether to look for updates to the marketplace's plugins every three hours.
    pub check_plugin_updates: bool,
    /// How much room each of the panel's rows takes.
    pub density: Density,
    /// How solid the panel's background is, in percent, where a Linux desktop blurs what's
    /// behind it.
    pub opacity: u8,
    /// Rows offered when no plugin answers a query, in this order: a built-in plugin's by its
    /// table's name, an external plugin's `[[fallback]]` as `plugin.id`.
    pub fallbacks: Vec<String>,
    pub plugins: PluginTables,
    /// The window actions with a hotkey, in `DEFAULT_BINDINGS`' order.
    pub window: Vec<Binding>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY,
            menu_bar: false,
            check_plugin_updates: true,
            density: Density::Comfortable,
            opacity: 75,
            fallbacks: vec!["kagi".into(), "dictionary".into()],
            plugins: PluginTables::default(),
            window: DEFAULT_BINDINGS.to_vec(),
        }
    }
}

/// How much room each of the panel's rows takes.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    Comfortable,
    /// Shorter rows with smaller icons and text, so more results fit.
    Compact,
}

impl Density {
    /// As the config file writes it.
    pub const NAMES: [&str; 2] = ["comfortable", "compact"];
}

/// The config file as written, before external plugins' settings are checked against what their
/// manifests declare.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct File {
    #[serde(deserialize_with = "hotkey")]
    hotkey: Hotkey,
    menu_bar: bool,
    check_plugin_updates: bool,
    density: Density,
    #[serde(deserialize_with = "opacity")]
    opacity: u8,
    fallbacks: Vec<String>,
    #[serde(deserialize_with = "plugin_tables")]
    plugins: (PluginTables, BTreeMap<String, ExternalTable>),
    #[serde(deserialize_with = "window_bindings")]
    window: Vec<Binding>,
    /// Moved under `[plugins]`, so only a mistake.
    #[serde(deserialize_with = "moved_calculator")]
    calculator: (),
    #[serde(deserialize_with = "moved_kagi")]
    kagi: (),
}

impl Default for File {
    fn default() -> Self {
        let config = Config::default();
        Self {
            hotkey: config.hotkey,
            menu_bar: config.menu_bar,
            check_plugin_updates: config.check_plugin_updates,
            density: config.density,
            opacity: config.opacity,
            fallbacks: config.fallbacks,
            plugins: (config.plugins, BTreeMap::new()),
            window: config.window,
            calculator: (),
            kagi: (),
        }
    }
}

/// An external plugin's table as written, each value with where it is in the file.
type ExternalTable = BTreeMap<String, Spanned<toml::Value>>;

fn moved_calculator<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
    moved(deserializer, "calculator")
}

fn moved_kagi<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
    moved(deserializer, "kagi")
}

fn moved<'de, D: Deserializer<'de>>(deserializer: D, name: &str) -> Result<(), D::Error> {
    de::IgnoredAny::deserialize(deserializer)?;
    Err(de::Error::custom(format!(
        "`[{name}]` is now `[plugins.{name}]`"
    )))
}

/// Each plugin's table under `[plugins]`: whether it's on, and its settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Serialize))]
pub struct PluginTables {
    pub calculator: Calculator,
    pub jwt: Toggle,
    pub cron: Toggle,
    pub devtools: Toggle,
    pub apps: Toggle,
    pub system_settings: Toggle,
    pub dictionary: Dictionary,
    pub kagi: Kagi,
    /// External plugins in `~/.config/launcher/plugins/`, by `name`.
    #[cfg_attr(test, serde(skip))]
    pub external: BTreeMap<String, External>,
}

impl PluginTables {
    /// Whether an external plugin named `name` is enabled; defaults to `true`.
    pub fn is_external_enabled(&self, name: &str) -> bool {
        self.external
            .get(name)
            .is_none_or(|external| external.enabled)
    }
}

/// A built-in plugin's table when `enabled` is all it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(default, deny_unknown_fields)]
pub struct Toggle {
    pub enabled: bool,
}

impl Default for Toggle {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// An external plugin's table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct External {
    pub enabled: bool,
    /// The settings the table gives, each one its manifest declares; the rest take their
    /// defaults.
    pub settings: BTreeMap<String, SettingValue>,
}

/// The `[plugins]` table: built-in plugins' typed, external plugins' to check once their
/// manifests are known.
fn plugin_tables<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<(PluginTables, BTreeMap<String, ExternalTable>), D::Error> {
    struct Visitor;

    impl<'de> de::Visitor<'de> for Visitor {
        type Value = (PluginTables, BTreeMap<String, ExternalTable>);

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a table for each plugin")
        }

        fn visit_map<M: de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut tables = PluginTables::default();
            let mut external = BTreeMap::new();
            while let Some(name) = map.next_key::<String>()? {
                match name.as_str() {
                    "calculator" => {
                        tables.calculator = map.next_value_seed(PluginTable::new(&name))?
                    }
                    "jwt" => tables.jwt = map.next_value_seed(PluginTable::new(&name))?,
                    "cron" => tables.cron = map.next_value_seed(PluginTable::new(&name))?,
                    "devtools" => tables.devtools = map.next_value_seed(PluginTable::new(&name))?,
                    "apps" => tables.apps = map.next_value_seed(PluginTable::new(&name))?,
                    "system_settings" => {
                        tables.system_settings = map.next_value_seed(PluginTable::new(&name))?
                    }
                    "dictionary" => {
                        tables.dictionary = map.next_value_seed(PluginTable::new(&name))?
                    }
                    "kagi" => tables.kagi = map.next_value_seed(PluginTable::new(&name))?,
                    _ => {
                        let table = map.next_value_seed(PluginTable::new(&name))?;
                        external.insert(name, table);
                    }
                }
            }
            Ok((tables, external))
        }
    }

    deserializer.deserialize_map(Visitor)
}

/// Reads plugin `name`'s table as a `Table`, saying where its toggle went when it's written as
/// before, `name = false`.
struct PluginTable<'a, Table> {
    name: &'a str,
    table: PhantomData<Table>,
}

impl<'a, Table> PluginTable<'a, Table> {
    fn new(name: &'a str) -> Self {
        Self {
            name,
            table: PhantomData,
        }
    }
}

impl<'de, Table: Deserialize<'de>> de::DeserializeSeed<'de> for PluginTable<'_, Table> {
    type Value = Table;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Table, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de, Table: Deserialize<'de>> de::Visitor<'de> for PluginTable<'_, Table> {
    type Value = Table;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(formatter, "a table, `[plugins.{}]`", self.name)
    }

    fn visit_bool<E: de::Error>(self, enabled: bool) -> Result<Table, E> {
        Err(E::custom(format!(
            "`{name} = {enabled}` is now `enabled = {enabled}` under `[plugins.{name}]`",
            name = self.name
        )))
    }

    fn visit_map<M: de::MapAccess<'de>>(self, map: M) -> Result<Table, M::Error> {
        Table::deserialize(de::value::MapAccessDeserializer::new(map))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DefaultCurrency {
    /// Use the system locale's currency, when supported.
    #[default]
    Auto,
    /// Don't convert currencies automatically.
    None,
    /// Convert to this supported ISO 4217 currency code.
    Code(&'static str),
}

#[cfg(test)]
impl serde::Serialize for DefaultCurrency {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Self::Auto => "auto",
            Self::None => "none",
            Self::Code(code) => code,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(default, deny_unknown_fields)]
pub struct Calculator {
    pub enabled: bool,
    /// Currency that bare foreign amounts and trailing conversions convert to: `"auto"`,
    /// `"none"`, or a supported ISO 4217 code.
    #[serde(deserialize_with = "default_currency")]
    pub currency: DefaultCurrency,
}

impl Default for Calculator {
    fn default() -> Self {
        Self {
            enabled: true,
            currency: DefaultCurrency::Auto,
        }
    }
}

fn default_currency<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<DefaultCurrency, D::Error> {
    let text = String::deserialize(deserializer)?;
    if text == "auto" {
        return Ok(DefaultCurrency::Auto);
    }
    if text == "none" {
        return Ok(DefaultCurrency::None);
    }
    if let Some(code) = launcher_calc::currency_code(&text) {
        return Ok(DefaultCurrency::Code(code));
    }
    let codes: Vec<&str> = launcher_calc::currency_codes().collect();
    Err(de::Error::custom(format!(
        "unknown currency `{text}`: use auto, none or {}",
        codes.join(", ")
    )))
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(default, deny_unknown_fields)]
pub struct Dictionary {
    pub enabled: bool,
    /// The word that asks for a definition, followed by a space and the word to define.
    #[serde(deserialize_with = "prefix")]
    pub prefix: String,
}

impl Default for Dictionary {
    fn default() -> Self {
        Self {
            enabled: true,
            prefix: "define".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(default, deny_unknown_fields)]
pub struct Kagi {
    pub enabled: bool,
    /// The word that starts a search, followed by a space, so nothing else typed reaches Kagi.
    #[serde(deserialize_with = "prefix")]
    pub prefix: String,
    /// How long typing must pause, in milliseconds, before a search goes to Kagi's API, which
    /// charges for each.
    #[serde(deserialize_with = "pause_ms")]
    pub pause_ms: u64,
}

impl Default for Kagi {
    fn default() -> Self {
        Self {
            enabled: true,
            prefix: "k".into(),
            pause_ms: 400,
        }
    }
}

fn opacity<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    let percent = i64::deserialize(deserializer)?;
    u8::try_from(percent)
        .ok()
        .filter(|percent| *percent <= MAX_OPACITY)
        .ok_or_else(|| {
            de::Error::custom(format!("an opacity of {percent}%: use 0 to {MAX_OPACITY}"))
        })
}

fn pause_ms<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    let pause = u64::deserialize(deserializer)?;
    let pauses = launcher_kagi::PAUSES_MS;
    if !u16::try_from(pause).is_ok_and(|pause| pauses.contains(&pause)) {
        return Err(de::Error::custom(format!(
            "a pause of {pause} ms: use {} to {}",
            pauses.start(),
            pauses.end()
        )));
    }
    Ok(pause)
}

fn prefix<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let prefix = String::deserialize(deserializer)?;
    if prefix.is_empty() || prefix.contains(char::is_whitespace) {
        return Err(de::Error::custom(format!(
            "`{prefix}` isn't one word: a prefix needs at least a character and no spaces"
        )));
    }
    Ok(prefix)
}

fn hotkey<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Hotkey, D::Error> {
    String::deserialize(deserializer)?
        .parse()
        .map_err(de::Error::custom)
}

/// The `[window]` table: `enabled`, then hotkeys, or `none`, by action name, over the defaults.
/// None when it's off.
fn window_bindings<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Binding>, D::Error> {
    deserializer.deserialize_map(WindowTable)
}

struct WindowTable;

impl<'de> de::Visitor<'de> for WindowTable {
    type Value = Vec<Binding>;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("a table of window action hotkeys")
    }

    /// Reads each value by its key's type, so a mistake points at its line.
    fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut enabled = true;
        let mut chosen = HashMap::<WindowAction, Option<Hotkey>>::new();
        while let Some(key) = map.next_key::<WindowKey>()? {
            match key {
                WindowKey::Enabled => enabled = map.next_value()?,
                WindowKey::Action(action) => {
                    chosen.insert(action, map.next_value::<WindowHotkey>()?.0);
                }
            }
        }
        if !enabled {
            return Ok(Vec::new());
        }
        Ok(DEFAULT_BINDINGS
            .iter()
            .filter_map(|default| {
                let hotkey = chosen
                    .remove(&default.action)
                    .unwrap_or(Some(default.hotkey))?;
                Some(Binding {
                    hotkey,
                    action: default.action,
                })
            })
            .collect())
    }
}

/// A key of the `[window]` table. Read on its own rather than as part of the whole table, so a
/// mistake points at its line.
enum WindowKey {
    Enabled,
    Action(WindowAction),
}

impl<'de> Deserialize<'de> for WindowKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        if name == Setting::ENABLED {
            return Ok(Self::Enabled);
        }
        let actions = DEFAULT_BINDINGS.iter().map(|binding| binding.action);
        if let Some(action) = actions.clone().find(|action| action.name() == name) {
            return Ok(Self::Action(action));
        }
        let names: Vec<&str> = actions.map(WindowAction::name).collect();
        Err(de::Error::custom(format!(
            "unknown window action `{name}`: use {}",
            names.join(", ")
        )))
    }
}

/// `None` for `none`. Read on its own, like `WindowKey`.
struct WindowHotkey(Option<Hotkey>);

impl<'de> Deserialize<'de> for WindowHotkey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text == "none" {
            return Ok(Self(None));
        }
        text.parse()
            .map(|hotkey| Self(Some(hotkey)))
            .map_err(de::Error::custom)
    }
}

/// A hotkey and what it does, named as the config file names it, for a shell to register.
#[derive(Clone, Debug, PartialEq)]
pub struct HotkeySetting {
    /// Such as `window.left_half`, for messages.
    pub name: String,
    pub hotkey: Hotkey,
    /// `None` for the hotkey that opens the launcher.
    pub action: Option<WindowAction>,
}

impl Config {
    /// The launcher hotkey, then the window actions' hotkeys.
    pub fn hotkeys(&self) -> Vec<HotkeySetting> {
        let window = self.window.iter().map(|binding| HotkeySetting {
            name: format!("window.{}", binding.action.name()),
            hotkey: binding.hotkey,
            action: Some(binding.action),
        });
        let launcher = HotkeySetting {
            name: "hotkey".into(),
            hotkey: self.hotkey,
            action: None,
        };
        [launcher].into_iter().chain(window).collect()
    }
}

/// Settings from a config file's text, with each external plugin's table checked against the
/// settings `declared` by its manifest, by plugin name. A mistake rejects the whole file, so a
/// half-read file can't take hotkeys away.
pub fn parse(text: &str, declared: &BTreeMap<String, Vec<Setting>>) -> Result<Config, String> {
    // One line rather than toml's source excerpt, whose caret only lines up in a monospaced
    // font.
    let at = |span: Option<Range<usize>>, message: &str| {
        let line = span
            .and_then(|span| text.get(..span.start))
            .map(|before| before.matches('\n').count() + 1);
        match line {
            Some(line) => format!("line {line}: {message}"),
            None => message.to_owned(),
        }
    };
    let file: File = toml::from_str(text).map_err(|error| at(error.span(), error.message()))?;
    let (mut plugins, external) = file.plugins;
    for (name, table) in external {
        let checked = check_external(&name, table, declared.get(&name))
            .map_err(|(span, message)| at(Some(span), &message))?;
        plugins.external.insert(name, checked);
    }
    let config = Config {
        hotkey: file.hotkey,
        menu_bar: file.menu_bar,
        check_plugin_updates: file.check_plugin_updates,
        density: file.density,
        opacity: file.opacity,
        fallbacks: file.fallbacks,
        plugins,
        window: file.window,
    };
    let hotkeys = config.hotkeys();
    for (index, setting) in hotkeys.iter().enumerate() {
        if let Some(other) = hotkeys
            .iter()
            .skip(index + 1)
            .find(|other| other.hotkey == setting.hotkey)
        {
            return Err(format!(
                "{} and {} both use `{}`",
                setting.name, other.name, setting.hotkey
            ));
        }
    }
    Ok(config)
}

/// External plugin `name`'s `table`, checked against the settings its manifest `declared`;
/// `None` when no plugin of that name is installed, whose settings go unchecked and unused. A
/// mistake comes with where it is.
fn check_external(
    name: &str,
    table: ExternalTable,
    declared: Option<&Vec<Setting>>,
) -> Result<External, (Range<usize>, String)> {
    let mut external = External {
        enabled: true,
        settings: BTreeMap::new(),
    };
    for (key, value) in table {
        let span = value.span();
        let value = value.into_inner();
        if key == Setting::ENABLED {
            external.enabled = value
                .as_bool()
                .ok_or_else(|| (span.clone(), "`enabled` takes true or false".to_owned()))?;
            continue;
        }
        let Some(declared) = declared else {
            continue;
        };
        let Some(setting) = declared.iter().find(|setting| setting.key == key) else {
            let keys: Vec<String> = [Setting::ENABLED]
                .into_iter()
                .chain(
                    declared
                        .iter()
                        .filter(|setting| !setting.is_secret())
                        .map(|setting| setting.key.as_str()),
                )
                .map(|key| format!("`{key}`"))
                .collect();
            return Err((
                span,
                format!("{name} has no setting `{key}`: use {}", keys.join(", ")),
            ));
        };
        let value = match value {
            toml::Value::Boolean(value) => Some(SettingValue::Bool(value)),
            toml::Value::String(value) => Some(SettingValue::String(value)),
            toml::Value::Integer(value) => Some(SettingValue::Integer(value)),
            _ => None,
        };
        let checked = value
            .ok_or_else(|| setting.wrong_type())
            .and_then(|value| setting.check(value))
            .map_err(|message| (span, message))?;
        external.settings.insert(key, checked);
    }
    Ok(external)
}

/// `~/.config/launcher/config.toml`.
pub fn path() -> Result<PathBuf, String> {
    config_directory()
        .map(|directory| directory.join(FILE))
        .ok_or_else(|| "no home folder, so no config file".into())
}

/// The config file's name, in `config_directory`.
const FILE: &str = "config.toml";

/// The settings in the config file, or the defaults without one, with external plugins' tables
/// checked against the settings their manifests `declared`. The error says why the file can't be
/// used, naming it.
pub fn load(declared: &BTreeMap<String, Vec<Setting>>) -> Result<Config, String> {
    read(&path()?, declared)
}

/// As `load`, from the config file in `directory`.
pub fn load_in(
    directory: &Path,
    declared: &BTreeMap<String, Vec<Setting>>,
) -> Result<Config, String> {
    read(&directory.join(FILE), declared)
}

fn read(path: &Path, declared: &BTreeMap<String, Vec<Setting>>) -> Result<Config, String> {
    match read_if_there(path)? {
        Some(text) => {
            parse(&text, declared).map_err(|error| format!("{}: {error}", path.display()))
        }
        None => Ok(Config::default()),
    }
}

/// Runs `config` commands, which every shell shares: the shell hands over its arguments, after
/// trying its own commands (macOS's `login`), before starting its UI. `None` when they aren't a
/// command, so the UI starts; else the exit status.
#[expect(
    clippy::disallowed_macros,
    reason = "a command's messages go to its terminal, not the log"
)]
pub fn run_command(arguments: &[String]) -> Option<i32> {
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let ["config", command @ ..] = arguments.as_slice() else {
        return None;
    };
    let path = match path() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("{error}");
            return Some(1);
        }
    };
    if command != ["init"] {
        eprintln!(
            "usage: config init\n  writes every setting, commented out at its default, to {}",
            path.display()
        );
        return Some(64);
    }
    Some(match init(&path) {
        Ok(true) => {
            println!("wrote {}", path.display());
            0
        }
        Ok(false) => {
            eprintln!(
                "{} already exists; move it aside to write the defaults again",
                path.display()
            );
            1
        }
        Err(error) => {
            eprintln!("can't write {}: {error}", path.display());
            1
        }
    })
}

/// The settings at the top of the config file, before its tables.
pub fn top_level_settings() -> Vec<Setting> {
    let defaults = Config::default();
    vec![
        Setting::new(
            "hotkey",
            "Open the launcher",
            "Opens the launcher. The default is alt+space on macOS and meta+space on Linux.",
            SettingKind::Hotkey {
                default: defaults.hotkey,
                optional: false,
            },
        ),
        Setting::new(
            "menu_bar",
            "Menu bar item",
            "On macOS, shows an item in the menu bar to open the launcher, the settings window \
                or the settings file, reload settings, launch at login and quit. Off by default, since showing it takes about 2 \
                MB. Launch at login stays as set when it's hidden; without it, the settings window sets it, or \
                `Launcher login on` (or `off`, `status`) from a terminal. Either way, ⌘Q in the launcher quits, \
                ⌘, opens the settings window and ⌥⌘, opens the settings file.",
            SettingKind::Bool {
                default: defaults.menu_bar,
            },
        ),
        Setting::new(
            "check_plugin_updates",
            "Check for plugin updates",
            "Whether to look every three hours for updates to the plugins installed from \
                the marketplace, and to turn off any it revoked. The empty panel says when there \
                are some; nothing is installed until you say so. While this is off, a revoked \
                plugin stays on until you open the marketplace.",
            SettingKind::Bool {
                default: defaults.check_plugin_updates,
            },
        ),
        Setting::new(
            "density",
            "Density",
            "How much room each of the panel's rows takes: \"compact\" fits more \
                results in shorter rows with smaller icons and text.",
            SettingKind::Choice {
                default: "comfortable".into(),
                choices: Density::NAMES.map(String::from).to_vec(),
            },
        ),
        Setting::new(
            "opacity",
            "Opacity",
            "On Linux, how solid the panel's background is, in percent, where the desktop blurs \
                what's behind it: lower shows more of the blur, 100 none. On a desktop without \
                blur, the panel is always solid.",
            SettingKind::Integer {
                default: defaults.opacity.into(),
                min: Some(0),
                max: Some(MAX_OPACITY.into()),
            },
        ),
        Setting::new(
            "fallbacks",
            "Fallbacks",
            "Rows offered when no plugin answers a query, such as a web search for \
                it, in this order. Name a built-in plugin's by its table, such as \"kagi\", and an \
                external plugin's by the plugin's name and the fallback's id, joined by \".\", such \
                as \"gh.search\". Empty turns them off.",
            SettingKind::List {
                default: defaults.fallbacks,
            },
        ),
    ]
}

/// The `[window]` table's settings: whether window management is on, then a hotkey for each
/// window action, or `none`.
pub fn window_settings() -> Vec<Setting> {
    let enabled = Setting::enabled(
        "Whether the window hotkeys lay out windows. Off, the launcher takes none \
            of them, leaving them to other apps.",
    );
    let actions = DEFAULT_BINDINGS.iter().map(|binding| {
        Setting::new(
            binding.action.name(),
            binding.action.title(),
            binding.action.description(),
            SettingKind::Hotkey {
                default: binding.hotkey,
                optional: true,
            },
        )
    });
    std::iter::once(enabled).chain(actions).collect()
}

/// The values the config file gives, unchecked; none without a file, or one that can't be read.
pub fn written() -> Written {
    let text = path().and_then(|path| fs::read_to_string(path).map_err(|error| error.to_string()));
    Written::parse(text.unwrap_or_default())
}

/// Sets `key` in the table at `table` (empty for the top level) of the config file to `value`,
/// or comments it out when that's `default`; see `edit`. Without a file, starts from what
/// `config init` writes. Refused when it would break a file that works, as a hotkey another
/// setting has would; see `checked_edit`.
pub fn set(
    table: &[&str],
    key: &str,
    value: &SettingValue,
    default: &SettingValue,
    declared: &BTreeMap<String, Vec<Setting>>,
) -> Result<(), String> {
    set_at(&path()?, table, key, value, default, declared)
}

/// Sets the fallbacks in `directory`'s config file, as `set` does.
pub fn set_fallbacks_in(
    directory: &Path,
    fallbacks: Vec<String>,
    declared: &BTreeMap<String, Vec<Setting>>,
) -> Result<(), String> {
    set_at(
        &directory.join(FILE),
        &[],
        "fallbacks",
        &SettingValue::List(fallbacks),
        &SettingValue::List(Config::default().fallbacks),
        declared,
    )
}

/// The config file as a plugin's new version takes it.
pub struct Migrated {
    text: String,
    /// What's different, in Markdown.
    pub changes: Vec<String>,
}

impl Migrated {
    /// Refuses a file that would be a mistake with the settings plugins `declared`.
    pub fn check(&self, declared: &BTreeMap<String, Vec<Setting>>) -> Result<(), String> {
        parse(&self.text, declared).map(drop)
    }

    pub fn write_in(&self, directory: &Path) -> Result<(), String> {
        let path = directory.join(FILE);
        write_whole(&path, &self.text)
            .map_err(|error| format!("can't write {}: {error}", path.display()))
    }
}

/// The config file in `directory` with external plugin `name`'s table brought up to date with
/// `settings`, and without the fallbacks that aren't `kept`. `None` when nothing changes.
pub fn migrate_plugin_in(
    directory: &Path,
    name: &str,
    settings: &[Setting],
    kept: impl Fn(&str) -> bool,
) -> Result<Option<Migrated>, String> {
    let path = directory.join(FILE);
    let Some(text) = read_if_there(&path)? else {
        return Ok(None);
    };
    let (mut text, mut changes) = migrate::migrate(&text, &["plugins", name], settings)?;
    let written = Written::parse(text.clone()).get(&[], "fallbacks");
    if let Some(SettingValue::List(fallbacks)) = written {
        let (kept, gone): (Vec<_>, Vec<_>) =
            fallbacks.into_iter().partition(|fallback| kept(fallback));
        if !gone.is_empty() {
            let default = SettingValue::List(Config::default().fallbacks);
            text = edit(&text, &[], "fallbacks", &SettingValue::List(kept), &default)?;
            changes.extend(
                gone.iter()
                    .map(|fallback| format!("`{fallback}` is gone, so it leaves `fallbacks`")),
            );
        }
    }
    Ok((!changes.is_empty()).then_some(Migrated { text, changes }))
}

fn set_at(
    path: &Path,
    table: &[&str],
    key: &str,
    value: &SettingValue,
    default: &SettingValue,
    declared: &BTreeMap<String, Vec<Setting>>,
) -> Result<(), String> {
    let text = read_if_there(path)?.unwrap_or_else(|| default_file().into_owned());
    let edited = checked_edit(&text, table, key, value, default, declared)?;
    write_whole(path, &edited).map_err(|error| format!("can't write {}: {error}", path.display()))
}

/// `text` edited as `set` describes, unless the edit breaks the file, since a mistake rejects the
/// whole file. A file already broken can take any edit, so the settings window can mend it.
fn checked_edit(
    text: &str,
    table: &[&str],
    key: &str,
    value: &SettingValue,
    default: &SettingValue,
    declared: &BTreeMap<String, Vec<Setting>>,
) -> Result<String, String> {
    let edited = edit(text, table, key, value, default)?;
    match parse(&edited, declared) {
        Err(problem) if parse(text, declared).is_ok() => Err(problem),
        _ => Ok(edited),
    }
}

/// The config file, writing what `config init` does first when there's none, so an editor opens
/// on every setting rather than an empty file.
pub fn file_to_edit() -> Result<PathBuf, String> {
    let path = path()?;
    init(&path).map_err(|error| format!("can't write {}: {error}", path.display()))?;
    Ok(path)
}

/// Writes `default_file` to `path`; `false` when a file is already there, left alone.
fn init(path: &Path) -> io::Result<bool> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => match file.write_all(default_file().as_bytes()) {
            Ok(()) => Ok(true),
            Err(error) => {
                // Left in place, a partial file would pass for the user's own from then on.
                if let Err(removing) = fs::remove_file(path) {
                    log!("can't remove the partial {}: {removing}", path.display());
                }
                Err(error)
            }
        },
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {

    use serde_json::Value;

    use super::*;

    fn parsed(text: &str) -> Hotkey {
        match text.parse() {
            Ok(hotkey) => hotkey,
            Err(error) => panic!("{error}"),
        }
    }

    /// The settings in `text`, for no external plugins.
    fn config(text: &str) -> Result<Config, String> {
        parse(text, &BTreeMap::new())
    }

    fn error(text: &str) -> String {
        config(text).err().unwrap_or_default()
    }

    #[test]
    fn an_empty_file_is_the_defaults() {
        assert_eq!(config(""), Ok(Config::default()));
        assert_eq!(Config::default().hotkey, DEFAULT_HOTKEY);
    }

    /// `default_file` with every setting uncommented, as a user would.
    fn uncommented_default_file() -> String {
        default_file()
            .lines()
            .map(|line| match line.strip_prefix('#') {
                Some(setting) if setting.starts_with(|first: char| first.is_ascii_alphabetic()) => {
                    setting
                }
                _ => line,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_default_file_is_the_defaults_commented_or_not() {
        assert_eq!(config(&default_file()), Ok(Config::default()));
        let uncommented = uncommented_default_file();
        assert!(uncommented.contains(&format!("\nhotkey = \"{DEFAULT_HOTKEY}\"\n")));
        assert!(uncommented.contains(&format!("+{}+right\"\n", Hotkey::COMMAND)));
        assert_eq!(config(&uncommented), Ok(Config::default()));
    }

    #[test]
    fn settings_override_the_defaults_and_none_unbinds() {
        let config = config(
            r#"
            hotkey = "cmd+space"
            menu_bar = true
            check_plugin_updates = false
            density = "compact"
            opacity = 60
            fallbacks = ["gh.search", "web-search.duckduckgo"]
            [plugins.jwt]
            enabled = false
            [plugins.gh-prs]
            enabled = false
            [plugins.calculator]
            currency = "eur"
            [plugins.kagi]
            prefix = "kagi"
            pause_ms = 1000
            [window]
            left_half = "ctrl+alt+shift+left"
            restore = "none"
            "#,
        );
        let Ok(config) = config else {
            panic!("{config:?}");
        };
        assert_eq!(config.hotkey, parsed("cmd+space"));
        assert!(config.menu_bar);
        assert!(!config.check_plugin_updates);
        assert_eq!(config.density, Density::Compact);
        assert_eq!(config.opacity, 60);
        assert_eq!(config.fallbacks, ["gh.search", "web-search.duckduckgo"]);
        assert_eq!(
            config.plugins,
            PluginTables {
                calculator: Calculator {
                    enabled: true,
                    currency: DefaultCurrency::Code("EUR"),
                },
                jwt: Toggle { enabled: false },
                kagi: Kagi {
                    enabled: true,
                    prefix: "kagi".into(),
                    pause_ms: 1000,
                },
                external: BTreeMap::from([(
                    "gh-prs".into(),
                    External {
                        enabled: false,
                        settings: BTreeMap::new(),
                    }
                )]),
                ..PluginTables::default()
            }
        );
        assert!(!config.plugins.is_external_enabled("gh-prs"));
        assert!(config.plugins.is_external_enabled("other"));
        assert_eq!(
            config.window.first(),
            Some(&Binding {
                hotkey: parsed("ctrl+alt+shift+left"),
                action: WindowAction::LeftHalf,
            })
        );
        assert_eq!(config.window.len(), DEFAULT_BINDINGS.len() - 1);
        assert!(
            config
                .window
                .iter()
                .all(|binding| binding.action != WindowAction::Restore)
        );
    }

    #[test]
    fn window_management_turned_off_binds_no_hotkeys() {
        assert_eq!(
            config("[window]\nenabled = false\nleft_half = \"ctrl+alt+shift+left\"\n")
                .map(|config| config.window),
            Ok(Vec::new())
        );
        assert_eq!(
            config("[window]\nenabled = true\n").map(|config| config.window),
            Ok(DEFAULT_BINDINGS.to_vec())
        );
        let message = error("[window]\nenabled = \"no\"\n");
        assert!(message.starts_with("line 2: invalid type"), "{message}");
    }

    #[test]
    fn mistakes_name_the_line_and_the_setting() {
        assert_eq!(
            error("[window]\nleft_half = \"ctrl+alt+lft\"\n"),
            "line 2: unknown key `lft` in `ctrl+alt+lft`: use a letter, a digit or left, right, \
             up, down, return, delete, space"
        );
        assert_eq!(
            error("\nhotkey = \"shift+space\"\n"),
            format!(
                "line 2: `shift+space` needs ctrl, alt or {}, so it doesn't take over typing",
                Hotkey::COMMAND
            )
        );
        let message = error("[window]\nleft_halve = \"ctrl+alt+left\"\n");
        assert!(
            message.starts_with(
                "line 2: unknown window action `left_halve`: use left_half, right_half, "
            ),
            "{message}"
        );
        let message = error("[plugins]\ncalculator = \"no\"\n");
        assert!(message.starts_with("line 2: invalid type"), "{message}");
        let message = error("[plugins]\ngh-prs = \"no\"\n");
        assert!(message.starts_with("line 2: invalid type"), "{message}");
        let message = error("[plugins.jwt]\nenabled = 0\n");
        assert!(message.starts_with("line 2: invalid type"), "{message}");
        let message = error("[plugins.jwt]\nprefix = \"j\"\n");
        assert!(
            message.starts_with("line 2: unknown field `prefix`"),
            "{message}"
        );
        assert_eq!(
            config("[plugins.calculator]\ncurrency = \"none\"\n")
                .map(|config| config.plugins.calculator.currency),
            Ok(DefaultCurrency::None)
        );
        assert!(
            error("[plugins.calculator]\ncurrency = \"XYZ\"\n")
                .starts_with("line 2: unknown currency `XYZ`: use auto, none or EUR, USD, ")
        );
        assert_eq!(
            error("[plugins.kagi]\nprefix = \"k g\"\n"),
            "line 2: `k g` isn't one word: a prefix needs at least a character and no spaces"
        );
        assert!(error("[plugins.kagi]\nprefix = \"\"\n").starts_with("line 2: `` isn't one word"));
        assert_eq!(
            error("[plugins.kagi]\npause_ms = 0\n"),
            "line 2: a pause of 0 ms: use 100 to 5000"
        );
        assert!(config("[plugins.kagi]\npause_ms = 5000\n").is_ok());
        let message = error("hotkey = 3");
        assert!(message.starts_with("line 1: invalid type"), "{message}");
        let message = error("hotkey = \"alt+space");
        assert!(message.starts_with("line 1: "), "{message}");
    }

    #[test]
    fn the_old_places_of_plugin_settings_say_where_they_went() {
        assert_eq!(
            error("[plugins]\ncron = false\n"),
            "line 2: `cron = false` is now `enabled = false` under `[plugins.cron]`"
        );
        assert_eq!(
            error("[plugins]\ngh-prs = true\n"),
            "line 2: `gh-prs = true` is now `enabled = true` under `[plugins.gh-prs]`"
        );
        assert_eq!(
            error("[calculator]\ncurrency = \"EUR\"\n"),
            "line 1: `[calculator]` is now `[plugins.calculator]`"
        );
        assert_eq!(
            error("\n[kagi]\nprefix = \"kg\"\n"),
            "line 2: `[kagi]` is now `[plugins.kagi]`"
        );
    }

    /// What an external plugin `gh` declares.
    fn declared() -> BTreeMap<String, Vec<Setting>> {
        let setting = |key: &str, kind| Setting::new(key, key, "", kind);
        BTreeMap::from([(
            "gh".to_owned(),
            vec![
                setting(
                    "org",
                    SettingKind::String {
                        default: String::new(),
                    },
                ),
                setting(
                    "limit",
                    SettingKind::Integer {
                        default: 10,
                        min: Some(1),
                        max: Some(50),
                    },
                ),
            ],
        )])
    }

    #[test]
    fn an_external_plugins_settings_are_checked_against_its_manifest() {
        let gh = parse(
            "[plugins.gh]\nenabled = false\norg = \"acme\"\n",
            &declared(),
        )
        .map(|config| config.plugins.external);
        assert_eq!(
            gh,
            Ok(BTreeMap::from([(
                "gh".into(),
                External {
                    enabled: false,
                    settings: BTreeMap::from([("org".into(), SettingValue::String("acme".into()))]),
                }
            )])),
            "only what the file sets; the plugin fills in the defaults"
        );
        let error = |text: &str| parse(text, &declared()).err().unwrap_or_default();
        assert_eq!(
            error("[plugins.gh]\n\nogr = \"acme\"\n"),
            "line 3: gh has no setting `ogr`: use `enabled`, `org`, `limit`"
        );
        assert_eq!(
            error("[plugins.gh]\nlimit = 51\n"),
            "line 2: `limit` is 51: use 1 to 50"
        );
        assert_eq!(
            error("[plugins.gh]\nlimit = 1.5\n"),
            "line 2: `limit` takes a whole number"
        );
        assert_eq!(
            error("[plugins.gh]\nenabled = \"no\"\n"),
            "line 2: `enabled` takes true or false"
        );
        assert_eq!(
            parse(
                "[plugins.uninstalled]\nenabled = false\nanything = 1\n",
                &declared()
            )
            .map(|config| config.plugins.is_external_enabled("uninstalled")),
            Ok(false),
            "an uninstalled plugin's settings go unchecked"
        );
    }

    #[test]
    fn a_density_is_comfortable_or_compact() {
        assert_eq!(Config::default().density, Density::Comfortable);
        assert!(error("density = \"tiny\"\n").contains("unknown variant `tiny`"));
    }

    #[test]
    fn an_opacity_is_a_percentage() {
        for percent in ["-1", "101", "300"] {
            assert_eq!(
                error(&format!("opacity = {percent}\n")),
                format!("line 1: an opacity of {percent}%: use 0 to 100")
            );
        }
        assert_eq!(config("opacity = 0\n").map(|config| config.opacity), Ok(0));
        assert_eq!(
            config("opacity = 100\n").map(|config| config.opacity),
            Ok(100)
        );
    }

    #[test]
    fn a_hotkey_bound_twice_is_a_mistake() {
        assert_eq!(
            error("[window]\nleft_half = \"ctrl+alt+c\"\n"),
            "window.left_half and window.centre both use `ctrl+alt+c`"
        );
        assert_eq!(
            error("hotkey = \"ctrl+alt+left\"\n"),
            "hotkey and window.left_half both use `ctrl+alt+left`"
        );
        assert!(config("[window]\nleft_half = \"ctrl+alt+c\"\ncentre = \"none\"\n").is_ok());
    }

    #[test]
    fn an_edit_that_breaks_the_file_is_refused() {
        let hotkey = |text: &str| SettingValue::String(text.into());
        let default = hotkey("ctrl+alt+right");
        let edit = |text: &str| {
            checked_edit(
                text,
                &["window"],
                "right_half",
                &hotkey("ctrl+alt+left"),
                &default,
                &declared(),
            )
        };
        assert_eq!(
            edit(""),
            Err("window.left_half and window.right_half both use `ctrl+alt+left`".into())
        );
        assert!(
            edit("[window]\nleft_half = \"none\"\n").is_ok(),
            "freed first, the hotkey can move"
        );
        assert!(
            edit("[window]\nleft_half = \"ctrl+alt+c\"\n").is_ok(),
            "a file that was already broken can still be edited, to mend it"
        );
    }

    #[test]
    fn read_falls_back_to_the_defaults_only_without_a_file() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("config.toml");
        assert_eq!(read(&path, &BTreeMap::new()), Ok(Config::default()));
        fs::write(&path, "hotkey = \"nonsense\"")?;
        let message = read(&path, &BTreeMap::new()).err().unwrap_or_default();
        assert!(
            message.starts_with(&format!("{}: ", path.display())),
            "{message}"
        );
        Ok(())
    }

    #[test]
    fn init_writes_the_defaults_once() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("launcher/config.toml");
        assert!(init(&path)?);
        assert_eq!(fs::read_to_string(&path)?, default_file());
        fs::write(&path, "hotkey = \"cmd+space\"")?;
        assert!(!init(&path)?);
        assert_eq!(fs::read_to_string(&path)?, "hotkey = \"cmd+space\"");
        Ok(())
    }

    #[test]
    fn a_file_in_place_of_the_folder_is_no_config_file() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        fs::write(folder.path().join("launcher"), "")?;
        assert!(init(&folder.path().join("launcher/config.toml")).is_err());
        Ok(())
    }

    #[test]
    fn other_arguments_start_the_app() {
        assert_eq!(run_command(&[]), None);
        assert_eq!(run_command(&["-NSDocumentRevisionsDebugMode".into()]), None);
        assert_eq!(run_command(&["config".into()]), Some(64));
        assert_eq!(run_command(&["config".into(), "nit".into()]), Some(64));
    }

    /// The schema editors read, kept in step with the settings.
    fn schema() -> Result<Value, Box<dyn std::error::Error>> {
        Ok(serde_json::from_str(&on_this_platform(include_str!(
            "../config.schema.json"
        )))?)
    }

    /// Each setting's default as the schema gives it, nested as in the file.
    fn schema_defaults(schema: &Value) -> Value {
        match schema["properties"].as_object() {
            Some(properties) => properties
                .iter()
                .map(|(name, property)| (name.clone(), schema_defaults(property)))
                .collect(),
            None => schema["default"].clone(),
        }
    }

    #[test]
    fn the_schema_and_default_file_cover_every_setting() -> Result<(), Box<dyn std::error::Error>> {
        let config = Config::default();
        let window: serde_json::Map<String, Value> =
            std::iter::once(("enabled".into(), true.into()))
                .chain(DEFAULT_BINDINGS.iter().map(|binding| {
                    (
                        binding.action.name().into(),
                        binding.hotkey.to_string().into(),
                    )
                }))
                .collect();
        let expected = serde_json::json!({
            "hotkey": config.hotkey.to_string(),
            "menu_bar": config.menu_bar,
            "check_plugin_updates": config.check_plugin_updates,
            "density": "comfortable",
            "opacity": config.opacity,
            "fallbacks": config.fallbacks,
            "plugins": serde_json::to_value(config.plugins)?,
            "window": window,
        });
        let schema = schema()?;
        assert_eq!(schema_defaults(&schema), expected);
        let file: toml::Table = toml::from_str(&uncommented_default_file())?;
        assert_eq!(serde_json::to_value(file)?, expected);
        // Maps compare regardless of order, but editors list the schema's in its order.
        let window_order: Vec<&String> = schema["properties"]["window"]["properties"]
            .as_object()
            .map(|properties| properties.keys().collect())
            .unwrap_or_default();
        assert_eq!(window_order, window.keys().collect::<Vec<_>>());
        Ok(())
    }

    #[test]
    fn the_default_file_points_editors_at_the_schema() {
        assert!(default_file().starts_with(
            "#:schema https://raw.githubusercontent.com/garthdw/launcher/main/crates/launcher-config/config.schema.json\n"
        ));
    }
}
