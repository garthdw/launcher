//! The boundary the native shells call. Its types mirror `launcher-core`'s so the core stays
//! free of FFI derives; a Rust shell (Linux) uses the core directly.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

use launcher_core::{ListItem, PluginId, Span, Style, log};
use launcher_marketplace::{Installed, Listed, Marketplace};
use launcher_window::{Display, Placement, Rect, WindowAction};

uniffi::setup_scaffolding!();

/// One plugin's results, under its name.
#[derive(uniffi::Record)]
pub struct Group {
    pub name: String,
    pub items: Vec<Item>,
}

impl Group {
    fn new(group: launcher_core::Group, query: &Arc<str>) -> Self {
        Self {
            name: group.name,
            items: group
                .items
                .into_iter()
                .map(|item| Item::new(group.plugin, query, item))
                .collect(),
        }
    }
}

/// Every plugin's results for a query, and which item is picked.
#[derive(Default, uniffi::Record)]
pub struct Results {
    pub groups: Vec<Group>,
    /// Counted across the groups' items.
    pub picked: u32,
    /// True while any plugin has background work in flight for this query.
    pub loading: bool,
    /// The picked item's action waiting for its second ↵, which the item's row shows in its place.
    pub confirming: Option<Confirming>,
    /// Whether to open the picked item's detail now, as a plugin answered ↵ on it with one.
    pub opens_detail: bool,
}

/// An action that runs on a second ↵, and what to ask meanwhile.
#[derive(uniffi::Record)]
pub struct Confirming {
    /// Shown in place of the picked item's title.
    pub prompt: String,
    /// Run on the second ↵, through `Launcher::confirm`.
    pub entry: MenuAction,
    /// Until it stops waiting, when the row should show its item again.
    pub remaining_ms: u32,
}

#[derive(uniffi::Record)]
pub struct Item {
    pub title: String,
    pub subtitle: String,
    pub icon: Icon,
    pub action: Action,
    /// Whether `action` runs only once `Launcher::confirm` says so.
    pub confirms: bool,
    /// Whether `Launcher::detail` has sections for it.
    pub has_detail: bool,
    /// Handed back to `Launcher::detail` to show its detail, and to `Launcher::ran` once its
    /// action has run.
    pub choice: Arc<Choice>,
}

/// A section read into what the shell draws, and what copying it whole gives.
#[derive(uniffi::Record)]
pub struct Section {
    pub title: String,
    pub blocks: Vec<Block>,
    pub copy_text: String,
}

impl From<launcher_core::Section> for Section {
    fn from(section: launcher_core::Section) -> Self {
        let blocks = section.blocks();
        Self {
            copy_text: launcher_core::plain_text(&blocks),
            blocks: blocks.into_iter().map(Block::from).collect(),
            title: section.title,
        }
    }
}

#[derive(uniffi::Enum)]
pub enum Block {
    Paragraph {
        spans: Vec<Span>,
    },
    Code {
        text: String,
    },
    List {
        items: Vec<ListItem>,
    },
    Table {
        header: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    Image {
        path: String,
        description: String,
    },
}

impl From<launcher_core::Block> for Block {
    fn from(block: launcher_core::Block) -> Self {
        match block {
            launcher_core::Block::Paragraph(spans) => Self::Paragraph { spans },
            launcher_core::Block::Code(text) => Self::Code { text },
            launcher_core::Block::List(items) => Self::List { items },
            launcher_core::Block::Table { header, rows } => Self::Table { header, rows },
            launcher_core::Block::Image { path, description } => Self::Image {
                path: path.to_string_lossy().into_owned(),
                description,
            },
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum Icon {
    File {
        path: String,
    },
    Image {
        path: String,
    },
    Template {
        path: String,
    },
    Calculator,
    Conversion,
    Token,
    Clock,
    Search,
    Warning,
    Code,
    Plugin,
    Launcher,
    Settings,
    Apps,
    SystemSettings,
    Window,
    Colour {
        red: u8,
        green: u8,
        blue: u8,
        alpha: u8,
    },
}

impl From<launcher_core::Icon> for Icon {
    fn from(icon: launcher_core::Icon) -> Self {
        match icon {
            launcher_core::Icon::File(path) => Self::File {
                path: path.to_string_lossy().into_owned(),
            },
            launcher_core::Icon::Image(path) => Self::Image {
                path: path.to_string_lossy().into_owned(),
            },
            launcher_core::Icon::Template(path) => Self::Template {
                path: path.to_string_lossy().into_owned(),
            },
            launcher_core::Icon::Calculator => Self::Calculator,
            launcher_core::Icon::Conversion => Self::Conversion,
            launcher_core::Icon::Token => Self::Token,
            launcher_core::Icon::Clock => Self::Clock,
            launcher_core::Icon::Search => Self::Search,
            launcher_core::Icon::Warning => Self::Warning,
            launcher_core::Icon::Code => Self::Code,
            launcher_core::Icon::Plugin => Self::Plugin,
            launcher_core::Icon::Launcher => Self::Launcher,
            launcher_core::Icon::Settings => Self::Settings,
            launcher_core::Icon::Apps => Self::Apps,
            launcher_core::Icon::SystemSettings => Self::SystemSettings,
            launcher_core::Icon::Window => Self::Window,
            launcher_core::Icon::Colour {
                red,
                green,
                blue,
                alpha,
            } => Self::Colour {
                red,
                green,
                blue,
                alpha,
            },
        }
    }
}

#[derive(uniffi::Enum)]
pub enum Action {
    Copy {
        text: String,
    },
    Paste {
        text: String,
    },
    Open {
        path: String,
    },
    Reveal {
        path: String,
    },
    OpenUrl {
        url: String,
    },
    OpenSettings {
        page: SettingsPage,
    },
    Fill {
        text: String,
    },
    /// `title` names it in the item's menu; which invocation it is stays in the `Choice`.
    Invoke {
        title: String,
    },
    Nothing,
}

/// Where `Action::OpenSettings` leads.
#[derive(uniffi::Enum)]
pub enum SettingsPage {
    General,
    /// Where plugins are installed and updated.
    Plugins,
}

impl From<&launcher_core::Action> for Action {
    fn from(action: &launcher_core::Action) -> Self {
        match action {
            launcher_core::Action::Copy(text) => Self::Copy { text: text.clone() },
            launcher_core::Action::Paste(text) => Self::Paste { text: text.clone() },
            launcher_core::Action::Open(path) => Self::Open {
                path: path.to_string_lossy().into_owned(),
            },
            launcher_core::Action::Reveal(path) => Self::Reveal {
                path: path.to_string_lossy().into_owned(),
            },
            launcher_core::Action::OpenUrl(url) => Self::OpenUrl { url: url.clone() },
            launcher_core::Action::OpenSettings(page) => Self::OpenSettings {
                page: match page {
                    launcher_core::SettingsPage::General => SettingsPage::General,
                    launcher_core::SettingsPage::Plugins => SettingsPage::Plugins,
                },
            },
            launcher_core::Action::Fill(text) => Self::Fill { text: text.clone() },
            launcher_core::Action::Invoke { title, .. } => Self::Invoke {
                title: title.to_string(),
            },
            launcher_core::Action::Nothing => Self::Nothing,
            // The shell sees what runs; `confirms` says it asks first.
            launcher_core::Action::Confirm { action, .. } => action.as_ref().into(),
        }
    }
}

/// One entry of an item's menu.
#[derive(uniffi::Record)]
pub struct MenuAction {
    pub action: Action,
    /// Whether `action` runs only once `Launcher::confirm` says so.
    pub confirms: bool,
    /// Handed to `Launcher::ran` once `action` has run.
    pub choice: Arc<Choice>,
}

impl MenuAction {
    /// `action` on `item`, which `plugin` returned for `query`.
    fn new(
        plugin: PluginId,
        query: Arc<str>,
        item: &launcher_core::Item,
        action: launcher_core::Action,
    ) -> Self {
        Self {
            action: (&action).into(),
            confirms: matches!(action, launcher_core::Action::Confirm { .. }),
            choice: Arc::new(Choice {
                plugin,
                query,
                item: launcher_core::Item {
                    action,
                    ..item.clone()
                },
            }),
        }
    }
}

/// Which plugin an item came from, for which query, and the item as the plugin made it: paths
/// stay `PathBuf`s rather than the lossy strings the shell sees. For an entry of the item's
/// menu, the item's action is the entry's, so `ran` reports what ran.
#[derive(uniffi::Object)]
pub struct Choice {
    plugin: PluginId,
    /// Shared by every item of one query.
    query: Arc<str>,
    item: launcher_core::Item,
}

impl Item {
    fn new(plugin: PluginId, query: &Arc<str>, item: launcher_core::Item) -> Self {
        Self {
            title: item.title.clone(),
            subtitle: item.subtitle.clone(),
            icon: item.icon.clone().into(),
            action: (&item.action).into(),
            confirms: matches!(item.action, launcher_core::Action::Confirm { .. }),
            has_detail: item.has_detail,
            choice: Arc::new(Choice {
                plugin,
                query: query.clone(),
                item,
            }),
        }
    }
}

// Restated for UniFFI to derive its converters; the compiler checks they match the originals.
#[uniffi::remote(Record)]
pub struct Span {
    pub text: String,
    pub style: Style,
    pub link: Option<String>,
}

#[uniffi::remote(Record)]
pub struct ListItem {
    pub depth: u8,
    pub marker: String,
    pub spans: Vec<Span>,
}

#[uniffi::remote(Record)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
}

#[uniffi::remote(Record)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[uniffi::remote(Record)]
pub struct Display {
    pub frame: Rect,
    pub visible: Rect,
}

#[uniffi::remote(Record)]
pub struct Placement {
    pub frame: Rect,
    pub visible: Rect,
}

#[uniffi::remote(Enum)]
pub enum WindowAction {
    LeftHalf,
    RightHalf,
    TopHalf,
    BottomHalf,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    FirstThird,
    CentreThird,
    LastThird,
    Maximise,
    Centre,
    Restore,
    NextDisplay,
    PreviousDisplay,
}

#[derive(uniffi::Record)]
pub struct Hotkey {
    pub key: Key,
    pub control: bool,
    pub option: bool,
    pub command: bool,
    pub shift: bool,
}

impl From<launcher_core::Hotkey> for Hotkey {
    fn from(hotkey: launcher_core::Hotkey) -> Self {
        Self {
            key: hotkey.key.into(),
            control: hotkey.control,
            option: hotkey.option,
            command: hotkey.command,
            shift: hotkey.shift,
        }
    }
}

impl TryFrom<Hotkey> for launcher_core::Hotkey {
    type Error = ();

    fn try_from(hotkey: Hotkey) -> Result<Self, ()> {
        Ok(Self {
            key: hotkey.key.try_into()?,
            control: hotkey.control,
            option: hotkey.option,
            command: hotkey.command,
            shift: hotkey.shift,
        })
    }
}

#[derive(uniffi::Enum)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Return,
    Delete,
    Space,
    /// UniFFI has no `char`.
    Character {
        character: String,
    },
}

impl From<launcher_core::Key> for Key {
    fn from(key: launcher_core::Key) -> Self {
        match key {
            launcher_core::Key::Left => Self::Left,
            launcher_core::Key::Right => Self::Right,
            launcher_core::Key::Up => Self::Up,
            launcher_core::Key::Down => Self::Down,
            launcher_core::Key::Return => Self::Return,
            launcher_core::Key::Delete => Self::Delete,
            launcher_core::Key::Space => Self::Space,
            launcher_core::Key::Character(character) => Self::Character {
                character: character.to_string(),
            },
        }
    }
}

/// Fails for a character key that isn't one character.
impl TryFrom<Key> for launcher_core::Key {
    type Error = ();

    fn try_from(key: Key) -> Result<Self, ()> {
        Ok(match key {
            Key::Left => Self::Left,
            Key::Right => Self::Right,
            Key::Up => Self::Up,
            Key::Down => Self::Down,
            Key::Return => Self::Return,
            Key::Delete => Self::Delete,
            Key::Space => Self::Space,
            Key::Character { character } => {
                let mut characters = character.chars();
                match (characters.next(), characters.next()) {
                    (Some(character), None) => Self::Character(character),
                    _ => return Err(()),
                }
            }
        })
    }
}

/// The text a hotkey setting takes, such as `ctrl+alt+left`, for a hotkey the shell recorded:
/// `None` when a character key isn't one character.
#[uniffi::export]
pub fn hotkey_text(hotkey: Hotkey) -> Option<String> {
    launcher_core::Hotkey::try_from(hotkey)
        .ok()
        .map(|hotkey| hotkey.to_string())
}

/// A global hotkey and what it does, for the shell to register.
#[derive(uniffi::Record)]
pub struct HotkeyBinding {
    pub hotkey: Hotkey,
    /// `None` for the hotkey that opens the launcher.
    pub action: Option<WindowAction>,
    /// The setting that binds it and its text, as the config file writes them, for messages:
    /// `window.left_half = "ctrl+alt+left"`.
    pub setting: String,
}

/// The settings a shell applies itself: its global hotkeys and menu bar item.
#[derive(uniffi::Record)]
pub struct Settings {
    pub bindings: Vec<HotkeyBinding>,
    pub menu_bar: bool,
    pub density: Density,
    /// Why the config file can't be used, naming it; the settings are then the ones from before,
    /// or the defaults.
    pub problem: Option<String>,
}

/// How much room each of the panel's rows takes; the shell sizes them.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum Density {
    Comfortable,
    Compact,
}

impl From<launcher_config::Density> for Density {
    fn from(density: launcher_config::Density) -> Self {
        match density {
            launcher_config::Density::Comfortable => Self::Comfortable,
            launcher_config::Density::Compact => Self::Compact,
        }
    }
}

/// Runs the commands every shell shares, such as `config init` and `secret set kagi`, before the
/// shell starts its UI but after its own commands: `None` without a command, else the exit status.
#[uniffi::export]
pub fn run_command(arguments: Vec<String>) -> Option<i32> {
    launcher_plugins::run_command(&arguments)
}

/// A command the shell runs itself, for `help` to list.
#[derive(uniffi::Record)]
pub struct ShellCommand {
    pub usage: String,
    pub description: String,
}

/// What to print when `arguments` ask for help, with the shell's own `commands` among the shared
/// ones: `None` when they don't. `log` is the file the log goes to without a stderr.
#[uniffi::export]
pub fn help(
    arguments: Vec<String>,
    version: String,
    log: String,
    commands: Vec<ShellCommand>,
) -> Option<String> {
    let commands = commands
        .into_iter()
        .map(|command| (command.usage, command.description))
        .collect();
    launcher_plugins::help(
        &arguments,
        launcher_plugins::Shell {
            version,
            log,
            commands,
        },
    )
}

#[derive(Debug, uniffi::Error)]
pub enum SettingsFileError {
    Unavailable { reason: String },
}

impl fmt::Display for SettingsFileError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self::Unavailable { reason } = self;
        formatter.write_str(reason)
    }
}

/// The config file's path, for the shell to open in an editor. Without a file, writes one first
/// with every setting commented out, as `config init` does.
#[uniffi::export]
pub fn settings_file() -> Result<String, SettingsFileError> {
    launcher_config::file_to_edit()
        .map_err(|reason| SettingsFileError::Unavailable { reason })?
        .into_os_string()
        .into_string()
        .map_err(|path| SettingsFileError::Unavailable {
            reason: format!("{} isn't UTF-8, so it can't be opened", path.display()),
        })
}

/// What a setting takes, which decides the control the settings window draws for it.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum SettingKind {
    Bool,
    Text,
    Integer {
        min: Option<i64>,
        max: Option<i64>,
    },
    Choice {
        choices: Vec<String>,
    },
    /// An `optional` one also takes `none`.
    Hotkey {
        optional: bool,
    },
    List,
}

impl From<launcher_core::SettingKind> for SettingKind {
    fn from(kind: launcher_core::SettingKind) -> Self {
        match kind {
            launcher_core::SettingKind::Bool { .. } => Self::Bool,
            launcher_core::SettingKind::String { .. } => Self::Text,
            launcher_core::SettingKind::Integer { min, max, .. } => Self::Integer { min, max },
            launcher_core::SettingKind::Choice { choices, .. } => Self::Choice { choices },
            launcher_core::SettingKind::Hotkey { optional, .. } => Self::Hotkey { optional },
            launcher_core::SettingKind::List { .. } => Self::List,
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct SettingField {
    /// Its name in its table, which `set_setting` takes.
    pub key: String,
    pub title: String,
    pub description: String,
    pub kind: SettingKind,
    /// What the config file gives it, or its default, as `set_setting` takes it: `true` or
    /// `false` for a bool, comma-separated items for a list.
    pub value: String,
}

/// A table of the config file, as a section of the settings window.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct SettingsSection {
    /// Where it is in the file, which `set_setting` takes: empty for the top level,
    /// `["plugins", "kagi"]` for Kagi's.
    pub table: Vec<String>,
    pub title: String,
    pub icon: Icon,
    pub description: String,
    pub group: SettingsGroup,
    pub fields: Vec<SettingField>,
}

/// Whose settings a section holds, in the order the settings window lists them.
#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum SettingsGroup {
    Launcher,
    BuiltIn,
    /// An external plugin's.
    External,
}

impl From<launcher_plugins::SettingsGroup> for SettingsGroup {
    fn from(group: launcher_plugins::SettingsGroup) -> Self {
        match group {
            launcher_plugins::SettingsGroup::Launcher => Self::Launcher,
            launcher_plugins::SettingsGroup::BuiltIn => Self::BuiltIn,
            launcher_plugins::SettingsGroup::External => Self::External,
        }
    }
}

/// What the settings window shows: every setting, built-in and external plugins' alike, with
/// its value.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct SettingsForm {
    pub sections: Vec<SettingsSection>,
    /// Why the config file or an external plugin can't be used, as the launcher says it.
    pub problem: Option<String>,
}

impl From<launcher_plugins::SettingsForm> for SettingsForm {
    fn from(form: launcher_plugins::SettingsForm) -> Self {
        let sections = form
            .sections
            .into_iter()
            .map(|section| SettingsSection {
                table: section.table,
                title: section.title,
                icon: section.icon.into(),
                description: section.description,
                group: section.group.into(),
                fields: section
                    .fields
                    .into_iter()
                    .map(|field| SettingField {
                        key: field.setting.key,
                        title: field.setting.title,
                        description: field.setting.description,
                        kind: field.setting.kind.into(),
                        value: field.value.to_string(),
                    })
                    .collect(),
            })
            .collect();
        Self {
            sections,
            problem: form.problem,
        }
    }
}

/// The settings window's form, read afresh from the config file and the external plugins.
#[uniffi::export]
pub fn settings_form() -> SettingsForm {
    launcher_plugins::SettingsForm::read().into()
}

#[derive(Debug, uniffi::Error)]
pub enum SettingError {
    Refused { reason: String },
}

impl fmt::Display for SettingError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self::Refused { reason } = self;
        formatter.write_str(reason)
    }
}

/// Sets `key` in `table` of the config file to the value typed as `text`, keeping the rest of the
/// file as it is, after checking it against the setting's description; set back to its default,
/// it's commented out. Gives the form read again. The running launcher reads it on its next
/// reload.
#[uniffi::export]
pub fn set_setting(
    table: Vec<String>,
    key: String,
    text: String,
) -> Result<SettingsForm, SettingError> {
    launcher_plugins::SettingsForm::read()
        .set(&table, &key, &text)
        .map_err(|reason| SettingError::Refused { reason })?;
    Ok(settings_form())
}

/// A plugin the marketplace's registry lists, as the settings window shows it.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct MarketplacePlugin {
    pub name: String,
    pub title: String,
    pub description: String,
    /// The programs it needs.
    pub requires: Vec<String>,
    pub permissions: Vec<String>,
    /// The web page of its files at the commit reviewed.
    pub source: String,
    /// Which version it is, for `PluginDownload`.
    pub sha256: String,
    pub downloads: u64,
    pub state: MarketplaceState,
    /// The oldest Launcher this version works with, when that's later than this one.
    pub later_launcher: Option<String>,
    /// Its fallbacks in the config file, which `remove_plugin` takes out.
    pub fallbacks: Vec<String>,
    /// Whether the registry still lists it; else it's here only because it's installed.
    pub available: bool,
    /// Why the registry revoked the version installed, if it did.
    pub revoked: Option<String>,
    /// Whether it's off because of that, until `enable_plugin`.
    pub turned_off: bool,
}

#[derive(Debug, PartialEq, uniffi::Enum)]
pub enum MarketplaceState {
    Available,
    Installed,
    UpdateAvailable,
    /// Installed, with files the user changed since.
    Edited,
    /// The user's own plugin has the name.
    Local,
}

impl From<&Listed> for MarketplacePlugin {
    fn from(listed: &Listed) -> Self {
        let entry = listed.entry.clone();
        Self {
            state: match &listed.installed {
                Installed::Missing => MarketplaceState::Available,
                Installed::Managed(hash) if *hash == entry.pin.sha256 => {
                    MarketplaceState::Installed
                }
                Installed::Managed(_) => MarketplaceState::UpdateAvailable,
                Installed::Edited(_) => MarketplaceState::Edited,
                Installed::Local => MarketplaceState::Local,
            },
            later_launcher: entry.later_launcher().map(str::to_owned),
            fallbacks: listed.fallbacks.clone(),
            available: listed.available,
            revoked: listed.revoked.clone(),
            turned_off: listed.turned_off,
            name: entry.pin.name,
            title: entry.title,
            description: entry.description,
            requires: entry.requires,
            permissions: entry.permissions,
            source: entry.pin.source,
            sha256: entry.pin.sha256,
            downloads: entry.downloads,
        }
    }
}

#[derive(Debug, uniffi::Error)]
pub enum MarketplaceError {
    Failed { reason: String },
}

impl fmt::Display for MarketplaceError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let Self::Failed { reason } = self;
        formatter.write_str(reason)
    }
}

impl From<String> for MarketplaceError {
    fn from(reason: String) -> Self {
        Self::Failed { reason }
    }
}

#[derive(uniffi::Enum)]
pub enum MarketplaceOrder {
    Downloads,
    Title,
}

/// The registry's plugins, as they were when it was fetched.
#[derive(uniffi::Object)]
pub struct MarketplaceListing(launcher_marketplace::Listing);

#[uniffi::export]
impl MarketplaceListing {
    /// Waits for the network, so call it off the main thread.
    #[uniffi::constructor]
    pub fn fetch() -> Result<Self, MarketplaceError> {
        Ok(Self(Marketplace::open()?.listing()?))
    }

    /// Those whose name, title or description contains `text`.
    pub fn plugins(&self, text: &str, order: MarketplaceOrder) -> Vec<MarketplacePlugin> {
        let order = match order {
            MarketplaceOrder::Downloads => launcher_marketplace::Order::Downloads,
            MarketplaceOrder::Title => launcher_marketplace::Order::Title,
        };
        let plugins = self.0.plugins(text, order);
        plugins.into_iter().map(Into::into).collect()
    }
}

/// Whether `arguments` are a command after which a launcher already running should reload.
#[uniffi::export]
pub fn changes_plugins(arguments: &[String]) -> bool {
    launcher_marketplace::changes_plugins(arguments)
}

/// What to tell the user before installing any plugin.
#[uniffi::export]
pub fn plugin_warning() -> String {
    launcher_marketplace::WARNING.into()
}

/// A plugin's version downloaded and checked, for the user to confirm before it's installed.
#[derive(uniffi::Object)]
pub struct PluginDownload(launcher_marketplace::Download);

#[uniffi::export]
impl PluginDownload {
    /// Downloads the version of `name` the user was shown. Waits for the network, so call it off
    /// the main thread.
    #[uniffi::constructor]
    pub fn fetch(name: &str, sha256: &str) -> Result<Self, MarketplaceError> {
        Ok(Self(Marketplace::open()?.download_shown(name, sha256)?))
    }

    /// What installing it changes in the config file, in Markdown.
    pub fn changes(&self) -> Vec<String> {
        self.0.changes.clone()
    }

    /// Installs it, or replaces the version installed.
    pub fn install(&self) -> Result<(), MarketplaceError> {
        Marketplace::open()?.install(&self.0)?;
        Ok(())
    }
}

/// Removes a plugin the marketplace installed, and its fallbacks from the config file.
#[uniffi::export]
pub fn remove_plugin(name: &str) -> Result<(), MarketplaceError> {
    Ok(Marketplace::open()?.remove_with_fallbacks(name)?)
}

/// Turns on a plugin that's off because its version was revoked.
#[uniffi::export]
pub fn enable_plugin(name: &str) -> Result<(), MarketplaceError> {
    Ok(Marketplace::open()?.enable(name)?)
}

/// Where `action` puts `window`, all in top-left-origin global coordinates; `None` for `Restore`,
/// for a display move with only one display, and without displays.
#[uniffi::export]
pub fn window_placement(
    action: WindowAction,
    window: Rect,
    displays: Vec<Display>,
) -> Option<Placement> {
    action.place(window, &displays)
}

/// Where `Restore` puts `window` back to `original`, saved among the displays `saved`; `None` to
/// restore it exactly, as while its display is still where it was.
#[uniffi::export]
pub fn window_restore_placement(
    original: Rect,
    saved: Vec<Display>,
    window: Rect,
    displays: Vec<Display>,
) -> Option<Placement> {
    launcher_window::restore_placement(original, &saved, window, &displays)
}

/// `frame` moved as little as it takes to lie within `visible`, keeping its size.
#[uniffi::export]
pub fn window_moved_within(frame: Rect, visible: Rect) -> Rect {
    launcher_window::moved_within(frame, visible)
}

#[derive(uniffi::Object)]
pub struct Launcher(Mutex<launcher_plugins::Launcher>);

fn to_u32(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

impl Launcher {
    /// `None` after a panic while holding the lock: one outside the plugins, whose own panics
    /// `Plugins` catches.
    fn lock(&self) -> Option<MutexGuard<'_, launcher_plugins::Launcher>> {
        let locked = self.0.lock().ok();
        if locked.is_none() {
            log!("the launcher panicked and is unavailable");
        }
        locked
    }
}

impl From<&launcher_plugins::Launcher> for Settings {
    fn from(launcher: &launcher_plugins::Launcher) -> Self {
        Self {
            bindings: launcher
                .config()
                .hotkeys()
                .into_iter()
                .map(|setting| HotkeyBinding {
                    hotkey: setting.hotkey.into(),
                    action: setting.action,
                    setting: format!("{} = \"{}\"", setting.name, setting.hotkey),
                })
                .collect(),
            menu_bar: launcher.config().menu_bar,
            density: launcher.config().density.into(),
            problem: launcher.problem().map(String::from),
        }
    }
}

/// What the empty panel says about the plugins installed, such as `2 updates`.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct PluginNotice {
    pub text: String,
    /// Whether a plugin was turned off, rather than only out of date.
    pub warns: bool,
}

/// The shell's side of `launcher_core::ResultsChanged`.
#[uniffi::export(callback_interface)]
pub trait ResultsListener: Send + Sync {
    /// Called from any thread when the results for the shown query may have changed.
    fn results_changed(&self);
}

#[uniffi::export]
impl Launcher {
    /// Starts the plugins the config file turns on.
    #[uniffi::constructor]
    pub fn new(listener: Box<dyn ResultsListener>) -> Arc<Self> {
        let listener: Arc<dyn ResultsListener> = Arc::from(listener);
        Arc::new(Self(Mutex::new(launcher_plugins::Launcher::start(
            Arc::new(move || listener.results_changed()),
        ))))
    }

    pub fn settings(&self) -> Settings {
        match self.lock() {
            Some(launcher) => Settings::from(&*launcher),
            None => Settings {
                bindings: Vec::new(),
                // With no hotkeys, the panel and its ⌘Q are out of reach; the item still quits.
                menu_bar: true,
                density: Density::Comfortable,
                problem: Some("the launcher crashed; relaunch to get the settings back".into()),
            },
        }
    }

    /// Asked for each time the empty panel is drawn, which also looks for updates when that's due;
    /// `results_changed` is called once that's done.
    pub fn plugin_notice(&self) -> Option<PluginNotice> {
        let notice = self.lock()?.plugin_notice()?;
        Some(PluginNotice {
            text: notice.text,
            warns: notice.warns,
        })
    }

    /// Reads the config file again, restarting the external plugins, as ⌘R does: `None` when
    /// nothing changed.
    pub fn reload_settings(&self) -> Option<Settings> {
        let mut launcher = self.lock()?;
        launcher.reload().then(|| Settings::from(&*launcher))
    }

    /// Reads the config file again after the settings window wrote it, restarting only what the
    /// change needs: `None` when nothing changed.
    pub fn reload_written_settings(&self) -> Option<Settings> {
        let mut launcher = self.lock()?;
        launcher
            .reload_changed()
            .then(|| Settings::from(&*launcher))
    }

    /// Each plugin's results, most relevant group first, and the item picked: the top one, or
    /// for the same query, the one the user moved to. Called on every keystroke from the UI
    /// thread, so plugins must answer well inside a frame.
    pub fn query(&self, query: String) -> Results {
        let Some(mut launcher) = self.lock() else {
            return Results::default();
        };
        let (groups, picked, loading) = launcher.query(&query);
        let opened = launcher.take_detail();
        let query: Arc<str> = query.into();
        let confirming = launcher.confirming().and_then(|(plugin, item, remaining)| {
            let launcher_core::Action::Confirm { prompt, .. } = &item.action else {
                return None;
            };
            Some(Confirming {
                prompt: prompt.clone(),
                entry: MenuAction::new(plugin, query.clone(), item, item.action.clone()),
                remaining_ms: u32::try_from(remaining.as_millis()).unwrap_or(u32::MAX),
            })
        });
        Results {
            groups: groups
                .into_iter()
                .map(|group| Group::new(group, &query))
                .collect(),
            picked: to_u32(opened.unwrap_or(picked)),
            loading,
            confirming,
            opens_detail: opened.is_some(),
        }
    }

    /// The user pointed at the `index`th item or opened its detail; returns the item picked.
    pub fn pick(&self, index: u32) -> u32 {
        self.lock().map_or(0, |mut launcher| {
            to_u32(launcher.pick(usize::try_from(index).unwrap_or(usize::MAX)))
        })
    }

    /// ↑, wrapping to the last item; returns the item picked.
    pub fn up(&self) -> u32 {
        self.lock().map_or(0, |mut launcher| to_u32(launcher.up()))
    }

    /// ↓, wrapping to the first item; returns the item picked.
    pub fn down(&self) -> u32 {
        self.lock()
            .map_or(0, |mut launcher| to_u32(launcher.down()))
    }

    /// The shell hid the panel, or is about to run an item's action, so plugins drop work for
    /// the query it showed.
    pub fn hidden(&self) {
        if let Some(mut launcher) = self.lock() {
            launcher.hidden();
        }
    }

    /// The sections of an item's detail, built now that the user opened it.
    pub fn detail(&self, choice: Arc<Choice>) -> Vec<Section> {
        self.lock().map_or_else(Vec::new, |mut launcher| {
            launcher
                .plugins()
                .detail(choice.plugin, &choice.query, &choice.item)
                .into_iter()
                .map(Section::from)
                .collect()
        })
    }

    /// The actions of an item's menu, built now that the user opened it, the item's own first.
    pub fn actions(&self, choice: Arc<Choice>) -> Vec<MenuAction> {
        let Some(mut launcher) = self.lock() else {
            return Vec::new();
        };
        launcher
            .plugins()
            .actions(choice.plugin, &choice.query, &choice.item)
            .into_iter()
            .map(|action| {
                MenuAction::new(choice.plugin, choice.query.clone(), &choice.item, action)
            })
            .collect()
    }

    /// ↵ on an item, or an entry of its menu, whose action `confirms`: true when it's the
    /// second ↵ on it within a few seconds, so the shell runs it now. Otherwise the shell shows
    /// the results again, where `Results::confirming` asks for the next.
    pub fn confirm(&self, choice: Arc<Choice>) -> bool {
        self.lock()
            .is_some_and(|mut launcher| launcher.confirm(choice.plugin, &choice.item))
    }

    /// The user chose an `Action::Invoke` item; starts it asynchronously.
    pub fn invoke(&self, choice: Arc<Choice>) {
        if let Some(mut launcher) = self.lock() {
            launcher
                .plugins()
                .invoke(choice.plugin, &choice.query, &choice.item);
        }
    }

    /// An action produced by a finished `invoke`, ready for the shell to run once.
    pub fn take_action(&self) -> Option<Action> {
        let mut launcher = self.lock()?;
        launcher.plugins().take_action().as_ref().map(Action::from)
    }

    /// The shell ran an item's action, or an entry of its menu, successfully.
    pub fn ran(&self, choice: Arc<Choice>) {
        if let Some(mut launcher) = self.lock() {
            launcher.plugins().ran(choice.plugin, &choice.item.action);
        }
    }
}

#[cfg(test)]
mod tests {
    use launcher_calc::Calc;
    use launcher_config::Config;
    use launcher_core::{Plugin, Plugins};

    use super::*;

    struct Pending;

    impl Plugin for Pending {
        fn name(&self) -> &str {
            "Pending"
        }

        fn query(&mut self, _query: &str) -> Vec<launcher_core::Item> {
            vec![launcher_core::Item {
                title: "Loading…".into(),
                subtitle: String::new(),
                icon: launcher_core::Icon::Calculator,
                action: launcher_core::Action::Nothing,
                has_detail: false,
                relevance: 0,
            }]
        }
    }

    /// Without the config file.
    fn launcher(plugins: Plugins) -> Launcher {
        Launcher(Mutex::new(launcher_plugins::Launcher::with(
            plugins,
            Config::default(),
            None,
            Arc::new(|| {}),
        )))
    }

    #[test]
    fn settings_name_each_hotkey_as_the_file_does() {
        let settings = launcher(Plugins::new(Vec::new())).settings();
        assert_eq!(settings.bindings.len(), Config::default().window.len() + 1);
        let named: Vec<(&str, Option<WindowAction>)> = settings
            .bindings
            .iter()
            .take(2)
            .map(|binding| (binding.setting.as_str(), binding.action))
            .collect();
        assert_eq!(
            named,
            [
                ("hotkey = \"alt+space\"", None),
                (
                    "window.left_half = \"ctrl+alt+left\"",
                    Some(WindowAction::LeftHalf)
                ),
            ]
        );
        assert!(!settings.menu_bar);
        assert_eq!(settings.density, Density::Comfortable);
        assert_eq!(settings.problem, None);
    }

    #[test]
    fn a_recorded_hotkey_is_written_as_the_file_takes_it() {
        let hotkey = |key| Hotkey {
            key,
            control: true,
            option: true,
            command: false,
            shift: true,
        };
        assert_eq!(
            hotkey_text(hotkey(Key::Left)).as_deref(),
            Some("ctrl+alt+shift+left")
        );
        assert_eq!(
            hotkey_text(hotkey(Key::Character {
                character: "k".into()
            }))
            .as_deref(),
            Some("ctrl+alt+shift+k")
        );
        assert_eq!(
            hotkey_text(hotkey(Key::Character {
                character: "ab".into()
            })),
            None
        );
    }

    #[test]
    fn query_converts_items_without_an_action() {
        let launcher = launcher(Plugins::new(vec![Box::new(Pending)]));
        let groups = launcher.query("anything".into()).groups;
        let [Group { name, items }] = groups.as_slice() else {
            panic!("expected one group, got {}", groups.len());
        };
        assert_eq!(name, "Pending");
        assert!(matches!(
            items.as_slice(),
            [Item {
                action: Action::Nothing,
                ..
            }]
        ));
    }

    struct Panicking;

    impl Plugin for Panicking {
        fn name(&self) -> &str {
            "Panicking"
        }

        fn query(&mut self, _query: &str) -> Vec<launcher_core::Item> {
            panic!("a bug in query");
        }
    }

    /// Offers to restart, asking first, and to copy the uptime, which doesn't.
    struct System;

    impl Plugin for System {
        fn name(&self) -> &str {
            "System"
        }

        fn query(&mut self, _query: &str) -> Vec<launcher_core::Item> {
            vec![launcher_core::Item {
                action: launcher_core::Action::Confirm {
                    prompt: "Restart now?".into(),
                    action: Box::new(launcher_core::Action::Invoke {
                        id: "restart".into(),
                        title: "Restart".into(),
                    }),
                },
                ..launcher_core::Item::notice("Restart", "", launcher_core::Icon::Plugin, 90)
            }]
        }

        fn actions(
            &mut self,
            _query: &str,
            _item: &launcher_core::Item,
        ) -> Vec<launcher_core::Action> {
            vec![launcher_core::Action::Copy("3 days".into())]
        }
    }

    #[test]
    fn an_action_that_confirms_runs_on_the_second_return() {
        let launcher = launcher(Plugins::new(vec![Box::new(System)]));
        let results = launcher.query("re".into());
        let Some(restart) = results.groups.first().and_then(|group| group.items.first()) else {
            panic!("expected the restart item");
        };
        assert!(restart.confirms);
        assert!(
            matches!(&restart.action, Action::Invoke { title } if title == "Restart"),
            "what runs, once confirmed"
        );
        let menu = launcher.actions(restart.choice.clone());
        assert_eq!(
            menu.iter().map(|entry| entry.confirms).collect::<Vec<_>>(),
            [true, false]
        );
        assert!(
            !launcher.confirm(restart.choice.clone()),
            "the first ↵ asks"
        );
        let confirming = launcher.query("re".into()).confirming;
        let Some(confirming) = confirming else {
            panic!("expected the picked row to ask");
        };
        assert_eq!(confirming.prompt, "Restart now?");
        assert!(confirming.remaining_ms <= 3_000);
        assert!(
            launcher.confirm(confirming.entry.choice),
            "the second runs it"
        );
        assert!(launcher.query("re".into()).confirming.is_none());
    }

    #[test]
    fn a_crashed_plugin_says_so_in_its_place() {
        let launcher = launcher(Plugins::new(vec![Box::new(Panicking)]));
        let groups = launcher.query("anything".into()).groups;
        let [Group { name, items }] = groups.as_slice() else {
            panic!("expected one group, got {}", groups.len());
        };
        assert_eq!(name, "Panicking");
        assert!(matches!(
            items.as_slice(),
            [Item {
                icon: Icon::Warning,
                action: Action::Nothing,
                ..
            }]
        ));
    }

    #[test]
    fn query_converts_items() -> Result<(), Box<dyn std::error::Error>> {
        // Only the calculator, so installed apps can't add results.
        let launcher = launcher(Plugins::new(vec![Box::new(Calc::new())]));
        let groups = launcher.query("2 + 3".into()).groups;
        let [Group { name, items }] = groups.as_slice() else {
            panic!("expected one group, got {}", groups.len());
        };
        assert_eq!(name, "Calculator");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "5");
        assert!(matches!(items[0].icon, Icon::Calculator));
        assert!(matches!(&items[0].action, Action::Copy { text } if text == "5"));
        assert_eq!(
            items[0].choice.item.action,
            launcher_core::Action::Copy("5".into())
        );
        assert!(items[0].has_detail);
        assert_eq!(
            launcher
                .actions(items[0].choice.clone())
                .iter()
                .map(|entry| entry.choice.item.action.clone())
                .collect::<Vec<_>>(),
            [
                launcher_core::Action::Copy("5".into()),
                launcher_core::Action::Paste("5".into()),
            ],
            "the number and its full precision are the answer itself"
        );
        assert_eq!(
            launcher
                .detail(items[0].choice.clone())
                .iter()
                .map(|section| (section.title.as_str(), section.copy_text.as_str()))
                .collect::<Vec<_>>(),
            [("Input", "2 + 3")]
        );
        Ok(())
    }

    #[test]
    fn each_menu_action_runs_as_itself() {
        let launcher = launcher(Plugins::new(vec![Box::new(Calc::new())]));
        let groups = launcher.query("2 km to m".into()).groups;
        let Some(item) = groups.first().and_then(|group| group.items.first()) else {
            panic!("expected an answer, got {} groups", groups.len());
        };
        let menu = launcher.actions(item.choice.clone());
        let shown_and_ran: Vec<(&str, &launcher_core::Action)> = menu
            .iter()
            .map(|entry| match &entry.action {
                Action::Copy { text } | Action::Paste { text } => {
                    (text.as_str(), &entry.choice.item.action)
                }
                _ => panic!("the calculator only copies and pastes"),
            })
            .collect();
        assert_eq!(
            shown_and_ran,
            [
                ("2000 m", &launcher_core::Action::Copy("2000 m".into())),
                ("2000 m", &launcher_core::Action::Paste("2000 m".into())),
                ("2000", &launcher_core::Action::Copy("2000".into())),
            ],
            "`ran` hears the action chosen, not the item's own"
        );
    }
}
