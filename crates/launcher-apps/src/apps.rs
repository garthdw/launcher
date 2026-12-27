use std::cmp::Reverse;
use std::collections::HashMap;
use std::fs;
use std::hash::Hash;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use launcher_core::fuzzy::{Matcher, folded};
use launcher_core::{
    Action, Icon, Item, Plugin, ResultsChanged, config_directory, log, write_whole,
};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};

pub const NAME: &str = "Apps";
const MAX_RESULTS: usize = 8;
/// Of the apps opened, and of the queries they were opened from.
const MAX_REMEMBERED: usize = 500;
/// The files of `History`, in the config directory.
const OPENED: &str = "frecency";
const PICKED: &str = "picks";
/// Installs and updates touch the folders many times in a burst; rescan once it settles.
const SETTLE: Duration = Duration::from_millis(500);
/// A folder that never goes quiet (a helper logging next to its app) still gets rescanned.
const MAX_SETTLE: Duration = Duration::from_secs(3);

/// Two word starts' worth: frecency reorders close matches but can't overturn a much better one.
const MAX_FRECENCY_BONUS: i32 = 24;
/// Twice frecency's, as is its growth, so one recent pick for a query beats an app opened more.
const MAX_PICKED_BONUS: i32 = 2 * MAX_FRECENCY_BONUS;

const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;
const WEEK: u64 = 7 * DAY;

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct App {
    name: String,
    path: PathBuf,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Usage {
    count: u32,
    last_opened: u64,
}

impl Usage {
    fn weight(self, now: u64) -> f64 {
        let recency = match now.saturating_sub(self.last_opened) {
            age if age < HOUR => 4.0,
            age if age < DAY => 2.0,
            age if age < WEEK => 0.5,
            _ => 0.25,
        };
        f64::from(self.count) * recency
    }

    fn bonus(self, growth: f64, max: i32, now: u64) -> i32 {
        // Saturating float-to-int cast; the weight is never negative.
        ((self.weight(now).ln_1p() * growth) as i32).min(max)
    }
}

/// An app opened from the results for a query.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Pick {
    /// As `folded` gives it, so with no tabs or line breaks.
    query: String,
    path: PathBuf,
}

/// What a line of a history file counts.
trait Remembered: Clone + Eq + Hash {
    fn parse(text: &str) -> Option<Self>;

    /// `None` for one a line can't hold, which would be misread when loaded.
    fn line(&self) -> Option<String>;
}

impl Remembered for PathBuf {
    fn parse(text: &str) -> Option<Self> {
        Some(Self::from(text))
    }

    fn line(&self) -> Option<String> {
        let path = self.to_str().filter(|path| !path.contains('\n'))?;
        Some(path.to_owned())
    }
}

impl Remembered for Pick {
    fn parse(text: &str) -> Option<Self> {
        let (query, path) = text.split_once('\t')?;
        Some(Self {
            query: query.to_owned(),
            path: PathBuf::parse(path)?,
        })
    }

    fn line(&self) -> Option<String> {
        Some(format!("{}\t{}", self.query, self.path.line()?))
    }
}

/// How often and how recently the user opened each app, over all queries and from each one.
#[derive(Default)]
struct History {
    opened: HashMap<PathBuf, Usage>,
    picked: HashMap<Pick, Usage>,
}

impl History {
    fn load(folder: &Path) -> Self {
        Self {
            opened: load_usage(&folder.join(OPENED)),
            picked: load_usage(&folder.join(PICKED)),
        }
    }

    fn record(&mut self, query: &str, path: &Path, now: u64) {
        record(&mut self.opened, path.to_path_buf(), now);
        let pick = Pick {
            query: folded(query),
            path: path.to_path_buf(),
        };
        record(&mut self.picked, pick, now);
    }

    fn serialize(&self) -> Saved {
        Saved {
            opened: serialize_usage(&self.opened),
            picked: serialize_usage(&self.picked),
        }
    }
}

/// Counts an opening, forgetting the weakest of the others over the cap.
fn record<Key: Remembered>(usage: &mut HashMap<Key, Usage>, key: Key, now: u64) {
    let entry = usage.entry(key.clone()).or_default();
    entry.count = entry.count.saturating_add(1);
    entry.last_opened = now;
    // A loop: a loaded history can already be over the cap.
    while usage.len() > MAX_REMEMBERED
        && let Some(weakest) = usage
            .iter()
            .filter(|(remembered, _)| **remembered != key)
            .min_by(|left, right| left.1.weight(now).total_cmp(&right.1.weight(now)))
            .map(|(remembered, _)| remembered.clone())
    {
        usage.remove(&weakest);
    }
}

/// Searches application bundles by name, ranked by match quality and frecency.
pub struct Apps {
    /// The index thread holds it weakly, and stops once it's dropped. Each scan replaces it
    /// whole, so a panic while it's locked can't leave it half-written: it's used even poisoned.
    index: Arc<Mutex<Vec<App>>>,
    history: History,
    saver: Option<Saver>,
    /// Has the index thread rescan. It wakes and ends once this and the watcher's are dropped.
    changes: Sender<()>,
    // Watching stops when this drops.
    _watcher: Option<Arc<Mutex<RecommendedWatcher>>>,
}

impl Apps {
    /// Indexes the app folders in the background and keeps the index current, with the history
    /// kept in the config directory. Calls `changed` when a scan changes the index.
    pub fn start(changed: ResultsChanged) -> Self {
        let history_folder = config_directory();
        if history_folder.is_none() {
            log!("no home folder, so apps are ranked without frecency");
        }
        Self::watching(app_folders(), history_folder, changed)
    }

    /// Without a `history_folder`, apps are ranked by match alone.
    fn watching(
        roots: Vec<PathBuf>,
        history_folder: Option<PathBuf>,
        changed: ResultsChanged,
    ) -> Self {
        let (sender, receiver) = mpsc::channel();
        let watcher = watch(sender.clone()).map(|watcher| Arc::new(Mutex::new(watcher)));
        Self::indexing(roots, history_folder, changed, watcher, (sender, receiver))
    }

    /// Rescans after each burst of `changes`, which the plugin sends when the panel opens, and
    /// `watcher`, if any, once `keep_index` has it watch the roots.
    fn indexing(
        roots: Vec<PathBuf>,
        history_folder: Option<PathBuf>,
        changed: ResultsChanged,
        watcher: Option<Arc<Mutex<RecommendedWatcher>>>,
        (changes, receiver): (Sender<()>, Receiver<()>),
    ) -> Self {
        let roots: Vec<PathBuf> = roots.iter().map(|root| resolve(root)).collect();
        let history = history_folder
            .as_deref()
            .map(History::load)
            .unwrap_or_default();
        let saver = history_folder.map(Saver::start);
        let index = Arc::new(Mutex::new(Vec::new()));
        // Last, so a panic starting the plugin can't leave the scan running.
        thread::spawn({
            let index = Arc::downgrade(&index);
            let watcher = watcher.as_ref().map_or_else(Weak::new, Arc::downgrade);
            move || {
                keep_index(&index, &roots, &watcher, &receiver, &*changed);
            }
        });
        Self {
            index,
            history,
            saver,
            changes,
            _watcher: watcher,
        }
    }
}

impl Plugin for Apps {
    fn name(&self) -> &str {
        NAME
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        let index = self.index.lock().unwrap_or_else(PoisonError::into_inner);
        rank(&index, &self.history, query, now())
            .into_iter()
            .take(MAX_RESULTS)
            .map(|(app, relevance)| Item {
                title: app.name.clone(),
                subtitle: app
                    .path
                    .parent()
                    .map(|folder| folder.display().to_string())
                    .unwrap_or_default(),
                icon: Icon::File(app.path.clone()),
                action: Action::Open(app.path.clone()),
                has_detail: false,
                relevance,
            })
            .collect()
    }

    /// FSEvents sometimes reports nothing, so an app could otherwise stay unlisted until a restart.
    fn shown(&mut self) {
        if self.changes.send(()).is_err() {
            log!("the app index thread stopped; not rescanning");
        }
    }

    fn ran(&mut self, query: &str, action: &Action) {
        let (Action::Open(path), Some(saver)) = (action, &self.saver) else {
            return;
        };
        self.history.record(query, path, now());
        saver.save(self.history.serialize());
    }
}

/// The contents of the history's files.
struct Saved {
    opened: String,
    picked: String,
}

/// Writes the history on its own thread, in order, so a later save can't land before an earlier
/// one. Dropping it waits for the saves queued, so a plugin started next, as when settings turn
/// apps off and on again, reads them; each is two small files.
struct Saver {
    sender: Sender<Saved>,
    thread: Option<JoinHandle<()>>,
}

impl Saver {
    fn start(folder: PathBuf) -> Self {
        let (sender, receiver) = mpsc::channel::<Saved>();
        let thread = thread::spawn(move || {
            while let Ok(saved) = receiver.recv() {
                // Each save is the whole history, so only the newest queued one needs writing;
                // a drop then waits for one write at most.
                let saved = receiver.try_iter().last().unwrap_or(saved);
                for (file, contents) in [(OPENED, saved.opened), (PICKED, saved.picked)] {
                    let path = folder.join(file);
                    if let Err(error) = write_whole(&path, &contents) {
                        log!("can't save {}: {error}", path.display());
                    }
                }
            }
        });
        Self {
            sender,
            thread: Some(thread),
        }
    }

    fn save(&self, saved: Saved) {
        if self.sender.send(saved).is_err() {
            log!("the app history writer stopped; not saving");
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        // Swapping in an unconnected sender closes the channel, which ends the thread once it
        // has written what's queued.
        self.sender = mpsc::channel().0;
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log!("the app history writer panicked");
        }
    }
}

/// The folders macOS installs apps into. Linux will index `.desktop` files instead.
fn app_folders() -> Vec<PathBuf> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let mut roots = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/System/Applications/Utilities"),
        // Keychain Access, Archive Utility and Directory Utility, among others.
        PathBuf::from("/System/Library/CoreServices/Applications"),
    ];
    if let Some(home) = std::env::home_dir() {
        roots.push(home.join("Applications"));
    }
    roots
}

/// Rescans after each burst of changes, until `index` or every sender is dropped, when it returns
/// `None`. Each root is watched from the first scan that finds it (`~/Applications` often doesn't
/// exist), before that scan, so an app added in between is still caught.
fn keep_index(
    index: &Weak<Mutex<Vec<App>>>,
    roots: &[PathBuf],
    watcher: &Weak<Mutex<RecommendedWatcher>>,
    changes: &Receiver<()>,
    changed: &dyn Fn(),
) -> Option<()> {
    let mut watched = vec![false; roots.len()];
    // `None` once `index` is dropped.
    let mut refresh = || -> Option<()> {
        if let Some(watcher) = watcher.upgrade() {
            // Held only to add roots, which a panic adding another doesn't stop.
            let mut watcher = watcher.lock().unwrap_or_else(PoisonError::into_inner);
            for (root, watched) in roots.iter().zip(&mut watched) {
                if *watched || !root.is_dir() {
                    continue;
                }
                match watcher.watch(root, RecursiveMode::Recursive) {
                    Ok(()) => *watched = true,
                    Err(error) => log!("can't watch {}: {error}", root.display()),
                }
            }
        }
        // Scan before locking: `query` takes the same lock on every keystroke.
        let apps = scan(roots, &|| index.strong_count() == 0)?;
        let index = index.upgrade()?;
        let mut current = index.lock().unwrap_or_else(PoisonError::into_inner);
        // Updates write inside bundles in bursts that change nothing here, and every call
        // rebuilds the shown rows.
        if *current == apps {
            return Some(());
        }
        *current = apps;
        // Unlocked first: the shell asks for results again at once.
        drop(current);
        changed();
        Some(())
    };
    refresh()?;
    loop {
        changes.recv().ok()?;
        let deadline = Instant::now() + MAX_SETTLE;
        while Instant::now() < deadline && changes.recv_timeout(SETTLE).is_ok() {}
        refresh()?;
    }
}

/// A watcher that tells `changes` of bundles appearing or going away; `keep_index` adds the roots.
fn watch(changes: Sender<()>) -> Option<RecommendedWatcher> {
    let handler = move |result: notify::Result<notify::Event>| match result {
        Ok(event) if event.paths.iter().any(|path| !inside_bundle(path)) => {
            if changes.send(()).is_err() {
                log!("the app index thread stopped; ignoring folder changes");
            }
        }
        Ok(_) => {}
        Err(error) => log!("app folder watcher: {error}"),
    };
    notify::recommended_watcher(handler)
        .inspect_err(|error| {
            log!("can't watch app folders, so new apps show once the panel opens: {error}")
        })
        .ok()
}

/// Resolves symlinks in the part of `path` that exists, since watchers report resolved paths
/// (`/private/var/…` for `/var/…`) and events are matched against the roots by prefix.
fn resolve(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|ancestor| {
            let rest = path.strip_prefix(ancestor).ok()?;
            Some(fs::canonicalize(ancestor).ok()?.join(rest))
        })
        .unwrap_or_else(|| path.to_path_buf())
}

/// Apps write inside their own bundles (updates, caches); only bundles appearing or going
/// away change the index.
fn inside_bundle(path: &Path) -> bool {
    path.ancestors().skip(1).any(is_bundle)
}

fn is_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "app")
}

/// Finder's name for the app: localized, and often not the bundle's file name ("Find My" for
/// `FindMy.app`). Info.plist names don't match Finder's either, so ask the system.
#[cfg(target_os = "macos")]
fn localized_name(path: &Path) -> Option<String> {
    use std::ffi::c_void;
    use std::ptr::{self, NonNull};

    use objc2_core_foundation::{CFRetained, CFString, CFType, CFURL, kCFURLLocalizedNameKey};

    let url = CFURL::from_file_path(path)?;
    let mut name: *const CFType = ptr::null();
    // SAFETY: the key is CoreFoundation's own constant, and on success `name` holds a +1 retained
    // CFString, which `CFRetained::from_raw` takes ownership of.
    let found = unsafe {
        url.resource_property_for_key(
            kCFURLLocalizedNameKey,
            (&raw mut name).cast::<c_void>(),
            ptr::null_mut(),
        )
    };
    if !found {
        return None;
    }
    let name = unsafe { CFRetained::from_raw(NonNull::new(name.cast_mut())?) };
    let name = name.downcast::<CFString>().ok()?;
    // The name keeps `.app` when the user has chosen to show all extensions.
    let name = name.to_string();
    Some(name.strip_suffix(".app").map(str::to_owned).unwrap_or(name))
}

#[cfg(not(target_os = "macos"))]
fn localized_name(_path: &Path) -> Option<String> {
    None
}

/// `None` if `cancelled` says so between bundles.
fn scan(roots: &[PathBuf], cancelled: &dyn Fn() -> bool) -> Option<Vec<App>> {
    let mut apps = Vec::new();
    for root in roots {
        // One level of plain folders, for vendor folders such as `/Applications/Adobe …/`.
        collect_apps(root, 1, &mut apps, cancelled)?;
    }
    Some(distinguish(apps))
}

/// `apps` in name order, without the copies overlapping roots find twice. Finder can give
/// different bundles one name (`Siri.app` and `Siri AI.app` are both "Siri"); those take their
/// file names, so their rows differ. One app in several folders keeps Finder's name, as its
/// folders tell its rows apart.
fn distinguish(mut apps: Vec<App>) -> Vec<App> {
    apps.sort();
    apps.dedup();
    for alike in apps.chunk_by_mut(|left, right| left.name == right.name) {
        let mut file_names = alike.iter().map(|app| app.path.file_stem());
        let first = file_names.next();
        if file_names.all(|file_name| Some(file_name) == first) {
            continue;
        }
        for app in alike {
            if let Some(file_name) = app.path.file_stem() {
                app.name = file_name.to_string_lossy().into_owned();
            }
        }
    }
    apps.sort();
    apps
}

fn collect_apps(
    folder: &Path,
    depth: usize,
    apps: &mut Vec<App>,
    cancelled: &dyn Fn() -> bool,
) -> Option<()> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Some(()),
        Err(error) => {
            log!("can't list {}: {error}", folder.display());
            return Some(());
        }
    };
    for entry in entries {
        if cancelled() {
            return None;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                log!("can't list {}: {error}", folder.display());
                continue;
            }
        };
        // Updaters stage hidden copies (`.Foo.app`) next to the real bundle.
        if entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if is_bundle(&path)
            && let Some(name) = localized_name(&path)
                .or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()))
        {
            // Apps a bundle offers as its own, such as Xcode's Instruments.
            let offered = path.join("Contents/Applications");
            apps.push(App { name, path });
            collect_apps(&offered, 0, apps, cancelled)?;
        } else if depth > 0 {
            collect_apps(&path, depth - 1, apps, cancelled)?;
        }
    }
    Some(())
}

/// Matching apps, best first, with their relevance. Ties keep the index's name order.
fn rank<'a>(apps: &'a [App], history: &History, query: &str, now: u64) -> Vec<(&'a App, u8)> {
    let mut matcher = Matcher::new(query);
    let query = folded(query);
    let picked: HashMap<&Path, Usage> = history
        .picked
        .iter()
        .filter(|(pick, _)| pick.query == query)
        .map(|(pick, usage)| (pick.path.as_path(), *usage))
        .collect();
    let mut ranked: Vec<(i32, &App, u8)> = apps
        .iter()
        .filter_map(|app| {
            let score = matcher.score(&app.name)?;
            let frecency = history.opened.get(&app.path);
            let picks = picked.get(app.path.as_path());
            let bonus = frecency.map_or(0, |usage| usage.bonus(8.0, MAX_FRECENCY_BONUS, now))
                + picks.map_or(0, |usage| usage.bonus(16.0, MAX_PICKED_BONUS, now));
            // History orders apps among themselves, but says nothing of how well the name
            // matches, which other plugins' results are weighed against.
            Some((score + bonus, app, matcher.relevance(score)))
        })
        .collect();
    ranked.sort_by_key(|(score, _, _)| Reverse(*score));
    ranked
        .into_iter()
        .map(|(_, app, relevance)| (app, relevance))
        .collect()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn load_usage<Key: Remembered>(path: &Path) -> HashMap<Key, Usage> {
    match fs::read_to_string(path) {
        Ok(contents) => parse_usage(&contents),
        Err(error) if error.kind() == io::ErrorKind::NotFound => HashMap::new(),
        Err(error) => {
            log!("can't read {}: {error}", path.display());
            HashMap::new()
        }
    }
}

/// One `count\tlast_opened\t…` line for each key, as `Remembered::line` gives it.
fn parse_usage<Key: Remembered>(contents: &str) -> HashMap<Key, Usage> {
    contents
        .lines()
        .filter_map(|line| {
            let parsed = parse_usage_line(line);
            if parsed.is_none() {
                log!("skipping unreadable app history line: {line:?}");
            }
            parsed
        })
        .collect()
}

fn parse_usage_line<Key: Remembered>(line: &str) -> Option<(Key, Usage)> {
    let mut fields = line.splitn(3, '\t');
    let count = fields.next()?.parse().ok()?;
    let last_opened = fields.next()?.parse().ok()?;
    let key = Key::parse(fields.next()?)?;
    Some((key, Usage { count, last_opened }))
}

fn serialize_usage<Key: Remembered>(usage: &HashMap<Key, Usage>) -> String {
    usage
        .iter()
        .filter_map(|(key, usage)| {
            let Usage { count, last_opened } = usage;
            Some(format!("{count}\t{last_opened}\t{}\n", key.line()?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn apps(names: &[&str]) -> Vec<App> {
        names
            .iter()
            .map(|name| App {
                name: (*name).to_owned(),
                path: PathBuf::from(format!("/Applications/{name}.app")),
            })
            .collect()
    }

    fn ranked_names(apps: &[App], history: &History, query: &str) -> Vec<String> {
        rank(apps, history, query, 1_000_000)
            .into_iter()
            .map(|(app, _)| app.name.clone())
            .collect()
    }

    fn opened(opened: HashMap<PathBuf, Usage>) -> History {
        History {
            opened,
            ..History::default()
        }
    }

    /// The calculator scores 90 for a calculation and 80 for a bare constant such as `pi`.
    #[test]
    fn relevance_is_a_share_of_the_best_match() {
        let installed = apps(&[
            "1Password",
            "Notes",
            "Pixelmator Pro",
            "Preview",
            "Safari",
            "Safe Exam Browser",
            "TextEdit",
            "Visual Studio Code",
        ]);
        let relevance = |query, name: &str| {
            rank(&installed, &History::default(), query, 1_000_000)
                .into_iter()
                .find(|(app, _)| app.name == name)
                .map(|(_, relevance)| relevance)
        };
        assert_eq!(relevance("safari", "Safari"), Some(97));
        assert_eq!(relevance("saf", "Safari"), Some(95));
        assert_eq!(relevance("1pass", "1Password"), Some(96));
        assert_eq!(relevance("vsc", "Visual Studio Code"), Some(86));
        assert_eq!(relevance("pi", "Pixelmator Pro"), Some(85));
        assert_eq!(relevance("e", "TextEdit"), Some(85));
        assert_eq!(relevance("pi", "Preview"), Some(75), "a gap");
        assert_eq!(relevance("e", "Notes"), Some(50), "mid-word");
    }

    #[test]
    fn frecency_orders_apps_but_leaves_relevance_alone() {
        let installed = apps(&["Notes", "TextEdit"]);
        let usage = HashMap::from([(
            PathBuf::from("/Applications/Notes.app"),
            Usage {
                count: 10_000,
                last_opened: 1_000_000,
            },
        )]);
        let ranked: Vec<(&str, u8)> = rank(&installed, &opened(usage), "e", 1_000_000)
            .into_iter()
            .map(|(app, relevance)| (app.name.as_str(), relevance))
            .collect();
        assert_eq!(
            ranked,
            [("Notes", 50), ("TextEdit", 85)],
            "a mid-word match stays below the calculator, however often it's opened"
        );
    }

    fn titles(plugin: &mut Apps, query: &str) -> Vec<String> {
        plugin
            .query(query)
            .into_iter()
            .map(|item| item.title)
            .collect()
    }

    fn quiet() -> ResultsChanged {
        Arc::new(|| {})
    }

    fn eventually(condition: impl FnMut() -> bool) -> bool {
        eventually_within(Duration::from_secs(5), condition)
    }

    /// Indexes `root`, rescanning when the test sends a change rather than when FSEvents
    /// reports one. fseventsd delivers anywhere from a fraction of a second to tens of seconds
    /// after a change under load, as while other tests create thousands of folders, so only
    /// `app_folders_created_later_are_watched` goes through it.
    fn fed(root: &Path, changed: ResultsChanged) -> (Apps, Sender<()>) {
        let (changes, receiver) = mpsc::channel();
        let plugin = Apps::indexing(
            vec![root.to_path_buf()],
            None,
            changed,
            None,
            (changes.clone(), receiver),
        );
        (plugin, changes)
    }

    fn eventually_within(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if condition() {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }

    const INSTALLED: &[&str] = &[
        "App Store",
        "Calendar",
        "Font Book",
        "Mail",
        "Maps",
        "Notes",
        "Safari",
        "Safe Exam Browser",
        "Screen Sharing",
        "Slack",
        "System Settings",
        "TextEdit",
        "Visual Studio Code",
        "Xcode",
    ];

    #[test]
    fn prefix_ranks_first() {
        let installed = apps(INSTALLED);
        let names = ranked_names(&installed, &History::default(), "saf");
        assert_eq!(names, ["Safari", "Safe Exam Browser"]);
    }

    #[test]
    fn acronym_matches_word_starts() {
        let installed = apps(INSTALLED);
        let names = ranked_names(&installed, &History::default(), "vsc");
        assert_eq!(
            names.first().map(String::as_str),
            Some("Visual Studio Code")
        );
        let names = ranked_names(&installed, &History::default(), "ss");
        assert_eq!(
            &names[..2],
            ["Screen Sharing", "System Settings"],
            "two word starts beat a word start and a mid-word s"
        );
    }

    #[test]
    fn frequently_opened_app_rises() {
        let installed = apps(INSTALLED);
        assert_eq!(
            ranked_names(&installed, &History::default(), "ma"),
            ["Mail", "Maps"]
        );
        let usage = HashMap::from([(
            PathBuf::from("/Applications/Maps.app"),
            Usage {
                count: 3,
                last_opened: 1_000_000,
            },
        )]);
        assert_eq!(
            ranked_names(&installed, &opened(usage), "ma"),
            ["Maps", "Mail"]
        );
    }

    #[test]
    fn an_app_picked_for_a_query_rises_for_that_query() {
        let installed = apps(&["Calculator", "Calendar", "Notes", "Annotate Hosts"]);
        let app = |name: &str| PathBuf::from(format!("/Applications/{name}.app"));
        let mut history = opened(HashMap::from([(
            app("Calculator"),
            Usage {
                count: 10_000,
                last_opened: 1_000_000,
            },
        )]));
        history.record("cal", &app("Calendar"), 1_000_000);
        assert_eq!(
            ranked_names(&installed, &history, "Cal"),
            ["Calendar", "Calculator"],
            "one pick beats opening another app often"
        );
        assert_eq!(
            ranked_names(&installed, &history, "ca"),
            ["Calculator", "Calendar"],
            "another query is as before"
        );
        assert_eq!(
            ranked_names(&installed, &history, "notes"),
            ["Notes", "Annotate Hosts"]
        );
    }

    #[test]
    fn picks_round_trip() {
        let pick = |query: &str, path: &str| Pick {
            query: query.into(),
            path: path.into(),
        };
        let usage = Usage {
            count: 2,
            last_opened: 7,
        };
        let picked = HashMap::from([
            (pick("saf", "/Applications/Safari.app"), usage),
            (pick("tab", "/Applications/Tab\tName.app"), usage),
        ]);
        assert_eq!(parse_usage(&serialize_usage(&picked)), picked);
        assert!(parse_usage::<Pick>("2\t7\tno path\n").is_empty());
    }

    #[test]
    fn frecency_doesnt_lift_a_scattered_match() {
        let installed = apps(&["Notes", "Annotate Hosts"]);
        let usage = HashMap::from([(
            PathBuf::from("/Applications/Annotate Hosts.app"),
            Usage {
                count: 10_000,
                last_opened: 1_000_000,
            },
        )]);
        assert_eq!(
            ranked_names(&installed, &opened(usage), "notes"),
            ["Notes", "Annotate Hosts"]
        );
    }

    #[test]
    fn usage_round_trips_and_skips_corrupt_lines() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("nested/frecency");
        let usage = HashMap::from([
            (
                PathBuf::from("/Applications/Safari.app"),
                Usage {
                    count: 3,
                    last_opened: 42,
                },
            ),
            (
                PathBuf::from("/Applications/Tab\tName.app"),
                Usage {
                    count: 1,
                    last_opened: 7,
                },
            ),
        ]);
        write_whole(&path, &serialize_usage(&usage))?;
        assert_eq!(load_usage(&path), usage);
        assert_eq!(
            parse_usage("garbage\n2\t5\t/Applications/Mail.app\nx\t1\t/a.app\n"),
            HashMap::from([(
                PathBuf::from("/Applications/Mail.app"),
                Usage {
                    count: 2,
                    last_opened: 5
                }
            )])
        );
        assert!(load_usage::<PathBuf>(&folder.path().join("missing")).is_empty());
        Ok(())
    }

    #[test]
    fn opening_records_usage() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let mut plugin = Apps::watching(Vec::new(), Some(folder.path().into()), quiet());
        let safari = Path::new("/Applications/Safari.app");
        let open = Action::Open(safari.into());
        plugin.ran("saf", &open);
        plugin.ran("S AF", &open);
        plugin.ran("web", &open);
        let picks = |query: &str| Pick {
            query: query.into(),
            path: safari.into(),
        };
        assert!(eventually(|| {
            let saved = History::load(folder.path());
            let count = |usage: Option<&Usage>| usage.map(|usage| usage.count);
            count(saved.opened.get(safari)) == Some(3)
                && count(saved.picked.get(&picks("saf"))) == Some(2)
                && count(saved.picked.get(&picks("web"))) == Some(1)
        }));
        Ok(())
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn apps_take_finders_name() -> io::Result<()> {
        // Finder shows "Find My" or a translation, never the bundle's file name.
        let path = Path::new("/System/Applications/FindMy.app");
        let apps = scan_all(&[PathBuf::from("/System/Applications")])?;
        let name = apps
            .iter()
            .find(|app| app.path == path)
            .map(|app| &app.name);
        assert!(
            name.is_some_and(|name| name != "FindMy"),
            "FindMy.app scanned as {name:?}"
        );
        Ok(())
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn keychain_access_is_found() -> io::Result<()> {
        let path = Path::new("/System/Library/CoreServices/Applications/Keychain Access.app");
        let apps = scan_all(&app_folders())?;
        assert!(apps.iter().any(|app| app.path == path));
        Ok(())
    }

    fn scan_all(roots: &[PathBuf]) -> io::Result<Vec<App>> {
        scan(roots, &|| false).ok_or_else(|| io::Error::other("a scan nothing cancelled stopped"))
    }

    #[test]
    fn scan_finds_bundles_one_folder_deep() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        for folder in [
            "Safari.app/Contents/Helper.app",
            "Vendor/Tool.app",
            "Vendor/Deeper/Hidden.app",
            "Not An App",
            ".Safari Update.app",
        ] {
            fs::create_dir_all(root.path().join(folder))?;
        }
        fs::write(root.path().join("notes.app"), "not a bundle")?;
        let names = |roots: &[PathBuf]| -> io::Result<Vec<String>> {
            Ok(scan_all(roots)?.into_iter().map(|app| app.name).collect())
        };
        let missing = root.path().join("missing");
        assert_eq!(
            names(&[root.path().to_path_buf(), missing])?,
            ["Safari", "Tool"]
        );
        // `/System/Applications/Utilities` is a root and inside one.
        let vendor = root.path().join("Vendor");
        assert_eq!(
            names(&[root.path().to_path_buf(), vendor])?,
            ["Hidden", "Safari", "Tool"]
        );
        assert_eq!(scan(&[root.path().to_path_buf()], &|| true), None);
        Ok(())
    }

    #[test]
    fn apps_a_bundle_offers_are_found() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        for folder in [
            "Xcode.app/Contents/Applications/Instruments.app",
            "Xcode.app/Contents/Library/Agent.app",
            "Vendor/Suite.app/Contents/Applications/Tool.app",
        ] {
            fs::create_dir_all(root.path().join(folder))?;
        }
        let names: Vec<String> = scan_all(&[root.path().to_path_buf()])?
            .into_iter()
            .map(|app| app.name)
            .collect();
        assert_eq!(names, ["Instruments", "Suite", "Tool", "Xcode"]);
        Ok(())
    }

    #[test]
    fn apps_finder_names_alike_take_their_file_names() {
        let app = |name: &str, path: &str| App {
            name: name.into(),
            path: path.into(),
        };
        let index = distinguish(vec![
            app("Siri", "/System/Applications/Siri.app"),
            app("Safari", "/Applications/Safari.app"),
            app("Siri", "/System/Applications/Siri AI.app"),
            app("Safari", "/Applications/Safari.app"),
            app("Zed Éditeur", "/Applications/Zed.app"),
            app("Zed Éditeur", "/Users/me/Applications/Zed.app"),
        ]);
        assert_eq!(
            index,
            [
                app("Safari", "/Applications/Safari.app"),
                app("Siri", "/System/Applications/Siri.app"),
                app("Siri AI", "/System/Applications/Siri AI.app"),
                app("Zed Éditeur", "/Applications/Zed.app"),
                app("Zed Éditeur", "/Users/me/Applications/Zed.app"),
            ],
            "an app found twice is one app, and copies in two folders keep Finder's name"
        );
    }

    #[test]
    fn ignores_changes_inside_bundles() {
        assert!(!inside_bundle(Path::new("/Applications/Safari.app")));
        assert!(!inside_bundle(Path::new("/Applications/Vendor")));
        assert!(inside_bundle(Path::new(
            "/Applications/Safari.app/Contents/Info.plist"
        )));
    }

    #[test]
    fn new_apps_appear_and_tell_the_shell() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("Safari.app"))?;
        let (sender, receiver) = mpsc::channel();
        let changed: ResultsChanged = Arc::new(move || {
            if sender.send(()).is_err() {
                log!("the test stopped listening");
            }
        });
        let (mut plugin, changes) = fed(root.path(), changed);
        receiver.recv_timeout(Duration::from_secs(5))?;
        assert_eq!(titles(&mut plugin, "saf"), ["Safari"]);
        assert!(plugin.query("saf").iter().all(
            |item| matches!((&item.icon, &item.action), (Icon::File(icon), Action::Open(app)) if icon == app)
        ), "an app shows its own icon");
        fs::create_dir(root.path().join("Zed.app"))?;
        changes.send(())?;
        receiver.recv_timeout(Duration::from_secs(5))?;
        assert_eq!(titles(&mut plugin, "zed"), ["Zed"]);
        Ok(())
    }

    #[test]
    fn opening_the_panel_finds_an_app_the_watcher_missed() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("Safari.app"))?;
        let (mut plugin, _changes) = fed(root.path(), quiet());
        assert!(eventually(|| titles(&mut plugin, "saf") == ["Safari"]));
        fs::create_dir(root.path().join("Zed.app"))?;
        plugin.shown();
        assert!(eventually(|| titles(&mut plugin, "zed") == ["Zed"]));
        Ok(())
    }

    #[test]
    fn a_panic_holding_the_index_loses_no_apps() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("Safari.app"))?;
        let (mut plugin, changes) = fed(root.path(), quiet());
        assert!(eventually(|| titles(&mut plugin, "saf") == ["Safari"]));
        let held = std::panic::catch_unwind(|| {
            let _held = plugin.index.lock();
            panic!("panicking with the index locked");
        });
        assert!(held.is_err() && plugin.index.is_poisoned());
        assert_eq!(titles(&mut plugin, "saf"), ["Safari"]);
        fs::create_dir(root.path().join("Zed.app"))?;
        changes.send(()).map_err(io::Error::other)?;
        assert!(
            eventually(|| titles(&mut plugin, "zed") == ["Zed"]),
            "rescans still replace the index"
        );
        Ok(())
    }

    #[test]
    fn turning_apps_off_stops_its_scan() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        // Far more than scan in the second the thread gets to end.
        for index in 0..2000 {
            fs::create_dir(root.path().join(format!("{index}.app")))?;
        }
        let called = Arc::new(AtomicBool::new(false));
        let changed: ResultsChanged = Arc::new({
            let called = called.clone();
            move || called.store(true, Ordering::Relaxed)
        });
        // The index thread holds the only other reference.
        let running = Arc::downgrade(&changed);
        drop(Apps::watching(
            vec![root.path().to_path_buf()],
            None,
            changed,
        ));
        assert!(
            eventually_within(Duration::from_secs(1), || running.strong_count() == 0),
            "the index thread ends"
        );
        assert!(!called.load(Ordering::Relaxed), "nothing to refresh");
        Ok(())
    }

    #[test]
    fn app_folders_created_later_are_watched() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let applications = home.path().join("Applications");
        let mut plugin = Apps::watching(vec![applications.clone()], None, quiet());
        fs::create_dir_all(applications.join("Zed.app"))?;
        plugin.shown();
        assert!(eventually(|| titles(&mut plugin, "zed") == ["Zed"]));
        // Through FSEvents, so it waits as long as a loaded machine can take. A create has once
        // gone unreported while later changes came, so a second app gets a second chance.
        let delivery = Duration::from_secs(60);
        fs::create_dir(applications.join("Yak.app"))?;
        let mut found = eventually_within(delivery, || titles(&mut plugin, "yak") == ["Yak"]);
        if !found {
            fs::create_dir(applications.join("Kiwi.app"))?;
            found = eventually_within(delivery, || titles(&mut plugin, "kiwi") == ["Kiwi"]);
        }
        assert!(found, "a folder that appears is watched");
        Ok(())
    }

    #[test]
    fn constant_writes_dont_hold_off_rescans() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("Safari.app"))?;
        let (mut plugin, changes) = fed(root.path(), quiet());
        assert!(eventually(|| titles(&mut plugin, "saf") == ["Safari"]));
        let stop = Arc::new(AtomicBool::new(false));
        // A change every 100 ms, as an app writing a log inside the folder makes.
        let writer = thread::spawn({
            let stop = stop.clone();
            move || {
                while !stop.load(Ordering::Relaxed) && changes.send(()).is_ok() {
                    thread::sleep(Duration::from_millis(100));
                }
            }
        });
        fs::create_dir(root.path().join("Zed.app"))?;
        let found = eventually_within(MAX_SETTLE * 2, || titles(&mut plugin, "zed") == ["Zed"]);
        stop.store(true, Ordering::Relaxed);
        assert!(writer.join().is_ok());
        assert!(found);
        Ok(())
    }

    #[test]
    fn opening_trims_an_overfull_history_to_the_cap() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let mut plugin = Apps::watching(Vec::new(), Some(folder.path().into()), quiet());
        plugin.history.opened = (0..MAX_REMEMBERED * 2)
            .map(|index| {
                let path = PathBuf::from(format!("/Applications/{index}.app"));
                (path, Usage::default())
            })
            .collect();
        plugin.ran("saf", &Action::Open("/Applications/Safari.app".into()));
        assert_eq!(plugin.history.opened.len(), MAX_REMEMBERED);
        Ok(())
    }

    #[test]
    fn opening_a_new_app_when_full_keeps_it() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let mut plugin = Apps::watching(Vec::new(), Some(folder.path().into()), quiet());
        let now = now();
        plugin.history.opened = (0..MAX_REMEMBERED)
            .map(|index| {
                let usage = Usage {
                    count: 2,
                    last_opened: now,
                };
                (PathBuf::from(format!("/Applications/{index}.app")), usage)
            })
            .collect();
        let safari = Path::new("/Applications/Safari.app");
        plugin.ran("saf", &Action::Open(safari.into()));
        assert!(plugin.history.opened.contains_key(safari));
        assert_eq!(plugin.history.opened.len(), MAX_REMEMBERED);
        Ok(())
    }

    #[test]
    fn a_restarted_plugin_sees_the_last_open_before_it() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let safari = PathBuf::from("/Applications/Safari.app");
        // As when settings turn apps off and straight back on.
        for opens in 1..=20 {
            let mut plugin = Apps::watching(Vec::new(), Some(folder.path().into()), quiet());
            plugin.ran("saf", &Action::Open(safari.clone()));
            drop(plugin);
            let saved = History::load(folder.path());
            let count = saved.opened.get(&safari).map(|usage| usage.count);
            assert_eq!(count, Some(opens));
        }
        Ok(())
    }

    #[test]
    fn newlines_in_paths_dont_corrupt_frecency() {
        let safari = PathBuf::from("/Applications/Safari.app");
        let usage = Usage {
            count: 1,
            last_opened: 7,
        };
        let saved = serialize_usage(&HashMap::from([
            (safari.clone(), usage),
            (PathBuf::from("/Applications/Two\nLines.app"), usage),
        ]));
        assert_eq!(parse_usage(&saved), HashMap::from([(safari, usage)]));
    }
}
