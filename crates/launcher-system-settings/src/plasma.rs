//! The pages of KDE Plasma's System Settings, each a Qt plugin that describes itself.

use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use launcher_core::desktop::{data_directories, localized, user_locales};
use launcher_core::{Icon, log};
use minicbor::Decoder;
use minicbor::data::Type;
use minicbor::decode::Error;

use crate::{Pane, Setting, Source};

const PAGES: &str = "plasma/kcms";
/// The folders of `PAGES` with System Settings' own; `kinfocenter` has another app's.
const FOLDERS: [&str; 3] = ["", "systemsettings", "systemsettings_qwidgets"];

/// How much of a file is read at a time.
const CHUNK: u64 = 64 * 1024;
/// The name of the ELF note Qt puts a plugin's description in, then what precedes it there.
const NOTE: &[u8] = b"qt-project!\0";
const NOTE_SIZES: usize = 12;
/// Qt's versions, before the description.
const HEADER: usize = 4;
/// The key of the plugin's own part of the description.
const METADATA: u8 = 4;

pub struct Plasma;

impl Source for Plasma {
    const KEYWORD_START: Option<usize> = Some(4);

    fn read_panes() -> Vec<Pane> {
        let Some(pages) = plugin_directories()
            .into_iter()
            .map(|folder| folder.join(PAGES))
            .find(|folder| folder.is_dir())
        else {
            return Vec::new();
        };
        let mut reader = Reader {
            locales: user_locales(),
            data: data_directories(),
            plugin: Vec::new(),
        };
        let mut panes: Vec<Pane> = FOLDERS
            .iter()
            .flat_map(|folder| reader.read_folder(&pages.join(folder)))
            .collect();
        panes.sort_by(|left, right| left.name.cmp(&right.name));
        panes
    }
}

/// Where distributions put Qt's plugins, as only Qt knows which it uses.
fn plugin_directories() -> Vec<PathBuf> {
    let set = env::var_os("QT_PLUGIN_PATH").unwrap_or_default();
    let mut folders: Vec<PathBuf> = env::split_paths(&set)
        .filter(|folder| folder.is_absolute())
        .collect();
    folders.extend([
        "/usr/lib/qt6/plugins".into(),
        "/usr/lib64/qt6/plugins".into(),
        format!("/usr/lib/{}-linux-gnu/qt6/plugins", env::consts::ARCH).into(),
    ]);
    folders
}

struct Reader {
    locales: Vec<String>,
    data: Vec<PathBuf>,
    /// The start of the file being read.
    plugin: Vec<u8>,
}

impl Reader {
    fn read_folder(&mut self, folder: &Path) -> Vec<Pane> {
        let entries = match fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) => {
                log!("can't list {}: {error}", folder.display());
                return Vec::new();
            }
        };
        entries
            .filter_map(|entry| match entry {
                Ok(entry) => self.read_page(&entry.path()),
                Err(error) => {
                    log!("can't list {}: {error}", folder.display());
                    None
                }
            })
            .collect()
    }

    /// `None` if the file isn't a page to show here.
    fn read_page(&mut self, path: &Path) -> Option<Pane> {
        if path.extension()? != "so" {
            return None;
        }
        let id = path.file_stem()?.to_str()?;
        self.read_description(path)
            .inspect_err(|error| log!("can't read {}: {error}", path.display()))
            .ok()?;
        let Some(description) = description(&self.plugin) else {
            log!("{} doesn't describe a page of settings", path.display());
            return None;
        };
        let page = Page::read(description)
            .inspect_err(|error| log!("can't read what {} is: {error}", path.display()))
            .ok()?;
        self.pane(id, &page)
    }

    /// Reads the file up to its description, which comes early: memory used to read whole ones
    /// would stay with the process.
    fn read_description(&mut self, path: &Path) -> io::Result<()> {
        let mut file = File::open(path)?;
        self.plugin.clear();
        while description(&self.plugin).is_none() {
            if file.by_ref().take(CHUNK).read_to_end(&mut self.plugin)? == 0 {
                break;
            }
        }
        Ok(())
    }

    fn pane(&self, id: &str, page: &Page) -> Option<Pane> {
        if !page.is_for_desktops || !page.is_for_wayland {
            return None;
        }
        let name = localized(page.names.iter().copied(), "Name", &self.locales)?;
        let keywords = localized(page.keywords.iter().copied(), KEYWORDS, &self.locales);
        Some(Pane {
            name: name.into(),
            icon: self.icon(id),
            address: format!("systemsettings:{id}"),
            settings: keywords
                .map(|keywords| Setting {
                    title: name.into(),
                    keywords: keywords.to_lowercase(),
                    anchor: String::new(),
                })
                .into_iter()
                .collect(),
            settings_last: false,
        })
    }

    /// Of the page's desktop entry, which a few pages lack.
    fn icon(&self, id: &str) -> Icon {
        self.data
            .iter()
            .map(|folder| folder.join("applications").join(format!("{id}.desktop")))
            .find(|entry| entry.is_file())
            .map_or(Icon::SystemSettings, Icon::File)
    }
}

/// The description in a plugin's file, in CBOR.
fn description(plugin: &[u8]) -> Option<&[u8]> {
    let name = plugin.windows(NOTE.len()).position(|part| part == NOTE)?;
    let sizes = plugin.get(name.checked_sub(NOTE_SIZES)?..name)?;
    let size = u32::from_ne_bytes(sizes.get(4..8)?.try_into().ok()?);
    let start = name + NOTE.len();
    plugin
        .get(start..start.checked_add(usize::try_from(size).ok()?)?)?
        .get(HEADER..)
}

const KEYWORDS: &str = "X-KDE-Keywords";

/// What a page says of itself. Its names and keywords have a key for each language.
struct Page<'a> {
    names: Vec<(&'a str, &'a str)>,
    keywords: Vec<(&'a str, &'a str)>,
    is_for_desktops: bool,
    is_for_wayland: bool,
}

impl<'a> Page<'a> {
    fn read(description: &'a [u8]) -> Result<Self, Error> {
        let mut page = Self {
            names: Vec::new(),
            keywords: Vec::new(),
            is_for_desktops: true,
            is_for_wayland: true,
        };
        let mut decoder = Decoder::new(description);
        each(&mut decoder, Decoder::map, |decoder| {
            if decoder.u8()? == METADATA {
                page.read_metadata(decoder)
            } else {
                decoder.skip()
            }
        })?;
        Ok(page)
    }

    fn read_metadata(&mut self, decoder: &mut Decoder<'a>) -> Result<(), Error> {
        each(decoder, Decoder::map, |decoder| match decoder.str()? {
            "KPlugin" => each(decoder, Decoder::map, |decoder| match decoder.str()? {
                "FormFactors" => {
                    self.is_for_desktops = lists(decoder, "desktop")?;
                    Ok(())
                }
                key if key.starts_with("Name") => {
                    self.names.push((key, decoder.str()?));
                    Ok(())
                }
                _ => decoder.skip(),
            }),
            "X-KDE-OnlyShowOnQtPlatforms" => {
                self.is_for_wayland = lists(decoder, "wayland")?;
                Ok(())
            }
            key if key.starts_with(KEYWORDS) => {
                self.keywords.push((key, decoder.str()?));
                Ok(())
            }
            _ => decoder.skip(),
        })
    }
}

/// Whether the list of text that comes next has `wanted`, or is empty, which is no limit.
fn lists(decoder: &mut Decoder, wanted: &str) -> Result<bool, Error> {
    let mut empty = true;
    let mut found = false;
    each(decoder, Decoder::array, |decoder| {
        empty = false;
        found |= decoder.str()? == wanted;
        Ok(())
    })?;
    Ok(empty || found)
}

/// Runs `read` at each entry of the map or list that `open` starts.
fn each<'a>(
    decoder: &mut Decoder<'a>,
    open: impl Fn(&mut Decoder<'a>) -> Result<Option<u64>, Error>,
    mut read: impl FnMut(&mut Decoder<'a>) -> Result<(), Error>,
) -> Result<(), Error> {
    match open(decoder)? {
        Some(count) => (0..count).try_for_each(|_| read(decoder)),
        // Of no stated length, up to a mark.
        None => {
            while decoder.datatype()? != Type::Break {
                read(decoder)?;
            }
            decoder.skip()
        }
    }
}

#[cfg(test)]
mod tests {
    use launcher_core::desktop::locales;
    use minicbor::Encoder;

    use super::*;
    use crate::search;

    /// A plugin's file, as Qt's compiler writes it: maps have no stated length.
    fn plugin(
        write: impl FnOnce(
            &mut Encoder<Vec<u8>>,
        ) -> Result<(), minicbor::encode::Error<std::convert::Infallible>>,
    ) -> io::Result<Vec<u8>> {
        let mut encoder = Encoder::new(Vec::new());
        encoder
            .begin_map()
            .and_then(|encoder| encoder.u8(2)?.str("org.kde.KPluginFactory"))
            .and_then(|encoder| encoder.u8(METADATA)?.begin_map())
            .map_err(io::Error::other)?;
        write(&mut encoder).map_err(io::Error::other)?;
        encoder
            .end()
            .and_then(|encoder| encoder.end())
            .map_err(io::Error::other)?;
        let description = encoder.into_writer();
        let size = u32::try_from(description.len() + HEADER).map_err(io::Error::other)?;
        let mut file = b"\x7fELF and more".to_vec();
        file.extend(12_u32.to_ne_bytes());
        file.extend(size.to_ne_bytes());
        file.extend([0; 4]);
        file.extend(NOTE);
        file.extend([1, 6, 12, 4]);
        file.extend(description);
        file.extend(b"code");
        Ok(file)
    }

    fn pages(folder: &Path) -> io::Result<()> {
        fs::write(
            folder.join("kcm_screen.so"),
            plugin(|encoder| {
                encoder
                    .str("KPlugin")?
                    .begin_map()?
                    .str("Description")?
                    .str("Screens")?
                    .str("Name")?
                    .str("Display Configuration")?
                    .str("Name[de]")?
                    .str("Anzeige")?
                    .end()?
                    .str("X-KDE-Init-Phase")?
                    .u8(0)?
                    .str(KEYWORDS)?
                    .str("Resolution,refresh rate")?
                    .str("X-KDE-Keywords[de]")?
                    .str("Auflösung")?
                    .str("X-KDE-OnlyShowOnQtPlatforms")?
                    .begin_array()?
                    .str("xcb")?
                    .str("wayland")?
                    .end()?;
                Ok(())
            })?,
        )?;
        for (id, table, key, value) in [
            ("x11", false, "X-KDE-OnlyShowOnQtPlatforms", "xcb"),
            ("phone", true, "FormFactors", "handset"),
        ] {
            fs::write(
                folder.join(format!("kcm_{id}.so")),
                plugin(|encoder| {
                    encoder.str("KPlugin")?.begin_map()?.str("Name")?.str(id)?;
                    if !table {
                        encoder.end()?;
                    }
                    encoder.str(key)?.array(1)?.str(value)?;
                    if table {
                        encoder.end()?;
                    }
                    Ok(())
                })?,
            )?;
        }
        fs::write(folder.join("other.so"), "not a plugin")?;
        fs::write(folder.join("notes.txt"), "not a plugin")
    }

    fn read(locale: &str, folder: &Path) -> Vec<Pane> {
        Reader {
            locales: locales(locale),
            data: vec![folder.into()],
            plugin: Vec::new(),
        }
        .read_folder(folder)
    }

    #[test]
    fn finds_pages_for_a_wayland_desktop_by_name_or_keyword() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        pages(folder.path())?;
        let panes = read("en_ZA.UTF-8", folder.path());
        assert_eq!(
            panes.iter().map(|pane| &pane.name).collect::<Vec<_>>(),
            ["Display Configuration"]
        );
        for query in ["display", "resolution", "refresh rate"] {
            let found = search(&panes, query, Plasma::KEYWORD_START);
            assert_eq!(found.len(), 1, "{query}");
            assert_eq!(
                found.first().map(|found| found.item().action),
                Some(launcher_core::Action::OpenUrl(
                    "systemsettings:kcm_screen".into()
                ))
            );
        }
        Ok(())
    }

    #[test]
    fn names_and_keywords_are_in_the_users_language() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        pages(folder.path())?;
        let panes = read("de_AT.UTF-8", folder.path());
        assert_eq!(search(&panes, "anzeige", Plasma::KEYWORD_START).len(), 1);
        assert_eq!(search(&panes, "auflösung", Plasma::KEYWORD_START).len(), 1);
        assert!(search(&panes, "resolution", Plasma::KEYWORD_START).is_empty());
        Ok(())
    }

    #[test]
    fn a_pages_icon_is_its_desktop_entrys() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        pages(folder.path())?;
        let icon = || {
            read("", folder.path())
                .first()
                .map(|pane| pane.icon.clone())
        };
        assert_eq!(icon(), Some(Icon::SystemSettings));
        let entry = folder.path().join("applications/kcm_screen.desktop");
        fs::create_dir(folder.path().join("applications"))?;
        fs::write(&entry, "[Desktop Entry]\nIcon=screen\n")?;
        assert_eq!(icon(), Some(Icon::File(entry)));
        Ok(())
    }
}
