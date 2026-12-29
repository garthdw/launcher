//! The plugins every shell runs and the settings that choose them, so a shell only draws
//! results, registers hotkeys and runs actions.

use std::time::{Duration, Instant};

use launcher_apps::Apps;
use launcher_calc::Calc;
use launcher_config::{Config, DefaultCurrency};
use std::collections::BTreeMap;

use launcher_core::{
    Action, Fallback, Group, Icon, Item, Plugin, PluginId, Plugins, ResultsChanged, Selection,
    cache_directory, config_directory, log, log_panics_without_their_messages, throttle,
};
use launcher_cron::Cron;
use launcher_devtools::DevTools;
use launcher_dictionary::Dictionary;
use launcher_ext::{Discovered, ExternalPlugin, SharedEnv, declared};

mod commands;
mod help;
mod settings;
mod updates;

use commands::Commands;
pub use help::{Shell, help};
use launcher_jwt::Jwt;
use launcher_kagi::Kagi;
use launcher_marketplace::{Marketplace, Notice};
use launcher_system_settings::SystemSettings;
pub use settings::{SettingsForm, SettingsGroup, SettingsSection, settings_sections};
use updates::UpdateCheck;

/// The least time between the shell's redraws for plugins' background work, so streamed answers
/// show smoothly without costing a frame each.
const REDRAW_INTERVAL: Duration = Duration::from_millis(50);

/// Runs the commands every shell shares, such as `config init` and `plugin list`, before the
/// shell starts its UI but after its own commands: `None` without a command, else the exit status.
pub fn run_command(arguments: &[String]) -> Option<i32> {
    launcher_config::run_command(arguments)
        .or_else(|| launcher_secret::run_command(arguments, settings::secret_names))
        .or_else(|| launcher_marketplace::run_command(arguments))
        .or_else(|| refuse_unknown_command(arguments))
}

/// A mistyped command would otherwise start a second copy of the app. An argument with a single
/// dash still starts it, since macOS and Xcode pass some, such as `-AppleLanguages`.
#[expect(
    clippy::disallowed_macros,
    reason = "a command's messages go to its terminal, not the log"
)]
fn refuse_unknown_command(arguments: &[String]) -> Option<i32> {
    let command = arguments.first()?;
    if command.starts_with('-') && !command.starts_with("--") {
        return None;
    }
    eprintln!("unknown command `{command}`; `Launcher --help` lists the commands");
    Some(64)
}

/// The plugins, in the order their results show when equally relevant; each has a place in
/// `Plugins`, empty while it's off.
#[derive(Clone, Copy)]
enum Place {
    /// The launcher's own, always on, so it has no table in the config file.
    Commands,
    Calculator,
    Jwt,
    Cron,
    DevTools,
    Apps,
    SystemSettings,
    Dictionary,
    Kagi,
}

const PLACES: [Place; 9] = [
    Place::Commands,
    Place::Calculator,
    Place::Jwt,
    Place::Cron,
    Place::DevTools,
    Place::Apps,
    Place::SystemSettings,
    Place::Dictionary,
    Place::Kagi,
];

/// Everything a plugin reads from the settings, and all `start` has to go on, so a plugin
/// restarts whenever any of it changes.
#[derive(PartialEq)]
enum PluginSettings {
    Commands,
    Calculator(launcher_config::Calculator),
    Jwt,
    Cron,
    DevTools,
    Apps,
    SystemSettings,
    Dictionary(launcher_config::Dictionary),
    Kagi(launcher_config::Kagi),
}

impl Place {
    /// Starts the plugin `config` turns on in this place, which is `index` in `plugins`, or
    /// empties the place while it's off.
    fn start(self, plugins: &mut Plugins, index: usize, config: &Config, changed: &ResultsChanged) {
        match self.settings(config) {
            Some(settings) => plugins.start(index, self.name(), || settings.start(changed)),
            None => plugins.turn_off(index),
        }
    }

    /// The plugin's `Plugin::name`, for before it has started.
    fn name(self) -> &'static str {
        match self {
            Self::Commands => commands::NAME,
            Self::Calculator => launcher_calc::NAME,
            Self::Jwt => launcher_jwt::NAME,
            Self::Cron => launcher_cron::NAME,
            Self::DevTools => launcher_devtools::NAME,
            Self::Apps => launcher_apps::NAME,
            Self::SystemSettings => launcher_system_settings::NAME,
            Self::Dictionary => launcher_dictionary::NAME,
            Self::Kagi => launcher_kagi::NAME,
        }
    }

    /// The name the settings list the plugin's fallback by, its table's; `None` without one.
    fn fallback(self) -> Option<&'static str> {
        match self {
            Self::Dictionary => Some("dictionary"),
            Self::Kagi => Some("kagi"),
            _ => None,
        }
    }

    /// What the plugin in this place reads from `config`; `None` while it's off.
    fn settings(self, config: &Config) -> Option<PluginSettings> {
        let tables = &config.plugins;
        match self {
            Self::Commands => Some(PluginSettings::Commands),
            Self::Calculator => tables
                .calculator
                .enabled
                .then_some(PluginSettings::Calculator(tables.calculator)),
            Self::Jwt => tables.jwt.enabled.then_some(PluginSettings::Jwt),
            Self::Cron => tables.cron.enabled.then_some(PluginSettings::Cron),
            Self::DevTools => tables.devtools.enabled.then_some(PluginSettings::DevTools),
            Self::Apps => tables.apps.enabled.then_some(PluginSettings::Apps),
            Self::SystemSettings => tables
                .system_settings
                .enabled
                .then_some(PluginSettings::SystemSettings),
            Self::Dictionary => tables
                .dictionary
                .enabled
                .then(|| PluginSettings::Dictionary(tables.dictionary.clone())),
            Self::Kagi => tables
                .kagi
                .enabled
                .then(|| PluginSettings::Kagi(tables.kagi.clone())),
        }
    }

    /// The plugin's table in the config file, `[plugins.<key>]`, with what the plugin does and
    /// the settings it describes; `None` for one without a table.
    fn section(self) -> Option<SettingsSection> {
        let (key, icon, description, settings) = match self {
            Self::Commands => return None,
            Self::Calculator => (
                "calculator",
                Icon::Calculator,
                "Arithmetic, units and currencies.",
                Calc::settings(),
            ),
            Self::Jwt => (
                "jwt",
                Icon::Token,
                "Decodes a pasted JSON Web Token.",
                Jwt::settings(),
            ),
            Self::Cron => (
                "cron",
                Icon::Clock,
                "Says when a cron schedule runs, such as \"0 10 * * *\".",
                Cron::settings(),
            ),
            Self::DevTools => (
                "devtools",
                Icon::Code,
                "Small conversions for developers. Type into the launcher, then ↵ copies a \
                result:\n\
                - `encode hello world`: the text in base64 and URL encoding\n\
                - `decode aGVsbG8=`: base64 or URL-encoded text, decoded\n\
                - `hash hello`: its MD5, SHA-1 and SHA-256; `md5 hello`, `sha1 hello` or \
                `sha256 hello` for one\n\
                - `uuid`: a new v4 and v7 UUID\n\
                - pasted base64 or URL-encoded text: decoded, when it can't be anything else\n\
                - pasted JSON: pretty-printed and minified\n\
                - a pasted colour, such as `#ff8800`: as hex, `rgb()` and `hsl()`",
                DevTools::settings(),
            ),
            Self::Apps => (
                "apps",
                Icon::Apps,
                "Finds and opens apps.",
                Apps::settings(),
            ),
            Self::SystemSettings => (
                "system_settings",
                Icon::SystemSettings,
                "Finds the panes of System Settings and the settings in them.",
                SystemSettings::settings(),
            ),
            Self::Dictionary => (
                "dictionary",
                Icon::Search,
                "Defines words, looked up on this computer:\n\
                - `define serendipity` shows its definition; ↵ copies it, and its detail has every \
                sense, with examples\n\
                - a word that nothing else answers shows its definition too, while `fallbacks` \
                lists `dictionary`\n\
                - macOS uses the dictionaries turned on in its Dictionary app; Linux offers to \
                download Wiktionary in English, 53 MB, the first time",
                Dictionary::settings(),
            ),
            Self::Kagi => (
                "kagi",
                Icon::Search,
                "Searches the web with Kagi, for queries that start with its prefix and a space, \
                such as `k rust`:\n\
                - a row searches kagi.com in the browser; it's offered for any other query that \
                nothing answers too, while `fallbacks` lists `kagi`\n\
                - with an API token, Kagi's results show once typing pauses, at Kagi's price per \
                search\n\
                - the token lives in the system's keychain or wallet: set it in the settings \
                window, or with `launcher secret set kagi.token`",
                Kagi::settings(),
            ),
        };
        Some(SettingsSection::plugin(
            key,
            self.name(),
            icon,
            description,
            settings,
        ))
    }
}

impl PluginSettings {
    /// Starts the plugin, and its background work, which calls `changed` when it may have
    /// changed the results.
    fn start(self, changed: &ResultsChanged) -> Box<dyn Plugin + Send> {
        match self {
            Self::Commands => Box::new(Commands),
            Self::Calculator(settings) => {
                let rates_directory = cache_directory().unwrap_or_else(|| {
                    log!("no home folder, so exchange rates are cached in the temporary folder");
                    std::env::temp_dir()
                });
                let currency = match settings.currency {
                    DefaultCurrency::Auto => launcher_calc::system_currency(),
                    DefaultCurrency::None => None,
                    DefaultCurrency::Code(code) => Some(code),
                };
                Box::new(Calc::start(rates_directory, currency, changed.clone()))
            }
            Self::Jwt => Box::new(Jwt),
            Self::Cron => Box::new(Cron),
            Self::DevTools => Box::new(DevTools),
            Self::Apps => Box::new(Apps::start(changed.clone())),
            Self::SystemSettings => Box::new(SystemSettings::start(changed.clone())),
            Self::Dictionary(settings) => {
                Box::new(Dictionary::new(settings.prefix, changed.clone()))
            }
            Self::Kagi(settings) => Box::new(Kagi::new(
                settings.prefix,
                Duration::from_millis(settings.pause_ms),
                changed.clone(),
            )),
        }
    }
}

/// The plugins and the settings from the config file, kept as the file changes, and which of
/// the results shown is picked.
pub struct Launcher {
    plugins: Plugins,
    selection: Selection,
    config: Config,
    /// Why the config file can't be used; `config` is then the settings from before, or the
    /// defaults.
    config_problem: Option<String>,
    external_problems: Vec<String>,
    /// The fallbacks the settings list, in their order, of the plugins that are on.
    fallbacks: Vec<Fallback>,
    /// The external plugins as they were last started, with `config`.
    found: Found,
    /// Handed to plugins restarted when the settings change.
    results_changed: ResultsChanged,
    update_check: UpdateCheck,
}

impl Launcher {
    /// Starts the plugins the config file turns on, plus any external plugins in
    /// `~/.config/launcher/plugins/`. The files are read again only on `reload`.
    pub fn start(results_changed: ResultsChanged) -> Self {
        log_panics_without_their_messages();
        let results_changed = throttle(results_changed, REDRAW_INTERVAL);
        let (found, loaded) = load(&BTreeMap::new());
        let (config, config_problem) = match loaded {
            Ok(config) => (config, None),
            Err(problem) => (Config::default(), Some(problem)),
        };
        let mut plugins = Plugins::empty(PLACES.len());
        for (index, place) in PLACES.into_iter().enumerate() {
            place.start(&mut plugins, index, &config, &results_changed);
        }
        let (fallbacks, external_problems) =
            start_external_plugins(&mut plugins, found.clone(), &config, &results_changed);
        Self {
            plugins,
            selection: Selection::default(),
            config,
            config_problem,
            external_problems,
            fallbacks,
            found,
            results_changed,
            update_check: UpdateCheck::default(),
        }
    }

    pub fn with(plugins: Plugins, config: Config, results_changed: ResultsChanged) -> Self {
        Self {
            plugins,
            selection: Selection::default(),
            config,
            config_problem: None,
            external_problems: Vec::new(),
            fallbacks: Vec::new(),
            found: Found::default(),
            results_changed,
            update_check: UpdateCheck::default(),
        }
    }

    pub fn plugins(&mut self) -> &mut Plugins {
        &mut self.plugins
    }

    /// The results for `query`, to show, the index of the item picked among them, and whether
    /// any plugin is still loading. When no item has an action and none is loading, the
    /// fallbacks follow: shown only once nothing can still answer, so results arriving later
    /// never replace them.
    pub fn query(&mut self, query: &str) -> (Vec<Group>, usize, bool) {
        if self.update_check.take_finished() {
            self.follow_turned_off();
        }
        let mut groups = self.plugins.query(query);
        let loading = self.plugins.loading();
        let answered = groups
            .iter()
            .flat_map(|group| &group.items)
            .any(|item| item.action != Action::Nothing);
        if !answered && !loading {
            groups.extend(self.plugins.fallbacks(query, &self.fallbacks));
        }
        let picked = self.selection.show(query, &groups);
        (groups, picked, loading)
    }

    /// `query` up to the end of the keyword that sends it to a plugin, for the shell to colour;
    /// empty without one.
    pub fn keyword<'a>(&mut self, query: &'a str) -> &'a str {
        self.plugins.keyword(query)
    }

    /// Picks the item an `invoke` answered with a detail for, once, if `query` showed it last;
    /// returns its index, for the shell to open its detail.
    pub fn take_detail(&mut self) -> Option<usize> {
        let (plugin, item) = self.plugins.take_detail()?;
        self.selection.pick_item(plugin, &item)
    }

    /// The user pointed at the `index`th item shown or opened its detail; returns the item
    /// picked.
    pub fn pick(&mut self, index: usize) -> usize {
        self.selection.pick(index)
    }

    /// ↑, wrapping to the last item; returns the item picked.
    pub fn up(&mut self) -> usize {
        self.selection.up()
    }

    /// ↓, wrapping to the first item; returns the item picked.
    pub fn down(&mut self) -> usize {
        self.selection.down()
    }

    /// ↵ on `item`, from `plugin`, whose action needs confirming: true when it's the second ↵
    /// on that action in time, so it runs now; see `Selection::confirm`.
    pub fn confirm(&mut self, plugin: PluginId, item: &Item) -> bool {
        self.selection.confirm(plugin, item, Instant::now())
    }

    /// The picked item, with the action waiting for its second ↵ as its own, and how long it
    /// waits yet.
    pub fn confirming(&self) -> Option<(PluginId, &Item, Duration)> {
        self.selection.confirming(Instant::now())
    }

    /// The shell hid the panel, or is about to run an item's action.
    /// Plugins drop work for the query shown, so its results are asked for again when the panel
    /// comes back.
    pub fn hidden(&mut self) {
        self.selection.hidden();
        self.plugins.hidden();
        (self.results_changed)();
    }

    /// What the empty panel says about the plugins installed: that some have updates, or were
    /// turned off because their version was revoked. Asking also looks for updates, at most every
    /// three hours.
    pub fn plugin_notice(&mut self) -> Option<Notice> {
        // The settings window and the `plugin` command turn plugins off and on too.
        self.follow_turned_off();
        let marketplace = Marketplace::open()
            .inspect_err(|problem| log!("can't check for plugin updates: {problem}"))
            .ok()?;
        let last = if self.config.check_plugin_updates {
            self.update_check.last(&marketplace, &self.results_changed)
        } else {
            None
        };
        marketplace.notice(last, self.found.turned_off.len())
    }

    /// Restarts the external plugins when others are turned off than when they were started.
    fn follow_turned_off(&mut self) {
        // `load` says why a lockfile can't be read.
        let Ok(turned_off) = turned_off() else { return };
        if turned_off != self.found.turned_off {
            self.restart_external(Found {
                turned_off,
                ..self.found.clone()
            });
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Why the config file or an external plugin can't be used, or the settings' fallbacks name
    /// one nothing offers.
    pub fn problem(&self) -> Option<String> {
        let all: Vec<&str> = self
            .config_problem
            .iter()
            .chain(&self.external_problems)
            .map(String::as_str)
            .collect();
        (!all.is_empty()).then(|| all.join("\n"))
    }

    /// Reads the config file and external plugin manifests again, restarting crashed built-ins
    /// and all external plugins, as ⌘R does, also to pick up a plugin's edited executable;
    /// returns whether the settings or their problems changed.
    pub fn reload(&mut self) -> bool {
        self.reload_restarting(true)
    }

    /// As `reload`, but keeps the external plugins running unless what they're started from
    /// changed or one crashed: for the settings window, which writes a setting at a time.
    pub fn reload_changed(&mut self) -> bool {
        self.reload_restarting(false)
    }

    fn reload_restarting(&mut self, external: bool) -> bool {
        let (found, loaded) = load(&self.found.turned_off);
        let configured_differently = loaded.as_ref().is_ok_and(|config| {
            config.plugins.external != self.config.plugins.external
                || config.fallbacks != self.config.fallbacks
        });
        let config_changed = self.apply(loaded);
        if !external
            && !configured_differently
            && found == self.found
            && !self.plugins.crashed_from(PLACES.len())
        {
            return config_changed;
        }
        let external_changed = self.restart_external(found);
        config_changed || external_changed
    }

    fn restart_external(&mut self, found: Found) -> bool {
        self.found = found.clone();
        self.plugins.truncate(PLACES.len());
        let previous_problems = std::mem::take(&mut self.external_problems);
        (self.fallbacks, self.external_problems) = start_external_plugins(
            &mut self.plugins,
            found,
            &self.config,
            &self.results_changed,
        );
        (self.results_changed)();
        !self.external_problems.is_empty() || !previous_problems.is_empty()
    }

    /// Takes `loaded` settings, starting or dropping only the plugins they turn on or off, or
    /// whose settings they change, and restarting those that crashed. On a problem, keeps the
    /// settings from before; the problem always counts as a change, so the shell says it again.
    fn apply(&mut self, loaded: Result<Config, String>) -> bool {
        let (config, config_problem) = match loaded {
            Ok(config) => (config, None),
            Err(problem) => (self.config.clone(), Some(problem)),
        };
        let changed =
            config_problem.is_some() || self.config_problem.is_some() || config != self.config;
        let mut restarted = false;
        for (index, place) in PLACES.into_iter().enumerate() {
            if place.settings(&config) != place.settings(&self.config)
                || self.plugins.crashed(index)
            {
                place.start(&mut self.plugins, index, &config, &self.results_changed);
                restarted = true;
            }
        }
        if restarted {
            (self.results_changed)();
        }
        self.config = config;
        self.config_problem = config_problem;
        changed
    }
}

/// The external plugins in `~/.config/launcher/plugins/`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Found {
    discovered: Vec<Discovered>,
    /// With those that can't be used, and with `plugins.lock`.
    problems: Vec<String>,
    /// Those whose version the marketplace revoked, with the reason.
    turned_off: BTreeMap<String, String>,
}

fn turned_off() -> Result<BTreeMap<String, String>, String> {
    Marketplace::open()?.turned_off()
}

/// The external plugins, and the config file, checked against the settings they declare. Those in
/// `known_off` stay off when `plugins.lock` can't be read.
fn load(known_off: &BTreeMap<String, String>) -> (Found, Result<Config, String>) {
    let (discovered, mut problems) = match config_directory() {
        Some(directory) => launcher_ext::discover(&directory.join("plugins")),
        None => (Vec::new(), Vec::new()),
    };
    let loaded = launcher_config::load(&declared(&discovered));
    let turned_off = turned_off().unwrap_or_else(|problem| {
        problems.push(problem);
        known_off.clone()
    });
    let found = Found {
        discovered,
        problems,
        turned_off,
    };
    (found, loaded)
}

/// Starts the plugins `found` that the settings turn on, in the places after the built-in ones.
/// Returns the fallbacks the settings list, and the problems with the plugins or that list.
fn start_external_plugins(
    plugins: &mut Plugins,
    found: Found,
    config: &Config,
    results_changed: &ResultsChanged,
) -> (Vec<Fallback>, Vec<String>) {
    for configured in config.plugins.external.keys() {
        if !found
            .discovered
            .iter()
            .any(|plugin| plugin.manifest.name == *configured)
        {
            log!("no plugin `{configured}` for [plugins.{configured}]");
        }
    }
    // Each fallback by the name the settings give it; `None` while its plugin is off. A built-in
    // plugin that's off keeps its place, which then offers nothing.
    let mut offered: Vec<(String, Option<Fallback>)> = PLACES
        .into_iter()
        .enumerate()
        .filter_map(|(place, plugin)| {
            let id = plugin.fallback()?.to_owned();
            Some((id.clone(), Some(Fallback { place, id })))
        })
        .collect();
    let mut env: Option<SharedEnv> = None;
    for entry in found.discovered {
        let fallback_ids: Vec<String> = entry
            .manifest
            .fallbacks
            .iter()
            .map(|fallback| fallback.id.clone())
            .collect();
        let name = entry.manifest.name.clone();
        let on = config.plugins.is_external_enabled(&name) && !found.turned_off.contains_key(&name);
        let place = on.then(|| {
            let env = env
                .get_or_insert_with(|| SharedEnv::resolve_in_background(results_changed.clone()))
                .clone();
            let changed = results_changed.clone();
            let title = entry.manifest.display_name().to_owned();
            let set = config
                .plugins
                .external
                .get(&name)
                .map(|external| external.settings.clone())
                .unwrap_or_default();
            plugins.push_start(&title, move || {
                Box::new(ExternalPlugin::new(
                    entry,
                    &set,
                    launcher_secret::read,
                    env,
                    changed,
                ))
            })
        });
        offered.extend(fallback_ids.into_iter().map(|id| {
            let fallback = place.map(|place| Fallback {
                place,
                id: id.clone(),
            });
            (format!("{name}.{id}"), fallback)
        }));
    }
    let (fallbacks, unknown) = resolve_fallbacks(&config.fallbacks, &offered);
    (
        fallbacks,
        found.problems.into_iter().chain(unknown).collect(),
    )
}

/// The fallbacks `listed` in the settings, from those `offered` by name, in the settings' order,
/// and a problem for each name nothing offers. One whose plugin is off is left out.
fn resolve_fallbacks(
    listed: &[String],
    offered: &[(String, Option<Fallback>)],
) -> (Vec<Fallback>, Vec<String>) {
    let mut fallbacks = Vec::new();
    let mut problems = Vec::new();
    for listed in listed {
        match offered.iter().find(|(name, _)| name == listed) {
            Some((_, Some(fallback))) => fallbacks.push(fallback.clone()),
            Some((_, None)) => {}
            None => problems.push(format!("fallbacks: no plugin offers `{listed}`")),
        }
    }
    (fallbacks, problems)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use launcher_config::{PluginTables, Toggle};
    use launcher_core::Item;

    use super::*;

    #[test]
    fn an_unknown_command_is_an_error_and_macos_arguments_start_the_app() {
        let run = |arguments: &[&str]| {
            run_command(
                &arguments
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(run(&["--hlep"]), Some(64));
        assert_eq!(run(&["confg", "init"]), Some(64));
        assert_eq!(run(&[]), None);
        assert_eq!(run(&["-AppleLanguages", "(en)"]), None);
    }

    struct Echo;

    impl Plugin for Echo {
        fn name(&self) -> &str {
            "Echo"
        }

        fn query(&mut self, query: &str) -> Vec<Item> {
            vec![Item {
                title: query.into(),
                subtitle: String::new(),
                icon: launcher_core::Icon::Calculator,
                action: launcher_core::Action::Nothing,
                has_detail: false,
                relevance: 50,
            }]
        }
    }

    fn launcher() -> Launcher {
        Launcher::with(
            Plugins::new(vec![Box::new(Echo)]),
            Config::default(),
            Arc::new(|| {}),
        )
    }

    #[test]
    fn a_problem_keeps_the_settings_from_before() {
        let mut launcher = launcher();
        let unbound = Config {
            window: Vec::new(),
            ..Config::default()
        };
        assert!(launcher.apply(Ok(unbound.clone())));
        assert!(launcher.apply(Err("config.toml: nonsense".into())));
        assert_eq!(launcher.config(), &unbound);
        assert_eq!(launcher.problem().as_deref(), Some("config.toml: nonsense"));
        // The same plugins are on, so they weren't restarted.
        assert_eq!(launcher.plugins().query("anything").len(), 1);
    }

    #[test]
    fn the_picked_item_stays_with_the_user_across_refreshes() {
        let mut launcher = Launcher::with(
            Plugins::new(vec![Box::new(Echo), Box::new(Echo)]),
            Config::default(),
            Arc::new(|| {}),
        );
        assert_eq!(launcher.query("a").1, 0);
        assert_eq!(launcher.down(), 1);
        assert_eq!(launcher.query("a").1, 1, "a refresh keeps it");
        assert_eq!(launcher.up(), 0);
        assert_eq!(launcher.pick(1), 1);
        assert_eq!(launcher.query("ab").1, 0, "a new query starts at the top");
    }

    /// Echoes the query, and has answered an invoke with a detail for it, until taken.
    struct Answered(bool);

    impl Plugin for Answered {
        fn name(&self) -> &str {
            "Answered"
        }

        fn query(&mut self, query: &str) -> Vec<Item> {
            Echo.query(query)
        }

        fn take_detail(&mut self) -> Option<Item> {
            std::mem::take(&mut self.0).then(|| Echo.query("a").remove(0))
        }
    }

    #[test]
    fn an_invoke_answered_with_a_detail_picks_its_item_once() {
        let mut launcher = Launcher::with(
            Plugins::new(vec![Box::new(Echo), Box::new(Answered(true))]),
            Config::default(),
            Arc::new(|| {}),
        );
        assert_eq!(launcher.query("a").1, 0);
        assert_eq!(launcher.take_detail(), Some(1));
        assert_eq!(launcher.query("a").1, 1, "it stays picked");
        assert_eq!(launcher.take_detail(), None, "and opens once");
    }

    /// The ids of the plugins with results for `query`.
    fn answering(launcher: &mut Launcher, query: &str) -> Vec<String> {
        launcher
            .plugins()
            .query(query)
            .into_iter()
            .map(|group| format!("{:?}", group.plugin))
            .collect()
    }

    #[test]
    fn turning_a_plugin_off_keeps_the_others() {
        let mut launcher = Launcher::with(
            Plugins::new(vec![
                Box::new(Echo),
                Box::new(Echo),
                Box::new(Echo),
                Box::new(Echo),
            ]),
            Config::default(),
            Arc::new(|| {}),
        );
        let jwt_off = Config {
            plugins: PluginTables {
                jwt: Toggle { enabled: false },
                ..PluginTables::default()
            },
            ..Config::default()
        };
        assert!(launcher.apply(Ok(jwt_off)));
        assert_eq!(
            answering(&mut launcher, "anything"),
            ["PluginId(0)", "PluginId(1)", "PluginId(3)"]
        );
    }

    #[test]
    fn a_plugin_restarts_when_its_own_settings_change() {
        let mut launcher = Launcher::with(
            Plugins::new(
                PLACES
                    .iter()
                    .map(|_| Box::new(Echo) as Box<dyn Plugin + Send>)
                    .collect(),
            ),
            Config::default(),
            Arc::new(|| {}),
        );
        let mut kagi_prefix = Config::default();
        kagi_prefix.plugins.kagi.prefix = "kagi".into();
        assert!(launcher.apply(Ok(kagi_prefix)));
        assert_eq!(
            answering(&mut launcher, "anything"),
            (0..PLACES.len() - 1)
                .map(|place| format!("PluginId({place})"))
                .collect::<Vec<_>>(),
            "Kagi, in place of the last echo, answers only its prefix"
        );
    }

    struct Panicking;

    impl Plugin for Panicking {
        fn name(&self) -> &str {
            "Panicking"
        }

        fn query(&mut self, _query: &str) -> Vec<Item> {
            panic!("a bug in query");
        }
    }

    #[test]
    fn reloading_restarts_a_crashed_plugin() {
        let refreshes = Arc::new(AtomicUsize::new(0));
        let counter = refreshes.clone();
        let mut launcher = Launcher::with(
            Plugins::new(vec![
                Box::new(Echo),
                Box::new(Panicking),
                Box::new(Echo),
                Box::new(Echo),
            ]),
            Config::default(),
            Arc::new(move || {
                counter.fetch_add(1, Ordering::Relaxed);
            }),
        );
        launcher.query("anything");
        assert!(launcher.plugins().crashed(1));
        assert!(
            !launcher.apply(Ok(Config::default())),
            "the settings are the same"
        );
        assert!(!launcher.plugins().crashed(1));
        assert_eq!(refreshes.load(Ordering::Relaxed), 1);
        assert_eq!(
            answering(&mut launcher, "not a token"),
            ["PluginId(0)", "PluginId(2)", "PluginId(3)"],
            "the token plugin is back, answering only tokens"
        );
    }

    /// Answers only `match`, and offers a fallback for every query.
    struct Offering {
        loading: Arc<AtomicBool>,
    }

    impl Plugin for Offering {
        fn name(&self) -> &str {
            "Web"
        }

        fn query(&mut self, query: &str) -> Vec<Item> {
            (query == "match")
                .then(|| Item {
                    action: Action::Copy(query.into()),
                    ..Item::notice(query, "", launcher_core::Icon::Search, 50)
                })
                .into_iter()
                .collect()
        }

        fn fallback(&mut self, id: &str, query: &str) -> Option<Item> {
            Some(Item {
                action: Action::Copy(query.into()),
                ..Item::notice(&format!("{id} {query}"), "", launcher_core::Icon::Search, 0)
            })
        }

        fn loading(&self) -> bool {
            self.loading.load(Ordering::Relaxed)
        }
    }

    #[test]
    fn fallbacks_show_once_nothing_answers_or_still_could() {
        let loading = Arc::new(AtomicBool::new(false));
        let mut launcher = Launcher::with(
            Plugins::new(vec![
                Box::new(Echo),
                Box::new(Offering {
                    loading: loading.clone(),
                }),
            ]),
            Config::default(),
            Arc::new(|| {}),
        );
        launcher.fallbacks = vec![Fallback {
            place: 1,
            id: "search".into(),
        }];
        let mut shown = |query| -> Vec<(String, Vec<String>)> {
            launcher
                .query(query)
                .0
                .into_iter()
                .map(|group| {
                    let titles = group.items.into_iter().map(|item| item.title).collect();
                    (group.name, titles)
                })
                .collect()
        };
        assert_eq!(
            shown("rust"),
            [
                ("Echo".into(), vec!["rust".to_owned()]),
                ("Web".into(), vec!["search rust".to_owned()]),
            ],
            "below a notice, which has nothing to run"
        );
        assert_eq!(shown("match").len(), 2, "an answer, and Echo's notice");
        assert_eq!(shown(""), []);
        loading.store(true, Ordering::Relaxed);
        assert_eq!(shown("rust").len(), 1, "only Echo's notice while loading");
    }

    #[test]
    fn fallbacks_resolve_by_name_in_the_settings_order() {
        let fallback = |place, id: &str| Fallback {
            place,
            id: id.into(),
        };
        let offered = [
            ("gh.search".to_owned(), Some(fallback(7, "search"))),
            ("gh.issues".into(), Some(fallback(7, "issues"))),
            ("off.search".into(), None),
        ];
        let listed = ["gh.issues", "nope", "off.search", "gh.search"].map(String::from);
        assert_eq!(
            resolve_fallbacks(&listed, &offered),
            (
                vec![fallback(7, "issues"), fallback(7, "search")],
                vec!["fallbacks: no plugin offers `nope`".to_owned()]
            )
        );
    }

    /// The titles of the rows `config` offers when nothing answers.
    fn offered_with(config: &Config) -> (Vec<String>, Vec<String>) {
        let mut plugins = Plugins::empty(PLACES.len());
        for (index, place) in PLACES.into_iter().enumerate() {
            if let Place::Kagi = place {
                place.start(
                    &mut plugins,
                    index,
                    config,
                    &(Arc::new(|| {}) as ResultsChanged),
                );
            }
        }
        let (fallbacks, problems) = start_external_plugins(
            &mut plugins,
            Found::default(),
            config,
            &(Arc::new(|| {}) as ResultsChanged),
        );
        let titles = plugins
            .fallbacks("zxqv", &fallbacks)
            .into_iter()
            .flat_map(|group| group.items)
            .map(|item| item.title)
            .collect();
        (titles, problems)
    }

    #[test]
    fn kagi_is_a_fallback_by_default_while_its_on() {
        let mut config = Config::default();
        assert_eq!(
            offered_with(&config),
            (vec!["Search Kagi for “zxqv”".to_owned()], Vec::new())
        );
        config.plugins.kagi.enabled = false;
        assert_eq!(offered_with(&config), (Vec::new(), Vec::new()));
        config.plugins.kagi.enabled = true;
        config.fallbacks = Vec::new();
        assert_eq!(offered_with(&config), (Vec::new(), Vec::new()));
    }

    #[test]
    fn hiding_says_the_results_changed_so_the_panel_asks_again() {
        let refreshes = Arc::new(AtomicUsize::new(0));
        let counter = refreshes.clone();
        let mut launcher = Launcher::with(
            Plugins::new(vec![Box::new(Echo)]),
            Config::default(),
            Arc::new(move || {
                counter.fetch_add(1, Ordering::Relaxed);
            }),
        );
        launcher.hidden();
        assert_eq!(refreshes.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn unchanged_settings_are_no_change() {
        let mut launcher = launcher();
        assert!(!launcher.apply(Ok(Config::default())));
        assert!(launcher.apply(Err("config.toml: nonsense".into())));
        assert!(launcher.apply(Ok(Config::default())));
        assert_eq!(launcher.problem(), None);
        assert!(!launcher.apply(Ok(Config::default())));
    }
}
