//! Open English WordNet, read from its StarDict files: `.idx` lists each word with where its
//! article is in `.dict`, a word having one for each part of speech, and `.syn` lists irregular
//! forms with the number of a word in `.idx`. The files are read through for each word, which
//! takes milliseconds, so nothing of them stays in memory.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use launcher_core::markdown::escape;
use launcher_core::{Section, cache_directory};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::{Entry, LookedUp, Source};

const URL: &str = "https://github.com/globalwordnet/english-wordnet/releases/download/2026-edition/english-wordnet-2026-stardict.zip";
const SHA256: &str = "be640eb3eec7beae5f33347d0e771a5ce84ba7327564c7b8842265d831f22538";
/// The folder in the archive, the files in it, and the folder they're kept in.
const EDITION: &str = "english-wordnet-2026-stardict";
const DOWNLOAD: &str = "Open English WordNet · 8 MB";
/// Its license asks for the credit.
const CREDIT: &str = "[Open English WordNet 2026](https://en-word.net), from Princeton WordNet, \
    under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)";
const DOWNLOAD_LIMIT: u64 = 16 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Each part of speech's tag in an article and its name, in the order they show.
const KINDS: [(&str, &str); 4] = [
    ("[n]", "noun"),
    ("[v]", "verb"),
    ("[adj]", "adjective"),
    ("[adv]", "adverb"),
];

/// Regular endings, what they stand for, and the part of speech that has them, as WordNet's own
/// search tries them.
const ENDINGS: [(&str, &str, &str); 19] = [
    ("s", "", "noun"),
    ("ses", "s", "noun"),
    ("xes", "x", "noun"),
    ("zes", "z", "noun"),
    ("ches", "ch", "noun"),
    ("shes", "sh", "noun"),
    ("ies", "y", "noun"),
    ("s", "", "verb"),
    ("ies", "y", "verb"),
    ("es", "e", "verb"),
    ("es", "", "verb"),
    ("ed", "e", "verb"),
    ("ed", "", "verb"),
    ("ing", "e", "verb"),
    ("ing", "", "verb"),
    ("er", "", "adjective"),
    ("est", "", "adjective"),
    ("er", "e", "adjective"),
    ("est", "e", "adjective"),
];

pub struct WordNet {
    /// `None` without a home folder.
    directory: Option<PathBuf>,
}

impl WordNet {
    pub fn in_cache() -> Self {
        Self {
            directory: cache_directory().map(|cache| cache.join(EDITION)),
        }
    }
}

impl Source for WordNet {
    fn look_up(&self, word: &str) -> LookedUp {
        let Some(directory) = self.directory.as_deref().filter(|path| path.is_dir()) else {
            return LookedUp::NotDownloaded(DOWNLOAD);
        };
        match articles(directory, word) {
            Ok(articles) => entry(&articles).map_or(LookedUp::NoEntry, LookedUp::Entry),
            Err(error) => LookedUp::Problem(format!("{}: {error}", directory.display())),
        }
    }

    fn download(&self) -> Result<(), String> {
        let directory = self.directory.as_deref().ok_or("there's no home folder")?;
        unpack(&fetch()?, directory).map_err(|error| error.to_string())
    }
}

fn fetch() -> Result<Vec<u8>, String> {
    let mut archive = Vec::new();
    attohttpc::get(URL)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(DOWNLOAD_TIMEOUT)
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| error.to_string())?
        .take(DOWNLOAD_LIMIT)
        .read_to_end(&mut archive)
        .map_err(|error| error.to_string())?;
    let hash: String = Sha256::digest(&archive)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if hash != SHA256 {
        return Err("the file isn't the one expected".into());
    }
    Ok(archive)
}

/// Puts the archive's files in `directory`, all of them or none.
fn unpack(archive: &[u8], directory: &Path) -> io::Result<()> {
    let parent = directory
        .parent()
        .ok_or_else(|| io::Error::other("no folder to unpack into"))?;
    fs::create_dir_all(parent)?;
    let staging = tempfile::tempdir_in(parent)?;
    let new = staging.path().join(EDITION);
    fs::create_dir(&new)?;
    let mut archive = ZipArchive::new(io::Cursor::new(archive))?;
    for extension in ["idx", "dict", "syn"] {
        let mut packed = archive.by_name(&format!("{EDITION}/{EDITION}.{extension}"))?;
        io::copy(&mut packed, &mut File::create(file(&new, extension))?)?;
    }
    fs::rename(new, directory)
}

fn file(directory: &Path, extension: &str) -> PathBuf {
    directory.join(format!("{EDITION}.{extension}"))
}

/// A word as one part of speech.
#[derive(Debug, PartialEq)]
struct Article {
    word: String,
    kind: &'static str,
    /// As the file has it, after the line with the part of speech.
    senses: String,
}

/// How an article's word answers the one looked up, the closest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Match {
    Same,
    /// Such as "Polish" for "polish".
    Case,
    /// Such as "run" for "ran".
    Irregular,
    /// Such as "cat" for "cats", tried only when nothing else answers.
    Regular,
}

/// The articles that answer `word`, the closest first.
fn articles(directory: &Path, word: &str) -> io::Result<Vec<Article>> {
    let same = |found: &[u8]| found.eq_ignore_ascii_case(word.as_bytes());
    let mut irregular = Vec::new();
    each_word(&file(directory, "syn"), |form, number: [u8; 4]| {
        if same(form) {
            irregular.push(u32::from_be_bytes(number));
        }
    })?;
    let stems = stems(word);
    let mut places = Vec::new();
    let mut number = 0;
    each_word(&file(directory, "idx"), |found, place: [u8; 8]| {
        let answers = if found == word.as_bytes() {
            Some(Match::Same)
        } else if same(found) {
            Some(Match::Case)
        } else if irregular.contains(&number) {
            Some(Match::Irregular)
        } else {
            stems
                .iter()
                .any(|(stem, _)| found.eq_ignore_ascii_case(stem.as_bytes()))
                .then_some(Match::Regular)
        };
        if let Some(answers) = answers {
            let place = u64::from_be_bytes(place);
            let found = String::from_utf8_lossy(found).into_owned();
            places.push((answers, found, place >> 32, place & u64::from(u32::MAX)));
        }
        number += 1;
    })?;
    if places.iter().any(|(answers, ..)| *answers < Match::Regular) {
        places.retain(|(answers, ..)| *answers < Match::Regular);
    }

    let mut text = File::open(file(directory, "dict"))?;
    let mut articles = Vec::new();
    for (answers, word, offset, size) in places {
        text.seek(SeekFrom::Start(offset))?;
        let mut article = String::new();
        (&mut text).take(size).read_to_string(&mut article)?;
        let Some((order, article)) = read_article(word, &article) else {
            continue;
        };
        if answers < Match::Regular
            || stems.iter().any(|(stem, kind)| {
                article.word.eq_ignore_ascii_case(stem) && article.kind == *kind
            })
        {
            articles.push((answers, order, article));
        }
    }
    articles.sort_by_key(|(answers, order, _)| (*answers, *order));
    Ok(articles.into_iter().map(|(.., article)| article).collect())
}

/// Calls `each` with every word in the index at `path` and the `SIZE` bytes that follow it.
fn each_word<const SIZE: usize>(
    path: &Path,
    mut each: impl FnMut(&[u8], [u8; SIZE]),
) -> io::Result<()> {
    let mut index = BufReader::with_capacity(64 * 1024, File::open(path)?);
    let mut word = Vec::new();
    while index.read_until(0, &mut word)? > 0 {
        word.pop();
        let mut numbers = [0; SIZE];
        index.read_exact(&mut numbers)?;
        each(&word, numbers);
        word.clear();
    }
    Ok(())
}

/// The words `word` may be a regular form of, each with its part of speech.
fn stems(word: &str) -> Vec<(String, &'static str)> {
    let word = word.to_ascii_lowercase();
    ENDINGS
        .iter()
        .filter_map(|(ending, stem, kind)| {
            let start = word
                .strip_suffix(ending)
                .filter(|start| !start.is_empty())?;
            Some((format!("{start}{stem}"), *kind))
        })
        .collect()
}

/// An article and its part of speech's place in `KINDS`.
fn read_article(word: String, article: &str) -> Option<(usize, Article)> {
    let (tag, senses) = article.split_once('\n')?;
    let (order, (_, kind)) = KINDS
        .iter()
        .enumerate()
        .find(|(_, (known, _))| *known == tag)?;
    Some((
        order,
        Article {
            word,
            kind,
            senses: senses.into(),
        },
    ))
}

fn entry(articles: &[Article]) -> Option<Entry> {
    let first = articles.first()?;
    let (_, definition, _) = first.senses.lines().find_map(sense)?;
    let sections = articles
        .iter()
        .map(|article| {
            let mut title = article.kind.to_owned();
            if let Some(initial) = title.get_mut(..1) {
                initial.make_ascii_uppercase();
            }
            if article.word != first.word {
                title = format!("{title}: {}", article.word);
            }
            Section::markdown(&title, markdown(&article.senses))
        })
        .chain([Section::markdown("Source", CREDIT)])
        .collect();
    Some(Entry {
        definition: definition.into(),
        about: format!("{} · {}", first.word, first.kind),
        sections,
    })
}

/// The number, definition and synonyms in a line such as "1. a feline (synonyms: true cat)";
/// `None` for an example.
fn sense(line: &str) -> Option<(&str, &str, Option<&str>)> {
    let (number, text) = line.split_once(". ")?;
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let (definition, synonyms) = text
        .strip_suffix(')')
        .and_then(|text| text.rsplit_once(" (synonyms: "))
        .map_or((text, None), |(definition, synonyms)| {
            (definition, Some(synonyms))
        });
    Some((number, definition, synonyms))
}

/// The senses as a numbered list, with the synonyms and examples of each in a list inside it.
fn markdown(senses: &str) -> String {
    let mut markdown = String::new();
    let mut indent = String::new();
    for line in senses.lines().filter(|line| !line.trim().is_empty()) {
        if let Some((number, definition, synonyms)) = sense(line) {
            markdown.push_str(&format!("{number}. {}\n", escape(definition)));
            // A list inside an item starts where the item's text does.
            indent = " ".repeat(number.len() + 2);
            if let Some(synonyms) = synonyms {
                markdown.push_str(&format!("{indent}- Synonyms: {}\n", escape(synonyms)));
            }
        } else {
            markdown.push_str(&format!("{indent}- *{}*\n", escape(line.trim())));
        }
    }
    markdown
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes the files as StarDict has them: each word with its article, and each irregular
    /// form with its word's number.
    fn wordnet(
        words: &[(&str, &str)],
        irregular: &[(&str, u32)],
    ) -> io::Result<(tempfile::TempDir, WordNet)> {
        let folder = tempfile::tempdir()?;
        let (mut index, mut text, mut forms) = (Vec::new(), String::new(), Vec::new());
        for (word, article) in words {
            let place = (text.len() as u64) << 32 | article.len() as u64;
            index.extend_from_slice(word.as_bytes());
            index.push(0);
            index.extend_from_slice(&place.to_be_bytes());
            text.push_str(article);
        }
        for (form, number) in irregular {
            forms.extend_from_slice(form.as_bytes());
            forms.push(0);
            forms.extend_from_slice(&number.to_be_bytes());
        }
        fs::write(file(folder.path(), "idx"), index)?;
        fs::write(file(folder.path(), "dict"), text)?;
        fs::write(file(folder.path(), "syn"), forms)?;
        let source = WordNet {
            directory: Some(folder.path().into()),
        };
        Ok((folder, source))
    }

    fn animals() -> io::Result<(tempfile::TempDir, WordNet)> {
        wordnet(
            &[
                (
                    "cat",
                    "[n]\n1. a feline (synonyms: true cat)\n   \"a *big* cat\"\n2. a gossip",
                ),
                ("cat", "[v]\n1. vomit"),
                ("mouse", "[n]\n1. a small rodent"),
                ("polish", "[v]\n1. make shiny"),
                ("Polish", "[adj]\n1. of Poland"),
                ("run", "[adj]\n1. of a stocking"),
                ("run", "[v]\n1. move fast"),
            ],
            &[("mice", 2), ("ran", 6)],
        )
    }

    fn look_up(source: &WordNet, word: &str) -> Option<Entry> {
        match source.look_up(word) {
            LookedUp::Entry(entry) => Some(entry),
            LookedUp::NoEntry => None,
            other => panic!("{other:?}"),
        }
    }

    fn sections(entry: &Entry) -> Vec<&str> {
        entry
            .sections
            .iter()
            .map(|section| section.title.as_str())
            .collect()
    }

    #[test]
    fn an_entry_has_a_section_for_each_part_of_speech() -> io::Result<()> {
        let (_folder, source) = animals()?;
        let Some(cat) = look_up(&source, "Cat") else {
            panic!("no entry");
        };
        assert_eq!(
            (cat.definition.as_str(), cat.about.as_str()),
            ("a feline", "cat · noun")
        );
        assert_eq!(sections(&cat), ["Noun", "Verb", "Source"]);
        assert_eq!(
            cat.sections[0].text,
            "1. a feline\n   - Synonyms: true cat\n   - *\\\"a \\*big\\* cat\\\"*\n2. a gossip\n"
        );
        assert_eq!(look_up(&source, "dog"), None);
        Ok(())
    }

    #[test]
    fn other_forms_find_their_word_as_their_part_of_speech() -> io::Result<()> {
        let (_folder, source) = animals()?;
        let about = |word| look_up(&source, word).map(|entry| entry.about);
        assert_eq!(about("mice").as_deref(), Some("mouse · noun"));
        assert_eq!(about("ran").as_deref(), Some("run · verb"));
        assert_eq!(about("cats").as_deref(), Some("cat · noun"));
        assert_eq!(about("polished").as_deref(), Some("polish · verb"));
        assert_eq!(about("mouseed"), None, "a noun has no past tense");
        Ok(())
    }

    #[test]
    fn the_word_as_typed_comes_before_one_in_another_case() -> io::Result<()> {
        let (_folder, source) = animals()?;
        let titles = |word| {
            look_up(&source, word)
                .iter()
                .flat_map(sections)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(titles("polish"), ["Verb", "Adjective: Polish", "Source"]);
        assert_eq!(titles("Polish"), ["Adjective", "Verb: polish", "Source"]);
        Ok(())
    }

    #[test]
    fn without_the_files_it_offers_them_and_broken_ones_are_a_problem() -> io::Result<()> {
        let (folder, source) = animals()?;
        fs::write(file(folder.path(), "idx"), "cat\0abc")?;
        assert!(matches!(source.look_up("cat"), LookedUp::Problem(_)));
        folder.close()?;
        assert_eq!(source.look_up("cat"), LookedUp::NotDownloaded(DOWNLOAD));
        Ok(())
    }
}
