//! The panes of macOS's System Settings, each an app extension with its search terms.

use std::path::{Path, PathBuf};
use std::{fs, ptr};

use launcher_core::{Icon, log};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFBundle, CFData, CFDictionary, CFPropertyListCreateWithData, CFRetained,
    CFString, CFType, CFURL,
};

use crate::{Pane, Setting, Source};

const EXTENSIONS: &str = "/System/Library/ExtensionKit/Extensions";
const EXTENSION_POINT: &str = "com.apple.Settings.extension.ui";
/// Over half of all settings are in this pane.
const ACCESSIBILITY: &str = "com.apple.Accessibility-Settings.extension";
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

pub struct Extensions;

impl Source for Extensions {
    const KEYWORD_START: Option<usize> = None;

    fn read_panes() -> Vec<Pane> {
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
        icon: Icon::File(path),
        address: format!("x-apple.systempreferences:{identifier}"),
        settings,
        settings_last: identifier == ACCESSIBILITY,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_systems_panes() {
        let panes = Extensions::read_panes();
        let network = panes.iter().find(|pane| {
            pane.address == "x-apple.systempreferences:com.apple.Network-Settings.extension"
        });
        assert!(network.is_some_and(|pane| !pane.settings.is_empty()));
        assert!(
            panes.iter().all(|pane| !pane.name.ends_with("Extension")),
            "names are those people see"
        );
    }
}
