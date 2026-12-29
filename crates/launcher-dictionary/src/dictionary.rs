//! Defines words, for queries that start with a prefix such as `define `, or that are a word
//! nothing else answers. Each platform has its own source: the dictionaries macOS comes with, or
//! on Linux, Wiktionary, once the user downloads it.

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use launcher_core::{
    Action, Icon, Item, Plugin, ResultsChanged, Section, Setting, SettingKind, after_prefix,
    first_word, log,
};

#[cfg(any(target_os = "macos", test))]
mod apple;
#[cfg(target_os = "linux")]
mod stardict;
#[cfg(target_os = "linux")]
mod wiktionary;

pub const NAME: &str = "Dictionary";
/// The prefix says the query is for the dictionary.
const RELEVANCE: u8 = 100;

/// Where a platform's definitions come from. Called on a background thread.
trait Source: Send + Sync {
    fn look_up(&self, word: &str) -> LookedUp;

    /// Fetches what `look_up` reads, once the user agrees to it.
    fn download(&self) -> Result<(), String> {
        Err("there's nothing to download".into())
    }

    /// What to download, when there's a newer dictionary than the one `look_up` reads. Can take a
    /// while, as it may ask a server.
    fn update(&self) -> Option<&'static str> {
        None
    }

    /// Opens `word` in the system's own dictionary.
    fn address(&self, _word: &str) -> Option<String> {
        None
    }
}

#[derive(Debug, PartialEq)]
#[cfg_attr(
    target_os = "macos",
    allow(dead_code, reason = "macOS comes with its dictionaries")
)]
enum LookedUp {
    /// At least one, the likeliest meant first.
    Entries(Vec<Entry>),
    NoEntry,
    /// Says what the download is, such as its name and size.
    NotDownloaded(&'static str),
    Problem(String),
}

#[derive(Debug, PartialEq)]
struct Entry {
    /// The word as the dictionary has it, such as "run" for "ran".
    headword: String,
    /// The first definition, which ↵ copies.
    definition: String,
    /// How the word is said and used, such as "/ɹʌn/ · verb".
    about: String,
    sections: Vec<Section>,
}

impl Entry {
    fn item(&self) -> Item {
        Item {
            title: format!("{}: {}", self.headword, self.definition),
            subtitle: self.about.clone(),
            icon: Icon::Search,
            action: Action::Copy(self.definition.clone()),
            has_detail: true,
            relevance: RELEVANCE,
        }
    }
}

pub struct Dictionary {
    prefix: String,
    shared: Arc<Shared>,
    /// The query is for a definition still to come.
    waiting: bool,
}

/// Between the plugin, on the UI thread, and its background threads.
struct Shared {
    source: Box<dyn Source>,
    state: Mutex<State>,
    changed: ResultsChanged,
}

#[derive(Default)]
struct State {
    /// The word to look up, until it's answered.
    wanted: Option<String>,
    /// Only the latest, so nothing is kept of the words before.
    answered: Option<(String, Arc<LookedUp>)>,
    /// A thread is looking up words. It exits once none is wanted, so an idle plugin keeps none.
    working: bool,
    downloading: bool,
    /// Why the last download failed.
    download_problem: Option<String>,
    /// Whether the source was asked for an update since the panel opened.
    checked: bool,
    /// What an update would download.
    update: Option<&'static str>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks up the wanted words until none is.
    fn work(&self) {
        loop {
            let word = {
                let mut state = self.state();
                let Some(word) = state.wanted.clone() else {
                    state.working = false;
                    return;
                };
                word
            };
            let found = self.source.look_up(&word);
            if let LookedUp::Problem(problem) = &found {
                log!("can't look up a word: {problem}");
            }
            {
                let mut state = self.state();
                if state.wanted.as_ref() != Some(&word) {
                    continue;
                }
                state.wanted = None;
                state.answered = Some((word, Arc::new(found)));
            }
            (self.changed)();
        }
    }

    fn download(&self) {
        let downloaded = self.source.download();
        if let Err(problem) = &downloaded {
            log!("can't download the dictionary: {problem}");
        }
        {
            let mut state = self.state();
            state.downloading = false;
            if downloaded.is_ok() {
                state.update = None;
            }
            state.download_problem = downloaded.err();
            state.answered = None;
        }
        (self.changed)();
    }

    fn check(&self) {
        let update = self.source.update();
        if update.is_some() {
            self.state().update = update;
            (self.changed)();
        }
    }
}

impl Dictionary {
    /// Defines what follows `prefix` and a space.
    pub fn new(prefix: String, changed: ResultsChanged) -> Self {
        #[cfg(target_os = "macos")]
        let source = apple::Apple;
        #[cfg(target_os = "linux")]
        let source = wiktionary::Wiktionary::in_cache();
        Self::with(prefix, Box::new(source), changed)
    }

    fn with(prefix: String, source: Box<dyn Source>, changed: ResultsChanged) -> Self {
        Self {
            prefix,
            shared: Arc::new(Shared {
                source,
                state: Mutex::default(),
                changed,
            }),
            waiting: false,
        }
    }

    /// What the source has on `word`; `None` while it's being looked up in the background.
    fn look_up(&self, word: &str) -> Option<Arc<LookedUp>> {
        let mut state = self.shared.state();
        if let Some((answered, found)) = &state.answered
            && answered == word
        {
            return Some(found.clone());
        }
        state.wanted = Some(word.to_owned());
        if !state.working {
            let shared = self.shared.clone();
            if let Err(error) = spawn(move || shared.work()) {
                state.wanted = None;
                return Some(Arc::new(LookedUp::Problem(error.to_string())));
            }
            state.working = true;
        }
        None
    }

    fn rows(&mut self, word: &str) -> Vec<Item> {
        let (downloading, update) = {
            let state = self.shared.state();
            (state.downloading, state.update)
        };
        self.waiting = downloading;
        if downloading && update.is_none() {
            return vec![notice("Downloading the dictionary…", "")];
        }
        let Some(found) = self.look_up(word) else {
            self.waiting = true;
            return vec![notice(&format!("Looking up “{word}”…"), "")];
        };
        let mut rows = match &*found {
            LookedUp::Entries(entries) => entries.iter().map(Entry::item).collect(),
            LookedUp::NoEntry => vec![notice(&format!("No definition of “{word}”"), "")],
            LookedUp::NotDownloaded(what) => vec![offer("Download the dictionary", what)],
            LookedUp::Problem(problem) => vec![notice("Can't read the dictionary", problem)],
        };
        if !matches!(*found, LookedUp::NotDownloaded(_)) {
            self.check();
            // Last, so it never takes ↵ from a definition.
            rows.extend(update.map(|what| {
                if downloading {
                    notice("Updating the dictionary…", "")
                } else {
                    offer("Update the dictionary", what)
                }
            }));
        }
        let problem = self.shared.state().download_problem.clone();
        rows.extend(problem.map(|problem| notice("Couldn't download the dictionary", &problem)));
        rows
    }

    /// Asks the source for an update in the background, once each time the panel opens.
    fn check(&self) {
        if std::mem::replace(&mut self.shared.state().checked, true) {
            return;
        }
        let shared = self.shared.clone();
        if let Err(error) = spawn(move || shared.check()) {
            log!("can't check for a newer dictionary: {error}");
        }
    }
}

fn spawn(work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    thread::Builder::new()
        .name("dictionary".into())
        .spawn(work)
        .map(drop)
}

/// Offers to download `what`.
fn offer(title: &str, what: &str) -> Item {
    Item {
        action: Action::Invoke {
            id: "download".into(),
            title: title.into(),
        },
        ..notice(title, what)
    }
}

/// A muted row saying why there's no definition.
fn notice(title: &str, subtitle: &str) -> Item {
    Item::notice(title, subtitle, Icon::Search, RELEVANCE)
}

impl Plugin for Dictionary {
    fn name(&self) -> &str {
        NAME
    }

    fn settings() -> Vec<Setting> {
        vec![Setting::new(
            "prefix",
            "Prefix",
            "The word that asks for a definition, followed by a space and the word to define.",
            SettingKind::String {
                default: "define".into(),
            },
        )]
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        self.waiting = false;
        after_prefix(query, &self.prefix)
            .map(|word| self.rows(word))
            .unwrap_or_default()
    }

    fn keyword<'a>(&self, query: &'a str) -> Option<&'a str> {
        first_word(query).filter(|word| *word == self.prefix)
    }

    /// The definition of a query that's one word with an entry. It's looked up only now, as most
    /// queries are answered without it, and its row shows once found.
    fn fallback(&mut self, _id: &str, query: &str) -> Option<Item> {
        if query.contains(char::is_whitespace) {
            return None;
        }
        match &*self.look_up(query)? {
            LookedUp::Entries(entries) => entries.first().map(Entry::item),
            _ => None,
        }
    }

    fn detail(&mut self, _query: &str, item: &Item) -> Vec<Section> {
        let state = self.shared.state();
        let Some((_, found)) = &state.answered else {
            return Vec::new();
        };
        match &**found {
            LookedUp::Entries(entries) => entries
                .iter()
                .find(|entry| entry.item() == *item)
                .map(|entry| entry.sections.clone())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    fn actions(&mut self, _query: &str, _item: &Item) -> Vec<Action> {
        match &self.shared.state().answered {
            Some((word, found)) if matches!(**found, LookedUp::Entries(_)) => self
                .shared
                .source
                .address(word)
                .map(Action::OpenUrl)
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    fn invoke(&mut self, _query: &str, _item: &Item) {
        let mut state = self.shared.state();
        if state.downloading {
            return;
        }
        let shared = self.shared.clone();
        match spawn(move || shared.download()) {
            Ok(()) => {
                state.downloading = true;
                state.download_problem = None;
            }
            Err(error) => state.download_problem = Some(error.to_string()),
        }
    }

    fn loading(&self) -> bool {
        self.waiting
    }

    /// Forgets the last word, so a problem isn't shown again without looking.
    fn hidden(&mut self) {
        let mut state = self.shared.state();
        state.wanted = None;
        state.answered = None;
        state.download_problem = None;
        state.checked = false;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    use super::*;

    /// Knows only "cat", once downloaded.
    struct Fake {
        downloaded: AtomicBool,
        outdated: AtomicBool,
        fails: bool,
    }

    impl Source for Fake {
        fn look_up(&self, word: &str) -> LookedUp {
            if !self.downloaded.load(Ordering::Relaxed) {
                return LookedUp::NotDownloaded("Fake, 1 MB");
            }
            if word == "cat" {
                LookedUp::Entries(vec![cat()])
            } else {
                LookedUp::NoEntry
            }
        }

        fn download(&self) -> Result<(), String> {
            if self.fails {
                return Err("offline".into());
            }
            self.downloaded.store(true, Ordering::Relaxed);
            self.outdated.store(false, Ordering::Relaxed);
            Ok(())
        }

        fn update(&self) -> Option<&'static str> {
            self.outdated
                .load(Ordering::Relaxed)
                .then_some("Fake, 2 MB")
        }

        fn address(&self, word: &str) -> Option<String> {
            Some(format!("dict://{word}"))
        }
    }

    fn cat() -> Entry {
        Entry {
            headword: "cat".into(),
            definition: "a feline".into(),
            about: "noun".into(),
            sections: vec![Section::markdown("Noun", "1. a feline")],
        }
    }

    fn plugin(downloaded: bool, fails: bool) -> (Dictionary, mpsc::Receiver<()>) {
        with(Fake {
            downloaded: AtomicBool::new(downloaded),
            outdated: AtomicBool::new(false),
            fails,
        })
    }

    fn outdated(fails: bool) -> (Dictionary, mpsc::Receiver<()>) {
        with(Fake {
            downloaded: AtomicBool::new(true),
            outdated: AtomicBool::new(true),
            fails,
        })
    }

    fn with(source: Fake) -> (Dictionary, mpsc::Receiver<()>) {
        let (sender, changed) = mpsc::channel();
        let dictionary = Dictionary::with(
            "define".into(),
            Box::new(source),
            Arc::new(move || {
                if let Err(error) = sender.send(()) {
                    log!("the test is over: {error}");
                }
            }),
        );
        (dictionary, changed)
    }

    fn wait(changed: &mpsc::Receiver<()>) -> Result<(), RecvTimeoutError> {
        changed.recv_timeout(Duration::from_secs(5))
    }

    fn titles(dictionary: &mut Dictionary, query: &str) -> Vec<String> {
        dictionary
            .query(query)
            .into_iter()
            .map(|item| item.title)
            .collect()
    }

    #[test]
    fn defines_what_follows_the_prefix() -> Result<(), RecvTimeoutError> {
        let (mut dictionary, changed) = plugin(true, false);
        for query in ["cat", "define", "defined cat"] {
            assert_eq!(titles(&mut dictionary, query), [""; 0], "{query}");
            assert!(!dictionary.loading());
        }
        assert_eq!(dictionary.keyword("define cat"), Some("define"));
        assert_eq!(dictionary.keyword("defined cat"), None);
        assert_eq!(titles(&mut dictionary, "define cat"), ["Looking up “cat”…"]);
        assert!(dictionary.loading(), "so no fallback shows meanwhile");
        wait(&changed)?;
        let rows = dictionary.query("define cat");
        assert_eq!(rows, [cat().item()]);
        assert!(!dictionary.loading());
        assert_eq!(
            dictionary.detail("define cat", &cat().item()),
            cat().sections
        );
        assert_eq!(
            dictionary.actions("define cat", &cat().item()),
            [Action::OpenUrl("dict://cat".into())]
        );
        Ok(())
    }

    #[test]
    fn a_word_without_an_entry_says_so() -> Result<(), RecvTimeoutError> {
        let (mut dictionary, changed) = plugin(true, false);
        dictionary.query("define zxqv");
        wait(&changed)?;
        let rows = dictionary.query("define zxqv");
        assert_eq!(rows, [notice("No definition of “zxqv”", "")]);
        Ok(())
    }

    #[test]
    fn the_fallback_offers_only_single_words_with_an_entry() -> Result<(), RecvTimeoutError> {
        let (mut dictionary, changed) = plugin(true, false);
        assert_eq!(dictionary.fallback("dictionary", "cat flap"), None);
        assert_eq!(dictionary.fallback("dictionary", "cat"), None);
        assert!(
            !dictionary.loading(),
            "the other fallbacks show while it looks"
        );
        wait(&changed)?;
        assert_eq!(dictionary.fallback("dictionary", "cat"), Some(cat().item()));
        assert_eq!(dictionary.fallback("dictionary", "zxqv"), None);
        wait(&changed)?;
        assert_eq!(dictionary.fallback("dictionary", "zxqv"), None);
        Ok(())
    }

    #[test]
    fn downloads_only_when_asked_and_then_defines_the_word() -> Result<(), RecvTimeoutError> {
        let (mut dictionary, changed) = plugin(false, false);
        assert_eq!(dictionary.fallback("dictionary", "cat"), None);
        wait(&changed)?;
        assert_eq!(dictionary.fallback("dictionary", "cat"), None);
        let rows = dictionary.query("define cat");
        let offer = offer("Download the dictionary", "Fake, 1 MB");
        assert_eq!(rows, std::slice::from_ref(&offer));
        dictionary.invoke("define cat", &offer);
        wait(&changed)?;
        dictionary.query("define cat");
        wait(&changed)?;
        assert_eq!(dictionary.query("define cat"), [cat().item()]);
        Ok(())
    }

    #[test]
    fn a_failed_download_says_why_and_is_offered_again() -> Result<(), RecvTimeoutError> {
        let (mut dictionary, changed) = plugin(false, true);
        let offer = offer("Download the dictionary", "Fake, 1 MB");
        dictionary.invoke("define cat", &offer);
        wait(&changed)?;
        dictionary.query("define cat");
        wait(&changed)?;
        assert_eq!(
            dictionary.query("define cat"),
            [offer, notice("Couldn't download the dictionary", "offline")]
        );
        Ok(())
    }

    /// Defines "cat", and waits for the check that starts.
    fn define_and_check(
        dictionary: &mut Dictionary,
        changed: &mpsc::Receiver<()>,
    ) -> Result<Vec<Item>, RecvTimeoutError> {
        dictionary.query("define cat");
        wait(changed)?;
        assert_eq!(dictionary.query("define cat"), [cat().item()]);
        wait(changed)?;
        Ok(dictionary.query("define cat"))
    }

    #[test]
    fn an_update_is_offered_below_the_definitions() -> Result<(), RecvTimeoutError> {
        let (mut dictionary, changed) = outdated(false);
        let offer = offer("Update the dictionary", "Fake, 2 MB");
        assert_eq!(
            define_and_check(&mut dictionary, &changed)?,
            [cat().item(), offer.clone()]
        );
        dictionary.invoke("define cat", &offer);
        wait(&changed)?;
        dictionary.query("define cat");
        wait(&changed)?;
        assert_eq!(dictionary.query("define cat"), [cat().item()]);
        Ok(())
    }

    #[test]
    fn words_are_defined_while_the_dictionary_updates() -> Result<(), RecvTimeoutError> {
        let (mut dictionary, changed) = outdated(false);
        define_and_check(&mut dictionary, &changed)?;
        dictionary.shared.state().downloading = true;
        assert_eq!(
            dictionary.query("define cat"),
            [cat().item(), notice("Updating the dictionary…", "")]
        );
        assert!(dictionary.loading());
        Ok(())
    }

    #[test]
    fn a_failed_update_says_why_and_keeps_defining() -> Result<(), RecvTimeoutError> {
        let (mut dictionary, changed) = outdated(true);
        let offer = offer("Update the dictionary", "Fake, 2 MB");
        define_and_check(&mut dictionary, &changed)?;
        dictionary.invoke("define cat", &offer);
        wait(&changed)?;
        dictionary.query("define cat");
        wait(&changed)?;
        assert_eq!(
            dictionary.query("define cat"),
            [
                cat().item(),
                offer,
                notice("Couldn't download the dictionary", "offline")
            ]
        );
        Ok(())
    }
}
