use std::cmp::Reverse;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
pub mod desktop;
pub mod fuzzy;
pub mod html;
pub mod markdown;
mod setting;

pub use setting::{Former, Setting, SettingKind, SettingValue};

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Shown on one line, as is the subtitle: `Plugins::query` turns each run of control
    /// characters or line separators into one space, and drops runs at either end.
    pub title: String,
    /// More about the item, such as an app's folder; the group's header already names the
    /// plugin. The shell adds the keys that act on it.
    pub subtitle: String,
    pub icon: Icon,
    pub action: Action,
    /// Whether the plugin has sections to show on request, in a scrolling, monospaced view.
    /// They're built by `Plugin::detail` only then, as most items are never opened.
    pub has_detail: bool,
    /// How well the item answers the query, from 0 to 100 on a scale every plugin shares, so the
    /// shell can show the best plugin's results first. 100: the query can only mean this item,
    /// such as a pasted token. About 90: a calculation, or an app whose name starts with the
    /// query. Lower: looser matches.
    pub relevance: u8,
}

impl Item {
    /// A muted row that only says something, such as that work is under way or why there's no
    /// answer.
    pub fn notice(title: &str, subtitle: &str, icon: Icon, relevance: u8) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            icon,
            action: Action::Nothing,
            has_detail: false,
            relevance,
        }
    }
}

/// What shows beside an item's title. Kinds rather than images keep the core free of platform
/// code: each shell draws them its own way, as macOS does with SF Symbols.
#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    /// The icon the system shows for the file, such as an app's own.
    File(PathBuf),
    /// The image in a PNG or SVG file, such as one an external plugin ships. Boxed, so it fits
    /// beside `File`'s path without making every item larger.
    Image(Box<Path>),
    /// The shape of the image in a PNG or SVG file, tinted as the shell tints the kinds below.
    Template(Box<Path>),
    Calculator,
    /// A value given in another unit, currency or form.
    Conversion,
    Token,
    Clock,
    Search,
    Warning,
    /// Text in a developer's format, such as base64.
    Code,
    /// An external plugin without a more specific icon.
    Plugin,
    /// The launcher's own.
    Launcher,
    /// The launcher's general settings.
    Settings,
    Apps,
    SystemSettings,
    /// Laying out windows.
    Window,
    /// A swatch of an sRGB colour, each channel and alpha from 0 to 255.
    Colour {
        red: u8,
        green: u8,
        blue: u8,
        alpha: u8,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: String,
    pub text: String,
    pub format: Format,
}

/// How a section's text is read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    /// Shown as is, monospaced, as for JSON.
    Mono,
    /// CommonMark with tables. Text from outside goes through `markdown::escape`.
    Markdown,
}

/// What a shell draws for part of a section. Plugins write sections; `Section::blocks` reads
/// them into blocks, so every shell draws the same thing.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Proportional text that wraps.
    Paragraph(Vec<Span>),
    /// Monospaced, its lines kept.
    Code(String),
    /// Every item of a list and the lists inside it, in order.
    List(Vec<ListItem>),
    /// Rows of cells, under a header row of cells.
    Table {
        header: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    /// A picture in a file, read only while the detail shows. A plugin downloads one in its
    /// background work, into `cache_directory`.
    Image {
        path: PathBuf,
        /// Copied in its place, and shown if it can't be read.
        description: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListItem {
    /// 0 for the outermost list.
    pub depth: u8,
    /// Such as `•` or `3.`; empty for text after a list inside the item.
    pub marker: String,
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
    /// A web or email address the text opens.
    pub link: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    /// Monospaced, as for a name in code.
    pub code: bool,
}

impl Section {
    pub fn mono(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            text: text.into(),
            format: Format::Mono,
        }
    }

    pub fn markdown(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            format: Format::Markdown,
            ..Self::mono(title, text)
        }
    }

    /// Read now, as most details are never opened.
    pub fn blocks(&self) -> Vec<Block> {
        match self.format {
            Format::Mono => vec![Block::Code(self.text.clone())],
            Format::Markdown => markdown::blocks(&self.text),
        }
    }
}

/// What copying a whole section with these blocks gives: its text without the Markdown.
pub fn plain_text(blocks: &[Block]) -> String {
    let blocks: Vec<String> = blocks.iter().map(Block::plain_text).collect();
    blocks.join("\n")
}

impl Block {
    /// Lists as their markers show them, and tables tab-separated, as a spreadsheet pastes them.
    fn plain_text(&self) -> String {
        fn text(spans: &[Span]) -> String {
            spans.iter().map(|span| span.text.as_str()).collect()
        }
        let lines: Vec<String> = match self {
            Self::Paragraph(spans) => return text(spans),
            Self::Code(code) => return code.clone(),
            Self::Image { description, .. } => return description.clone(),
            Self::List(items) => items
                .iter()
                .map(|item| {
                    let indent = "  ".repeat(item.depth.into());
                    match item.marker.as_str() {
                        "" => format!("{indent}{}", text(&item.spans)),
                        marker => format!("{indent}{marker} {}", text(&item.spans)),
                    }
                })
                .collect(),
            Self::Table { header, rows } => std::iter::once(header)
                .chain(rows)
                .map(|row| {
                    let cells: Vec<String> = row.iter().map(|cell| text(cell)).collect();
                    cells.join("\t")
                })
                .collect(),
        };
        lines.join("\n")
    }
}

/// Where `Action::OpenSettings` leads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SettingsPage {
    General,
    /// Where plugins are installed and updated.
    Plugins,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Copy(String),
    /// Typed into the app that was in front before the panel opened, through the clipboard.
    Paste(String),
    Open(PathBuf),
    /// Selected in the platform's file manager, as Finder's "Show in Finder" does.
    Reveal(PathBuf),
    /// Opened in the browser, or in the app the address's scheme belongs to.
    OpenUrl(String),
    /// Opens the launcher's settings, however the shell shows them.
    OpenSettings(SettingsPage),
    /// Puts text in the query field and keeps the panel open.
    Fill(String),
    /// Runs the producing plugin asynchronously on Enter; the panel stays open until it finishes.
    /// `id` tells the plugin which of the item's invocations it is, as an item's menu can offer
    /// several, and `title` names it there. Boxed, which keeps `Action`, and so every `Item`,
    /// no bigger than `Confirm` makes it.
    Invoke {
        id: Box<str>,
        title: Box<str>,
    },
    /// The item only says something, such as that work is under way; the shell draws it muted.
    Nothing,
    /// `action`, run only on a second ↵ within `CONFIRM_WINDOW`, for one a stray ↵ mustn't run,
    /// such as a restart. The first turns the picked row into `prompt`.
    Confirm {
        prompt: String,
        action: Box<Action>,
    },
}

impl Action {
    /// What runs once confirmed: the action itself when it needs no confirming.
    pub fn confirmed(&self) -> &Action {
        match self {
            Self::Confirm { action, .. } => action.confirmed(),
            action => action,
        }
    }
}

/// A duration in its largest whole unit, as in "3 h" or "12 min".
pub fn short_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds < 60 {
        format!("{seconds} s")
    } else if seconds < 3_600 {
        format!("{} min", seconds / 60)
    } else if seconds < 86_400 {
        format!("{} h", seconds / 3_600)
    } else {
        format!("{} d", seconds / 86_400)
    }
}

/// A global key combination, named by key position on a US layout, which the shell registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub key: Key,
    pub control: bool,
    pub option: bool,
    pub command: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Return,
    Delete,
    Space,
    /// A letter or digit, in lower case.
    Character(char),
}

impl Key {
    /// The keys with names in a hotkey's text; letters and digits stand for themselves.
    pub const NAMED: [Self; 7] = [
        Self::Left,
        Self::Right,
        Self::Up,
        Self::Down,
        Self::Return,
        Self::Delete,
        Self::Space,
    ];
}

impl fmt::Display for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let name = match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Up => "up",
            Self::Down => "down",
            Self::Return => "return",
            Self::Delete => "delete",
            Self::Space => "space",
            Self::Character(character) => return write!(formatter, "{character}"),
        };
        formatter.write_str(name)
    }
}

impl Hotkey {
    /// The modifiers a hotkey's text may name; `opt` is another name for `alt`, and `meta` for
    /// `cmd`, so one file works on macOS and Linux.
    pub const MODIFIERS: [&str; 6] = ["ctrl", "alt", "opt", "cmd", "meta", "shift"];

    /// What this platform calls `command`.
    pub const COMMAND: &str = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "meta"
    };
}

/// Modifiers then a key, joined by `+`: `ctrl+alt+left`, `cmd+shift+k`. A hotkey needs ctrl, alt
/// or cmd, so it can't take over typing.
impl FromStr for Hotkey {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut key_then_modifiers = text.rsplit('+');
        let key_name = key_then_modifiers.next().unwrap_or_default();
        let key = parse_key(key_name).ok_or_else(|| {
            if key_name.is_empty() || Self::MODIFIERS.contains(&key_name) {
                format!("`{text}` has no key after its modifiers")
            } else {
                let named: Vec<String> = Key::NAMED.iter().map(Key::to_string).collect();
                format!(
                    "unknown key `{key_name}` in `{text}`: use a letter, a digit or {}",
                    named.join(", ")
                )
            }
        })?;
        let mut hotkey = Self {
            key,
            control: false,
            option: false,
            command: false,
            shift: false,
        };
        for modifier in key_then_modifiers {
            let held = match modifier {
                "ctrl" => &mut hotkey.control,
                "alt" | "opt" => &mut hotkey.option,
                "cmd" | "meta" => &mut hotkey.command,
                "shift" => &mut hotkey.shift,
                _ => {
                    return Err(format!(
                        "unknown modifier `{modifier}` in `{text}`: use {}",
                        Self::MODIFIERS.join(", ")
                    ));
                }
            };
            if *held {
                return Err(format!("`{text}` names a modifier twice"));
            }
            *held = true;
        }
        if !(hotkey.control || hotkey.option || hotkey.command) {
            return Err(format!(
                "`{text}` needs ctrl, alt or {}, so it doesn't take over typing",
                Self::COMMAND
            ));
        }
        Ok(hotkey)
    }
}

fn parse_key(name: &str) -> Option<Key> {
    let mut characters = name.chars();
    match (characters.next(), characters.next()) {
        (Some(character), None) if character.is_ascii_lowercase() || character.is_ascii_digit() => {
            Some(Key::Character(character))
        }
        _ => Key::NAMED.into_iter().find(|key| key.to_string() == name),
    }
}

/// As `FromStr` reads it, with the modifiers in the order macOS menus show them.
impl fmt::Display for Hotkey {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let modifiers = [
            (self.control, "ctrl"),
            (self.option, "alt"),
            (self.shift, "shift"),
            (self.command, Self::COMMAND),
        ];
        for (_, name) in modifiers.into_iter().filter(|(held, _)| *held) {
            write!(formatter, "{name}+")?;
        }
        write!(formatter, "{}", self.key)
    }
}

/// Where settings and state live: `LAUNCHER_CONFIG_DIR` when set, as when measuring or testing
/// the app without the user's own, or else `~/.config/launcher` on every platform.
pub fn config_directory() -> Option<PathBuf> {
    config_directory_from(
        std::env::var_os("LAUNCHER_CONFIG_DIR"),
        user_config_directory(),
    )
}

fn config_directory_from(moved: Option<OsString>, config: Option<PathBuf>) -> Option<PathBuf> {
    match moved {
        Some(directory) if !directory.is_empty() => Some(PathBuf::from(directory)),
        _ => config.map(|config| config.join("launcher")),
    }
}

#[cfg(not(target_os = "linux"))]
fn user_config_directory() -> Option<PathBuf> {
    std::env::home_dir().map(|home| home.join(".config"))
}

#[cfg(target_os = "linux")]
fn user_config_directory() -> Option<PathBuf> {
    xdg_directory("XDG_CONFIG_HOME", ".config")
}

/// The folder an environment variable of the XDG Base Directory specification names, or
/// `default` in the home folder. A path that isn't absolute doesn't count.
#[cfg(target_os = "linux")]
pub fn xdg_directory(variable: &str, default: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|directory| directory.is_absolute())
        .or_else(|| Some(std::env::home_dir()?.join(default)))
}

/// The macOS bundle identifier, as `scripts/bundle` sets it, which names the app's cache folder
/// and keychain items.
pub const BUNDLE_IDENTIFIER: &str = "dev.dewet.launcher";

/// Where downloads that can be fetched again live: the platform's cache folder, which backups
/// skip. On macOS it is named for the bundle identifier.
#[cfg(not(target_os = "linux"))]
pub fn cache_directory() -> Option<PathBuf> {
    let home = std::env::home_dir()?;
    Some(home.join("Library/Caches").join(BUNDLE_IDENTIFIER))
}

#[cfg(target_os = "linux")]
pub fn cache_directory() -> Option<PathBuf> {
    Some(xdg_directory("XDG_CACHE_HOME", ".cache")?.join("launcher"))
}

/// Whether the file at `path` was written less than `age` ago.
pub fn written_within(path: &Path, age: Duration) -> bool {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .is_ok_and(|modified| modified.elapsed().is_ok_and(|elapsed| elapsed < age))
}

/// The text of the file at `path`; `None` when there's no such file.
pub fn read_if_there(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("can't read {}: {error}", path.display())),
    }
}

/// Writes `text` to `path` through a file beside it, so a process reading it meanwhile sees the
/// old file or the new one, never half of one. Where `path` is a link, such as into a dotfiles
/// repository, it stays one and the file it leads to is written.
pub fn write_whole(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static WRITES: AtomicUsize = AtomicUsize::new(0);
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let path = match fs::canonicalize(path) {
        Ok(target) => target,
        Err(error) if error.kind() == io::ErrorKind::NotFound => path.to_owned(),
        Err(error) => return Err(error),
    };
    let mut writing = path.as_os_str().to_owned();
    writing.push(format!(
        ".writing.{}.{}",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let writing = PathBuf::from(writing);
    let written = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&writing)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&writing, path));
    if written.is_err() {
        let _removed = fs::remove_file(&writing);
    }
    written
}

/// Writes a line to the log, which is stderr. Unlike `eprintln!`, a failed write doesn't panic:
/// the shell may point stderr at a file, which a full disk refuses.
#[macro_export]
macro_rules! log {
    ($($argument:tt)*) => {
        $crate::write_log(format_args!($($argument)*))
    };
}

#[doc(hidden)]
pub fn write_log(line: fmt::Arguments) {
    use std::io::Write;
    if let Err(_error) = writeln!(std::io::stderr(), "{line}") {
        // There's nowhere left to report that the log can't be written.
    }
}

/// Logs where a panic happened and not its message, which can quote what the user typed, such
/// as a token, and the log is kept on disk. Call once, before any plugin starts.
pub fn log_panics_without_their_messages() {
    std::panic::set_hook(Box::new(|panic| {
        let thread = std::thread::current();
        let location = panic
            .location()
            .map_or_else(|| "an unknown place".into(), ToString::to_string);
        log!(
            "thread '{}' panicked at {location}",
            thread.name().unwrap_or("unnamed")
        );
        // Only with `RUST_BACKTRACE` set. Frames name code, never data.
        let backtrace = std::backtrace::Backtrace::capture();
        if backtrace.status() == std::backtrace::BacktraceStatus::Captured {
            log!("{backtrace}");
        }
    }));
}

/// For a test that checks what's logged: `None` in the copy of the test `name` (its full path,
/// such as `tests::logs_once`) this starts, which should then log; otherwise that copy's output,
/// once it has passed, with its stderr sent to `stderr`. `--nocapture`, so a regression to
/// `eprintln!` reaches `stderr` rather than libtest.
#[cfg(any(test, feature = "test-support"))]
pub fn run_test_again(
    name: &str,
    stderr: std::process::Stdio,
) -> Result<Option<std::process::Output>, Box<dyn std::error::Error>> {
    const AGAIN: &str = "LAUNCHER_TEST_AGAIN";
    if std::env::var_os(AGAIN).is_some() {
        return Ok(None);
    }
    let again = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", name, "--nocapture"])
        .env(AGAIN, "1")
        .stderr(stderr)
        .output()?;
    if !again.status.success() {
        return Err(format!(
            "{name} failed when run again ({}):\n{}{}",
            again.status,
            String::from_utf8_lossy(&again.stdout),
            String::from_utf8_lossy(&again.stderr)
        )
        .into());
    }
    // A stale test name would run nothing and pass.
    if !String::from_utf8_lossy(&again.stdout).contains("1 passed") {
        return Err(format!("no test {name} to run again").into());
    }
    Ok(Some(again))
}

/// What follows the word `prefix` and a space in `query`; `None` when that's nothing.
pub fn after_prefix<'a>(query: &'a str, prefix: &str) -> Option<&'a str> {
    query
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix(char::is_whitespace))
        .map(str::trim)
        .filter(|rest| !rest.is_empty())
}

/// The word `query` starts with, once whitespace follows it.
pub fn first_word(query: &str) -> Option<&str> {
    query.split_once(char::is_whitespace).map(|(word, _)| word)
}

/// Called from a plugin's background work when it may have changed the plugin's results, so the
/// shell asks again for the query it shows. Any thread may call it.
pub type ResultsChanged = Arc<dyn Fn() + Send + Sync>;

/// `changed`, called at most once every `interval`: a call within it waits for its end, and the
/// calls meanwhile join it, so a plugin streaming many answers a second costs the shell one
/// redraw per interval rather than one per answer.
pub fn throttle(changed: ResultsChanged, interval: Duration) -> ResultsChanged {
    #[derive(Default)]
    struct Throttle {
        last: Option<Instant>,
        waiting: bool,
    }
    let state = Arc::new(Mutex::new(Throttle::default()));
    Arc::new(move || {
        let mut throttle = state.lock().unwrap_or_else(PoisonError::into_inner);
        if throttle.waiting {
            return;
        }
        let now = Instant::now();
        let wait = throttle
            .last
            .map_or(Duration::ZERO, |last| interval.saturating_sub(now - last));
        if wait.is_zero() {
            throttle.last = Some(now);
            drop(throttle);
            changed();
            return;
        }
        throttle.waiting = true;
        drop(throttle);
        let (waited, then) = (state.clone(), changed.clone());
        let spawned = std::thread::Builder::new()
            .name("results changed".into())
            .spawn(move || {
                std::thread::sleep(wait);
                {
                    let mut throttle = waited.lock().unwrap_or_else(PoisonError::into_inner);
                    throttle.waiting = false;
                    throttle.last = Some(Instant::now());
                }
                then();
            });
        if let Err(error) = spawned {
            log!("can't put off a redraw, so redrawing now: {error}");
            state.lock().unwrap_or_else(PoisonError::into_inner).waiting = false;
            changed();
        }
    })
}

pub trait Plugin {
    /// Heads the plugin's results.
    fn name(&self) -> &str;

    /// The settings the user can set in the plugin's table of the settings file, beside
    /// `enabled`. Needs no running plugin, so a plugin that's off still describes them.
    fn settings() -> Vec<Setting>
    where
        Self: Sized,
    {
        Vec::new()
    }

    /// Runs on the UI thread for every keystroke, so it must stay well under a frame. The query
    /// is trimmed, and empty once cleared.
    fn query(&mut self, query: &str) -> Vec<Item>;

    /// The start of `query` that says it's for this plugin, such as `define` in `define cat`, for
    /// the shell to colour. Unlike in `query`, spaces at the end are kept, so a keyword can wait
    /// for the space after it. Runs on the UI thread for every keystroke too.
    fn keyword<'a>(&self, _query: &'a str) -> Option<&'a str> {
        None
    }

    /// The row this plugin's fallback `id` offers for `query`, shown only when no plugin answers
    /// it. Like `query`, runs on the UI thread and must stay well under a frame.
    fn fallback(&mut self, _id: &str, _query: &str) -> Option<Item> {
        None
    }

    /// The sections shown on request for `item`, which this plugin returned for `query`.
    fn detail(&mut self, _query: &str, _item: &Item) -> Vec<Section> {
        Vec::new()
    }

    /// Actions `item`, which this plugin returned for `query`, offers in its menu, after its own
    /// and those `Plugins::actions` gives every item like it. Built only when the menu opens.
    fn actions(&mut self, _query: &str, _item: &Item) -> Vec<Action> {
        Vec::new()
    }

    /// The user chose an `Action::Invoke` item that this plugin returned for `query`. Must return
    /// immediately without blocking the UI thread; call `ResultsChanged` when done.
    fn invoke(&mut self, _query: &str, _item: &Item) {}

    /// An action produced by a finished `invoke`, ready for the shell to run once.
    fn take_action(&mut self) -> Option<Action> {
        None
    }

    /// An item, among those `query` returns now, whose detail an `invoke` answered with, for
    /// the shell to open once.
    fn take_detail(&mut self) -> Option<Item> {
        None
    }

    /// The shell ran `action` from one of the items this plugin returned for `query`, or from
    /// one's menu.
    fn ran(&mut self, _query: &str, _action: &Action) {}

    /// The panel is opening. Must return immediately, as `invoke` does.
    fn shown(&mut self) {}

    /// The panel hid, so work for the query it showed would go unseen and can be dropped: the
    /// shell asks again for the query when the panel comes back.
    fn hidden(&mut self) {}

    /// True while the plugin has background work in flight for the current query.
    fn loading(&self) -> bool {
        false
    }
}

/// Which plugin produced an item. Only `Plugins::query` makes one, so it always names a plugin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PluginId(usize);

/// One plugin's items for a query, in the plugin's order.
pub struct Group {
    pub plugin: PluginId,
    pub name: String,
    pub items: Vec<Item>,
}

/// A fallback the settings turn on: the one named `id` of the plugin in `place`.
#[derive(Clone, Debug, PartialEq)]
pub struct Fallback {
    pub place: usize,
    pub id: String,
}

/// The title of the notice a crashed plugin shows in place of its results.
pub const CRASHED: &str = "Crashed, so it's off";

/// The plugins a shell runs, asked in order. A place can be empty, for a plugin that's off, so
/// turning one on or off leaves the others' ids, and the items they made, pointing at them.
pub struct Plugins(Vec<Slot>);

enum Slot {
    Off,
    On(Box<dyn Plugin + Send>),
    /// Turned off by a panic, until started again; it says so in place of its results.
    Crashed(String),
}

impl Plugins {
    pub fn new(plugins: Vec<Box<dyn Plugin + Send>>) -> Self {
        Self(plugins.into_iter().map(Slot::On).collect())
    }

    /// `count` empty places, for `start` to fill.
    pub fn empty(count: usize) -> Self {
        Self(std::iter::repeat_with(|| Slot::Off).take(count).collect())
    }

    /// Puts the plugin `start` makes, named `name`, in place `place`, dropping the plugin there.
    /// If `start` panics, the place shows that the plugin crashed.
    pub fn start(
        &mut self,
        place: usize,
        name: &str,
        start: impl FnOnce() -> Box<dyn Plugin + Send>,
    ) {
        let started =
            catch_plugin_panic(name, start).map_or_else(|| Slot::Crashed(name.into()), Slot::On);
        self.put(place, started);
    }

    /// Appends a plugin made by `start`, named `name`, after the existing places; returns its
    /// place.
    pub fn push_start(
        &mut self,
        name: &str,
        start: impl FnOnce() -> Box<dyn Plugin + Send>,
    ) -> usize {
        let started =
            catch_plugin_panic(name, start).map_or_else(|| Slot::Crashed(name.into()), Slot::On);
        self.0.push(started);
        self.0.len() - 1
    }

    /// Drops every plugin from `len` onward, keeping earlier places and their ids intact.
    pub fn truncate(&mut self, len: usize) {
        while self.0.len() > len {
            if let Some(slot) = self.0.pop() {
                drop_plugin(slot);
            }
        }
    }

    /// Empties place `place`, dropping the plugin there.
    pub fn turn_off(&mut self, place: usize) {
        self.put(place, Slot::Off);
    }

    /// Whether the plugin in place `place` panicked, and hasn't been started again since.
    pub fn crashed(&self, place: usize) -> bool {
        matches!(self.0.get(place), Some(Slot::Crashed(_)))
    }

    /// Whether any plugin from `place` on crashed.
    pub fn crashed_from(&self, place: usize) -> bool {
        self.0
            .iter()
            .skip(place)
            .any(|slot| matches!(slot, Slot::Crashed(_)))
    }

    fn put(&mut self, place: usize, slot: Slot) {
        match self.0.get_mut(place) {
            Some(old) => drop_plugin(std::mem::replace(old, slot)),
            None => log!("no place {place} for a plugin"),
        }
    }

    /// Each plugin's items, the group with the most relevant item first; ties keep the plugins'
    /// order; none for an empty query, though plugins still hear it. Runs on the UI thread for
    /// every keystroke, so every plugin must stay well under a frame.
    pub fn query(&mut self, query: &str) -> Vec<Group> {
        let query = query.trim();
        let mut groups: Vec<Group> = (0..self.0.len())
            .filter_map(|place| {
                let answer = self.ask(place, |plugin| {
                    (plugin.name().to_owned(), plugin.query(query))
                });
                let (name, mut items) = match (answer, self.0.get(place)) {
                    (Some(answer), _) => answer,
                    (None, Some(Slot::Crashed(name))) => (name.clone(), vec![crashed_notice()]),
                    (None, _) => return None,
                };
                items.iter_mut().for_each(make_item_one_line);
                (!items.is_empty()).then_some(Group {
                    plugin: PluginId(place),
                    name: (*name).into(),
                    items,
                })
            })
            .collect();
        // Asked all the same, so plugins can drop work for the query before.
        if query.is_empty() {
            return Vec::new();
        }
        groups.sort_by_key(|group| Reverse(group.items.iter().map(|item| item.relevance).max()));
        groups
    }

    /// `query` up to the end of the first plugin's keyword it starts with; empty without one.
    pub fn keyword<'a>(&mut self, query: &'a str) -> &'a str {
        let trimmed = query.trim_start();
        let spaces = query.len() - trimmed.len();
        (0..self.0.len())
            .find_map(|place| self.ask(place, |plugin| plugin.keyword(trimmed)).flatten())
            .and_then(|keyword| query.get(..spaces + keyword.len()))
            .unwrap_or_default()
    }

    /// The rows `fallbacks` offer for `query`, in their order, each run of one plugin's rows
    /// under its name; none for an empty query.
    pub fn fallbacks(&mut self, query: &str, fallbacks: &[Fallback]) -> Vec<Group> {
        let query = query.trim();
        let mut groups: Vec<Group> = Vec::new();
        if query.is_empty() {
            return groups;
        }
        for fallback in fallbacks {
            let answer = self.ask(fallback.place, |plugin| {
                (
                    plugin.name().to_owned(),
                    plugin.fallback(&fallback.id, query),
                )
            });
            let Some((name, Some(mut item))) = answer else {
                continue;
            };
            make_item_one_line(&mut item);
            match groups.last_mut() {
                Some(group) if group.plugin == PluginId(fallback.place) => group.items.push(item),
                _ => groups.push(Group {
                    plugin: PluginId(fallback.place),
                    name,
                    items: vec![item],
                }),
            }
        }
        groups
    }

    /// The shell is opening the panel; every plugin hears of it.
    pub fn shown(&mut self) {
        for place in 0..self.0.len() {
            self.ask(place, |plugin| plugin.shown());
        }
    }

    /// The shell hid the panel, or is about to run an item's action; every plugin hears of it.
    pub fn hidden(&mut self) {
        for place in 0..self.0.len() {
            self.ask(place, |plugin| plugin.hidden());
        }
    }

    /// The sections shown on request for `item`, which `plugin` returned for `query`; none if
    /// the plugin is gone or panics.
    pub fn detail(&mut self, plugin: PluginId, query: &str, item: &Item) -> Vec<Section> {
        self.ask(plugin.0, |found| found.detail(query.trim(), item))
            .unwrap_or_default()
    }

    /// The menu of `item`, which `plugin` returned for `query`: the item's own action, then what
    /// any text, file or web address offers, then the plugin's own actions, without repeats. Empty for
    /// an item with nothing to run. What the text, file or address offers needs no confirming,
    /// even when the item's own action does: copying a path or showing it in Finder is harmless.
    pub fn actions(&mut self, plugin: PluginId, query: &str, item: &Item) -> Vec<Action> {
        let shared = match item.action.confirmed() {
            Action::Nothing => return Vec::new(),
            Action::Copy(text) => vec![Action::Paste(text.clone())],
            Action::Paste(text) => vec![Action::Copy(text.clone())],
            // `confirmed` leaves no confirmation.
            Action::Fill(_) | Action::Invoke { .. } | Action::Confirm { .. } => Vec::new(),
            Action::Open(path) | Action::Reveal(path) => vec![
                Action::Reveal(path.clone()),
                Action::Copy(path.to_string_lossy().into_owned()),
            ],
            Action::OpenUrl(url) => vec![Action::Copy(url.clone())],
            Action::OpenSettings(_) => Vec::new(),
        };
        let own = self
            .ask(plugin.0, |found| found.actions(query.trim(), item))
            .unwrap_or_default();
        let mut actions = vec![item.action.clone()];
        for action in shared.into_iter().chain(own) {
            if action != Action::Nothing && !actions.contains(&action) {
                actions.push(action);
            }
        }
        actions
    }

    /// The user chose an `Action::Invoke` item that `plugin` produced for `query`.
    pub fn invoke(&mut self, plugin: PluginId, query: &str, item: &Item) {
        if let Some(Slot::On(_)) = self.0.get(plugin.0) {
            self.ask(plugin.0, |found| found.invoke(query.trim(), item));
        } else {
            log!("no plugin {} to invoke", plugin.0);
        }
    }

    /// The first finished `invoke` action ready for the shell to run, if any.
    pub fn take_action(&mut self) -> Option<Action> {
        for place in 0..self.0.len() {
            if let Some(Some(action)) = self.ask(place, |plugin| plugin.take_action()) {
                return Some(action);
            }
        }
        None
    }

    /// The first item an `invoke` answered with a detail for, and its plugin, if any.
    pub fn take_detail(&mut self) -> Option<(PluginId, Item)> {
        (0..self.0.len()).find_map(|place| {
            self.ask(place, |plugin| plugin.take_detail())
                .flatten()
                .map(|item| (PluginId(place), item))
        })
    }

    /// True while any plugin has background work in flight for the current query.
    pub fn loading(&mut self) -> bool {
        for place in 0..self.0.len() {
            if self.ask(place, |plugin| plugin.loading()) == Some(true) {
                return true;
            }
        }
        false
    }

    /// The shell ran `action` from an item `plugin` returned for `query`; only that plugin hears
    /// of it.
    pub fn ran(&mut self, plugin: PluginId, query: &str, action: &Action) {
        if let Some(Slot::On(_)) = self.0.get(plugin.0) {
            self.ask(plugin.0, |found| found.ran(query.trim(), action));
        } else {
            // Not the action: a copy's text can be a token's claims, and the log is kept on disk.
            log!("no plugin {} to tell it ran an action", plugin.0);
        }
    }

    /// `call` with the plugin in `place`; `None` if there's none or it panicked. One that panics
    /// is dropped rather than asked again, as its state may be broken.
    fn ask<T>(
        &mut self,
        place: usize,
        call: impl FnOnce(&mut (dyn Plugin + Send)) -> T,
    ) -> Option<T> {
        let Some(Slot::On(plugin)) = self.0.get_mut(place) else {
            return None;
        };
        let name = plugin.name().to_owned();
        let answer = catch_plugin_panic(&name, || call(plugin.as_mut()));
        if answer.is_none() {
            self.put(place, Slot::Crashed(name));
        }
        answer
    }
}

/// Last, as it answers no query, and muted, as there's nothing to run.
fn crashed_notice() -> Item {
    Item::notice(
        CRASHED,
        "Reload Settings to start it again",
        Icon::Warning,
        0,
    )
}

/// A plugin's `Drop` is its code too, so a panic there is caught as well.
fn drop_plugin(slot: Slot) {
    if let Slot::On(plugin) = slot {
        let name = plugin.name().to_owned();
        catch_plugin_panic(&name, || drop(plugin));
    }
}

/// `call`, which starts or asks the plugin `name`; `None` if it panicked, logging that the
/// plugin is off. So a plugin's bug costs only its own results: the shell would otherwise go
/// down with it.
fn catch_plugin_panic<T>(name: &str, call: impl FnOnce() -> T) -> Option<T> {
    let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)).ok();
    if answer.is_none() {
        log!("the {name} plugin panicked, so it's off");
    }
    answer
}

/// Which shown item is picked: the top one for a new query. Once the user moves the selection
/// (↑, ↓, hover) or opens an item's detail, a refresh for the same query keeps it on that item,
/// as results arriving in the background come and go around it.
#[derive(Default)]
pub struct Selection {
    query: String,
    /// A hash of each shown item's plugin, title and subtitle, to find the picked one among the
    /// next results without keeping their text. Two of a few dozen rows sharing one is unlikely
    /// enough to ignore.
    shown: Vec<u64>,
    /// The item the user moved to; the top one while `None`.
    moved_to: Option<usize>,
    /// An `Action::Confirm` waiting for its second ↵.
    armed: Option<Armed>,
}

/// How long an `Action::Confirm` waits for its second ↵.
pub const CONFIRM_WINDOW: Duration = Duration::from_secs(3);

struct Armed {
    /// The `shown` hash of the item it's on.
    shown: u64,
    plugin: PluginId,
    /// The item, with the action to confirm as its own: the row's, or one from its menu.
    item: Item,
    until: Instant,
}

/// The `Selection::shown` hash of `item`, from `plugin`.
fn shown_hash(plugin: PluginId, item: &Item) -> u64 {
    let mut hasher = DefaultHasher::new();
    (plugin.0, &item.title, &item.subtitle).hash(&mut hasher);
    hasher.finish()
}

impl Selection {
    /// Takes `groups`, shown for `query`, and returns the index of the picked item among their
    /// items, counted across groups. A new query, or the picked item going, ends a confirmation.
    pub fn show(&mut self, query: &str, groups: &[Group]) -> usize {
        let same_query = query == self.query;
        let kept = self
            .moved_to
            .filter(|_| same_query)
            .and_then(|index| self.shown.get(index).copied());
        // Refilled rather than rebuilt, as this runs on every keystroke.
        self.shown.clear();
        self.shown.extend(groups.iter().flat_map(|group| {
            group
                .items
                .iter()
                .map(|item| shown_hash(group.plugin, item))
        }));
        self.moved_to = kept.and_then(|kept| self.shown.iter().position(|&item| item == kept));
        query.clone_into(&mut self.query);
        let picked = self.shown.get(self.picked()).copied();
        if !same_query || self.armed.as_ref().map(|armed| armed.shown) != picked {
            self.armed = None;
        }
        self.picked()
    }

    /// The user picked the `index`th item, by pointing at it or opening its detail. An index
    /// past the items shown leaves the selection where it is; moving ends a confirmation.
    pub fn pick(&mut self, index: usize) -> usize {
        if index < self.shown.len() {
            if index != self.picked() {
                self.armed = None;
            }
            self.moved_to = Some(index);
        }
        self.picked()
    }

    /// ↵ on `item` from `plugin`, whose action is an `Action::Confirm`: the row's own, or one
    /// chosen from its menu. True when it's the second ↵ on that action within
    /// `CONFIRM_WINDOW`, so the action runs; otherwise it waits for the next.
    pub fn confirm(&mut self, plugin: PluginId, item: &Item, now: Instant) -> bool {
        let shown = shown_hash(plugin, item);
        let again = self.armed.take().is_some_and(|armed| {
            armed.shown == shown && armed.item.action == item.action && now < armed.until
        });
        if !again {
            self.armed = Some(Armed {
                shown,
                plugin,
                item: item.clone(),
                until: now + CONFIRM_WINDOW,
            });
        }
        again
    }

    /// The item whose action waits for its second ↵, with that action as its own, if it's the
    /// picked one, and how long it waits yet.
    pub fn confirming(&self, now: Instant) -> Option<(PluginId, &Item, Duration)> {
        let armed = self.armed.as_ref()?;
        let picked = self.shown.get(self.picked()).copied();
        (picked == Some(armed.shown) && now < armed.until)
            .then(|| (armed.plugin, &armed.item, armed.until - now))
    }

    /// Picks `item`, from `plugin`, if it's shown; returns its index then.
    pub fn pick_item(&mut self, plugin: PluginId, item: &Item) -> Option<usize> {
        let shown = shown_hash(plugin, item);
        let index = self.shown.iter().position(|&each| each == shown)?;
        Some(self.pick(index))
    }

    /// The panel closed, which ends a confirmation.
    pub fn hidden(&mut self) {
        self.armed = None;
    }

    /// ↓: the next item, wrapping from the last to the first.
    pub fn down(&mut self) -> usize {
        let count = self.shown.len();
        if count == 0 {
            return 0;
        }
        self.pick((self.picked() + 1) % count)
    }

    /// ↑: the previous item, wrapping from the first to the last.
    pub fn up(&mut self) -> usize {
        let count = self.shown.len();
        if count == 0 {
            return 0;
        }
        self.pick((self.picked() + count - 1) % count)
    }

    fn picked(&self) -> usize {
        self.moved_to.unwrap_or(0)
    }
}

fn make_item_one_line(item: &mut Item) {
    make_one_line(&mut item.title);
    make_one_line(&mut item.subtitle);
}

/// The shell draws titles and subtitles on one line, but plugins can pass on text with line
/// breaks or tabs, as a calculator string or a token's claims. Each run of control characters
/// or Unicode line and paragraph separators becomes one space, and runs at either end go.
fn make_one_line(text: &mut String) {
    let breaks =
        |character: char| character.is_control() || matches!(character, '\u{2028}' | '\u{2029}');
    // Almost no text has any, and this runs for every item on every keystroke.
    if text.contains(breaks) {
        *text = text
            .split(breaks)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn writing_replaces_the_whole_file_leaving_nothing_beside_it() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir()?;
        let path = folder.path().join("launcher/config.toml");
        write_whole(&path, "menu_bar = true\n")?;
        write_whole(&path, "hotkey = \"cmd+space\"\n")?;
        assert_eq!(fs::read_to_string(&path)?, "hotkey = \"cmd+space\"\n");
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(folder.path().join("launcher"))?.count(), 1);
        Ok(())
    }

    #[test]
    fn writing_through_a_link_keeps_the_link() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let kept = folder.path().join("dotfiles.toml");
        fs::write(&kept, "old")?;
        let link = folder.path().join("config.toml");
        std::os::unix::fs::symlink(&kept, &link)?;
        write_whole(&link, "new")?;
        assert!(fs::symlink_metadata(&link)?.is_symlink());
        assert_eq!(fs::read_to_string(kept)?, "new");
        Ok(())
    }

    /// Has the keyword it holds.
    struct Keyword(&'static str);

    impl Plugin for Keyword {
        fn name(&self) -> &str {
            self.0
        }

        fn query(&mut self, _query: &str) -> Vec<Item> {
            Vec::new()
        }

        fn keyword<'a>(&self, query: &'a str) -> Option<&'a str> {
            first_word(query).filter(|word| *word == self.0)
        }
    }

    #[test]
    fn a_keyword_is_found_once_a_space_follows() {
        let mut plugins = Plugins::new(vec![Box::new(Keyword("k")), Box::new(Keyword("define"))]);
        for (query, keyword) in [
            ("define", ""),
            ("define ", "define"),
            ("define cat", "define"),
            ("  k cats", "  k"),
            ("defined cat", ""),
            ("", ""),
        ] {
            assert_eq!(plugins.keyword(query), keyword, "{query:?}");
        }
    }

    #[test]
    fn a_burst_of_changes_redraws_at_once_and_once_more_when_the_interval_ends() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let changed = throttle(
            Arc::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
            }),
            Duration::from_millis(200),
        );
        for _ in 0..50 {
            changed();
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "the first goes through");
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "the rest join one at the interval's end"
        );
    }

    type Ran = Arc<Mutex<Vec<Action>>>;

    /// Answers every query with an item per relevance, titled with its name, the query and the
    /// item's place.
    struct Recorder {
        name: &'static str,
        relevances: Vec<u8>,
        ran: Ran,
    }

    impl Recorder {
        fn new(name: &'static str, relevances: &[u8]) -> Self {
            Self {
                name: (*name).into(),
                relevances: relevances.to_vec(),
                ran: Ran::default(),
            }
        }
    }

    impl Plugin for Recorder {
        fn name(&self) -> &str {
            self.name
        }

        fn query(&mut self, query: &str) -> Vec<Item> {
            self.relevances
                .iter()
                .enumerate()
                .map(|(place, &relevance)| Item {
                    title: format!("{} {query} {place}", self.name),
                    subtitle: String::new(),
                    icon: Icon::Calculator,
                    action: Action::Copy(self.name.into()),
                    has_detail: false,
                    relevance,
                })
                .collect()
        }

        /// Offers every fallback but `none`.
        fn fallback(&mut self, id: &str, query: &str) -> Option<Item> {
            (id != "none").then(|| Item {
                title: format!("{} {id} {query}", self.name),
                ..Item::notice("", "", Icon::Search, 0)
            })
        }

        fn ran(&mut self, _query: &str, action: &Action) {
            if let Ok(mut ran) = self.ran.lock() {
                ran.push(action.clone());
            }
        }
    }

    /// Panics whatever it's asked.
    struct Panicking;

    impl Plugin for Panicking {
        fn name(&self) -> &str {
            "panicking"
        }

        fn query(&mut self, _query: &str) -> Vec<Item> {
            panic!("a bug in query");
        }

        fn ran(&mut self, _query: &str, _action: &Action) {
            panic!("a bug in ran");
        }

        fn actions(&mut self, _query: &str, _item: &Item) -> Vec<Action> {
            panic!("a bug in actions");
        }

        fn hidden(&mut self) {
            panic!("a bug in hidden");
        }
    }

    /// Runs itself again with stderr on a pipe, to count what it logs.
    #[test]
    fn a_plugin_that_panics_is_turned_off() -> Result<(), Box<dyn std::error::Error>> {
        let Some(again) = run_test_again(
            "tests::a_plugin_that_panics_is_turned_off",
            std::process::Stdio::piped(),
        )?
        else {
            let calm = Recorder::new("calm", &[50]);
            let mut plugins = Plugins::new(vec![Box::new(Panicking), Box::new(calm)]);
            for query in ["a", "ab"] {
                assert_eq!(
                    shown(&mut plugins, query),
                    [
                        ("calm".into(), vec![format!("calm {query} 0")]),
                        ("panicking".into(), vec![CRASHED.into()])
                    ]
                );
            }
            plugins.hidden();
            assert!(plugins.crashed(0));
            assert!(!plugins.crashed(1));
            return Ok(());
        };
        let logged = String::from_utf8(again.stderr)?;
        assert_eq!(
            logged.matches("the panicking plugin").count(),
            1,
            "{logged}"
        );
        Ok(())
    }

    #[test]
    fn a_plugin_that_panics_starting_says_it_crashed() {
        let mut plugins = Plugins::empty(1);
        plugins.start(0, "panicking", || panic!("a bug in start"));
        assert!(plugins.crashed(0));
        let crashed = vec![CRASHED.to_owned()];
        assert_eq!(shown(&mut plugins, "a"), [("panicking".into(), crashed)]);
        assert_eq!(shown(&mut plugins, ""), []);
    }

    #[test]
    fn a_crashed_plugin_started_again_answers() {
        let mut plugins = Plugins::new(vec![Box::new(Panicking)]);
        plugins.hidden();
        plugins.start(0, "calm", || Box::new(Recorder::new("calm", &[50])));
        assert!(!plugins.crashed(0));
        assert_eq!(
            shown(&mut plugins, "a"),
            [("calm".into(), vec!["calm a 0".into()])]
        );
        plugins.hidden();
        plugins.turn_off(0);
        assert!(!plugins.crashed(0));
        assert_eq!(shown(&mut plugins, "a"), []);
    }

    #[test]
    fn hiding_or_running_an_action_survives_a_plugin_that_panics() {
        let (mut plugins, _, second_ran) = recorders();
        plugins.start(0, "panicking", || Box::new(Panicking));
        plugins.hidden();
        assert!(plugins.crashed(0));
        plugins.start(0, "panicking", || Box::new(Panicking));
        plugins.ran(PluginId(0), "", &Action::Nothing);
        plugins.ran(PluginId(1), "", &Action::Nothing);
        assert!(second_ran.lock().is_ok_and(|ran| *ran == [Action::Nothing]));
    }

    fn recorders() -> (Plugins, Ran, Ran) {
        let first = Recorder::new("first", &[50]);
        let second = Recorder::new("second", &[50]);
        let (first_ran, second_ran) = (first.ran.clone(), second.ran.clone());
        let plugins = Plugins::new(vec![Box::new(first), Box::new(second)]);
        (plugins, first_ran, second_ran)
    }

    /// Each group's name and its items' titles, in the order shown.
    fn shown(plugins: &mut Plugins, query: &str) -> Vec<(String, Vec<String>)> {
        titles(plugins.query(query))
    }

    /// Each group's name and its items' titles.
    fn titles(groups: Vec<Group>) -> Vec<(String, Vec<String>)> {
        groups
            .into_iter()
            .map(|group| {
                let titles = group.items.into_iter().map(|item| item.title).collect();
                (group.name, titles)
            })
            .collect()
    }

    #[test]
    fn the_environment_can_move_the_config_directory() {
        let config = Some(PathBuf::from("/Users/someone/.config"));
        let moved = Some(PathBuf::from("/tmp/measure"));
        assert_eq!(
            config_directory_from(None, config.clone()),
            Some(PathBuf::from("/Users/someone/.config/launcher"))
        );
        assert_eq!(
            config_directory_from(Some("/tmp/measure".into()), config.clone()),
            moved
        );
        assert_eq!(
            config_directory_from(Some("".into()), config),
            Some(PathBuf::from("/Users/someone/.config/launcher")),
            "set but empty, as `LAUNCHER_CONFIG_DIR= Launcher` leaves it"
        );
        assert_eq!(
            config_directory_from(Some("/tmp/measure".into()), None),
            moved
        );
        assert_eq!(config_directory_from(None, None), None);
    }

    #[test]
    fn query_asks_every_plugin_with_the_trimmed_query() {
        let (mut plugins, _, _) = recorders();
        assert_eq!(
            shown(&mut plugins, "  2 + 3 "),
            [
                ("first".into(), vec!["first 2 + 3 0".to_owned()]),
                ("second".into(), vec!["second 2 + 3 0".to_owned()]),
            ]
        );
        assert!(plugins.query("   ").is_empty());
    }

    /// Records what it's asked, answering every query, even an empty one.
    #[derive(Default)]
    struct Listener(Arc<Mutex<Vec<String>>>);

    impl Plugin for Listener {
        fn name(&self) -> &str {
            "listener"
        }

        fn query(&mut self, query: &str) -> Vec<Item> {
            if let Ok(mut heard) = self.0.lock() {
                heard.push(format!("query {query:?}"));
            }
            vec![Item::notice(query, "", Icon::Calculator, 50)]
        }

        fn shown(&mut self) {
            if let Ok(mut heard) = self.0.lock() {
                heard.push("shown".into());
            }
        }

        fn hidden(&mut self) {
            if let Ok(mut heard) = self.0.lock() {
                heard.push("hidden".into());
            }
        }
    }

    #[test]
    fn an_empty_query_reaches_plugins_but_shows_nothing() {
        let listener = Listener::default();
        let heard = listener.0.clone();
        let mut plugins = Plugins::new(vec![Box::new(listener)]);
        plugins.shown();
        assert!(plugins.query("  ").is_empty());
        plugins.hidden();
        assert!(
            heard
                .lock()
                .is_ok_and(|heard| *heard == ["shown", "query \"\"", "hidden"])
        );
    }

    #[test]
    fn groups_are_ordered_by_their_best_item() {
        let mut plugins = Plugins::new(vec![
            Box::new(Recorder::new("calculator", &[60])),
            Box::new(Recorder::new("silent", &[])),
            Box::new(Recorder::new("apps", &[40, 90, 20])),
            Box::new(Recorder::new("tied", &[90])),
        ]);
        let order: Vec<(String, Vec<String>)> = shown(&mut plugins, "q");
        assert_eq!(
            order,
            [
                (
                    "apps".into(),
                    vec!["apps q 0".to_owned(), "apps q 1".into(), "apps q 2".into()]
                ),
                ("tied".into(), vec!["tied q 0".to_owned()]),
                ("calculator".into(), vec!["calculator q 0".to_owned()]),
            ],
            "a plugin's own order stands, ties keep the plugins' order, and empty groups go"
        );
    }

    #[test]
    fn ran_reaches_only_the_producing_plugin() {
        let (mut plugins, first, second) = recorders();
        let groups = plugins.query("anything");
        let Some((group, item)) = groups
            .get(1)
            .and_then(|group| Some((group, group.items.first()?)))
        else {
            panic!("expected a second group with an item, got {}", groups.len());
        };
        plugins.ran(group.plugin, "", &item.action);
        assert!(first.lock().is_ok_and(|ran| ran.is_empty()));
        assert!(
            second
                .lock()
                .is_ok_and(|ran| *ran == [Action::Copy("second".into())])
        );
    }

    /// Answers with one item that runs `action`, and offers `more` in its menu, then a copy of
    /// the query it was asked with.
    struct Offering {
        action: Action,
        more: Vec<Action>,
    }

    impl Plugin for Offering {
        fn name(&self) -> &str {
            "offering"
        }

        fn query(&mut self, _query: &str) -> Vec<Item> {
            vec![Item {
                action: self.action.clone(),
                ..Item::notice("offered", "", Icon::Calculator, 50)
            }]
        }

        fn actions(&mut self, query: &str, _item: &Item) -> Vec<Action> {
            let mut more = self.more.clone();
            more.push(Action::Copy(query.into()));
            more
        }
    }

    /// The menu of the item `Offering` makes with `action` and `more`.
    fn menu(action: Action, more: &[Action]) -> Vec<Action> {
        let offering = Offering {
            action,
            more: more.to_vec(),
        };
        let mut plugins = Plugins::new(vec![Box::new(offering)]);
        let groups = plugins.query("a");
        let Some((group, item)) = groups
            .first()
            .and_then(|group| Some((group, group.items.first()?)))
        else {
            panic!("expected an item, got {} groups", groups.len());
        };
        plugins.actions(group.plugin, " query ", item)
    }

    #[test]
    fn a_files_menu_reveals_and_copies_it_before_the_plugins_own_actions() {
        let app = PathBuf::from("/Applications/Safari.app");
        let path = || Action::Copy("/Applications/Safari.app".into());
        assert_eq!(
            menu(
                Action::Open(app.clone()),
                &[path(), Action::Nothing, Action::Copy("Safari".into())]
            ),
            [
                Action::Open(app.clone()),
                Action::Reveal(app),
                path(),
                Action::Copy("Safari".into()),
                Action::Copy("query".into()),
            ],
            "without repeats or Nothing; the plugin hears the trimmed query"
        );
    }

    #[test]
    fn a_web_addresss_menu_copies_it() {
        let url = "https://kagi.com/search?q=rust";
        assert_eq!(
            menu(Action::OpenUrl(url.into()), &[]),
            [
                Action::OpenUrl(url.into()),
                Action::Copy(url.into()),
                Action::Copy("query".into()),
            ]
        );
    }

    #[test]
    fn copied_text_can_be_pasted_and_pasted_text_copied() {
        let text = || "5".to_string();
        assert_eq!(
            menu(Action::Copy(text()), &[]),
            [
                Action::Copy(text()),
                Action::Paste(text()),
                Action::Copy("query".into()),
            ]
        );
        assert_eq!(
            menu(Action::Paste(text()), &[]),
            [
                Action::Paste(text()),
                Action::Copy(text()),
                Action::Copy("query".into()),
            ]
        );
    }

    #[test]
    fn an_item_with_nothing_to_run_has_no_menu() {
        assert_eq!(menu(Action::Nothing, &[Action::Copy("more".into())]), []);
    }

    #[test]
    fn a_plugin_that_panics_building_a_menu_leaves_the_items_own_actions() {
        let mut plugins = Plugins::new(vec![Box::new(Panicking)]);
        let item = Item {
            action: Action::Copy("5".into()),
            ..Item::notice("5", "", Icon::Calculator, 50)
        };
        assert_eq!(
            plugins.actions(PluginId(0), "2 + 3", &item),
            [Action::Copy("5".into()), Action::Paste("5".into())]
        );
        assert!(plugins.crashed(0));
    }

    /// Answers with an item whose title, subtitle and copied text are all `text`.
    struct Echo(&'static str);

    impl Plugin for Echo {
        fn name(&self) -> &str {
            "echo"
        }

        fn query(&mut self, _query: &str) -> Vec<Item> {
            vec![Item {
                title: self.0.into(),
                subtitle: self.0.into(),
                icon: Icon::Calculator,
                action: Action::Copy(self.0.into()),
                has_detail: false,
                relevance: 50,
            }]
        }
    }

    /// One group per plugin, each item titled with its own name. A plugin keeps its id
    /// whichever order the groups come in, as in `Plugins`.
    fn groups(plugins: &[(&'static str, &[&str])]) -> Vec<Group> {
        plugins
            .iter()
            .map(|(name, titles)| Group {
                plugin: PluginId(
                    ["Calculator", "Apps"]
                        .iter()
                        .position(|place| place == name)
                        .unwrap_or(2),
                ),
                name: (*name).into(),
                items: titles
                    .iter()
                    .map(|title| Item::notice(title, "", Icon::Calculator, 50))
                    .collect(),
            })
            .collect()
    }

    #[test]
    fn a_new_query_picks_the_top_result() {
        let mut selection = Selection::default();
        assert_eq!(
            selection.show("pi", &groups(&[("Calculator", &["3.14"])])),
            0
        );
        selection.down();
        let apps = groups(&[("Apps", &["Pixelmator", "Pi-hole"])]);
        assert_eq!(selection.show("pix", &apps), 0);
    }

    /// As when the calculator answered `pi` before the apps loaded, and apps rank above it.
    #[test]
    fn a_refresh_picks_the_new_top_result_until_the_selection_moves() {
        let mut selection = Selection::default();
        selection.show("pi", &groups(&[("Calculator", &["3.14"])]));
        let loaded = groups(&[
            ("Apps", &["Raspberry Pi Imager"]),
            ("Calculator", &["3.14"]),
        ]);
        assert_eq!(selection.show("pi", &loaded), 0);
    }

    #[test]
    fn a_moved_selection_follows_its_item_across_refreshes() {
        let mut selection = Selection::default();
        selection.show("ma", &groups(&[("Apps", &["Mail", "Maps"])]));
        assert_eq!(selection.down(), 1);
        let more = groups(&[("Calculator", &["ma"]), ("Apps", &["Mail", "Maps"])]);
        assert_eq!(selection.show("ma", &more), 2, "Maps, below the new row");
        assert_eq!(
            selection.show("ma", &more),
            2,
            "and still after another refresh"
        );
        let gone = groups(&[("Apps", &["Mail"])]);
        assert_eq!(
            selection.show("ma", &gone),
            0,
            "the top result once Maps goes"
        );
        let back = groups(&[("Apps", &["Mail", "Maps"])]);
        assert_eq!(selection.show("ma", &back), 0, "which isn't a move");
    }

    /// Typing that gives the same query again, as pasting it over itself, is no new query.
    #[test]
    fn the_same_query_again_keeps_a_moved_selection() {
        let mut selection = Selection::default();
        let apps = groups(&[("Apps", &["Mail", "Maps"])]);
        selection.show("ma", &apps);
        selection.down();
        assert_eq!(selection.show("ma", &apps), 1);
    }

    #[test]
    fn picking_an_item_counts_as_moving() {
        let mut selection = Selection::default();
        let apps = groups(&[("Apps", &["Mail", "Maps"])]);
        selection.show("ma", &apps);
        assert_eq!(selection.pick(1), 1);
        assert_eq!(selection.pick(5), 1, "past the items, nothing changes");
        assert_eq!(selection.show("ma", &apps), 1);
        assert_eq!(
            selection.show("map", &apps),
            0,
            "a new query starts at the top"
        );
    }

    #[test]
    fn up_and_down_wrap_across_groups() {
        let mut selection = Selection::default();
        selection.show(
            "e",
            &groups(&[("Calculator", &["e"]), ("Apps", &["Mail", "Notes"])]),
        );
        assert_eq!(
            selection.up(),
            2,
            "from the first to the last, past the headers"
        );
        assert_eq!(selection.down(), 0);
        assert_eq!(selection.down(), 1, "into the next group");
        selection.show("", &[]);
        assert_eq!(
            (selection.up(), selection.down()),
            (0, 0),
            "nothing to move through"
        );
    }

    /// `group`'s `index`th item with `action`, as the shell hands it back on ↵ or from ⌘K.
    fn chosen(group: &Group, index: usize, action: Action) -> (PluginId, Item) {
        let Some(item) = group.items.get(index) else {
            panic!("no item {index}");
        };
        (
            group.plugin,
            Item {
                action,
                ..item.clone()
            },
        )
    }

    fn restart() -> Action {
        asking("Restart now?", "restart")
    }

    /// Invokes `id` once the user confirms `prompt`.
    fn asking(prompt: &str, id: &str) -> Action {
        Action::Confirm {
            prompt: prompt.into(),
            action: Box::new(Action::Invoke {
                id: id.into(),
                title: "Run".into(),
            }),
        }
    }

    #[test]
    fn a_second_return_on_the_same_action_within_the_window_confirms_it() {
        let mut selection = Selection::default();
        let system = groups(&[("System", &["Restart", "Shut Down"])]);
        selection.show("re", &system);
        let (plugin, restarting) = chosen(&system[0], 0, restart());
        let start = Instant::now();
        assert!(!selection.confirm(plugin, &restarting, start), "arms it");
        assert_eq!(
            selection.confirming(start + Duration::from_secs(1)),
            Some((plugin, &restarting, Duration::from_secs(2))),
            "the picked row asks, for what's left of the window"
        );
        assert!(selection.confirm(plugin, &restarting, start + Duration::from_secs(2)));
        assert_eq!(
            selection.confirming(start + Duration::from_secs(2)),
            None,
            "and is done asking"
        );
    }

    #[test]
    fn a_return_after_the_window_asks_again() {
        let mut selection = Selection::default();
        let system = groups(&[("System", &["Restart"])]);
        selection.show("re", &system);
        let (plugin, restarting) = chosen(&system[0], 0, restart());
        let start = Instant::now();
        selection.confirm(plugin, &restarting, start);
        let late = start + CONFIRM_WINDOW;
        assert_eq!(selection.confirming(late), None);
        assert!(!selection.confirm(plugin, &restarting, late));
        assert!(selection.confirm(plugin, &restarting, late + Duration::from_secs(1)));
    }

    #[test]
    fn typing_moving_or_hiding_cancels_a_confirmation() {
        let system = groups(&[("System", &["Restart", "Shut Down"])]);
        let (plugin, restarting) = chosen(&system[0], 0, restart());
        let now = Instant::now();
        let cancelled_by = |cancel: &dyn Fn(&mut Selection)| {
            let mut selection = Selection::default();
            selection.show("re", &system);
            selection.confirm(plugin, &restarting, now);
            cancel(&mut selection);
            selection.show("re", &system);
            selection.confirming(now).is_none() && !selection.confirm(plugin, &restarting, now)
        };
        assert!(cancelled_by(&|selection| {
            selection.show("res", &system);
        }));
        assert!(cancelled_by(&|selection| {
            selection.down();
            selection.up();
        }));
        assert!(cancelled_by(&|selection| {
            selection.pick(1);
        }));
        assert!(cancelled_by(&Selection::hidden));
        assert!(
            !cancelled_by(&|selection| {
                selection.pick(0);
            }),
            "pointing at the row it's on isn't a move"
        );
    }

    #[test]
    fn a_confirmation_follows_its_item_across_refreshes_until_it_goes() {
        let mut selection = Selection::default();
        let system = groups(&[("System", &["Restart", "Shut Down"])]);
        selection.show("re", &system);
        let (plugin, shutting_down) = chosen(&system[0], 1, restart());
        selection.pick(1);
        let now = Instant::now();
        selection.confirm(plugin, &shutting_down, now);
        let more = groups(&[("System", &["Lock", "Restart", "Shut Down"])]);
        assert_eq!(selection.show("re", &more), 2);
        assert!(selection.confirming(now).is_some(), "still on Shut Down");
        let gone = groups(&[("System", &["Restart"])]);
        selection.show("re", &gone);
        selection.show("re", &more);
        assert_eq!(selection.confirming(now), None, "and over once it went");
    }

    /// As when ↵ armed the row's own action and ⌘K then chose another that needs confirming.
    #[test]
    fn another_action_on_the_same_item_asks_for_itself() {
        let mut selection = Selection::default();
        let apps = groups(&[("Apps", &["Safari"])]);
        selection.show("sa", &apps);
        let (plugin, quitting) = chosen(&apps[0], 0, asking("Quit Safari?", "quit"));
        let (_, force_quitting) = chosen(&apps[0], 0, asking("Force quit Safari?", "force"));
        let now = Instant::now();
        selection.confirm(plugin, &quitting, now);
        assert!(!selection.confirm(plugin, &force_quitting, now));
        assert_eq!(
            selection.confirming(now).map(|(_, item, _)| item),
            Some(&force_quitting)
        );
        assert!(selection.confirm(plugin, &force_quitting, now));
    }

    #[test]
    fn a_confirmed_items_menu_offers_its_text_without_confirming() {
        let copy = Action::Confirm {
            prompt: "Copy the key?".into(),
            action: Box::new(Action::Copy("secret".into())),
        };
        assert_eq!(
            menu(copy.clone(), &[]),
            [
                copy,
                Action::Paste("secret".into()),
                Action::Copy("query".into())
            ]
        );
    }

    #[test]
    fn fallbacks_show_in_their_order_under_their_plugins() {
        let (mut plugins, _, _) = recorders();
        let fallback = |place, id: &str| Fallback {
            place,
            id: id.into(),
        };
        let fallbacks = [
            fallback(1, "web"),
            fallback(1, "none"),
            fallback(1, "docs"),
            fallback(0, "web"),
            fallback(1, "maps"),
            fallback(7, "gone"),
        ];
        assert_eq!(
            titles(plugins.fallbacks(" rust\n", &fallbacks)),
            [
                (
                    "second".into(),
                    vec!["second web rust".to_owned(), "second docs rust".into()]
                ),
                ("first".into(), vec!["first web rust".to_owned()]),
                ("second".into(), vec!["second maps rust".to_owned()]),
            ]
        );
        assert!(plugins.fallbacks(" ", &fallbacks).is_empty());
    }

    #[test]
    fn titles_and_subtitles_show_on_one_line() {
        let text = "\na\nb\r\n\tc\u{2028}\u{2029}d  e \t";
        let mut plugins = Plugins::new(vec![Box::new(Echo(text))]);
        let items: Vec<(String, String, Action)> = plugins
            .query("anything")
            .into_iter()
            .flat_map(|group| group.items)
            .map(|item| (item.title, item.subtitle, item.action))
            .collect();
        assert_eq!(
            items,
            [(
                "a b c d  e ".into(),
                "a b c d  e ".into(),
                Action::Copy(text.into())
            )],
            "each run of control characters is one space, spaces stay, and the copy is exact"
        );
    }

    #[test]
    fn emptying_a_place_keeps_the_others_ids() {
        let (mut plugins, _, second) = recorders();
        let groups = plugins.query("anything");
        plugins.turn_off(0);
        assert_eq!(
            shown(&mut plugins, "again"),
            [("second".into(), vec!["second again 0".to_owned()])]
        );
        for group in &groups {
            for item in &group.items {
                plugins.ran(group.plugin, "", &item.action);
            }
        }
        assert!(
            second
                .lock()
                .is_ok_and(|ran| *ran == [Action::Copy("second".into())])
        );
    }

    fn hotkey(key: Key, modifiers: &str) -> Hotkey {
        Hotkey {
            key,
            control: modifiers.contains('⌃'),
            option: modifiers.contains('⌥'),
            command: modifiers.contains('⌘'),
            shift: modifiers.contains('⇧'),
        }
    }

    #[test]
    fn hotkeys_parse_modifiers_in_any_order() {
        assert_eq!("ctrl+alt+left".parse(), Ok(hotkey(Key::Left, "⌃⌥")));
        assert_eq!("cmd+opt+ctrl+right".parse(), Ok(hotkey(Key::Right, "⌃⌥⌘")));
        assert_eq!("shift+cmd+k".parse(), Ok(hotkey(Key::Character('k'), "⇧⌘")));
        assert_eq!("alt+space".parse(), Ok(hotkey(Key::Space, "⌥")));
        assert_eq!("ctrl+alt+7".parse(), Ok(hotkey(Key::Character('7'), "⌃⌥")));
    }

    #[test]
    fn every_named_key_and_modifier_parses() {
        for key in Key::NAMED {
            assert_eq!(format!("ctrl+{key}").parse(), Ok(hotkey(key, "⌃")));
        }
        // Shift alone takes over typing; `hotkey_errors_say_what_is_wrong` covers it.
        for modifier in Hotkey::MODIFIERS
            .iter()
            .filter(|&&modifier| modifier != "shift")
        {
            let modified = format!("{modifier}+x").parse::<Hotkey>();
            assert!(modified.is_ok(), "{modifier}: {modified:?}");
        }
    }

    #[test]
    fn hotkeys_print_as_they_parse() {
        let command = Hotkey::COMMAND;
        for text in [
            "ctrl+alt+left".to_owned(),
            format!("ctrl+alt+shift+{command}+return"),
            "alt+space".into(),
            format!("{command}+9"),
        ] {
            assert_eq!(
                text.parse::<Hotkey>().map(|hotkey| hotkey.to_string()),
                Ok(text)
            );
        }
        assert_eq!(
            "opt+cmd+ctrl+d"
                .parse::<Hotkey>()
                .map(|hotkey| hotkey.to_string()),
            Ok(format!("ctrl+alt+{command}+d"))
        );
    }

    #[test]
    fn hotkey_errors_say_what_is_wrong() {
        let error = |text: &str| text.parse::<Hotkey>().err().unwrap_or_default();
        assert_eq!(
            error("ctrl+alt+lft"),
            "unknown key `lft` in `ctrl+alt+lft`: use a letter, a digit or left, right, up, down, return, delete, space"
        );
        assert_eq!(
            error("ctrl+alt+K"),
            "unknown key `K` in `ctrl+alt+K`: use a letter, a digit or left, right, up, down, return, delete, space"
        );
        assert_eq!(
            error("control+x"),
            "unknown modifier `control` in `control+x`: use ctrl, alt, opt, cmd, meta, shift"
        );
        assert_eq!(
            error("ctrl+alt"),
            "`ctrl+alt` has no key after its modifiers"
        );
        assert_eq!(error("ctrl+"), "`ctrl+` has no key after its modifiers");
        assert_eq!(error(""), "`` has no key after its modifiers");
        assert_eq!(error("alt+opt+x"), "`alt+opt+x` names a modifier twice");
        assert_eq!(
            error("shift+x"),
            format!(
                "`shift+x` needs ctrl, alt or {}, so it doesn't take over typing",
                Hotkey::COMMAND
            )
        );
        assert_eq!(
            error("left"),
            format!(
                "`left` needs ctrl, alt or {}, so it doesn't take over typing",
                Hotkey::COMMAND
            )
        );
        assert!("ctrl + x".parse::<Hotkey>().is_err());
    }

    /// The shell may point stderr at a log file, where a write fails on a full disk. Runs itself
    /// again with stderr on a pipe nobody reads, since macOS has no `/dev/full`.
    #[test]
    fn logging_survives_a_failed_write() -> Result<(), Box<dyn std::error::Error>> {
        let (reader, writer) = std::io::pipe()?;
        drop(reader);
        if run_test_again("tests::logging_survives_a_failed_write", writer.into())?.is_none() {
            log!("nobody reads this");
        }
        Ok(())
    }

    /// Runs itself again with stderr on a pipe, to read what's logged.
    #[test]
    fn a_panic_logs_where_it_happened_but_not_its_message() -> Result<(), Box<dyn std::error::Error>>
    {
        let Some(again) = run_test_again(
            "tests::a_panic_logs_where_it_happened_but_not_its_message",
            std::process::Stdio::piped(),
        )?
        else {
            log_panics_without_their_messages();
            let caught =
                std::panic::catch_unwind(|| panic!("can't read eyJhbGciOiJIUzI1NiJ9.secret"));
            assert!(caught.is_err());
            return Ok(());
        };
        let logged = String::from_utf8(again.stderr)?;
        assert!(!logged.contains("secret"), "{logged}");
        assert!(
            logged.contains("panicked at crates/launcher-core/src/core.rs:"),
            "{logged}"
        );
        Ok(())
    }
}
