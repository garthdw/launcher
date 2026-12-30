//! JSON Lines v1 wire types exchanged between Launcher and an external plugin.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

use launcher_core::markdown::web_address;
use launcher_core::{Action, Format, Icon, Item, Section, Setting, SettingValue, log};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use zeroize::Zeroize;

pub const PROTOCOL_VERSION: u32 = 1;
const DEFAULT_RELEVANCE: u8 = 80;
/// The shell reads an icon's image each time it draws its row, on the UI thread.
const MAX_IMAGE_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Request {
    pub v: u32,
    pub id: u64,
    pub method: Method,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contribution: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<Context>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Query,
    Invoke,
    Cancel,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Context {
    pub platform: String,
    /// Every setting the manifest declares, at the value `config.toml` gives it or its default;
    /// a secret is null until `set_secret`, just before the request is sent.
    #[serde(default)]
    pub settings: Map<String, Value>,
    /// A folder of the plugin's own to keep data in, which exists by the time it's sent.
    pub data_directory: PathBuf,
}

/// Leaves the settings' values out, since some may be secrets.
impl fmt::Debug for Context {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter
            .debug_struct("Context")
            .field("platform", &self.platform)
            .field("settings", &self.settings.keys().collect::<Vec<_>>())
            .field("data_directory", &self.data_directory)
            .finish()
    }
}

impl Context {
    /// The context of a plugin that declares `declared` and has `set` in `config.toml`. A value
    /// that no longer fits a changed declaration gives way to its default.
    pub fn new(
        declared: &[Setting],
        set: &BTreeMap<String, SettingValue>,
        data_directory: PathBuf,
    ) -> Self {
        let platform = if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        };
        let settings = declared
            .iter()
            .map(|setting| {
                let value = setting.value_or_default(set.get(&setting.key).cloned());
                (setting.key.clone(), value.map_or(Value::Null, json_value))
            })
            .collect();
        Self {
            platform: platform.into(),
            settings,
            data_directory,
        }
    }

    pub fn set_secret(&mut self, key: &str, secret: String) {
        self.settings.insert(key.to_owned(), secret.into());
    }

    /// Overwrites secret strings with zeroes before dropping them.
    pub fn clear_secrets(&mut self, declared: &[Setting]) {
        for setting in declared {
            if setting.is_secret()
                && let Some(Value::String(mut secret)) =
                    self.settings.insert(setting.key.clone(), Value::Null)
            {
                secret.zeroize();
            }
        }
    }
}

/// As a plugin's requests and the config file's schema write it.
pub fn json_value(value: SettingValue) -> Value {
    match value {
        SettingValue::Bool(value) => value.into(),
        SettingValue::String(value) => value.into(),
        SettingValue::Integer(value) => value.into(),
        SettingValue::List(values) => values.into(),
    }
}

impl Request {
    pub fn query(
        id: u64,
        contribution: impl Into<String>,
        query: impl Into<String>,
        context: Context,
    ) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            method: Method::Query,
            contribution: Some(contribution.into()),
            query: Some(query.into()),
            arg: None,
            data: None,
            context: Some(context),
        }
    }

    pub fn invoke(
        id: u64,
        contribution: impl Into<String>,
        arg: Option<String>,
        data: Option<Value>,
        context: Context,
    ) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            method: Method::Invoke,
            contribution: Some(contribution.into()),
            query: None,
            arg,
            data,
            context: Some(context),
        }
    }

    pub fn cancel(id: u64) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            method: Method::Cancel,
            contribution: None,
            query: None,
            arg: None,
            data: None,
            context: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Response {
    pub id: u64,
    #[serde(default)]
    pub items: Option<Vec<WireItem>>,
    /// An `invoke`'s answer: the action to run, or with `detail`, ↵'s on the detail's row.
    #[serde(default)]
    pub action: Option<ItemAction>,
    /// An `invoke`'s answer: sections the shell opens in the detail of the row it ran from.
    #[serde(default)]
    pub detail: Option<Vec<WireSection>>,
    /// With `detail`, the menu of the detail's row, and the data its invocations send.
    #[serde(default)]
    pub actions: Vec<ItemAction>,
    #[serde(default)]
    pub data: Option<Value>,
    #[serde(default)]
    pub error: Option<String>,
    /// More answers to the request follow, each replacing this one.
    #[serde(default)]
    pub partial: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct WireItem {
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub icon: Option<WireIcon>,
    #[serde(default = "default_relevance")]
    pub relevance: u8,
    #[serde(default)]
    pub action: ItemAction,
    #[serde(default)]
    pub actions: Vec<ItemAction>,
    #[serde(default)]
    pub detail: Vec<WireSection>,
    #[serde(default)]
    pub data: Option<Value>,
}

fn default_relevance() -> u8 {
    DEFAULT_RELEVANCE
}

/// Names an invocation in an item's menu when the plugin gives it no title.
const RUN: &str = "Run";

/// An item's action, with optional settings beside its key: `"confirm"` asks before it runs,
/// and `"title"` names an invocation in the menu, as in
/// `{"invoke": "force", "title": "Force Quit", "confirm": "Force quit Safari?"}`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemAction {
    pub action: WireAction,
    pub confirm: Option<WireConfirm>,
    pub title: Option<String>,
}

impl<'de> Deserialize<'de> for ItemAction {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut value = Value::deserialize(deserializer)?;
        let mut setting = |key: &str| value.as_object_mut().and_then(|object| object.remove(key));
        let confirm = setting("confirm")
            .map(WireConfirm::deserialize)
            .transpose()
            .map_err(D::Error::custom)?;
        let title = setting("title")
            .map(String::deserialize)
            .transpose()
            .map_err(D::Error::custom)?;
        let action = WireAction::deserialize(value).map_err(D::Error::custom)?;
        Ok(Self {
            action,
            confirm,
            title,
        })
    }
}

impl ItemAction {
    /// The action of the item titled `title`; see `WireAction::into_core`. A title for any
    /// action but an invocation goes unused: the menu names those by what they do.
    pub fn into_core(self, may_paste: bool, title: &str) -> Action {
        let mut action = self.action.into_core(may_paste);
        if let (Action::Invoke { title: named, .. }, Some(name)) = (&mut action, self.title) {
            *named = name.into();
        }
        match &self.confirm {
            Some(confirm) => confirm.ask(title, action),
            None => action,
        }
    }
}

/// Whether an action asks before it runs: `true` shows the item's title meanwhile, text shows
/// itself.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum WireConfirm {
    Asks(bool),
    Prompt(String),
}

impl WireConfirm {
    /// `action`, asking first if this says to, on an item titled `title`.
    pub fn ask(&self, title: &str, action: Action) -> Action {
        let prompt = match self {
            Self::Asks(false) => return action,
            Self::Asks(true) => title,
            Self::Prompt(prompt) => prompt,
        };
        let prompt = prompt.to_owned();
        Action::Confirm {
            prompt,
            action: Box::new(action),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WireAction {
    Copy(String),
    Paste(String),
    Open(PathBuf),
    Reveal(PathBuf),
    OpenUrl(String),
    Fill(String),
    Invoke(String),
    #[default]
    Nothing,
}

impl WireAction {
    /// A plugin without the `paste` permission gets its text copied instead.
    pub fn into_core(self, may_paste: bool) -> Action {
        match self {
            Self::Copy(text) => Action::Copy(text),
            Self::Paste(text) if may_paste => Action::Paste(text),
            Self::Paste(text) => Action::Copy(text),
            Self::Open(path) => Action::Open(path),
            Self::Reveal(path) => Action::Reveal(path),
            Self::OpenUrl(url) => match web_address(&url) {
                Some(url) => Action::OpenUrl(url),
                None => {
                    let scheme = url.split_once(':').map_or("unknown", |(scheme, _)| scheme);
                    log!("ignoring open_url with disallowed scheme `{scheme}`");
                    Action::Nothing
                }
            },
            Self::Fill(text) => Action::Fill(text),
            Self::Invoke(contribution) => Action::Invoke {
                id: contribution.into(),
                title: RUN.into(),
            },
            Self::Nothing => Action::Nothing,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(
    untagged,
    expecting = "expected an icon's name, such as \"search\", or a table with `image`, `file` or `colour`"
)]
pub enum WireIcon {
    Image(WireImage),
    Kind(WireIconKind),
}

/// An image file drawn as itself, as in `{"image": "icons/repo.svg", "template": true}`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WireImage {
    /// Relative to the plugin's folder; an item's may also be absolute.
    image: PathBuf,
    /// Whether only its shape counts, tinted as the named icons are.
    #[serde(default)]
    template: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WireIconKind {
    File(PathBuf),
    Calculator,
    Token,
    Clock,
    Search,
    Warning,
    Code,
    Plugin,
    /// Hex colour such as `#ff8800` or `#ff8800cc`.
    Colour(String),
}

impl WireIcon {
    /// The icon of the plugin in `directory`, or the plugin icon for an image that can't be used.
    pub fn to_core(&self, directory: &Path) -> Icon {
        match self {
            Self::Image(image) => image.to_core(directory).unwrap_or(Icon::Plugin),
            Self::Kind(kind) => kind.to_core(),
        }
    }

    /// Checks that an image is one the plugin can ship, as a manifest's must be.
    pub fn check_shipped(&self) -> Result<(), String> {
        let Self::Image(WireImage { image, .. }) = self else {
            return Ok(());
        };
        if !image
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
        {
            return Err(format!(
                "icon image `{}` must be inside the plugin's folder",
                image.display()
            ));
        }
        if !is_png_or_svg(image) {
            return Err(format!(
                "icon image `{}` must be a .png or .svg file",
                image.display()
            ));
        }
        Ok(())
    }
}

impl WireImage {
    fn to_core(&self, directory: &Path) -> Option<Icon> {
        let path = directory.join(&self.image);
        let metadata = fs::metadata(&path).ok()?;
        let usable =
            is_png_or_svg(&path) && metadata.is_file() && metadata.len() <= MAX_IMAGE_BYTES;
        let icon = if self.template {
            Icon::Template
        } else {
            Icon::Image
        };
        usable.then(|| icon(path.into()))
    }
}

fn is_png_or_svg(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("png") || extension.eq_ignore_ascii_case("svg")
    })
}

impl WireIconKind {
    fn to_core(&self) -> Icon {
        match self {
            Self::File(path) => Icon::File(path.clone()),
            Self::Calculator => Icon::Calculator,
            Self::Token => Icon::Token,
            Self::Clock => Icon::Clock,
            Self::Search => Icon::Search,
            Self::Warning => Icon::Warning,
            Self::Code => Icon::Code,
            Self::Plugin => Icon::Plugin,
            Self::Colour(hex) => parse_hex_colour(hex).unwrap_or(Icon::Plugin),
        }
    }
}

fn parse_hex_colour(hex: &str) -> Option<Icon> {
    let digits = hex.strip_prefix('#').unwrap_or(hex);
    let (red, green, blue, alpha) = match digits.len() {
        6 => (
            u8::from_str_radix(digits.get(0..2)?, 16).ok()?,
            u8::from_str_radix(digits.get(2..4)?, 16).ok()?,
            u8::from_str_radix(digits.get(4..6)?, 16).ok()?,
            255,
        ),
        8 => (
            u8::from_str_radix(digits.get(0..2)?, 16).ok()?,
            u8::from_str_radix(digits.get(2..4)?, 16).ok()?,
            u8::from_str_radix(digits.get(4..6)?, 16).ok()?,
            u8::from_str_radix(digits.get(6..8)?, 16).ok()?,
        ),
        _ => return None,
    };
    Some(Icon::Colour {
        red,
        green,
        blue,
        alpha,
    })
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct WireSection {
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub format: WireFormat,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WireFormat {
    #[default]
    Mono,
    Markdown,
}

impl WireSection {
    pub fn into_core(self) -> Section {
        Section {
            title: self.title,
            text: self.text,
            format: match self.format {
                WireFormat::Mono => Format::Mono,
                WireFormat::Markdown => Format::Markdown,
            },
        }
    }
}

/// A parsed item from a plugin response, keeping its detail, extra actions, and the data sent
/// back when one of its actions invokes the plugin.
#[derive(Clone, Debug)]
pub struct Row {
    pub item: Item,
    pub detail: Vec<Section>,
    pub actions: Vec<Action>,
    pub data: Option<Value>,
}

impl Row {
    /// The contributions its action and menu entries invoke.
    pub fn invoked(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.item.action)
            .chain(&self.actions)
            .filter_map(|action| match action.confirmed() {
                Action::Invoke { id, .. } => Some(&**id),
                _ => None,
            })
    }
}

impl WireItem {
    /// The row of the plugin in `directory`, with `default_icon` if it names none.
    pub fn into_row(self, default_icon: &Icon, directory: &Path, may_paste: bool) -> Row {
        let icon = self
            .icon
            .as_ref()
            .map_or_else(|| default_icon.clone(), |icon| icon.to_core(directory));
        let detail: Vec<Section> = self
            .detail
            .into_iter()
            .map(WireSection::into_core)
            .collect();
        let actions: Vec<Action> = self
            .actions
            .into_iter()
            .map(|action| action.into_core(may_paste, &self.title))
            .collect();
        let item = Item {
            action: self.action.into_core(may_paste, &self.title),
            title: self.title,
            subtitle: self.subtitle,
            icon,
            has_detail: !detail.is_empty(),
            relevance: self.relevance.min(100),
        };
        Row {
            item,
            detail,
            actions,
            data: self.data,
        }
    }
}

/// Parses a single JSON line from a plugin's stdout, returning `None` for non-response noise.
pub fn parse_response_line(line: &[u8]) -> Option<Response> {
    let trimmed = std::str::from_utf8(line).ok()?.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

#[cfg(test)]
mod tests {
    use launcher_core::SettingKind;

    use super::*;

    #[test]
    fn request_serializes_as_one_json_line() -> Result<(), Box<dyn std::error::Error>> {
        let line = serde_json::to_string(&Request::query(
            1,
            "pr",
            "fix",
            Context::new(&[], &BTreeMap::new(), PathBuf::from("/data/gh")),
        ))?;
        assert!(!line.contains('\n'));
        let decoded: Value = serde_json::from_str(&line)?;
        assert_eq!(decoded["v"], 1);
        assert_eq!(decoded["id"], 1);
        assert_eq!(decoded["method"], "query");
        assert_eq!(decoded["contribution"], "pr");
        assert_eq!(decoded["query"], "fix");
        assert_eq!(decoded["context"]["data_directory"], "/data/gh");
        Ok(())
    }

    #[test]
    fn parses_items_actions_icons_and_skips_noise() {
        assert_eq!(parse_response_line(b"hello from shell\n"), None);
        let line = br##"{"id":7,"items":[{"title":"PR #1","subtitle":"repo","icon":{"colour":"#ff8800"},"relevance":120,"action":{"open_url":"https://example.com"},"actions":[{"copy":"https://example.com"}],"detail":[{"title":"Body","format":"markdown","text":"hi"}],"data":{"n":1}}]}"##;
        let response = parse_response_line(line);
        let Some(response) = response else {
            panic!("expected response");
        };
        assert_eq!(response.id, 7);
        let items = response.items.unwrap_or_default();
        assert_eq!(items.len(), 1);
        let row = items[0]
            .clone()
            .into_row(&Icon::Plugin, Path::new(""), false);
        assert_eq!(row.item.relevance, 100);
        assert_eq!(
            row.item.icon,
            Icon::Colour {
                red: 255,
                green: 136,
                blue: 0,
                alpha: 255,
            }
        );
        assert_eq!(
            row.item.action,
            Action::OpenUrl("https://example.com".into())
        );
        assert!(row.item.has_detail);
        assert_eq!(row.detail.len(), 1);
        assert_eq!(row.detail[0].format, Format::Markdown);
        assert_eq!(row.actions, [Action::Copy("https://example.com".into())]);
    }

    #[test]
    fn an_image_that_cant_be_used_gives_way_to_the_plugin_icon()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let elsewhere = tempfile::tempdir()?;
        fs::write(folder.path().join("a.svg"), "<svg/>")?;
        fs::write(folder.path().join("a.txt"), "text")?;
        fs::create_dir(folder.path().join("folder.png"))?;
        let avatar = elsewhere.path().join("avatar.png");
        fs::write(&avatar, "png")?;
        fs::File::create(folder.path().join("large.png"))?.set_len(MAX_IMAGE_BYTES + 1)?;
        let icon = |json: Value| {
            serde_json::from_value::<WireIcon>(json).map(|icon| icon.to_core(folder.path()))
        };
        assert_eq!(
            icon(serde_json::json!({"image": "a.svg", "template": true}))?,
            Icon::Template(folder.path().join("a.svg").into())
        );
        assert_eq!(
            icon(serde_json::json!({"image": avatar}))?,
            Icon::Image(avatar.into()),
            "an item's image may be outside the folder, such as in a cache"
        );
        for unusable in ["missing.png", "a.txt", "folder.png", "large.png"] {
            assert_eq!(
                icon(serde_json::json!({"image": unusable}))?,
                Icon::Plugin,
                "{unusable}"
            );
        }
        Ok(())
    }

    #[test]
    fn a_plugin_without_the_paste_permission_copies_instead() {
        let line = r#"{"id":1,"items":[{"title":"🙂","action":{"paste":"🙂"},"actions":[{"paste":"smile"}]}]}"#;
        let item = parse_response_line(line.as_bytes())
            .and_then(|response| response.items)
            .and_then(|items| items.into_iter().next());
        let Some(item) = item else {
            panic!("expected an item");
        };
        let row = |may_paste| {
            item.clone()
                .into_row(&Icon::Plugin, Path::new(""), may_paste)
        };
        assert_eq!(row(true).item.action, Action::Paste("🙂".into()));
        assert_eq!(row(true).actions, [Action::Paste("smile".into())]);
        assert_eq!(row(false).item.action, Action::Copy("🙂".into()));
        assert_eq!(row(false).actions, [Action::Copy("smile".into())]);
    }

    #[test]
    fn an_action_asks_first_with_confirm_beside_its_key() {
        let line = r#"{"id":1,"items":[{"title":"Safari","action":{"open":"/Applications/Safari.app","confirm":false},"actions":[{"invoke":"quit","confirm":true},{"invoke":"force","confirm":"Force quit Safari?"}]}]}"#;
        let row = parse_response_line(line.as_bytes())
            .and_then(|response| response.items)
            .and_then(|items| items.into_iter().next())
            .map(|item| item.into_row(&Icon::Plugin, Path::new(""), false));
        let Some(row) = row else {
            panic!("expected an item");
        };
        let asking = |prompt: &str, id: &str| Action::Confirm {
            prompt: prompt.into(),
            action: Box::new(Action::Invoke {
                id: id.into(),
                title: RUN.into(),
            }),
        };
        assert_eq!(
            row.item.action,
            Action::Open("/Applications/Safari.app".into())
        );
        assert_eq!(
            row.actions,
            [
                asking("Safari", "quit"),
                asking("Force quit Safari?", "force")
            ],
            "true shows the item's title"
        );
    }

    #[test]
    fn a_request_carries_every_declared_setting_at_its_value_or_default()
    -> Result<(), Box<dyn std::error::Error>> {
        let setting = |key: &str, kind| Setting::new(key, key, "", kind);
        let declared = [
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
            setting("drafts", SettingKind::Bool { default: false }),
            setting("token", SettingKind::Secret { optional: true }),
        ];
        let set = BTreeMap::from([
            ("org".to_owned(), SettingValue::String("acme".into())),
            // Set before the manifest lowered its `max`.
            ("limit".to_owned(), SettingValue::Integer(99)),
            ("gone".to_owned(), SettingValue::Bool(true)),
        ]);
        let request = Request::invoke(
            1,
            "open",
            None,
            None,
            Context::new(&declared, &set, PathBuf::new()),
        );
        let line: Value = serde_json::from_str(&serde_json::to_string(&request)?)?;
        assert_eq!(
            line["context"]["settings"],
            serde_json::json!({"org": "acme", "limit": 10, "drafts": false, "token": null})
        );
        Ok(())
    }

    #[test]
    fn open_url_allows_only_web_and_email_schemes() {
        for allowed in ["https://example.com", "http://example.com", "MAILTO:a@b.c"] {
            assert_eq!(
                WireAction::OpenUrl(allowed.into()).into_core(false),
                Action::OpenUrl(allowed.into())
            );
        }
        for disallowed in ["file:///etc/passwd", "javascript:alert(1)", "custom://open"] {
            assert_eq!(
                WireAction::OpenUrl(disallowed.into()).into_core(false),
                Action::Nothing,
                "{disallowed}"
            );
        }
    }

    #[test]
    fn a_requests_debug_output_leaves_secrets_out() {
        let mut context = Context::new(&[], &BTreeMap::new(), PathBuf::new());
        context.set_secret("token", "hunter2".into());
        let request = Request::query(1, "open", "", context);
        assert!(serde_json::to_string(&request).is_ok_and(|line| line.contains("hunter2")));
        let debug = format!("{request:?}");
        assert!(debug.contains("token"), "{debug}");
        assert!(!debug.contains("hunter2"), "{debug}");
    }

    #[test]
    fn a_confirm_that_isnt_true_false_or_text_is_a_broken_answer() {
        let line =
            br#"{"id":1,"items":[{"title":"Restart","action":{"invoke":"restart","confirm":3}}]}"#;
        assert_eq!(parse_response_line(line), None);
    }
}
