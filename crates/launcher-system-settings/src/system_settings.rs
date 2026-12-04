//! Finds the system's settings: the panes of macOS's System Settings and the settings in them.

use std::cmp::Reverse;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::thread;

use launcher_core::fuzzy::Matcher;
use launcher_core::{Action, Icon, Item, Plugin, ResultsChanged};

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

/// Over half of all settings are in this pane, so they come after the others'.
const ACCESSIBILITY: &str = "com.apple.Accessibility-Settings.extension";

struct Pane {
    name: String,
    /// The extension that shows the pane, which has its icon.
    path: PathBuf,
    identifier: String,
    settings: Vec<Setting>,
}

struct Setting {
    title: String,
    /// Other words for the setting, in lower case, such as "dark" for Appearance.
    keywords: String,
    /// Its place in the pane, which several settings can share.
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
                let read = read_panes();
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
    fn name(&self) -> &'static str {
        NAME
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        let panes = self.panes.get().map_or(&[][..], Vec::as_slice);
        search(panes, query)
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
        self.pane.identifier == other.pane.identifier
            && (self.title() == other.title() || anchor(self) == anchor(other))
    }

    fn item(&self) -> Item {
        let mut url = format!("x-apple.systempreferences:{}", self.pane.identifier);
        if let Some(setting) = self.setting {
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
            icon: Icon::File(self.pane.path.clone()),
            action: Action::OpenUrl(url),
            has_detail: false,
            relevance: self.relevance,
        }
    }
}

/// The best matches, best first.
fn search<'a>(panes: &'a [Pane], query: &str) -> Vec<Found<'a>> {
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
                relevance: setting_relevance(pane, setting, &words)?,
            })
        }));
    }
    matches.sort_by_key(|found| {
        (
            found.setting.is_some() && found.pane.identifier == ACCESSIBILITY,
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

/// `None` unless each word of the query starts one in the title or is a keyword.
fn setting_relevance(pane: &Pane, setting: &Setting, query: &[&str]) -> Option<u8> {
    let title = setting.title.to_lowercase();
    let in_title = |word: &&str| words(&title).any(|start| start.starts_with(*word));
    // Whole keywords only: there are so many that the start of most apps' names starts one.
    let is_keyword = |word: &&str| words(&setting.keywords).any(|keyword| keyword == *word);
    if !query.iter().all(|word| in_title(word) || is_keyword(word)) {
        return None;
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

/// Linux desktops' settings will be read here too.
#[cfg(not(target_os = "macos"))]
fn read_panes() -> Vec<Pane> {
    Vec::new()
}

#[cfg(target_os = "macos")]
use macos::read_panes;

#[cfg(target_os = "macos")]
mod macos {
    use std::path::{Path, PathBuf};
    use std::{fs, ptr};

    use launcher_core::log;
    use objc2_core_foundation::{
        CFArray, CFBoolean, CFBundle, CFData, CFDictionary, CFPropertyListCreateWithData,
        CFRetained, CFString, CFType, CFURL,
    };

    use super::{Pane, Setting};

    const EXTENSIONS: &str = "/System/Library/ExtensionKit/Extensions";
    const EXTENSION_POINT: &str = "com.apple.Settings.extension.ui";
    const BATTERY: &str = "com.apple.Battery-Settings.extension";
    /// Shown only with certain devices or accounts; a link to one that isn't shown does nothing.
    const OFTEN_HIDDEN: [&str; 6] = [
        "com.apple.CD-DVD-Settings.extension",
        "com.apple.ClassKit-Settings.extension",
        "com.apple.Classroom-Settings.extension",
        "com.apple.FollowUpSettings.FollowUpSettingsExtension",
        "com.apple.Game-Controller-Settings.extension",
        "com.apple.HeadphoneSettings",
    ];

    type Dictionary = CFDictionary<CFString, CFType>;

    pub fn read_panes() -> Vec<Pane> {
        let entries = match fs::read_dir(EXTENSIONS) {
            Ok(entries) => entries,
            Err(error) => {
                log!("can't list {EXTENSIONS}, so settings aren't searched: {error}");
                return Vec::new();
            }
        };
        let mut panes: Vec<Pane> = entries
            .filter_map(|entry| match entry {
                Ok(entry) => read_pane(entry.path()),
                Err(error) => {
                    log!("can't list {EXTENSIONS}: {error}");
                    None
                }
            })
            .collect();
        panes.sort_by(|left, right| left.name.cmp(&right.name));
        panes
    }

    /// `None` if the extension isn't a settings pane that a link opens.
    fn read_pane(path: PathBuf) -> Option<Pane> {
        // CoreFoundation keeps every bundle it makes, and most extensions here aren't settings.
        // Property lists hold ASCII text as is, whether they're binary or XML.
        let information = fs::read(path.join("Contents/Info.plist")).ok()?;
        if !information
            .windows(EXTENSION_POINT.len())
            .any(|window| window == EXTENSION_POINT.as_bytes())
        {
            return None;
        }
        let bundle = CFBundle::new(None, Some(&*CFURL::from_directory_path(&path)?))?;
        let info = |key| bundle.value_for_info_dictionary_key(Some(&CFString::from_str(key)));
        let extension = dictionary(info("EXAppExtensionAttributes")?)?;
        if string(&extension, "EXExtensionPointIdentifier")? != EXTENSION_POINT {
            return None;
        }
        let attributes = dictionary(value(&extension, "SettingsExtensionAttributes")?)?;
        let has_link = value(&attributes, "allowsXAppleSystemPreferencesURLScheme")?
            .downcast::<CFBoolean>()
            .is_ok_and(|allowed| allowed.as_bool());
        let identifier = text(info("CFBundleIdentifier")?)?;
        if !has_link || OFTEN_HIDDEN.contains(&identifier.as_str()) {
            return None;
        }
        // The system names this pane by whether the Mac has a battery, not in the bundle's name.
        let name = if identifier == BATTERY {
            let key = CFString::from_str("BATTERY_PREF_TITLE");
            bundle.localized_string(Some(&key), None, None)?.to_string()
        } else {
            text(info("CFBundleDisplayName").or_else(|| info("CFBundleName"))?)?
        };
        let settings = string(&attributes, "searchTermsFileName")
            .and_then(|file| {
                bundle.resource_url(
                    Some(&CFString::from_str(&file)),
                    Some(&CFString::from_str("searchTerms")),
                    None,
                )
            })
            .and_then(|url| read_settings(&url.to_file_path()?))
            .unwrap_or_default();
        Some(Pane {
            name,
            path,
            identifier,
            settings,
        })
    }

    /// The settings in a pane's search terms: for each anchor, titles with their keywords.
    fn read_settings(path: &Path) -> Option<Vec<Setting>> {
        let contents = fs::read(path)
            .inspect_err(|error| log!("can't read {}: {error}", path.display()))
            .ok()?;
        // SAFETY: the format and error may be null when they're not wanted.
        let terms = unsafe {
            CFPropertyListCreateWithData(
                None,
                Some(&CFData::from_bytes(&contents)),
                0,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        let Some(terms) = terms.and_then(dictionary) else {
            log!("{} isn't a property list of search terms", path.display());
            return None;
        };
        let mut settings = Vec::new();
        let (anchors, groups) = terms.to_vecs();
        for (anchor, group) in anchors.iter().zip(groups) {
            let Some(strings) = dictionary(group)
                .and_then(|group| value(&group, "localizableStrings"))
                .and_then(array)
            else {
                continue;
            };
            settings.extend(strings.iter().filter_map(|entry| {
                let entry = dictionary(entry)?;
                Some(Setting {
                    title: string(&entry, "title")?,
                    keywords: string(&entry, "index").unwrap_or_default().to_lowercase(),
                    anchor: anchor.to_string(),
                })
            }));
        }
        settings.shrink_to_fit();
        Some(settings)
    }

    fn value(dictionary: &Dictionary, key: &str) -> Option<CFRetained<CFType>> {
        dictionary.get(&CFString::from_str(key))
    }

    fn string(dictionary: &Dictionary, key: &str) -> Option<String> {
        text(value(dictionary, key)?)
    }

    fn text(value: CFRetained<CFType>) -> Option<String> {
        Some(value.downcast::<CFString>().ok()?.to_string())
    }

    fn dictionary(value: CFRetained<CFType>) -> Option<CFRetained<Dictionary>> {
        let dictionary = value.downcast::<CFDictionary>().ok()?;
        // SAFETY: a property list's dictionaries have string keys, and any value is a CFType.
        Some(unsafe { CFRetained::cast_unchecked(dictionary) })
    }

    fn array(value: CFRetained<CFType>) -> Option<CFRetained<CFArray<CFType>>> {
        let array = value.downcast::<CFArray>().ok()?;
        // SAFETY: anything in a property list's array is a CFType.
        Some(unsafe { CFRetained::cast_unchecked(array) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(name: &str, settings: &[(&str, &str, &str)]) -> Pane {
        Pane {
            name: name.into(),
            path: format!("/{name}.appex").into(),
            identifier: format!("com.apple.{name}-Settings.extension"),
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
            pane("Displays", &[("Night Shift options", "warm", "night")]),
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
        search(&panes(), query)
            .iter()
            .map(|found| found.title().to_owned())
            .collect()
    }

    #[test]
    fn finds_panes_by_name_and_settings_by_title_or_keyword() {
        assert_eq!(titles("disp"), ["Displays"]);
        assert_eq!(titles("night shift"), ["Night Shift options"]);
        assert_eq!(titles("shift warm"), ["Night Shift options"]);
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
    fn rows_that_look_alike_or_open_the_same_place_show_once() {
        assert_eq!(titles("appearance"), ["Appearance"]);
        assert_eq!(titles("dns"), ["DNS servers"]);
    }

    #[test]
    fn accessibilitys_settings_come_last() {
        assert_eq!(titles("servers"), ["DNS servers", "Servers"]);
        assert_eq!(titles("accessibility"), ["Accessibility"]);
    }

    #[test]
    fn opens_the_place_in_the_pane() {
        let panes = panes();
        let action = |query| {
            search(&panes, query)
                .first()
                .map(|found| found.item().action)
        };
        let opens = |url: &str| Some(Action::OpenUrl(format!("x-apple.systempreferences:{url}")));
        assert_eq!(
            action("network"),
            opens("com.apple.Network-Settings.extension")
        );
        assert_eq!(
            action("vpn"),
            opens("com.apple.Network-Settings.extension?VPN%20on%20Demand")
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn reads_the_systems_panes() {
        let panes = read_panes();
        let network = panes
            .iter()
            .find(|pane| pane.identifier == "com.apple.Network-Settings.extension");
        assert!(network.is_some_and(|pane| !pane.settings.is_empty()));
        assert!(
            panes.iter().all(|pane| !pane.name.ends_with("Extension")),
            "names are those people see"
        );
    }
}
