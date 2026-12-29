//! Finds the system's settings: the panes of its settings app and the settings in them.

use std::cmp::Reverse;
use std::sync::{Arc, OnceLock};
use std::thread;

use launcher_core::fuzzy::Matcher;
use launcher_core::{Action, Icon, Item, Plugin, ResultsChanged};

#[cfg(target_os = "macos")]
mod extensions;
#[cfg(target_os = "linux")]
mod plasma;

#[cfg(target_os = "macos")]
use extensions::Extensions as Platform;

#[cfg(target_os = "linux")]
use plasma::Plasma as Platform;

pub const NAME: &str = "System Settings";
const MAX_RESULTS: usize = 5;
/// Lets through starts of words and acronyms. Looser matches would put a pane under most apps.
const MIN_PANE_RELEVANCE: u8 = 80;
/// Queries without a word this long start one in too many of the hundreds of settings.
const MIN_WORD: usize = 3;
/// These are below an app whose name starts with the query, at about 90.
const PANE_KEYWORD_RELEVANCE: u8 = 78;
const TITLE_RELEVANCE: u8 = 75;
const KEYWORD_RELEVANCE: u8 = 55;
const PART_KEYWORD_RELEVANCE: u8 = 50;

/// How a platform describes its settings.
trait Source {
    /// How many letters of a keyword find it before it's typed in full. `None` where there are so
    /// many keywords that the start of most apps' names starts one.
    const KEYWORD_START: Option<usize>;

    /// The panes the user can open, in the order equally good matches show.
    fn read_panes() -> Vec<Pane>;
}

struct Pane {
    name: String,
    icon: Icon,
    /// Opens the pane.
    address: String,
    settings: Vec<Setting>,
    /// Whether its settings come after the others', as a pane with most of them would crowd the
    /// rest out.
    settings_last: bool,
}

struct Setting {
    title: String,
    /// Other words for the setting, in lower case, such as "dark" for Appearance.
    keywords: String,
    /// Its place in the pane, which several settings can share, for the address's query. Empty
    /// where only the pane has an address.
    anchor: String,
}

pub struct SystemSettings {
    /// Set once: the panes change only with the system, which restarts the Mac.
    panes: Arc<OnceLock<Vec<Pane>>>,
}

impl SystemSettings {
    /// Reads the panes in the background, then calls `changed`.
    pub fn start(changed: ResultsChanged) -> Self {
        let panes = Arc::new(OnceLock::new());
        thread::spawn({
            let panes = Arc::downgrade(&panes);
            move || {
                let read = Platform::read_panes();
                if let Some(panes) = panes.upgrade()
                    && panes.set(read).is_ok()
                {
                    changed();
                }
            }
        });
        Self { panes }
    }
}

impl Plugin for SystemSettings {
    fn name(&self) -> &str {
        NAME
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        let panes = self.panes.get().map_or(&[][..], Vec::as_slice);
        search(panes, query, Platform::KEYWORD_START)
            .into_iter()
            .map(|found| found.item())
            .collect()
    }
}

struct Found<'a> {
    pane: &'a Pane,
    /// `None` for the pane itself.
    setting: Option<&'a Setting>,
    relevance: u8,
}

impl Found<'_> {
    fn title(&self) -> &str {
        self.setting
            .map_or(&self.pane.name, |setting| &setting.title)
    }

    /// Whether a row for each would look alike or open the same place.
    fn repeats(&self, other: &Self) -> bool {
        let anchor = |found: &Self| found.setting.map(|setting| setting.anchor.clone());
        self.pane.address == other.pane.address
            && (self.title() == other.title() || anchor(self) == anchor(other))
    }

    fn item(&self) -> Item {
        let mut url = self.pane.address.clone();
        if let Some(setting) = self.setting.filter(|setting| !setting.anchor.is_empty()) {
            url.push('?');
            url.push_str(&setting.anchor.replace(' ', "%20"));
        }
        Item {
            title: self.title().to_owned(),
            subtitle: if self.title() == self.pane.name {
                String::new()
            } else {
                self.pane.name.clone()
            },
            icon: self.pane.icon.clone(),
            action: Action::OpenUrl(url),
            has_detail: false,
            relevance: self.relevance,
        }
    }
}

/// The best matches, best first. `keyword_start` is as in `Source`.
fn search<'a>(panes: &'a [Pane], query: &str, keyword_start: Option<usize>) -> Vec<Found<'a>> {
    let mut matcher = Matcher::new(query);
    let query = query.to_lowercase();
    let words: Vec<&str> = words(&query).collect();
    let search_settings = words.iter().any(|word| word.chars().count() >= MIN_WORD);
    let mut matches = Vec::new();
    for pane in panes {
        if let Some(score) = matcher.score(&pane.name) {
            let relevance = matcher.relevance(score);
            if relevance >= MIN_PANE_RELEVANCE {
                matches.push(Found {
                    pane,
                    setting: None,
                    relevance,
                });
            }
        }
        if !search_settings {
            continue;
        }
        matches.extend(pane.settings.iter().filter_map(|setting| {
            Some(Found {
                pane,
                setting: Some(setting),
                relevance: setting_relevance(pane, setting, &words, keyword_start)?,
            })
        }));
    }
    matches.sort_by_key(|found| {
        (
            found.setting.is_some() && found.pane.settings_last,
            Reverse(found.relevance),
            // Among equals the shortest title is the closest match.
            found.title().len(),
        )
    });
    let mut best: Vec<Found> = Vec::new();
    for found in matches {
        if best.len() == MAX_RESULTS {
            break;
        }
        if !best.iter().any(|better| found.repeats(better)) {
            best.push(found);
        }
    }
    best
}

/// `None` unless each word of the query starts one in the title, or is a keyword or enough of one.
fn setting_relevance(
    pane: &Pane,
    setting: &Setting,
    query: &[&str],
    keyword_start: Option<usize>,
) -> Option<u8> {
    let title = setting.title.to_lowercase();
    let in_title = |word: &&str| words(&title).any(|start| start.starts_with(*word));
    let is_keyword = |word: &&str| words(&setting.keywords).any(|keyword| keyword == *word);
    let starts_keyword = |word: &&str| {
        keyword_start.is_some_and(|fewest| word.chars().count() >= fewest)
            && words(&setting.keywords).any(|keyword| keyword.starts_with(*word))
    };
    if !query.iter().all(|word| in_title(word) || is_keyword(word)) {
        return query
            .iter()
            .all(|word| in_title(word) || is_keyword(word) || starts_keyword(word))
            .then_some(PART_KEYWORD_RELEVANCE);
    }
    Some(if setting.title == pane.name {
        PANE_KEYWORD_RELEVANCE
    } else if query.iter().all(in_title) {
        TITLE_RELEVANCE
    } else {
        KEYWORD_RELEVANCE
    })
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(name: &str, settings: &[(&str, &str, &str)]) -> Pane {
        Pane {
            name: name.into(),
            icon: Icon::SystemSettings,
            address: format!("settings:{name}"),
            settings_last: name == "Accessibility",
            settings: settings
                .iter()
                .map(|(title, keywords, anchor)| Setting {
                    title: (*title).into(),
                    keywords: (*keywords).into(),
                    anchor: (*anchor).into(),
                })
                .collect(),
        }
    }

    fn panes() -> Vec<Pane> {
        vec![
            pane(
                "Accessibility",
                &[
                    ("Dark Noise", "", "noise"),
                    ("24-hour clock", "", "clock"),
                    ("Servers", "", "servers"),
                ],
            ),
            pane("Appearance", &[("Appearance", "dark, light", "Main")]),
            pane(
                "Displays",
                &[("Night Shift options", "warmth, lux", "night")],
            ),
            pane(
                "Network",
                &[
                    ("DNS servers", "lookup", "DNS"),
                    ("DNS domains", "lookup", "DNS"),
                    ("VPN on Demand", "", "VPN on Demand"),
                ],
            ),
        ]
    }

    fn titles(query: &str) -> Vec<String> {
        search(&panes(), query, None)
            .iter()
            .map(|found| found.title().to_owned())
            .collect()
    }

    #[test]
    fn finds_panes_by_name_and_settings_by_title_or_keyword() {
        assert_eq!(titles("disp"), ["Displays"]);
        assert_eq!(titles("night shift"), ["Night Shift options"]);
        assert_eq!(titles("shift warmth"), ["Night Shift options"]);
        assert_eq!(
            titles("dark"),
            ["Appearance", "Dark Noise"],
            "a pane's own keywords come first"
        );
        assert!(titles("").is_empty());
        assert!(titles("ight").is_empty(), "only starts of words");
        assert!(titles("war").is_empty(), "only whole keywords");
        assert!(titles("ni").is_empty(), "too short for settings");
        assert!(titles("2+2").is_empty(), "no word is long enough");
    }

    #[test]
    fn part_of_a_keyword_finds_it_where_the_source_allows() {
        let panes = panes();
        let found = |query| {
            search(&panes, query, Some(4))
                .iter()
                .map(|found| (found.title().to_owned(), found.relevance))
                .collect::<Vec<_>>()
        };
        let lookup = |relevance| vec![("DNS servers".to_owned(), relevance)];
        assert_eq!(found("look"), lookup(PART_KEYWORD_RELEVANCE));
        assert_eq!(found("dns look"), lookup(PART_KEYWORD_RELEVANCE));
        assert_eq!(found("lookup"), lookup(KEYWORD_RELEVANCE));
        assert_eq!(found("lux warm").len(), 1, "a short keyword in full");
        assert!(found("loo").is_empty(), "too short");
        assert!(found("lookups").is_empty(), "more than the keyword");
    }

    #[test]
    fn rows_that_look_alike_or_open_the_same_place_show_once() {
        assert_eq!(titles("appearance"), ["Appearance"]);
        assert_eq!(titles("dns"), ["DNS servers"]);
    }

    #[test]
    fn a_crowded_panes_settings_come_last() {
        assert_eq!(titles("servers"), ["DNS servers", "Servers"]);
        assert_eq!(titles("accessibility"), ["Accessibility"]);
    }

    #[test]
    fn opens_the_place_in_the_pane() {
        let panes = panes();
        let action = |query| {
            search(&panes, query, None)
                .first()
                .map(|found| found.item().action)
        };
        let opens = |url: &str| Some(Action::OpenUrl(url.into()));
        assert_eq!(action("network"), opens("settings:Network"));
        assert_eq!(action("vpn"), opens("settings:Network?VPN%20on%20Demand"));
    }
}
