//! External plugins: folders under `~/.config/launcher/plugins/` with a `plugin.toml` manifest
//! and an executable speaking JSON Lines on stdin/stdout.

pub mod manifest;
pub mod process;
pub mod protocol;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use launcher_core::fuzzy::Matcher;
use launcher_core::{
    Action, Icon, Item, Plugin, ResultsChanged, Section, Setting, SettingKind, SettingValue, log,
};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::manifest::{MANIFEST_FILE, Manifest, Mode};
use crate::process::{
    Cancel, PersistentRunner, call_oneshot, find_executable, has_all_requires, resolve_login_path,
};
use crate::protocol::{Context, Request, Response, Row, WireAction, WireSection};

const PREFIX_RELEVANCE: u8 = 95;
const COMMAND_MIN_RELEVANCE: u8 = 50;
/// Shown while an `invoke` runs, unless the manifest says otherwise.
const BUSY: &str = "Running…";

/// JSON Schema for `plugin.toml`, printed by `Launcher plugin schema`.
pub const SCHEMA: &str = include_str!("../plugin.schema.json");

/// Written by the marketplace into each plugin's folder it installs: the hash of its files.
pub const RECEIPT_FILE: &str = ".launcher-installed";

/// A discovered external plugin whose `plugin.toml` parsed and validated.
#[derive(Clone, Debug, PartialEq)]
pub struct Discovered {
    pub manifest: Arc<Manifest>,
    pub directory: PathBuf,
    /// Where the plugin keeps its data: `data/<name>`, beside the plugins folder.
    pub data_directory: PathBuf,
    /// The marketplace's receipt, so an update that changes only the executable counts as a
    /// change.
    pub receipt: Option<String>,
}

/// Scans `plugins_dir` for `<subdir>/plugin.toml`, returning valid plugins sorted by folder name
/// and a list of human-readable problems for manifests that failed to parse or validate.
pub fn discover(plugins_dir: &Path) -> (Vec<Discovered>, Vec<String>) {
    let entries = match fs::read_dir(plugins_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (Vec::new(), Vec::new());
        }
        Err(error) => {
            return (
                Vec::new(),
                vec![format!("can't read {}: {error}", plugins_dir.display())],
            );
        }
    };

    let mut subdirectories: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_dir())
        // The marketplace unpacks into hidden folders beside the plugins.
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| !name.as_encoded_bytes().starts_with(b"."))
        })
        .collect();
    subdirectories.sort();

    let mut discovered = Vec::new();
    let mut problems = Vec::new();
    let mut seen_names = std::collections::HashSet::new();

    for directory in subdirectories {
        let manifest_path = directory.join(MANIFEST_FILE);
        if !manifest_path.exists() {
            continue;
        }
        let text = match fs::read_to_string(&manifest_path) {
            Ok(text) => text,
            Err(error) => {
                problems.push(format!("can't read {}: {error}", manifest_path.display()));
                continue;
            }
        };
        match manifest::parse(&text) {
            Ok(manifest) => {
                if !seen_names.insert(manifest.name.clone()) {
                    problems.push(format!(
                        "{}: duplicate external plugin `{}`",
                        manifest_path.display(),
                        manifest.name
                    ));
                    continue;
                }
                discovered.push(Discovered {
                    data_directory: plugins_dir.with_file_name("data").join(&manifest.name),
                    receipt: fs::read_to_string(directory.join(RECEIPT_FILE)).ok(),
                    manifest: Arc::new(manifest),
                    directory,
                });
            }
            Err(error) => {
                problems.push(format!("{}: {error}", manifest_path.display()));
            }
        }
    }

    (discovered, problems)
}

/// The settings each external plugin's manifest declares, by plugin name.
pub fn declared(discovered: &[Discovered]) -> BTreeMap<String, Vec<Setting>> {
    discovered
        .iter()
        .map(|plugin| {
            (
                plugin.manifest.name.clone(),
                plugin.manifest.settings.clone(),
            )
        })
        .collect()
}

/// Login-shell `PATH` shared across all external plugins, resolved once on a background thread.
#[derive(Clone, Default)]
pub struct SharedEnv {
    path: Arc<OnceLock<OsString>>,
}

impl SharedEnv {
    /// Starts resolving the login-shell `PATH` in the background and calls `changed` once ready.
    pub fn resolve_in_background(changed: ResultsChanged) -> Self {
        let env = Self::default();
        let target = env.path.clone();
        let spawned = thread::Builder::new()
            .name("launcher-ext env".into())
            .spawn(move || {
                let resolved = resolve_login_path();
                if target.set(resolved).is_ok() {
                    changed();
                }
            });
        if let Err(error) = spawned {
            log!("can't spawn login-shell PATH resolver: {error}");
            let _already_set = env.path.set(std::env::var_os("PATH").unwrap_or_default());
        }
        env
    }

    /// Creates an already-resolved environment, useful in tests.
    pub fn with_path(path: impl Into<OsString>) -> Self {
        let env = Self::default();
        let _already_set = env.path.set(path.into());
        env
    }

    fn path(&self) -> Option<&OsString> {
        self.path.get()
    }
}

/// Reads the secret of that name from the platform's secret store, `None` when it's not set.
pub type ReadSecret = fn(&str) -> Result<Option<Zeroizing<String>>, String>;

/// An external plugin wired into `launcher_core::Plugin`.
pub struct ExternalPlugin {
    manifest: Arc<Manifest>,
    directory: Arc<PathBuf>,
    env: SharedEnv,
    shared: Arc<Shared>,
    next_id: Arc<AtomicU64>,
    runner: Arc<PersistentRunner>,
    /// Static and dynamic rows currently shown for the latest query, for `detail`, `actions`,
    /// and `invoke` lookups.
    last_rows: Vec<ShownRow>,
    last_query: String,
}

#[derive(Clone)]
struct ShownRow {
    item: Item,
    detail: Vec<Section>,
    actions: Vec<Action>,
    /// What its action and menu entries invoke, by contribution.
    invokes: Vec<InvokeTarget>,
}

impl ShownRow {
    /// `row` from a plugin's answer, whose invocations send its data and wait `timeout`.
    fn answered(row: Row, timeout: Duration) -> Self {
        let invokes = row
            .invoked()
            .map(|contribution| InvokeTarget {
                contribution: contribution.to_owned(),
                arg: None,
                data: row.data.clone(),
                busy: BUSY.into(),
                timeout,
            })
            .collect();
        Self {
            item: row.item,
            detail: row.detail,
            actions: row.actions,
            invokes,
        }
    }

    /// A row that's only its item, with no detail, menu or invocations.
    fn bare(item: Item) -> Self {
        Self {
            item,
            detail: Vec::new(),
            actions: Vec::new(),
            invokes: Vec::new(),
        }
    }
}

#[derive(Clone)]
struct InvokeTarget {
    contribution: String,
    arg: Option<String>,
    data: Option<Value>,
    busy: String,
    timeout: Duration,
}

struct Shared {
    state: Mutex<WorkerState>,
    wake: Condvar,
    changed: ResultsChanged,
    /// Sent in each request, with the plugin's secrets, which are read for each so none stays in
    /// memory.
    context: Context,
    read_secret: ReadSecret,
}

#[derive(Default)]
struct WorkerState {
    /// The dynamic query the shown query needs, from the keystroke until its answer arrives;
    /// the worker sends it once typing pauses. Set exactly while the plugin is loading.
    wanted: Option<QueryJob>,
    /// Counts changes to `wanted`, so the worker can tell typing hasn't paused.
    typed: u64,
    /// Cancels the request the worker sent, which is always for `wanted`: changing `wanted`
    /// cancels it.
    in_flight: Option<Cancel>,
    /// The latest answer, kept so asking again for its query doesn't send it again, and so a
    /// refined query to the same contribution shows its rows that still match while it loads.
    /// Dropped when the panel hides, so reopening asks again.
    answered: Option<Answered>,
    /// A worker thread is running; it exits once nothing is wanted.
    working: bool,
    stopped: bool,
    /// The latest `invoke`, while it runs or after it failed.
    invoked: Option<Invoked>,
    /// Action produced by a finished `invoke`, waiting for `take_action`.
    pending_action: Option<Action>,
}

impl WorkerState {
    /// Stops the request in flight, whose answer is then dropped.
    fn cancel_request(&mut self) {
        if let Some(cancel) = self.in_flight.take() {
            cancel.cancel();
        }
    }

    /// Stops the invoke in flight, if any, and forgets what it shows.
    fn cancel_invoke(&mut self) {
        if let Some(Invoked {
            running: Some(cancel),
            ..
        }) = self.invoked.take()
        {
            cancel.cancel();
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct QueryKey {
    contribution: String,
    query: String,
}

#[derive(Clone)]
struct QueryJob {
    key: QueryKey,
    timeout: Duration,
    default_icon: Icon,
}

struct Answered {
    key: QueryKey,
    answer: Answer,
    /// Whether it's the last answer to its request, rather than one more may replace.
    complete: bool,
}

#[derive(Clone)]
enum Answer {
    Rows(Vec<Row>),
    Failed(Failure),
}

/// Why a request has no answer, as the muted row that says so.
#[derive(Clone)]
struct Failure {
    title: String,
    subtitle: String,
}

impl Failure {
    fn notice(&self, relevance: u8) -> Item {
        Item::notice(&self.title, &self.subtitle, Icon::Warning, relevance)
    }
}

impl From<String> for Failure {
    fn from(title: String) -> Self {
        Self {
            title,
            subtitle: String::new(),
        }
    }
}

/// What a query can show of the latest answer.
enum Latest {
    /// The answer to the query itself.
    Answer(Answer),
    /// The rows of an earlier query to the same contribution that still match this one, while
    /// it loads.
    Matching(Vec<Row>),
}

/// An `invoke`, and the rows shown in place of the plugin's own for the query it ran from.
struct Invoked {
    query: String,
    rows: Vec<ShownRow>,
    /// Cancels it while it runs.
    running: Option<Cancel>,
    /// Whether the plugin answered with rows yet, which a later failure keeps.
    answered: bool,
    detail: InvokedDetail,
}

/// Whether an invoke answered with a detail, and so the shell opens it, once.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InvokedDetail {
    None,
    ToOpen,
    Opened,
}

impl Invoked {
    /// Says why it failed: below its rows, or at the end of the detail it answered with, which
    /// shows in place of the rows. With no answer yet, in place of the busy row.
    fn fail(&mut self, failure: &Failure) {
        let row = ShownRow::bare(failure.notice(100));
        if !self.answered {
            self.rows = vec![row];
            return;
        }
        match (self.detail, self.rows.first_mut()) {
            (InvokedDetail::None, _) | (_, None) => self.rows.push(row),
            (_, Some(row)) => row.detail.push(Section::mono("Stopped", &failure.title)),
        }
    }
}

/// What an answer to an `invoke` does.
enum InvokeAnswer {
    /// Shows rows in place of the plugin's own, one with the answer's detail if `detail`.
    Rows {
        rows: Vec<ShownRow>,
        detail: bool,
    },
    Failed(Failure),
    Run(Action),
}

impl InvokeAnswer {
    /// `response` to an invoke from the row `from`: `detail` gives that row the detail, and
    /// `items` show in its place.
    fn new(response: Response, from: &ShownRow, manifest: &Manifest, directory: &Path) -> Self {
        match response {
            Response {
                error: Some(message),
                ..
            } => Self::Failed(message.into()),
            Response {
                detail: Some(sections),
                action,
                actions,
                data,
                ..
            } => {
                let detail: Vec<Section> =
                    sections.into_iter().map(WireSection::into_core).collect();
                let title = &from.item.title;
                let action = action.map_or_else(
                    || Action::Copy(copy_text(&detail)),
                    |action| action.into_core(manifest.may_paste(), title),
                );
                let runs_again = actions.is_empty();
                let row = Row {
                    item: Item {
                        action,
                        has_detail: true,
                        ..from.item.clone()
                    },
                    detail,
                    actions: actions
                        .into_iter()
                        .map(|action| action.into_core(manifest.may_paste(), title))
                        .collect(),
                    data,
                };
                let mut shown = ShownRow::answered(row, manifest.timeout(None));
                if runs_again {
                    shown.actions.push(from.item.action.clone());
                    shown.invokes.extend(from.invokes.iter().cloned());
                }
                Self::Rows {
                    rows: vec![shown],
                    detail: true,
                }
            }
            Response {
                items: Some(items), ..
            } => {
                let icon = manifest.icon(None, directory);
                Self::Rows {
                    rows: items
                        .into_iter()
                        .map(|item| {
                            let row = item.into_row(&icon, directory, manifest.may_paste());
                            ShownRow::answered(row, manifest.timeout(None))
                        })
                        .collect(),
                    detail: false,
                }
            }
            Response {
                action: Some(action),
                ..
            } => Self::Run(match action.action {
                WireAction::Invoke(_) => Action::Nothing,
                other => other.into_core(manifest.may_paste()),
            }),
            Response { .. } => Self::Run(Action::Nothing),
        }
    }
}

impl ExternalPlugin {
    /// The plugin `discovered`, with the settings `set` for it in `config.toml` and its secrets
    /// from `read_secret`.
    pub fn new(
        discovered: Discovered,
        set: &BTreeMap<String, SettingValue>,
        read_secret: ReadSecret,
        env: SharedEnv,
        changed: ResultsChanged,
    ) -> Self {
        let context = Context::new(
            &discovered.manifest.settings,
            set,
            discovered.data_directory,
        );
        Self {
            manifest: discovered.manifest,
            directory: Arc::new(discovered.directory),
            env,
            shared: Arc::new(Shared {
                state: Mutex::default(),
                wake: Condvar::new(),
                changed,
                context,
                read_secret,
            }),
            next_id: Arc::new(AtomicU64::new(1)),
            runner: Arc::new(PersistentRunner::default()),
            last_rows: Vec::new(),
            last_query: String::new(),
        }
    }

    fn available(&self) -> bool {
        let Some(path) = self.env.path() else {
            return false;
        };
        has_all_requires(&self.manifest.requires, path)
            && find_executable(&self.manifest.exec, &self.directory, path).is_some()
    }

    /// Wants `job` answered, once typing pauses, unless its answer is in; returns what it can
    /// show meanwhile.
    fn want_query(&mut self, job: Option<QueryJob>) -> Option<Latest> {
        let mut state = lock(&self.shared.state);
        let (latest, complete) = match (&job, &state.answered) {
            (Some(job), Some(answered)) if answered.key == job.key => (
                Some(Latest::Answer(answered.answer.clone())),
                answered.complete,
            ),
            (
                Some(job),
                Some(Answered {
                    key,
                    answer: Answer::Rows(rows),
                    ..
                }),
            ) if key.contribution == job.key.contribution => {
                let mut matcher = Matcher::new(&job.key.query);
                let matching = rows
                    .iter()
                    .filter(|row| {
                        matcher.score(&row.item.title).is_some()
                            || matcher.score(&row.item.subtitle).is_some()
                    })
                    .cloned()
                    .collect();
                (Some(Latest::Matching(matching)), false)
            }
            _ => (None, false),
        };
        let wanted = job.filter(|_| !complete);
        if state.wanted.as_ref().map(|job| &job.key) != wanted.as_ref().map(|job| &job.key) {
            state.cancel_request();
            state.wanted = wanted;
            state.typed += 1;
            self.shared.wake.notify_one();
        }

        if state.wanted.is_some() && !state.working {
            let shared = self.shared.clone();
            let manifest = self.manifest.clone();
            let directory = self.directory.clone();
            let env = self.env.clone();
            let next_id = self.next_id.clone();
            let runner = self.runner.clone();
            match thread::Builder::new()
                .name(format!("ext query {}", manifest.name))
                .spawn(move || {
                    query_worker(&shared, &manifest, &directory, &env, &next_id, &runner)
                }) {
                Ok(_) => state.working = true,
                Err(error) => {
                    log!(
                        "can't spawn query worker for {}: {error}",
                        self.manifest.name
                    );
                }
            }
        }
        latest
    }

    /// What ↵ on a row the manifest describes invokes, with the manifest's busy text and
    /// timeout for it, or the defaults.
    fn invoke_target(
        &self,
        contribution: &str,
        arg: Option<&str>,
        busy: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> InvokeTarget {
        InvokeTarget {
            contribution: contribution.to_owned(),
            arg: arg.map(str::to_owned),
            data: None,
            busy: busy.unwrap_or(BUSY).to_owned(),
            timeout: self.manifest.timeout(timeout_ms),
        }
    }

    /// Stops the query and invoke in flight, whose answers would go unseen, and forgets the
    /// latest answer and a failed invoke.
    fn forget(&mut self) {
        let mut state = lock(&self.shared.state);
        state.answered = None;
        state.cancel_invoke();
        drop(state);
        self.want_query(None);
    }
}

impl Drop for ExternalPlugin {
    fn drop(&mut self) {
        lock(&self.shared.state).stopped = true;
        self.forget();
        self.shared.wake.notify_one();
        self.runner.shutdown();
    }
}

impl Plugin for ExternalPlugin {
    fn name(&self) -> &str {
        self.manifest.display_name()
    }

    fn keyword<'a>(&self, query: &'a str) -> Option<&'a str> {
        self.manifest
            .prefixes
            .iter()
            .find(|prefix| query.starts_with(&prefix.prefix))
            .and_then(|prefix| query.get(..prefix.prefix.trim_end().len()))
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        self.last_rows.clear();
        if query != self.last_query {
            let mut state = lock(&self.shared.state);
            if state
                .invoked
                .as_ref()
                .is_some_and(|invoked| invoked.query != query)
            {
                state.cancel_invoke();
            }
            query.clone_into(&mut self.last_query);
        }

        if query.is_empty() {
            self.want_query(None);
            return Vec::new();
        }

        if !self.available() {
            self.want_query(None);
            return Vec::new();
        }

        // An invoke from this query shows its rows in place of the plugin's own.
        if let Some(invoked) = &lock(&self.shared.state).invoked
            && invoked.query == query
        {
            self.last_rows.clone_from(&invoked.rows);
            return self.last_rows.iter().map(|row| row.item.clone()).collect();
        }

        let mut rows: Vec<ShownRow> = Vec::new();
        let mut dynamic_job: Option<QueryJob> = None;

        // 1. Prefix contributions.
        for prefix in &self.manifest.prefixes {
            if let Some(rest) = match_prefix(query, &prefix.prefix) {
                let arg = rest.trim();
                let icon = self.manifest.icon(prefix.icon.as_ref(), &self.directory);
                if prefix.dynamic {
                    if arg.chars().count() >= prefix.min_chars {
                        dynamic_job = Some(QueryJob {
                            key: QueryKey {
                                contribution: prefix.id.clone(),
                                query: arg.to_owned(),
                            },
                            timeout: self.manifest.timeout(prefix.timeout_ms),
                            default_icon: icon,
                        });
                    } else {
                        let title = prefix.title.replace("{arg}", arg);
                        rows.push(ShownRow::bare(Item::notice(
                            &title,
                            prefix.subtitle.as_deref().unwrap_or(""),
                            icon,
                            PREFIX_RELEVANCE,
                        )));
                    }
                } else {
                    let title = prefix.title.replace("{arg}", arg);
                    let item = Item {
                        title,
                        subtitle: prefix.subtitle.clone().unwrap_or_default(),
                        icon,
                        action: WireAction::Invoke(prefix.id.clone()).into_core(false),
                        has_detail: false,
                        relevance: PREFIX_RELEVANCE,
                    };
                    rows.push(ShownRow {
                        invokes: vec![self.invoke_target(
                            &prefix.id,
                            Some(arg),
                            prefix.busy.as_deref(),
                            prefix.timeout_ms,
                        )],
                        ..ShownRow::bare(item)
                    });
                }
                break;
            }
        }

        // 2. Static command contributions (fuzzy matched via Matcher, zero spawn).
        if dynamic_job.is_none() && !self.manifest.commands.is_empty() {
            let mut matcher = Matcher::new(query);
            let mut matched_commands: Vec<ShownRow> = Vec::new();
            for command in &self.manifest.commands {
                let Some(score) = matcher.score(&command.title) else {
                    continue;
                };
                let relevance = matcher.relevance(score);
                if relevance < COMMAND_MIN_RELEVANCE {
                    continue;
                }
                let icon = self.manifest.icon(command.icon.as_ref(), &self.directory);
                let (action, invokes) = if let Some(fill) = &command.fill {
                    (Action::Fill(fill.clone()), Vec::new())
                } else if let Some(text) = &command.paste {
                    let paste = WireAction::Paste(text.clone());
                    (paste.into_core(self.manifest.may_paste()), Vec::new())
                } else if let Some(contribution) = &command.invoke {
                    (
                        WireAction::Invoke(contribution.clone()).into_core(false),
                        vec![self.invoke_target(
                            contribution,
                            None,
                            command.busy.as_deref(),
                            command.timeout_ms,
                        )],
                    )
                } else {
                    continue;
                };
                let action = match &command.confirm {
                    Some(confirm) => confirm.ask(&command.title, action),
                    None => action,
                };
                let item = Item {
                    title: command.title.clone(),
                    subtitle: command.subtitle.clone().unwrap_or_default(),
                    icon,
                    action,
                    has_detail: false,
                    relevance,
                };
                matched_commands.push(ShownRow {
                    invokes,
                    ..ShownRow::bare(item)
                });
            }
            matched_commands.sort_by_key(|row| std::cmp::Reverse(row.item.relevance));
            rows.extend(matched_commands);
        }

        // 3. Provider contributions (if no dynamic prefix claimed the query).
        if dynamic_job.is_none()
            && let Some(provider) = self
                .manifest
                .providers
                .iter()
                .find(|provider| query.chars().count() >= provider.min_chars)
        {
            dynamic_job = Some(QueryJob {
                key: QueryKey {
                    contribution: provider.id.clone(),
                    query: query.to_owned(),
                },
                timeout: self.manifest.timeout(provider.timeout_ms),
                default_icon: self.manifest.icon(None, &self.directory),
            });
        }

        // 4. Schedule or read dynamic query results, which may still be streaming.
        let timeout = self.manifest.timeout(None);
        match self.want_query(dynamic_job) {
            Some(Latest::Answer(Answer::Rows(dynamic_rows)) | Latest::Matching(dynamic_rows)) => {
                rows.extend(
                    dynamic_rows
                        .into_iter()
                        .map(|row| ShownRow::answered(row, timeout)),
                );
            }
            Some(Latest::Answer(Answer::Failed(failure))) => {
                rows.push(ShownRow::bare(failure.notice(40)));
            }
            None => {}
        }

        let items = rows.iter().map(|row| row.item.clone()).collect();
        self.last_rows = rows;
        items
    }

    /// Keeps no row: `invoke` finds the fallback in the manifest by its id.
    fn fallback(&mut self, id: &str, query: &str) -> Option<Item> {
        if !self.available() {
            return None;
        }
        let fallback = self
            .manifest
            .fallbacks
            .iter()
            .find(|fallback| fallback.id == id)?;
        Some(Item {
            title: fallback.title.replace("{query}", query),
            subtitle: fallback.subtitle.clone().unwrap_or_default(),
            icon: self.manifest.icon(fallback.icon.as_ref(), &self.directory),
            action: WireAction::Invoke(fallback.id.clone()).into_core(false),
            has_detail: false,
            relevance: 0,
        })
    }

    fn detail(&mut self, _query: &str, item: &Item) -> Vec<Section> {
        self.last_rows
            .iter()
            .find(|row| row.item == *item)
            .map(|row| row.detail.clone())
            .unwrap_or_default()
    }

    fn actions(&mut self, _query: &str, item: &Item) -> Vec<Action> {
        self.last_rows
            .iter()
            .find(|row| row.item == *item)
            .map(|row| row.actions.clone())
            .unwrap_or_default()
    }

    /// `item` is the row's own, or carries the action of one of its menu entries.
    fn invoke(&mut self, query: &str, item: &Item) {
        let Action::Invoke { id, .. } = item.action.confirmed() else {
            return;
        };
        let row = self.last_rows.iter().find(|row| {
            row.item
                == Item {
                    action: row.item.action.clone(),
                    ..item.clone()
                }
        });
        let Some(target) = row
            .and_then(|row| {
                row.invokes
                    .iter()
                    .find(|target| *target.contribution == **id)
            })
            .cloned()
            .or_else(|| {
                let fallback = self
                    .manifest
                    .fallbacks
                    .iter()
                    .find(|fallback| *fallback.id == **id)?;
                Some(self.invoke_target(
                    &fallback.id,
                    Some(query),
                    fallback.busy.as_deref(),
                    fallback.timeout_ms,
                ))
            })
        else {
            return;
        };
        let Some(path_env) = self.env.path().cloned() else {
            return;
        };
        // A fallback's row is the item itself.
        let from = row.cloned().unwrap_or_else(|| ShownRow {
            invokes: vec![target.clone()],
            ..ShownRow::bare(item.clone())
        });

        let cancel = Cancel::new();
        {
            let mut state = lock(&self.shared.state);
            state.cancel_invoke();
            state.invoked = Some(Invoked {
                query: query.to_owned(),
                rows: vec![ShownRow::bare(Item::notice(
                    &target.busy,
                    "Esc cancels",
                    self.manifest.icon(None, &self.directory),
                    100,
                ))],
                running: Some(cancel.clone()),
                answered: false,
                detail: InvokedDetail::None,
            });
        }

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let request = Request::invoke(
            id,
            target.contribution,
            target.arg,
            target.data,
            self.shared.context.clone(),
        );
        let manifest = self.manifest.clone();
        let directory = self.directory.clone();
        let shared = self.shared.clone();
        let runner = self.runner.clone();
        let timeout = target.timeout;

        let spawned = thread::Builder::new()
            .name(format!("ext invoke {}", self.manifest.name))
            .spawn(move || {
                let answer = |response| InvokeAnswer::new(response, &from, &manifest, &directory);
                let outcome = send(
                    &manifest,
                    &directory,
                    &path_env,
                    &runner,
                    shared.read_secret,
                    request,
                    timeout,
                    &cancel,
                    &mut |response| answer_invoke(&shared, &cancel, answer(response), false),
                );
                let last = outcome.map_or_else(InvokeAnswer::Failed, answer);
                answer_invoke(&shared, &cancel, last, true);
            });
        if let Err(error) = spawned {
            log!(
                "can't spawn invoke worker for {}: {error}",
                self.manifest.name
            );
            if let Some(invoked) = &mut lock(&self.shared.state).invoked {
                invoked.fail(&format!("Can't start plugin: {error}").into());
                invoked.running = None;
            }
        }
    }

    fn take_action(&mut self) -> Option<Action> {
        lock(&self.shared.state).pending_action.take()
    }

    fn take_detail(&mut self) -> Option<Item> {
        let mut state = lock(&self.shared.state);
        let invoked = state.invoked.as_mut()?;
        if invoked.query != self.last_query || invoked.detail != InvokedDetail::ToOpen {
            return None;
        }
        invoked.detail = InvokedDetail::Opened;
        invoked.rows.first().map(|row| row.item.clone())
    }

    fn hidden(&mut self) {
        self.forget();
    }

    fn loading(&self) -> bool {
        let state = lock(&self.shared.state);
        state.wanted.is_some()
            || state
                .invoked
                .as_ref()
                .is_some_and(|invoked| invoked.running.is_some())
    }
}

/// Shows `answer`, the `last` to an invoke or one more may replace, unless the invoke was
/// cancelled meanwhile. An action runs only as the last answer.
fn answer_invoke(shared: &Shared, cancel: &Cancel, answer: InvokeAnswer, last: bool) {
    let mut state = lock(&shared.state);
    // Cancelling takes the invoke from the state under this lock, so one not cancelled is ours.
    if state.stopped || cancel.is_cancelled() {
        return;
    }
    match answer {
        InvokeAnswer::Rows { rows, detail } => {
            let Some(invoked) = state.invoked.as_mut() else {
                return;
            };
            invoked.rows = rows;
            invoked.answered = true;
            if last {
                invoked.running = None;
            }
            if detail && invoked.detail == InvokedDetail::None {
                invoked.detail = InvokedDetail::ToOpen;
            }
        }
        InvokeAnswer::Failed(failure) => {
            let Some(invoked) = state.invoked.as_mut() else {
                return;
            };
            invoked.fail(&failure);
            if last {
                invoked.running = None;
            }
        }
        InvokeAnswer::Run(_) if !last => return,
        InvokeAnswer::Run(action) => {
            state.invoked = None;
            state.pending_action = Some(action);
        }
    }
    drop(state);
    (shared.changed)();
}

/// The text of `detail` as plain text, each section's apart, as ⌘C copies one.
fn copy_text(detail: &[Section]) -> String {
    let sections: Vec<String> = detail
        .iter()
        .map(|section| launcher_core::plain_text(&section.blocks()))
        .collect();
    sections.join("\n\n")
}

/// Matches `query` against `prefix`, also accepting the prefix without its trailing space
/// when `query` equals `prefix.trim_end()`.
fn match_prefix<'a>(query: &'a str, prefix: &str) -> Option<&'a str> {
    if let Some(rest) = query.strip_prefix(prefix) {
        return Some(rest);
    }
    let trimmed = prefix.trim_end();
    if !trimmed.is_empty() && query == trimmed {
        return Some("");
    }
    None
}

fn query_worker(
    shared: &Shared,
    manifest: &Manifest,
    directory: &Path,
    env: &SharedEnv,
    next_id: &AtomicU64,
    runner: &PersistentRunner,
) {
    let pause = manifest.pause();
    while let Some((job, cancel)) = next_query_job(shared, pause) {
        // Not sent until the login `PATH` resolves.
        let answer = env.path().map(|path_env| {
            let id = next_id.fetch_add(1, Ordering::Relaxed);
            let request = Request::query(
                id,
                &job.key.contribution,
                &job.key.query,
                shared.context.clone(),
            );
            let answer = |response: Response| match response {
                Response {
                    error: Some(message),
                    ..
                } => Answer::Failed(message.into()),
                Response {
                    items: Some(items), ..
                } => Answer::Rows(
                    items
                        .into_iter()
                        .map(|item| {
                            item.into_row(&job.default_icon, directory, manifest.may_paste())
                        })
                        .collect(),
                ),
                Response { .. } => Answer::Rows(Vec::new()),
            };
            send(
                manifest,
                directory,
                path_env,
                runner,
                shared.read_secret,
                request,
                job.timeout,
                &cancel,
                &mut |response| stream_query(shared, &job.key, answer(response)),
            )
            .map_or_else(Answer::Failed, answer)
        });
        finish_query(shared, job.key, answer);
    }
}

/// Sends `request` to the plugin's executable, found in `directory` or on `path_env`, in the
/// manifest's mode, with the plugin's secrets: hands each partial answer to `partial` and returns the last.
#[expect(
    clippy::too_many_arguments,
    reason = "each is what a request needs, from the plugin and the caller"
)]
fn send(
    manifest: &Manifest,
    directory: &Path,
    path_env: &OsStr,
    runner: &PersistentRunner,
    read_secret: ReadSecret,
    mut request: Request,
    timeout: Duration,
    cancel: &Cancel,
    partial: &mut dyn FnMut(Response),
) -> Result<Response, Failure> {
    let executable = find_executable(&manifest.exec, directory, path_env)
        .ok_or_else(|| format!("Executable `{}` not found", manifest.exec))?;
    if let Some(context) = &mut request.context {
        let data_directory = &context.data_directory;
        fs::create_dir_all(data_directory)
            .map_err(|error| format!("Can't create {}: {error}", data_directory.display()))?;
        add_secrets(context, manifest, read_secret)?;
    }
    let answer = match manifest.mode {
        Mode::Oneshot => call_oneshot(
            &executable,
            directory,
            path_env,
            &request,
            timeout,
            cancel,
            partial,
        ),
        Mode::Persistent => runner.call(
            &executable,
            directory,
            path_env,
            &request,
            timeout,
            cancel,
            partial,
        ),
    };
    if let Some(context) = &mut request.context {
        context.clear_secrets(&manifest.settings);
    }
    Ok(answer?)
}

/// Fails when a secret the plugin can't work without isn't set.
fn add_secrets(
    context: &mut Context,
    manifest: &Manifest,
    read_secret: ReadSecret,
) -> Result<(), Failure> {
    for setting in &manifest.settings {
        let SettingKind::Secret { optional } = setting.kind else {
            continue;
        };
        let name = Setting::secret_name(&manifest.name, &setting.key);
        match read_secret(&name) {
            Ok(Some(secret)) => context.set_secret(&setting.key, secret.as_str().to_owned()),
            Ok(None) if optional => {}
            Ok(None) => {
                return Err(Failure {
                    title: format!("{} needs its {}", manifest.display_name(), setting.title),
                    subtitle: Setting::HOW_TO_STORE.into(),
                });
            }
            Err(error) => {
                log!("can't read the secret {name}: {error}");
                return Err(Failure {
                    title: format!("Can't read {name}"),
                    subtitle: error,
                });
            }
        }
    }
    Ok(())
}

/// Waits for typing to pause with a query wanted, and marks it in flight; `None` once nothing
/// is wanted, when the worker exits.
fn next_query_job(shared: &Shared, pause: Duration) -> Option<(QueryJob, Cancel)> {
    let mut state = lock(&shared.state);
    loop {
        if state.stopped || state.wanted.is_none() {
            state.working = false;
            return None;
        }
        let typed = state.typed;
        let (paused, waited) = match shared
            .wake
            .wait_timeout_while(state, pause, |state| state.typed == typed && !state.stopped)
        {
            Ok(pair) => pair,
            Err(poisoned) => poisoned.into_inner(),
        };
        state = paused;
        if waited.timed_out()
            && let Some(job) = state.wanted.clone()
        {
            let cancel = Cancel::new();
            state.in_flight = Some(cancel.clone());
            return Some((job, cancel));
        }
    }
}

/// The request for `key` is over. One cancelled meanwhile is dropped, and one not sent leaves
/// its query wanted, to send once typing pauses again; an answer is kept, and its query is no
/// longer loading.
fn finish_query(shared: &Shared, key: QueryKey, answer: Option<Answer>) {
    let mut state = lock(&shared.state);
    if state.in_flight.take().is_none() {
        return;
    }
    let Some(answer) = answer else {
        return;
    };
    state.wanted = None;
    // A stream that fails keeps what it showed, with why below.
    let answer = match (answer, state.answered.take()) {
        (
            Answer::Failed(failure),
            Some(Answered {
                key: streamed,
                answer: Answer::Rows(mut rows),
                complete: false,
            }),
        ) if streamed == key => {
            rows.push(Row {
                item: failure.notice(40),
                detail: Vec::new(),
                actions: Vec::new(),
                data: None,
            });
            Answer::Rows(rows)
        }
        (answer, _) => answer,
    };
    state.answered = Some(Answered {
        key,
        answer,
        complete: true,
    });
    drop(state);
    (shared.changed)();
}

/// One answer to the request for `key` that more will replace, kept and shown while its query
/// stays loading, unless the request was cancelled meanwhile.
fn stream_query(shared: &Shared, key: &QueryKey, answer: Answer) {
    let mut state = lock(&shared.state);
    if state.in_flight.is_none() {
        return;
    }
    state.answered = Some(Answered {
        key: key.clone(),
        answer,
        complete: false,
    });
    drop(state);
    (shared.changed)();
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::mpsc;

    use super::*;

    fn write_script(dir: &Path, name: &str, body: &str) -> Result<PathBuf, std::io::Error> {
        let path = dir.join(name);
        fs::write(&path, body)?;
        let mut permissions = fs::metadata(&path)?.permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions)?;
        Ok(path)
    }

    fn make_plugin(
        dir: &Path,
        manifest_toml: &str,
        script_name: &str,
        script_body: &str,
    ) -> Result<(ExternalPlugin, mpsc::Receiver<()>), Box<dyn std::error::Error>> {
        write_script(dir, script_name, script_body)?;
        let manifest = manifest::parse(manifest_toml)?;
        let (sender, receiver) = mpsc::channel();
        let env = SharedEnv::with_path(std::env::var_os("PATH").unwrap_or_default());
        let plugin = ExternalPlugin::new(
            Discovered {
                data_directory: dir.join("data").join(&manifest.name),
                manifest: Arc::new(manifest),
                directory: dir.to_path_buf(),
                receipt: None,
            },
            &BTreeMap::new(),
            |name| match name {
                "vault.token" => Ok(Some(Zeroizing::new("hunter2".into()))),
                "locked.token" => Err("the keychain is locked".into()),
                _ => Ok(None),
            },
            env,
            Arc::new(move || {
                let _send_failed = sender.send(());
            }),
        );
        Ok((plugin, receiver))
    }

    #[test]
    fn static_command_matches_without_spawning() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (mut plugin, _rx) = make_plugin(
            folder.path(),
            r#"
            name = "demo"
            title = "Demo"
            exec = "run.sh"

            [[command]]
            id = "open"
            title = "Open Demo Search"
            subtitle = "Starts demo search"
            fill = "demo "
            "#,
            "run.sh",
            "#!/bin/sh\nexit 99\n",
        )?;
        assert_eq!(plugin.name(), "Demo");
        let items = plugin.query("open demo");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Open Demo Search");
        assert_eq!(items[0].action, Action::Fill("demo ".into()));
        Ok(())
    }

    #[test]
    fn a_row_without_an_icon_shows_the_plugins() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        fs::write(folder.path().join("icon.svg"), "<svg/>")?;
        fs::write(folder.path().join("item.png"), "png")?;
        let (mut plugin, rx) = make_plugin(
            folder.path(),
            r#"
            name = "demo"
            exec = "run.sh"
            icon = { image = "icon.svg", template = true }
            pause_ms = 50
            [[command]]
            id = "open"
            title = "Open Demo"
            fill = "demo "
            [[command]]
            id = "find"
            title = "Find Demo"
            icon = "search"
            fill = "demo "
            [[prefix]]
            id = "items"
            prefix = "demo "
            title = "Demo"
            dynamic = true
            [[prefix]]
            id = "run"
            prefix = "run "
            title = "Run"
            "#,
            "run.sh",
            r#"#!/bin/sh
read -r line
id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
printf '{"id":%s,"items":[{"title":"Own"},{"title":"Named","icon":{"image":"item.png"}}]}\n' "$id"
"#,
        )?;
        let own = Icon::Template(folder.path().join("icon.svg").into());
        let answered = [
            own.clone(),
            Icon::Image(folder.path().join("item.png").into()),
        ];
        let icons =
            |items: Vec<Item>| -> Vec<Icon> { items.into_iter().map(|item| item.icon).collect() };
        assert_eq!(icons(plugin.query("open demo")), [own]);
        assert_eq!(icons(plugin.query("find demo")), [Icon::Search]);
        plugin.query("demo x");
        rx.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(icons(plugin.query("demo x")), answered);

        let rows = plugin.query("run x");
        plugin.invoke("run x", &rows[0]);
        rx.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(icons(plugin.query("run x")), answered);
        Ok(())
    }

    #[test]
    fn a_static_command_pastes_only_with_the_permission() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let manifest = |permissions| {
            format!(
                "name = \"snippets\"\nexec = \"run.sh\"\n{permissions}\n[[command]]\nid = \"sign\"\ntitle = \"Signature\"\npaste = \"Regards\"\n"
            )
        };
        let action = |permissions| -> Result<Option<Action>, Box<dyn std::error::Error>> {
            let (mut plugin, _rx) = make_plugin(
                folder.path(),
                &manifest(permissions),
                "run.sh",
                "#!/bin/sh\nexit 99\n",
            )?;
            Ok(plugin
                .query("signature")
                .first()
                .map(|item| item.action.clone()))
        };
        assert_eq!(
            action("permissions = [\"paste\"]")?,
            Some(Action::Paste("Regards".into()))
        );
        assert_eq!(action("")?, Some(Action::Copy("Regards".into())));
        Ok(())
    }

    #[test]
    fn a_static_command_can_ask_before_it_runs() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (mut plugin, _rx) = make_plugin(
            folder.path(),
            "name = \"system\"\nexec = \"run.sh\"\n[[command]]\nid = \"empty\"\ntitle = \"Empty Trash\"\ninvoke = \"empty\"\nconfirm = \"Empty the Trash for good?\"\n[[command]]\nid = \"restart\"\ntitle = \"Restart\"\ninvoke = \"restart\"\nconfirm = true\n",
            "run.sh",
            "#!/bin/sh\nexit 99\n",
        )?;
        let mut action = |query| plugin.query(query).first().map(|item| item.action.clone());
        let asking = |prompt: &str, id: &str| Action::Confirm {
            prompt: prompt.into(),
            action: Box::new(WireAction::Invoke(id.into()).into_core(false)),
        };
        assert_eq!(
            action("empty"),
            Some(asking("Empty the Trash for good?", "empty"))
        );
        assert_eq!(action("restart"), Some(asking("Restart", "restart")));
        Ok(())
    }

    #[test]
    fn oneshot_dynamic_prefix_and_invoke_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let script = r#"#!/bin/sh
read -r line
id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
case "$line" in
  *'"method":"query"'*)
    printf '{"id":%s,"items":[{"title":"Result item","subtitle":"sub","relevance":92,"action":{"copy":"copied!"},"detail":[{"title":"Info","text":"hello"}]}]}\n' "$id"
    ;;
  *'"method":"invoke"'*)
    printf '{"id":%s,"action":{"copy":"invoked!"}}\n' "$id"
    ;;
esac
"#;
        let (mut plugin, rx) = make_plugin(
            folder.path(),
            r#"
            name = "echo"
            exec = "echo.sh"
            pause_ms = 50

            [[prefix]]
            id = "search"
            prefix = "e "
            title = "Search {arg}"
            dynamic = true

            [[prefix]]
            id = "run"
            prefix = "r "
            title = "Run {arg}"
            busy = "Working…"
            "#,
            "echo.sh",
            script,
        )?;
        assert_eq!(plugin.keyword("e cats"), Some("e"));
        assert_eq!(plugin.keyword("e"), None);

        // Dynamic prefix query reports loading while debouncing/in-flight, keeping results empty.
        assert!(plugin.query("e hi").is_empty());
        assert!(plugin.loading());
        rx.recv_timeout(Duration::from_secs(2))?;
        let items = plugin.query("e hi");
        assert!(!plugin.loading());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Result item");
        assert_eq!(items[0].action, Action::Copy("copied!".into()));
        assert!(items[0].has_detail);
        assert_eq!(plugin.detail("e hi", &items[0]).len(), 1);

        // Refining the query keeps matching rows visible while the new request loads,
        // and drops rows that no longer match.
        let kept = plugin.query("e res");
        assert!(plugin.loading());
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].title, "Result item");
        assert!(plugin.query("e zzz").is_empty());
        assert!(plugin.loading());
        rx.recv_timeout(Duration::from_secs(2))?;

        // Reopening the panel asks again rather than showing the answer from before it hid.
        plugin.hidden();
        assert!(plugin.query("e zzz").is_empty());
        assert!(plugin.loading());
        rx.recv_timeout(Duration::from_secs(2))?;

        // Non-dynamic prefix invoke.
        let run_items = plugin.query("r now");
        assert_eq!(run_items.len(), 1);
        assert_eq!(
            run_items[0].action,
            WireAction::Invoke("run".into()).into_core(false)
        );
        plugin.invoke("r now", &run_items[0]);
        let busy = plugin.query("r now");
        assert_eq!(busy[0].title, "Working…");
        assert_eq!(busy[0].action, Action::Nothing);
        rx.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(plugin.take_action(), Some(Action::Copy("invoked!".into())));
        assert_eq!(plugin.take_action(), None);
        Ok(())
    }

    #[test]
    fn a_plugin_keeps_data_in_the_folder_its_requests_name()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (mut plugin, receiver) = make_plugin(
            folder.path(),
            "name = \"notes\"\nexec = \"notes.sh\"\n[[command]]\nid = \"add\"\ntitle = \"Add\"\ninvoke = \"add\"\n",
            "notes.sh",
            r#"#!/bin/sh
read -r line
data=$(printf '%s' "$line" | sed -n 's/.*"data_directory":"\([^"]*\)".*/\1/p')
echo note >>"$data/notes" && printf '{"id":1,"action":{"copy":"kept"}}\n'
"#,
        )?;
        let items = plugin.query("add");
        plugin.invoke("add", &items[0]);
        receiver.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(plugin.take_action(), Some(Action::Copy("kept".into())));
        assert_eq!(
            fs::read_to_string(folder.path().join("data/notes/notes"))?,
            "note\n"
        );
        Ok(())
    }

    #[test]
    fn a_menu_entry_invokes_its_own_contribution_with_the_items_data()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let script = r#"#!/bin/sh
read -r line
id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
case "$line" in
  *'"method":"query"'*)
    printf '{"id":%s,"items":[{"title":"Safari","action":{"copy":"Safari"},"actions":[{"invoke":"quit","title":"Quit"},{"invoke":"force","title":"Force Quit","confirm":"Force quit Safari?"}],"data":{"pid":42}}]}\n' "$id"
    ;;
  *'"method":"invoke"'*)
    contribution=$(printf '%s' "$line" | sed -n 's/.*"contribution":"\([^"]*\)".*/\1/p')
    pid=$(printf '%s' "$line" | sed -n 's/.*"pid":\([0-9]*\).*/\1/p')
    printf '{"id":%s,"action":{"copy":"%s %s"}}\n' "$id" "$contribution" "$pid"
    ;;
esac
"#;
        let (mut plugin, rx) = make_plugin(
            folder.path(),
            "name = \"running\"\nexec = \"apps.sh\"\npause_ms = 50\n[[prefix]]\nid = \"running\"\nprefix = \"ps \"\ntitle = \"Running {arg}\"\ndynamic = true\n",
            "apps.sh",
            script,
        )?;
        plugin.query("ps saf");
        rx.recv_timeout(Duration::from_secs(2))?;
        let items = plugin.query("ps saf");
        let Some(safari) = items.first() else {
            panic!("expected Safari");
        };
        let invoking = |id: &str, title: &str| Action::Invoke {
            id: id.into(),
            title: title.into(),
        };
        let actions = plugin.actions("ps saf", safari);
        assert_eq!(
            actions,
            [
                invoking("quit", "Quit"),
                Action::Confirm {
                    prompt: "Force quit Safari?".into(),
                    action: Box::new(invoking("force", "Force Quit")),
                },
            ]
        );
        for (action, ran) in actions.into_iter().zip(["quit 42", "force 42"]) {
            let entry = Item {
                action,
                ..safari.clone()
            };
            plugin.invoke("ps saf", &entry);
            rx.recv_timeout(Duration::from_secs(2))?;
            assert_eq!(plugin.take_action(), Some(Action::Copy(ran.into())));
        }
        Ok(())
    }

    #[test]
    fn persistent_plugin_answers_multiple_queries() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let script = r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"query"'*)
      printf '{"id":%s,"items":[{"title":"Got %s","action":{"copy":"ok"}}]}\n' "$id" "$id"
      ;;
  esac
done
"#;
        let (mut plugin, rx) = make_plugin(
            folder.path(),
            r#"
            name = "persist"
            exec = "persist.sh"
            mode = "persistent"
            pause_ms = 50

            [[provider]]
            id = "search"
            min_chars = 2
            "#,
            "persist.sh",
            script,
        )?;

        assert!(plugin.query("ab").is_empty());
        rx.recv_timeout(Duration::from_secs(2))?;
        let first = plugin.query("ab");
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].title, "Got 1");

        let _ = plugin.query("abc");
        rx.recv_timeout(Duration::from_secs(2))?;
        let second = plugin.query("abc");
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].title, "Got 2");
        Ok(())
    }

    /// Writes `answers` to the request in `line`, 300 ms apart, all but the last partial.
    const STREAM: &str = r#"stream() {
  id=$(printf '%s' "$1" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  shift
  while [ $# -gt 1 ]; do
    printf '{"id":%s,"partial":true,%s}\n' "$id" "$1"
    shift
    sleep 0.3
  done
  printf '{"id":%s,%s}\n' "$id" "$1"
}
"#;

    #[test]
    fn a_query_shows_each_streamed_answer_until_the_last() -> Result<(), Box<dyn std::error::Error>>
    {
        let answers = r#"'"items":[{"title":"Hel"}]' '"items":[{"title":"Hello"}]' '"items":[{"title":"Hello there"}]'"#;
        for (mode, body) in [
            (
                "oneshot",
                format!("read -r line\nstream \"$line\" {answers}\n"),
            ),
            (
                "persistent",
                format!("while IFS= read -r line; do\n  stream \"$line\" {answers}\ndone\n"),
            ),
        ] {
            let folder = tempfile::tempdir()?;
            // Each gap is under the timeout, though the whole reply takes longer.
            let (mut plugin, rx) = make_plugin(
                folder.path(),
                &format!(
                    "name = \"chat\"\nexec = \"chat.sh\"\nmode = \"{mode}\"\npause_ms = 50\ntimeout_ms = 500\n[[provider]]\nid = \"ask\"\n"
                ),
                "chat.sh",
                &format!("#!/bin/sh\n{STREAM}{body}"),
            )?;
            plugin.query("hi");
            for (title, loading) in [("Hel", true), ("Hello", true), ("Hello there", false)] {
                rx.recv_timeout(Duration::from_secs(2))?;
                let titles: Vec<String> = plugin
                    .query("hi")
                    .into_iter()
                    .map(|item| item.title)
                    .collect();
                assert_eq!(titles, [title], "{mode}");
                assert_eq!(plugin.loading(), loading, "{mode}: {title}");
            }
        }
        Ok(())
    }

    #[test]
    fn a_query_streaming_again_after_a_detour_asks_again() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let (mut plugin, rx) = make_plugin(
            folder.path(),
            "name = \"chat\"\nexec = \"chat.sh\"\npause_ms = 50\n[[provider]]\nid = \"ask\"\n",
            "chat.sh",
            &format!(
                "#!/bin/sh\n{STREAM}read -r line\nstream \"$line\" '\"items\":[{{\"title\":\"Hel\"}}]' '\"items\":[{{\"title\":\"Hello\"}}]'\n"
            ),
        )?;
        plugin.query("hi");
        rx.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(plugin.query("hi")[0].title, "Hel");
        plugin.query("hit");
        let back = plugin.query("hi");
        assert_eq!(
            back[0].title, "Hel",
            "the unfinished answer shows meanwhile"
        );
        assert!(plugin.loading(), "and the query is asked again");
        Ok(())
    }

    /// A plugin whose `ask ` prefix invokes it, and which streams `answers` to that.
    fn asking(
        folder: &Path,
        answers: &str,
    ) -> Result<(ExternalPlugin, mpsc::Receiver<()>), Box<dyn std::error::Error>> {
        make_plugin(
            folder,
            "name = \"chat\"\nexec = \"chat.sh\"\n[[prefix]]\nid = \"ask\"\nprefix = \"ask \"\ntitle = \"Ask {arg}\"\n",
            "chat.sh",
            &format!("#!/bin/sh\n{STREAM}read -r line\nstream \"$line\" {answers}\n"),
        )
    }

    #[test]
    fn an_invoke_can_answer_with_rows_that_stream() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (mut plugin, rx) = asking(
            folder.path(),
            r#"'"items":[{"title":"One"}]' '"items":[{"title":"One"},{"title":"Two","action":{"copy":"2"}}]'"#,
        )?;
        let asked = plugin.query("ask hi");
        plugin.invoke("ask hi", &asked[0]);
        for (titles, loading) in [(&["One"][..], true), (&["One", "Two"], false)] {
            rx.recv_timeout(Duration::from_secs(2))?;
            let shown: Vec<String> = plugin
                .query("ask hi")
                .into_iter()
                .map(|item| item.title)
                .collect();
            assert_eq!(shown, titles);
            assert_eq!(plugin.loading(), loading);
        }
        assert_eq!(plugin.take_action(), None, "rows, not an action to run");
        assert_eq!(plugin.take_detail(), None);
        assert_eq!(
            plugin.query("ask hi!")[0].title,
            "Ask hi!",
            "another query shows the plugin's own rows"
        );
        Ok(())
    }

    #[test]
    fn an_invoke_can_answer_with_a_detail_that_opens_once() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let (mut plugin, rx) = asking(
            folder.path(),
            r#"'"detail":[{"title":"Reply","text":"Hel"}]' '"detail":[{"title":"Reply","text":"Hello"}]'"#,
        )?;
        let asked = plugin.query("ask hi");
        plugin.invoke("ask hi", &asked[0]);
        for (text, opens) in [("Hel", true), ("Hello", false)] {
            rx.recv_timeout(Duration::from_secs(2))?;
            let shown = plugin.query("ask hi");
            assert_eq!(shown.len(), 1);
            assert_eq!(shown[0].title, "Ask hi", "the invoked row, with the detail");
            assert!(shown[0].has_detail);
            assert_eq!(
                plugin.take_detail().is_some(),
                opens,
                "only the first answer opens it"
            );
            let detail = plugin.detail("ask hi", &shown[0]);
            assert_eq!(
                detail.first().map(|section| section.text.as_str()),
                Some(text)
            );
        }
        assert!(!plugin.loading());
        Ok(())
    }

    /// The titles `plugin` shows for `query`.
    fn titles(plugin: &mut ExternalPlugin, query: &str) -> Vec<String> {
        plugin
            .query(query)
            .into_iter()
            .map(|item| item.title)
            .collect()
    }

    #[test]
    fn a_failing_stream_keeps_what_it_showed() -> Result<(), Box<dyn std::error::Error>> {
        let failing = r#"'"items":[{"title":"Hel"}]' '"error":"Lost the connection"'"#;
        let folder = tempfile::tempdir()?;
        let (mut plugin, rx) = make_plugin(
            folder.path(),
            "name = \"chat\"\nexec = \"chat.sh\"\npause_ms = 50\n[[provider]]\nid = \"ask\"\n",
            "chat.sh",
            &format!("#!/bin/sh\n{STREAM}read -r line\nstream \"$line\" {failing}\n"),
        )?;
        plugin.query("hi");
        rx.recv_timeout(Duration::from_secs(2))?;
        rx.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(titles(&mut plugin, "hi"), ["Hel", "Lost the connection"]);
        assert!(!plugin.loading());

        let (mut plugin, rx) = asking(folder.path(), failing)?;
        let asked = plugin.query("ask hi");
        plugin.invoke("ask hi", &asked[0]);
        rx.recv_timeout(Duration::from_secs(2))?;
        rx.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(
            titles(&mut plugin, "ask hi"),
            ["Hel", "Lost the connection"]
        );
        assert!(!plugin.loading());
        Ok(())
    }

    #[test]
    fn a_detail_that_stops_streaming_says_why_at_its_end() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let (mut plugin, rx) = make_plugin(
            folder.path(),
            "name = \"chat\"\nexec = \"chat.sh\"\n[[prefix]]\nid = \"ask\"\nprefix = \"ask \"\ntitle = \"Ask {arg}\"\n",
            "chat.sh",
            r#"#!/bin/sh
read -r line
id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
printf '{"id":%s,"partial":true,"detail":[{"title":"Reply","text":"Hel"}]}\n' "$id"
sleep 0.2
echo "Lost the connection" >&2
exit 1
"#,
        )?;
        let asked = plugin.query("ask hi");
        plugin.invoke("ask hi", &asked[0]);
        rx.recv_timeout(Duration::from_secs(2))?;
        rx.recv_timeout(Duration::from_secs(2))?;
        let shown = plugin.query("ask hi");
        assert_eq!(shown.len(), 1, "still the reply's row");
        let detail: Vec<(String, String)> = plugin
            .detail("ask hi", &shown[0])
            .into_iter()
            .map(|section| (section.title, section.text))
            .collect();
        assert_eq!(
            detail,
            [
                ("Reply".into(), "Hel".into()),
                ("Stopped".into(), "Lost the connection".into())
            ]
        );
        assert!(!plugin.loading());
        Ok(())
    }

    /// A plugin whose `ask ` prefix answers with a detail of the request's `arg`, `data` and
    /// `extra`, a JSON object's members to add to the answer.
    fn replying(
        folder: &Path,
        extra: &str,
    ) -> Result<(ExternalPlugin, mpsc::Receiver<()>), Box<dyn std::error::Error>> {
        make_plugin(
            folder,
            "name = \"chat\"\nexec = \"chat.sh\"\n[[prefix]]\nid = \"ask\"\nprefix = \"ask \"\ntitle = \"Ask {arg}\"\n",
            "chat.sh",
            &format!(
                r#"#!/bin/sh
read -r line
id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
arg=$(printf '%s' "$line" | sed -n 's/.*"arg":"\([^"]*\)".*/\1/p')
chat=$(printf '%s' "$line" | sed -n 's/.*"chat":\([0-9]*\).*/\1/p')
printf '{{"id":%s,"detail":[{{"title":"Reply","text":"%s%s"}}]{extra}}}\n' "$id" "$arg" "$chat"
"#
            ),
        )
    }

    /// Invokes `item`, from `ask hi`, with `action`, and returns the reply's row once it's in.
    fn reply_to(
        plugin: &mut ExternalPlugin,
        rx: &mpsc::Receiver<()>,
        item: &Item,
        action: Action,
    ) -> Result<Item, Box<dyn std::error::Error>> {
        plugin.invoke(
            "ask hi",
            &Item {
                action,
                ..item.clone()
            },
        );
        rx.recv_timeout(Duration::from_secs(2))?;
        plugin
            .query("ask hi")
            .into_iter()
            .next()
            .ok_or_else(|| "no reply".into())
    }

    #[test]
    fn a_detail_answer_copies_on_return_and_runs_again_from_its_menu()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (mut plugin, rx) = replying(folder.path(), "")?;
        let asked = plugin.query("ask hi");
        let reply = reply_to(&mut plugin, &rx, &asked[0], asked[0].action.clone())?;
        assert_eq!(
            reply.action,
            Action::Copy("hi".into()),
            "↵ copies the reply"
        );
        let menu = plugin.actions("ask hi", &reply);
        assert_eq!(menu, [asked[0].action.clone()], "⌘K runs it again");
        let again = reply_to(&mut plugin, &rx, &reply, menu[0].clone())?;
        assert_eq!(
            plugin.detail("ask hi", &again)[0].text,
            "hi",
            "with the prefix's argument"
        );
        Ok(())
    }

    #[test]
    fn a_detail_answer_can_give_its_row_actions_and_data() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let (mut plugin, rx) = replying(
            folder.path(),
            r#","action":{"invoke":"more","title":"Continue"},"actions":[{"copy":"x"}],"data":{"chat":7}"#,
        )?;
        let asked = plugin.query("ask hi");
        let reply = reply_to(&mut plugin, &rx, &asked[0], asked[0].action.clone())?;
        let continuing = Action::Invoke {
            id: "more".into(),
            title: "Continue".into(),
        };
        assert_eq!(reply.action, continuing);
        assert_eq!(plugin.actions("ask hi", &reply), [Action::Copy("x".into())]);
        let continued = reply_to(&mut plugin, &rx, &reply, continuing)?;
        assert_eq!(
            plugin.detail("ask hi", &continued)[0].text,
            "7",
            "the answer's data goes with it"
        );
        Ok(())
    }

    #[test]
    fn a_fallback_invokes_the_plugin_with_the_whole_query() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let script = r#"#!/bin/sh
read -r line
id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
arg=$(printf '%s' "$line" | sed -n 's/.*"arg":"\([^"]*\)".*/\1/p')
printf '{"id":%s,"action":{"open_url":"https://example.com/?q=%s"}}\n' "$id" "$arg"
"#;
        let (mut plugin, rx) = make_plugin(
            folder.path(),
            "name = \"web\"\nexec = \"web.sh\"\n[[fallback]]\nid = \"search\"\ntitle = \"Search the web for {query}\"\nsubtitle = \"Example\"\nicon = \"search\"\n",
            "web.sh",
            script,
        )?;
        assert!(plugin.query("rust lang").is_empty());
        assert_eq!(plugin.fallback("other", "rust lang"), None);
        let Some(row) = plugin.fallback("search", "rust lang") else {
            panic!("expected the fallback's row");
        };
        assert_eq!(
            (row.title.as_str(), row.subtitle.as_str(), &row.icon),
            ("Search the web for rust lang", "Example", &Icon::Search)
        );
        plugin.invoke("rust lang", &row);
        rx.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(
            plugin.take_action(),
            Some(Action::OpenUrl("https://example.com/?q=rust lang".into()))
        );
        Ok(())
    }

    /// A provider answering every query with one row titled `Got <query>`.
    fn echoing_provider(
        folder: &Path,
    ) -> Result<(ExternalPlugin, mpsc::Receiver<()>), Box<dyn std::error::Error>> {
        make_plugin(
            folder,
            "name = \"echo\"\nexec = \"echo.sh\"\npause_ms = 50\n[[provider]]\nid = \"search\"\n",
            "echo.sh",
            r#"#!/bin/sh
read -r line
id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
query=$(printf '%s' "$line" | sed -n 's/.*"query":"\([^"]*\)".*/\1/p')
printf '{"id":%s,"items":[{"title":"Got %s","action":{"copy":"ok"}}]}\n' "$id" "$query"
"#,
        )
    }

    #[test]
    fn an_answer_lasts_until_the_panel_hides() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (mut plugin, rx) = echoing_provider(folder.path())?;
        plugin.query("ab");
        rx.recv_timeout(Duration::from_secs(2))?;
        assert_eq!(plugin.query("ab").len(), 1);
        plugin.query("a");
        assert_eq!(
            plugin.query("ab").len(),
            1,
            "a query too short for the provider keeps the answer"
        );
        assert!(!plugin.loading());
        Ok(())
    }

    #[test]
    fn a_provider_is_loading_only_while_its_query_is_wanted()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (mut plugin, rx) = make_plugin(
            folder.path(),
            "name = \"slow\"\nexec = \"slow.sh\"\npause_ms = 50\n[[provider]]\nid = \"search\"\n",
            "slow.sh",
            "#!/bin/sh\nread -r line\nsleep 5\n",
        )?;
        plugin.query("ab");
        assert!(plugin.loading(), "loading while typing pauses");
        thread::sleep(Duration::from_millis(300));
        assert!(plugin.loading(), "loading while the request runs");
        plugin.query("a");
        assert!(
            !plugin.loading(),
            "a query too short for the provider cancels it"
        );
        plugin.query("abc");
        thread::sleep(Duration::from_millis(300));
        assert!(plugin.loading());
        plugin.hidden();
        assert!(!plugin.loading(), "hiding the panel cancels it");
        assert!(rx.try_recv().is_err(), "no answer arrives");
        Ok(())
    }

    /// What the plugin `name`, whose `token` is a secret, shows for a query: the token its
    /// request carried, or why it has no answer.
    fn answer_with_token(
        name: &str,
        optional: bool,
    ) -> Result<(String, String), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let (mut plugin, changed) = make_plugin(
            folder.path(),
            &format!(
                "name = \"{name}\"\ntitle = \"Vault\"\nexec = \"token.sh\"\npause_ms = 50\n[[provider]]\nid = \"a\"\n\
                 [[setting]]\nkey = \"token\"\ntitle = \"API token\"\ntype = \"secret\"\noptional = {optional}\n"
            ),
            "token.sh",
            "#!/bin/sh\nread -r line\ntoken=$(printf '%s' \"$line\" | sed 's/.*\"token\":\\([^,}]*\\).*/\\1/; s/\"//g')\nprintf '{\"id\":1,\"items\":[{\"title\":\"%s\"}]}\\n' \"$token\"\n",
        )?;
        plugin.query("ab");
        changed.recv_timeout(Duration::from_secs(5))?;
        let items = plugin.query("ab");
        let item = items.first().ok_or("no row")?;
        Ok((item.title.clone(), item.subtitle.clone()))
    }

    #[test]
    fn a_request_carries_the_plugins_secret_or_says_why_it_cant()
    -> Result<(), Box<dyn std::error::Error>> {
        let row = |title: &str, subtitle: &str| (title.to_owned(), subtitle.to_owned());
        assert_eq!(answer_with_token("vault", false)?, row("hunter2", ""));
        assert_eq!(
            answer_with_token("empty", false)?,
            row("Vault needs its API token", Setting::HOW_TO_STORE)
        );
        assert_eq!(answer_with_token("empty", true)?, row("null", ""));
        assert_eq!(
            answer_with_token("locked", true)?,
            row("Can't read locked.token", "the keychain is locked")
        );
        Ok(())
    }

    #[test]
    fn discover_reports_bad_manifests_and_keeps_good_ones() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        fs::create_dir(folder.path().join("good"))?;
        fs::write(
            folder.path().join("good/plugin.toml"),
            "name = \"good\"\nexec = \"good\"\n[[provider]]\nid = \"p\"\n",
        )?;
        fs::create_dir(folder.path().join("bad"))?;
        fs::write(folder.path().join("bad/plugin.toml"), "name = \"bad\"\n")?;

        let (found, problems) = discover(folder.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].manifest.name, "good");
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("bad/plugin.toml"));
        Ok(())
    }

    #[test]
    fn the_example_plugins_load() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins");
        let (found, problems) = discover(&examples);
        assert!(problems.is_empty(), "{problems:?}");
        let mut names: Vec<&str> = found
            .iter()
            .map(|plugin| plugin.manifest.name.as_str())
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "clipboard",
                "github-notifications",
                "ping",
                "repos",
                "snippets",
                "web-search"
            ]
        );
    }

    #[test]
    fn schema_is_valid_json_and_matches_manifest_defaults() -> Result<(), Box<dyn std::error::Error>>
    {
        let schema: Value = serde_json::from_str(SCHEMA)?;
        assert_eq!(schema["properties"]["mode"]["default"], "oneshot");
        assert_eq!(schema["properties"]["timeout_ms"]["default"], 5_000);
        assert_eq!(schema["properties"]["pause_ms"]["default"], 250);
        assert_eq!(
            schema["properties"]["provider"]["items"]["properties"]["min_chars"]["default"],
            2
        );
        Ok(())
    }
}
