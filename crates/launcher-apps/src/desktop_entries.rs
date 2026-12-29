//! The apps of a Linux desktop: `.desktop` files in the `applications` folder of each data folder,
//! as freedesktop.org's Desktop Entry and Base Directory specifications say.

use std::collections::HashSet;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use launcher_core::log;

use crate::{App, Source, distinguish};

/// Folders inside `applications` are few and shallow; the limit stops a link to one above it.
const MAX_DEPTH: usize = 4;

pub struct DesktopEntries;

impl Source for DesktopEntries {
    /// First those whose entries win over others of the same id. Flatpak and Snap add theirs to
    /// `XDG_DATA_DIRS`.
    fn folders() -> Vec<PathBuf> {
        let listed = |name| env::var_os(name).filter(|folders| !folders.is_empty());
        let home = listed("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(env::home_dir()?.join(".local/share")));
        let shared =
            listed("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let mut folders: Vec<PathBuf> = Vec::new();
        for folder in home.into_iter().chain(env::split_paths(&shared)) {
            let applications = folder.join("applications");
            if folder.is_absolute() && !folders.contains(&applications) {
                folders.push(applications);
            }
        }
        folders
    }

    fn scan(folders: &[PathBuf], cancelled: &dyn Fn() -> bool) -> Option<Vec<App>> {
        let variable = |name| env::var(name).unwrap_or_default();
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .map(variable)
            .into_iter()
            .find(|locale| !locale.is_empty())
            .unwrap_or_default();
        let desktops = variable("XDG_CURRENT_DESKTOP");
        Scan {
            locales: name_locales(&locale),
            desktops: desktops.split(':').collect(),
            seen: HashSet::new(),
            apps: Vec::new(),
            cancelled,
        }
        .run(folders)
    }

    /// Nothing, as `distinguish` has named apps of the same name by their ids.
    fn subtitle(_app: &App) -> String {
        String::new()
    }

    /// Installing an app also rewrites caches there, such as `mimeinfo.cache`.
    fn matters(path: &Path) -> bool {
        // A folder's name has no extension.
        path.extension()
            .is_none_or(|extension| extension == "desktop")
    }
}

/// The icon the entry at `path` names: one of the icon theme, or a picture's full path.
pub fn icon(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path)
        .inspect_err(|error| log!("can't read {}: {error}", path.display()))
        .ok()?;
    let icon =
        entry_lines(&text).find_map(|(key, value)| (key == "Icon").then(|| unescaped(value)))?;
    Some(icon).filter(|icon| !icon.is_empty())
}

struct Scan<'a> {
    /// The locales whose names the user reads, best first.
    locales: Vec<String>,
    desktops: Vec<&'a str>,
    /// The ids of the entries read, even those that aren't shown: one the user hides hides the
    /// system's.
    seen: HashSet<PathBuf>,
    apps: Vec<App>,
    cancelled: &'a dyn Fn() -> bool,
}

impl Scan<'_> {
    fn run(mut self, folders: &[PathBuf]) -> Option<Vec<App>> {
        for folder in folders {
            self.collect(folder, Path::new(""), MAX_DEPTH)?;
        }
        Some(distinguish(self.apps))
    }

    /// Reads the entries in `inside`, a folder of `applications`.
    fn collect(&mut self, applications: &Path, inside: &Path, depth: usize) -> Option<()> {
        let folder = applications.join(inside);
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Some(()),
            Err(error) => {
                log!("can't list {}: {error}", folder.display());
                return Some(());
            }
        };
        for entry in entries {
            if (self.cancelled)() {
                return None;
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    log!("can't list {}: {error}", folder.display());
                    continue;
                }
            };
            let path = entry.path();
            let id = inside.join(entry.file_name());
            if path.extension() == Some(OsStr::new("desktop")) {
                if self.seen.insert(id)
                    && let Some(name) = self.read(&path)
                {
                    self.apps.push(App { name, path });
                }
            } else if depth > 0 && path.is_dir() {
                self.collect(applications, &id, depth - 1)?;
            }
        }
        Some(())
    }

    fn read(&self, path: &Path) -> Option<String> {
        match fs::read_to_string(path) {
            Ok(text) => self.name(&text),
            // As a link to an app that's gone, which its uninstaller left.
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                log!("can't read {}: {error}", path.display());
                None
            }
        }
    }

    /// The name of the app an entry describes, unless it's not one to show here.
    fn name(&self, text: &str) -> Option<String> {
        let mut name = None;
        let mut best = usize::MAX;
        let mut application = false;
        for (key, value) in entry_lines(text) {
            let here = || {
                value
                    .split(';')
                    .any(|desktop| self.desktops.contains(&desktop))
            };
            match key {
                "Type" => application = value == "Application",
                "NoDisplay" | "Hidden" if value == "true" => return None,
                "OnlyShowIn" if !here() => return None,
                "NotShowIn" if here() => return None,
                "TryExec" if !is_installed(&unescaped(value)) => return None,
                _ => {
                    // Without a locale it's the last resort.
                    let rank = match key.strip_prefix("Name") {
                        Some("") => self.locales.len(),
                        Some(locale) => {
                            let locale =
                                locale.strip_prefix('[').and_then(|it| it.strip_suffix(']'));
                            let Some(rank) = self
                                .locales
                                .iter()
                                .position(|it| Some(it.as_str()) == locale)
                            else {
                                continue;
                            };
                            rank
                        }
                        None => continue,
                    };
                    if rank < best {
                        best = rank;
                        name = Some(value);
                    }
                }
            }
        }
        name.filter(|_| application).map(unescaped)
    }
}

/// The keys and values of the group that describes the app, before those of its actions.
fn entry_lines(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .map(str::trim)
        .skip_while(|line| *line != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim_end(), value.trim_start()))
}

fn unescaped(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            text.push(character);
            continue;
        }
        match characters.next() {
            Some('s') => text.push(' '),
            Some('n') => text.push('\n'),
            Some('t') => text.push('\t'),
            Some('r') => text.push('\r'),
            Some(other) => text.push(other),
            None => {}
        }
    }
    text
}

/// The locales an entry can name an app in for `locale`, such as `sr_RS.UTF-8@latin`, best first.
fn name_locales(locale: &str) -> Vec<String> {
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

/// Whether `program`, a path or a name to find in `PATH`, is there.
fn is_installed(program: &str) -> bool {
    let found = |path: &Path| path.is_file();
    if program.contains('/') {
        return found(Path::new(program));
    }
    env::var_os("PATH").is_some_and(|folders| {
        env::split_paths(&folders).any(|folder| found(&folder.join(program)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(desktops: &[&str], locale: &str, folders: &[PathBuf]) -> io::Result<Vec<App>> {
        Scan {
            locales: name_locales(locale),
            desktops: desktops.to_vec(),
            seen: HashSet::new(),
            apps: Vec::new(),
            cancelled: &|| false,
        }
        .run(folders)
        .ok_or_else(|| io::Error::other("a scan nothing cancelled stopped"))
    }

    fn write(folder: &Path, entries: &[(&str, &str)]) -> io::Result<()> {
        for (file, lines) in entries {
            let path = folder.join(file);
            fs::create_dir_all(path.parent().unwrap_or(folder))?;
            fs::write(
                path,
                format!("[Desktop Entry]\nType=Application\n{lines}\n"),
            )?;
        }
        Ok(())
    }

    fn names(apps: Vec<App>) -> Vec<String> {
        apps.into_iter().map(|app| app.name).collect()
    }

    #[test]
    fn only_apps_for_this_desktop_are_listed() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        write(
            folder.path(),
            &[
                ("kate.desktop", "Name=Kate"),
                ("kde/konsole.desktop", "Name=Konsole\nNoDisplay=false"),
                ("handler.desktop", "Name=Handler\nNoDisplay=true"),
                ("removed.desktop", "Name=Removed\nHidden=true"),
                ("tweaks.desktop", "Name=Tweaks\nOnlyShowIn=GNOME;Unity;"),
                ("settings.desktop", "Name=Settings\nOnlyShowIn=GNOME;KDE;"),
                ("not-here.desktop", "Name=Not Here\nNotShowIn=KDE;"),
                ("gone.desktop", "Name=Gone\nTryExec=/nowhere/gone"),
                ("shell.desktop", "Name=Shell\nTryExec=sh"),
                ("link.desktop", "Type=Link\nName=Link"),
                ("nameless.desktop", "Icon=none"),
                ("mimeinfo.cache", "Name=Cache"),
            ],
        )?;
        std::os::unix::fs::symlink("/nowhere/app.desktop", folder.path().join("broken.desktop"))?;
        let found = scan(
            &["KDE"],
            "",
            &[folder.path().into(), folder.path().join("missing")],
        )?;
        assert_eq!(names(found), ["Kate", "Konsole", "Settings", "Shell"]);
        Ok(())
    }

    #[test]
    fn an_entry_hides_later_ones_with_its_id() -> io::Result<()> {
        let (user, system) = (tempfile::tempdir()?, tempfile::tempdir()?);
        write(
            user.path(),
            &[
                ("firefox.desktop", "Name=My Firefox"),
                ("kde/vim.desktop", "Name=Vim\nHidden=true"),
            ],
        )?;
        write(
            system.path(),
            &[
                ("firefox.desktop", "Name=Firefox"),
                ("kde/vim.desktop", "Name=Vim"),
                ("vim.desktop", "Name=Vim"),
            ],
        )?;
        let found = scan(&[], "", &[user.path().into(), system.path().into()])?;
        assert_eq!(
            found,
            [
                App {
                    name: "My Firefox".into(),
                    path: user.path().join("firefox.desktop")
                },
                App {
                    name: "Vim".into(),
                    path: system.path().join("vim.desktop")
                },
            ]
        );
        Ok(())
    }

    #[test]
    fn copies_from_two_packagers_take_their_ids() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        write(
            folder.path(),
            &[
                ("firefox.desktop", "Name=Firefox"),
                ("org.mozilla.firefox.desktop", "Name=Firefox"),
            ],
        )?;
        let found = scan(&[], "", &[folder.path().into()])?;
        assert_eq!(names(found), ["firefox", "org.mozilla.firefox"]);
        Ok(())
    }

    #[test]
    fn names_are_in_the_users_language() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        write(
            folder.path(),
            &[(
                "files.desktop",
                "Name[sr]=Датотеке\nName=Files\nName[sr@latin]=Datoteke\nName[de]=Dateien\nName[pt_BR]=Arquivos\n\
                 [Desktop Action new]\nName=New Window",
            )],
        )?;
        for (locale, expected) in [
            ("en_ZA.UTF-8", "Files"),
            ("C", "Files"),
            ("", "Files"),
            ("de_AT.UTF-8", "Dateien"),
            ("sr_RS.UTF-8@latin", "Datoteke"),
            ("sr_RS", "Датотеке"),
            ("pt_PT", "Files"),
            ("pt_BR", "Arquivos"),
        ] {
            assert_eq!(
                names(scan(&[], locale, &[folder.path().into()])?),
                [expected],
                "{locale}"
            );
        }
        Ok(())
    }

    #[test]
    fn an_entrys_icon_is_its_own_not_an_actions() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        write(
            folder.path(),
            &[
                (
                    "kate.desktop",
                    "Name=Kate\n# Icon=old\nIcon = /opt/a\\sb.png\n[Desktop Action new]\nIcon=new",
                ),
                (
                    "plain.desktop",
                    "Name=Plain\n[Desktop Action new]\nIcon=new",
                ),
            ],
        )?;
        assert_eq!(
            icon(&folder.path().join("kate.desktop")).as_deref(),
            Some("/opt/a b.png")
        );
        assert_eq!(icon(&folder.path().join("plain.desktop")), None);
        Ok(())
    }

    #[test]
    fn caches_beside_the_entries_dont_matter() {
        let folder = Path::new("/usr/share/applications");
        assert!(DesktopEntries::matters(&folder.join("kate.desktop")));
        assert!(DesktopEntries::matters(&folder.join("kde")));
        assert!(!DesktopEntries::matters(&folder.join("mimeinfo.cache")));
    }
}
