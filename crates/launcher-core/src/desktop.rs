//! What Linux desktops share with their apps, as freedesktop.org's Base Directory and Desktop
//! Entry specifications say.

use std::env;
use std::path::PathBuf;

use crate::xdg_directory;

/// The data folders, first those whose files win over others of the same name. Flatpak and Snap
/// add theirs to `XDG_DATA_DIRS`.
pub fn data_directories() -> Vec<PathBuf> {
    let home = xdg_directory("XDG_DATA_HOME", ".local/share");
    let shared = env::var_os("XDG_DATA_DIRS")
        .filter(|folders| !folders.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in home.into_iter().chain(env::split_paths(&shared)) {
        if folder.is_absolute() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

/// The locales the user reads, as `locales` names them.
pub fn user_locales() -> Vec<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| env::var(name).ok())
        .find(|locale| !locale.is_empty())
        .map(|locale| locales(&locale))
        .unwrap_or_default()
}

/// The locales a translation can be in for `locale`, such as `sr_RS.UTF-8@latin`, best first.
pub fn locales(locale: &str) -> Vec<String> {
    let (rest, modifier) = match locale.split_once('@') {
        Some((rest, modifier)) => (rest, Some(modifier)),
        None => (locale, None),
    };
    let rest = rest.split('.').next().unwrap_or_default();
    let (language, country) = match rest.split_once('_') {
        Some((language, country)) => (language, Some(country)),
        None => (rest, None),
    };
    let mut locales = Vec::new();
    for place in country
        .map(|country| format!("{language}_{country}"))
        .into_iter()
        .chain([language.to_owned()])
    {
        locales.extend(modifier.map(|modifier| format!("{place}@{modifier}")));
        locales.push(place);
    }
    locales
}

/// The value of `key` in the best of `locales`, best first, where a translation's key is as
/// `Name[de]`; the plain key's without one.
pub fn localized<'a>(
    entries: impl IntoIterator<Item = (&'a str, &'a str)>,
    key: &str,
    locales: &[String],
) -> Option<&'a str> {
    entries
        .into_iter()
        .filter_map(|(entry, value)| {
            let rank = match entry.strip_prefix(key)? {
                "" => locales.len(),
                locale => {
                    let locale = locale.strip_prefix('[')?.strip_suffix(']')?;
                    locales.iter().position(|it| it == locale)?
                }
            };
            Some((rank, value))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, value)| value)
}
