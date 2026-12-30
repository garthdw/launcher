//! English Wiktionary, which reader.dict packs as a StarDict dictionary and rebuilds about twice
//! a month.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use launcher_core::html::{Piece, pieces};
use launcher_core::markdown::escape;
use launcher_core::{Section, cache_directory, log, read_if_there, write_whole, written_within};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::stardict::{self, Match};
use crate::{Entry, LookedUp, Source};

/// Always the latest, so no hash of it can be pinned here. It's only ever read as text.
const URL: &str = "https://www.reader-dict.com/file/en/dict-en-en-noetym.zip";
const DOWNLOAD: &str = "Wiktionary in English · 53 MB";
/// Its license asks for the credit.
const CREDIT: &str = "[Wiktionary](https://en.wiktionary.org), packed by \
    [reader.dict](https://www.reader-dict.com), under \
    [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/)";
/// Its folder in the cache.
const FOLDER: &str = "wiktionary-en";
/// The response header with the archive's SHA-256, which tells a new one from ours. The server
/// sends no `ETag`.
const HASH_HEADER: &str = "checksum-sha256";
/// In the dictionary's folder, the hash of the archive it came from.
const VERSION_FILE: &str = "version";
/// Beside it, the hash of the server's archive when last asked, or nothing if it never answered.
/// The file's age is how long ago that was.
const LATEST_FILE: &str = "latest";
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// The archive's size and each file's once unpacked, at most.
const SIZE_LIMIT: u64 = 256 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Enough at half a megabit a second.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// The most headwords shown for a word.
const HEADWORDS: usize = 4;
/// A form with an entry of its own but fewer senses than this, such as "mice" as a verb, is
/// more likely meant as a form.
const FEW_SENSES: usize = 3;

pub struct Wiktionary {
    /// `None` without a home folder.
    folder: Option<PathBuf>,
}

impl Wiktionary {
    pub fn in_cache() -> Self {
        Self {
            folder: cache_directory().map(|cache| cache.join(FOLDER)),
        }
    }
}

impl Source for Wiktionary {
    fn look_up(&self, word: &str) -> LookedUp {
        let Some(folder) = self.folder.as_deref().filter(|path| path.is_dir()) else {
            return LookedUp::NotDownloaded(DOWNLOAD);
        };
        match entries(folder, word) {
            Ok(entries) if entries.is_empty() => LookedUp::NoEntry,
            Ok(entries) => LookedUp::Entries(entries),
            Err(error) => LookedUp::Problem(format!("{}: {error}", folder.display())),
        }
    }

    fn download(&self) -> Result<(), String> {
        let folder = self.folder.as_deref().ok_or("there's no home folder")?;
        let parent = folder.parent().ok_or("there's no cache folder")?;
        // Beside where it goes, so a rename puts all of it there or none.
        let staging = fs::create_dir_all(parent)
            .and_then(|()| tempfile::tempdir_in(parent))
            .map_err(|error| format!("can't write to {}: {error}", parent.display()))?;
        let archive = staging.path().join("archive.zip");
        let version = fetch(&archive)?;
        let new = staging.path().join("new");
        File::open(&archive)
            .and_then(|archive| unpack(archive, &new))
            .and_then(|()| fs::write(new.join(VERSION_FILE), version))
            .and_then(|()| replace(folder, &new, &staging.path().join("old")))
            .map_err(|error| error.to_string())
    }

    fn update(&self) -> Option<&'static str> {
        let folder = self.folder.as_deref().filter(|path| path.is_dir())?;
        outdated(folder, latest)
            .unwrap_or_else(|problem| {
                log!("can't check for a newer dictionary: {problem}");
                false
            })
            .then_some(DOWNLOAD)
    }
}

/// Whether the server has another archive than the one `folder` came from. Calls `ask` for its hash
/// at most once a day, even if that fails.
fn outdated(folder: &Path, ask: impl FnOnce() -> Result<String, String>) -> Result<bool, String> {
    let path = folder.join(LATEST_FILE);
    let mut latest = read_if_there(&path)?.unwrap_or_default();
    if !written_within(&path, CHECK_EVERY) {
        let asked = ask();
        if let Ok(hash) = &asked {
            latest.clone_from(hash);
        }
        write_whole(&path, &latest)
            .map_err(|error| format!("can't write {}: {error}", path.display()))?;
        asked?;
    }
    Ok(!latest.is_empty() && read_if_there(&folder.join(VERSION_FILE))?.as_ref() != Some(&latest))
}

const REDIRECTS: usize = 3;

fn send_https(
    url: &str,
    build: impl Fn(&str) -> attohttpc::RequestBuilder,
) -> Result<attohttpc::Response, String> {
    let mut current = url::Url::parse(url).map_err(|error| error.to_string())?;
    for _ in 0..=REDIRECTS {
        if current.scheme() != "https" {
            return Err("the download leads to no https address".into());
        }
        let response = build(current.as_str())
            .follow_redirects(false)
            .send()
            .map_err(|error| error.to_string())?;
        if response.status().is_redirection() {
            let next = response
                .headers()
                .get("location")
                .and_then(|location| current.join(location.to_str().ok()?).ok())
                .filter(|next| next.scheme() == "https")
                .ok_or_else(|| "the download leads to no https address".to_owned())?;
            current = next;
            continue;
        }
        return response
            .error_for_status()
            .map_err(|error| error.to_string());
    }
    Err("the download redirects too often".into())
}

/// The hash of the server's archive.
fn latest() -> Result<String, String> {
    let response = send_https(URL, |url| attohttpc::head(url).timeout(CONNECT_TIMEOUT))?;
    hash_header(&response).ok_or_else(|| format!("no valid {HASH_HEADER} in the response"))
}

fn hash_header(response: &attohttpc::Response) -> Option<String> {
    let value = response.headers().get(HASH_HEADER)?.to_str().ok()?;
    let value = value.trim().to_ascii_lowercase();
    (value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(value)
}

/// Puts `new` at `folder`, moving what's there to `old`, or back if that fails.
fn replace(folder: &Path, new: &Path, old: &Path) -> io::Result<()> {
    let replaces = folder.exists();
    if replaces {
        fs::rename(folder, old)?;
    }
    fs::rename(new, folder).or_else(|error| {
        if replaces {
            fs::rename(old, folder)?;
        }
        Err(error)
    })
}

/// Downloads to a file, as the archive would take 53 MB of memory, and gives its hash.
fn fetch(archive: &Path) -> Result<String, String> {
    let response = send_https(URL, |url| {
        attohttpc::get(url)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(DOWNLOAD_TIMEOUT)
    })?;
    let expected =
        hash_header(&response).ok_or_else(|| format!("no valid {HASH_HEADER} in the response"))?;
    let hash = File::create(archive)
        .and_then(|file| copy_hashed(response.take(SIZE_LIMIT), file))
        .map_err(|error| error.to_string())?;
    if expected != hash {
        return Err("the download is damaged".into());
    }
    Ok(hash)
}

/// Copies `from` to `to`, and gives the SHA-256 of it in hex.
fn copy_hashed(mut from: impl Read, mut to: impl Write) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0; 16 * 1024];
    loop {
        let read = match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => buffer.get(..read).unwrap_or_default(),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hasher.update(read);
        to.write_all(read)?;
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Puts the dictionary in `archive` in a new folder at `folder`.
fn unpack(archive: File, folder: &Path) -> io::Result<()> {
    fs::create_dir(folder)?;
    let mut archive = ZipArchive::new(archive)?;
    for extension in stardict::FILES {
        let ending = format!(".{extension}");
        let name = archive
            .file_names()
            .filter_map(Result::ok)
            .find(|name| name.ends_with(&ending))
            .map(Cow::into_owned)
            .ok_or_else(|| io::Error::other(format!("no {ending} file in the archive")))?;
        let packed = archive.by_name(&name)?;
        let mut file = File::create(stardict::file(folder, extension))?;
        io::copy(&mut packed.take(SIZE_LIMIT), &mut file)?;
    }
    let about = fs::read_to_string(stardict::file(folder, "ifo"))?;
    if !about.lines().any(|line| line == "sametypesequence=h") {
        return Err(io::Error::other("the dictionary isn't in HTML"));
    }
    Ok(())
}

/// The entries that answer `word`, the likeliest meant first.
fn entries(folder: &Path, word: &str) -> io::Result<Vec<Entry>> {
    let mut found = stardict::find(folder, word)?;
    // The longest entry of a word's forms is the commonest word: "run" rather than "rin" for "ran".
    found.sort_by_key(|found| {
        let order = match found.how {
            Match::Same => 0,
            Match::Form => 1,
            Match::Case => 2,
        };
        (order, Reverse(found.size))
    });
    found.truncate(HEADWORDS);
    let mut text = stardict::Text::open(folder)?;
    let mut read = Vec::new();
    for found in &found {
        let article = Article::read(&text.entry(found)?);
        read.push((found, article));
    }
    if let [(first, article), (second, _), ..] = read.as_slice()
        && first.how == Match::Same
        && second.how == Match::Form
        && article.senses() < FEW_SENSES
    {
        let forms = read
            .iter()
            .filter(|(found, _)| found.how == Match::Form)
            .count();
        if let Some(moved) = read.get_mut(..=forms) {
            moved.rotate_left(1);
        }
    }
    Ok(read
        .into_iter()
        .filter_map(|(found, article)| article.entry(&found.headword))
        .collect())
}

/// An entry's text, read from HTML such as `/kæt/`, then for each part of speech,
/// `<p><b>Noun</b></p><ol><li>A feline.</li><ol><li>A pet.</li></ol></ol>`: a list inside a sense
/// follows it rather than being in it.
#[derive(Default)]
struct Article {
    pronunciation: String,
    /// Each part of speech, or note such as "Synonym".
    parts: Vec<Part>,
}

#[derive(Default)]
struct Part {
    title: String,
    /// Each with its depth, 1 for the outermost list.
    senses: Vec<(usize, String)>,
}

impl Article {
    fn read(html: &str) -> Self {
        let mut article = Self::default();
        let mut depth = 0_usize;
        let mut in_title = false;
        let mut in_picture = false;
        for piece in pieces(html) {
            let mut character = [0; 4];
            let text: &str = match piece {
                Piece::Text(text) => text,
                Piece::Character(found) => found.encode_utf8(&mut character),
                Piece::Tag { name: tag, .. } => {
                    match tag {
                        "p" => {
                            article.parts.push(Part::default());
                            in_title = true;
                        }
                        "/p" => in_title = false,
                        "ol" => depth += 1,
                        "/ol" => depth = depth.saturating_sub(1),
                        "li" => {
                            if let Some(part) = article.parts.last_mut() {
                                part.senses.push((depth, String::new()));
                            }
                        }
                        "svg" => in_picture = true,
                        "/svg" => in_picture = false,
                        _ => {}
                    }
                    match tag {
                        // Otherwise 10² reads as 102.
                        "sup" => "^",
                        // Drawn, so there's no text to show.
                        "svg" => "[formula]",
                        "br" => " ",
                        _ => continue,
                    }
                }
            };
            if in_picture && !matches!(piece, Piece::Tag { name: "svg", .. }) {
                continue;
            }
            match article.parts.last_mut() {
                None => article.pronunciation.push_str(text),
                Some(part) if in_title => part.title.push_str(text),
                Some(part) => {
                    if let Some((_, sense)) = part.senses.last_mut() {
                        sense.push_str(text);
                    }
                }
            }
        }
        article
    }

    fn senses(&self) -> usize {
        self.parts
            .iter()
            .flat_map(|part| &part.senses)
            .filter(|(depth, _)| *depth == 1)
            .count()
    }

    /// `None` without a definition.
    fn entry(&self, headword: &str) -> Option<Entry> {
        let first = self.parts.iter().find(|part| !part.senses.is_empty())?;
        let mut senses = first.senses.iter().map(|(_, sense)| sense.trim());
        let definition = senses.next()?;
        // Some words' senses are in groups, which say nothing of the word.
        let is_group = ["Terms relat", "Senses relat"]
            .iter()
            .any(|start| definition.starts_with(start));
        let definition = senses
            .next()
            .filter(|_| is_group)
            .unwrap_or(definition)
            .to_owned();
        let kind = first.title.trim().to_lowercase();
        let pronunciation = self.pronunciation.trim();
        let about = [pronunciation, &kind]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let spoken = (!pronunciation.is_empty())
            .then(|| Section::markdown("Pronunciation", escape(pronunciation)));
        let parts = self
            .parts
            .iter()
            .map(|part| Section::markdown(part.title.trim(), part.markdown()));
        let sections = spoken
            .into_iter()
            .chain(parts)
            .chain([Section::markdown("Source", CREDIT)])
            .collect();
        Some(Entry {
            headword: headword.into(),
            definition,
            about,
            sections,
        })
    }
}

impl Part {
    /// The senses as a numbered list, with bulleted lists inside it.
    fn markdown(&self) -> String {
        let mut markdown = String::new();
        let mut number = 0;
        // A list inside an item starts where the item's text does.
        let mut inside = 0;
        for (depth, sense) in &self.senses {
            let sense = escape(sense.trim());
            if *depth <= 1 {
                number += 1;
                let marker = format!("{number}. ");
                inside = marker.len();
                markdown.push_str(&format!("{marker}{sense}\n"));
            } else {
                let indent = " ".repeat(inside + (depth - 2) * 2);
                markdown.push_str(&format!("{indent}- {sense}\n"));
            }
        }
        markdown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUSE: &str = "/maʊs/\n<p><b>Noun</b></p><ol><li>(<i>loosely</i>) A small rodent.</li>\
        <ol style=\"list-style-type:lower-alpha\"><li>A quiet&#32;person.</li></ol>\
        <li>A pointer, 10<sup>2</sup> <svg><path d=\"M0\"/></svg>.</li></ol>\
        <p><b>Verb</b></p><ol><li>To creep.</li></ol>";

    fn wiktionary() -> io::Result<(tempfile::TempDir, Wiktionary)> {
        let folder = tempfile::tempdir()?;
        let sense = |senses: usize| {
            format!(
                "<p><b>Noun</b></p><ol>{}</ol>",
                "<li>A sense.</li>".repeat(senses)
            )
        };
        stardict::tests::write(
            folder.path(),
            &[
                (
                    "cat",
                    "<p><b>Noun</b></p><ol><li>Terms relating to animals.</li><ol><li>A feline.</li></ol></ol>",
                ),
                (
                    "mice",
                    "<p><b>Verb</b></p><ol><li>To be distracted.</li></ol>",
                ),
                ("mouse", MOUSE),
                ("rin", &sense(1)),
                ("run", &sense(9)),
                ("running", &sense(5)),
            ],
            &[("mice", 2), ("ran", 3), ("ran", 4), ("running", 4)],
        )?;
        let source = Wiktionary {
            folder: Some(folder.path().into()),
        };
        Ok((folder, source))
    }

    #[test]
    fn asks_for_the_latest_once_a_day_even_if_that_fails() -> Result<(), Box<dyn std::error::Error>>
    {
        let folder = tempfile::tempdir()?;
        let folder = folder.path();
        let not_again = || -> Result<String, String> { panic!("asked again") };
        let a_day_passes = || -> io::Result<()> {
            File::options()
                .write(true)
                .open(folder.join(LATEST_FILE))?
                .set_modified(std::time::SystemTime::now() - CHECK_EVERY)
        };
        fs::write(folder.join(VERSION_FILE), "one")?;
        assert_eq!(
            outdated(folder, || Err("offline".into())),
            Err("offline".into())
        );
        assert_eq!(outdated(folder, not_again), Ok(false));
        a_day_passes()?;
        assert_eq!(outdated(folder, || Ok("one".into())), Ok(false));
        assert_eq!(outdated(folder, not_again), Ok(false));
        a_day_passes()?;
        assert_eq!(outdated(folder, || Ok("two".into())), Ok(true));
        assert_eq!(outdated(folder, not_again), Ok(true), "until it's updated");
        Ok(())
    }

    #[test]
    fn a_new_dictionary_replaces_the_old_or_leaves_it() -> io::Result<()> {
        let parent = tempfile::tempdir()?;
        let path = |name: &str| parent.path().join(name);
        fs::create_dir(path("new"))?;
        fs::write(path("new").join(VERSION_FILE), "one")?;
        replace(&path("folder"), &path("new"), &path("old"))?;
        assert!(replace(&path("folder"), &path("missing"), &path("old")).is_err());
        assert_eq!(
            fs::read_to_string(path("folder").join(VERSION_FILE))?,
            "one"
        );
        fs::create_dir(path("new"))?;
        fs::write(path("new").join(VERSION_FILE), "two")?;
        replace(&path("folder"), &path("new"), &path("old"))?;
        assert_eq!(
            fs::read_to_string(path("folder").join(VERSION_FILE))?,
            "two"
        );
        Ok(())
    }

    #[test]
    fn hashes_what_it_copies() -> io::Result<()> {
        let mut copied = Vec::new();
        assert_eq!(
            copy_hashed(&b"abc"[..], &mut copied)?,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(copied, b"abc");
        Ok(())
    }

    fn look_up(source: &Wiktionary, word: &str) -> Vec<Entry> {
        match source.look_up(word) {
            LookedUp::Entries(entries) => entries,
            LookedUp::NoEntry => Vec::new(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_entry_has_its_pronunciation_and_a_section_for_each_part_of_speech() {
        let Some(mouse) = Article::read(MOUSE).entry("mouse") else {
            panic!("no entry");
        };
        assert_eq!(mouse.definition, "(loosely) A small rodent.");
        assert_eq!(mouse.about, "/maʊs/ · noun");
        let sections: Vec<_> = mouse
            .sections
            .iter()
            .map(|section| (section.title.as_str(), section.text.as_str()))
            .collect();
        assert_eq!(
            sections,
            [
                ("Pronunciation", "\\/maʊs\\/"),
                (
                    "Noun",
                    "1. \\(loosely\\) A small rodent\\.\n   - A quiet person\\.\n\
                     2. A pointer\\, 10\\^2 \\[formula\\]\\.\n"
                ),
                ("Verb", "1. To creep\\.\n"),
                ("Source", CREDIT),
            ]
        );
    }

    #[test]
    fn a_group_of_senses_isnt_the_definition() -> io::Result<()> {
        let (_folder, source) = wiktionary()?;
        let cat = look_up(&source, "cat");
        assert_eq!(cat.first().map(|cat| &*cat.definition), Some("A feline."));
        assert!(look_up(&source, "zxqv").is_empty());
        Ok(())
    }

    #[test]
    fn a_forms_word_comes_before_its_own_entry_only_when_that_has_few_senses() -> io::Result<()> {
        let (_folder, source) = wiktionary()?;
        let headwords = |word| -> Vec<String> {
            look_up(&source, word)
                .into_iter()
                .map(|entry| entry.headword)
                .collect()
        };
        assert_eq!(headwords("mice"), ["mouse", "mice"]);
        assert_eq!(headwords("ran"), ["run", "rin"]);
        assert_eq!(headwords("running"), ["running", "run"]);
        Ok(())
    }

    #[test]
    fn without_the_files_it_offers_them_and_broken_ones_are_a_problem() -> io::Result<()> {
        let (folder, source) = wiktionary()?;
        fs::write(stardict::file(folder.path(), "idx"), "cat\0abc")?;
        assert!(matches!(source.look_up("cat"), LookedUp::Problem(_)));
        folder.close()?;
        assert_eq!(source.look_up("cat"), LookedUp::NotDownloaded(DOWNLOAD));
        Ok(())
    }
}
