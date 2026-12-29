//! Reads a dictionary in StarDict's format. `.idx` lists each headword with where its entry is
//! in the text, `.syn` lists other forms with the number of their headword in `.idx`, and
//! `.dict.dz` is the text, gzipped in chunks that unpack on their own. The lists are read through
//! for each word, which takes milliseconds, so nothing of them stays in memory.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use flate2::read::DeflateDecoder;

/// A dictionary's files, by what their names end with.
pub const FILES: [&str; 4] = ["ifo", "idx", "syn", "dict.dz"];
/// Longer than any real entry, so a broken list can't ask for all the memory there is.
const LONGEST_ENTRY: u64 = 4 * 1024 * 1024;

/// How a headword answers the word looked up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    Same,
    /// The word is a form of it, such as "mice" of "mouse".
    Form,
    /// Only when case is ignored, such as "Polish" for "polish".
    Case,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub headword: String,
    pub how: Match,
    offset: u64,
    pub size: u64,
}

/// The file in `folder` whose name ends with `extension`, one of `FILES`.
pub fn file(folder: &Path, extension: &str) -> PathBuf {
    folder.join(format!("dictionary.{extension}"))
}

/// The headwords in the dictionary in `folder` that answer `word`.
pub fn find(folder: &Path, word: &str) -> io::Result<Vec<Found>> {
    // Headwords are matched to a word that starts a sentence too.
    let lowercase = word.to_lowercase();
    let mut forms = Vec::new();
    each_word(&file(folder, "syn"), |form, number: [u8; 4]| {
        if form == word.as_bytes() || form == lowercase.as_bytes() {
            forms.push(u32::from_be_bytes(number));
        }
    })?;
    let mut found = Vec::new();
    let mut number = 0;
    each_word(&file(folder, "idx"), |headword, place: [u8; 8]| {
        let how = if headword == word.as_bytes() {
            Some(Match::Same)
        } else if forms.contains(&number) {
            Some(Match::Form)
        } else {
            headword
                .eq_ignore_ascii_case(word.as_bytes())
                .then_some(Match::Case)
        };
        if let Some(how) = how {
            let place = u64::from_be_bytes(place);
            found.push(Found {
                headword: String::from_utf8_lossy(headword).into_owned(),
                how,
                offset: place >> 32,
                size: place & u64::from(u32::MAX),
            });
        }
        number += 1;
    })?;
    Ok(found)
}

/// Calls `each` with every word in the list at `path` and the `SIZE` bytes that follow it.
fn each_word<const SIZE: usize>(
    path: &Path,
    mut each: impl FnMut(&[u8], [u8; SIZE]),
) -> io::Result<()> {
    let mut list = BufReader::with_capacity(64 * 1024, File::open(path)?);
    let mut word = Vec::new();
    while list.read_until(0, &mut word)? > 0 {
        word.pop();
        let mut numbers = [0; SIZE];
        list.read_exact(&mut numbers)?;
        each(&word, numbers);
        word.clear();
    }
    Ok(())
}

/// The dictionary's text, read a chunk at a time.
pub struct Text {
    file: File,
    /// How much text each chunk holds but the last, which holds less.
    chunk: u64,
    /// Where each chunk starts in the file, and its size there.
    chunks: Vec<(u64, u64)>,
}

impl Text {
    pub fn open(folder: &Path) -> io::Result<Self> {
        Self::read_header(File::open(file(folder, "dict.dz"))?)
    }

    /// Reads the gzip header, where dictzip lists the chunks in a field of its own, "RA".
    fn read_header(file: File) -> io::Result<Self> {
        const CHECKSUM: u8 = 2;
        const EXTRA: u8 = 4;
        const NAME: u8 = 8;
        const COMMENT: u8 = 16;

        let mut header = BufReader::new(file);
        let [first, second, _, flags, ..] = bytes::<10>(&mut header)?;
        if [first, second] != [0x1f, 0x8b] || flags & EXTRA == 0 {
            return Err(broken("isn't in chunks"));
        }
        let mut extra = vec![0; number(&mut header)?.into()];
        header.read_exact(&mut extra)?;
        let mut extra = extra.as_slice();
        let (chunk, sizes) = loop {
            let field = bytes::<2>(&mut extra).map_err(|_| broken("lists no chunks"))?;
            let mut content = vec![0; number(&mut extra)?.into()];
            extra.read_exact(&mut content)?;
            if field == *b"RA" {
                let mut content = content.as_slice();
                let _version = number(&mut content)?;
                let chunk = number(&mut content)?;
                let count = number(&mut content)?;
                let sizes = (0..count)
                    .map(|_| number(&mut content))
                    .collect::<io::Result<Vec<_>>>()?;
                break (chunk, sizes);
            }
        };
        if chunk == 0 {
            return Err(broken("has empty chunks"));
        }
        for text in [NAME, COMMENT] {
            if flags & text != 0 {
                header.read_until(0, &mut Vec::new())?;
            }
        }
        if flags & CHECKSUM != 0 {
            number(&mut header)?;
        }
        let mut start = header.stream_position()?;
        let chunks = sizes
            .into_iter()
            .map(|size| {
                let place = (start, u64::from(size));
                start += u64::from(size);
                place
            })
            .collect();
        Ok(Self {
            file: header.into_inner(),
            chunk: chunk.into(),
            chunks,
        })
    }

    pub fn entry(&mut self, found: &Found) -> io::Result<String> {
        if found.size > LONGEST_ENTRY {
            return Err(broken("has an entry too long to be one"));
        }
        let end = found.offset + found.size;
        let mut entry = Vec::new();
        let mut at = found.offset;
        while at < end {
            let (start, size) = usize::try_from(at / self.chunk)
                .ok()
                .and_then(|index| self.chunks.get(index).copied())
                .ok_or_else(|| broken("ends before an entry does"))?;
            self.file.seek(SeekFrom::Start(start))?;
            let mut text = DeflateDecoder::new((&mut self.file).take(size));
            let before = at % self.chunk;
            io::copy(&mut (&mut text).take(before), &mut io::sink())?;
            let wanted = (end - at).min(self.chunk - before);
            if (&mut text).take(wanted).read_to_end(&mut entry)? as u64 != wanted {
                return Err(broken("ends before an entry does"));
            }
            at += wanted;
        }
        String::from_utf8(entry).map_err(|_| broken("isn't in UTF-8"))
    }
}

fn broken(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("the text {why}"))
}

fn bytes<const SIZE: usize>(from: &mut impl Read) -> io::Result<[u8; SIZE]> {
    let mut bytes = [0; SIZE];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn number(from: &mut impl Read) -> io::Result<u16> {
    bytes(from).map(u16::from_le_bytes)
}

#[cfg(test)]
pub mod tests {
    use std::fs;
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::DeflateEncoder;

    use super::*;

    /// Writes a dictionary of `words`, in chunks of 16 bytes, and `forms`, each with its
    /// headword's number.
    pub fn write(folder: &Path, words: &[(&str, &str)], forms: &[(&str, u32)]) -> io::Result<()> {
        const CHUNK: u16 = 16;
        let (mut index, mut text, mut synonyms) = (Vec::new(), String::new(), Vec::new());
        for (word, entry) in words {
            let place = (text.len() as u64) << 32 | entry.len() as u64;
            index.extend_from_slice(word.as_bytes());
            index.push(0);
            index.extend_from_slice(&place.to_be_bytes());
            text.push_str(entry);
        }
        for (form, number) in forms {
            synonyms.extend_from_slice(form.as_bytes());
            synonyms.push(0);
            synonyms.extend_from_slice(&number.to_be_bytes());
        }

        let mut packed = Vec::new();
        let mut sizes = Vec::new();
        for chunk in text.as_bytes().chunks(CHUNK.into()) {
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(chunk)?;
            // Ends the chunk without ending the stream, as dictzip does.
            encoder.flush()?;
            let chunk = encoder.get_ref().clone();
            sizes.push(u16::try_from(chunk.len()).map_err(io::Error::other)?);
            packed.extend_from_slice(&chunk);
        }
        let count = u16::try_from(sizes.len()).map_err(io::Error::other)?;
        let field: Vec<u8> = [1, CHUNK, count]
            .iter()
            .chain(&sizes)
            .flat_map(|number| number.to_le_bytes())
            .collect();
        let length = u16::try_from(field.len()).map_err(io::Error::other)?;
        let mut packed_file = vec![0x1f, 0x8b, 8, 4 | 8, 0, 0, 0, 0, 0, 3];
        packed_file.extend_from_slice(&(length + 4).to_le_bytes());
        packed_file.extend_from_slice(b"RA");
        packed_file.extend_from_slice(&length.to_le_bytes());
        packed_file.extend_from_slice(&field);
        packed_file.extend_from_slice(b"dictionary.dict\0");
        packed_file.extend_from_slice(&packed);

        fs::write(file(folder, "ifo"), "sametypesequence=h\n")?;
        fs::write(file(folder, "idx"), index)?;
        fs::write(file(folder, "syn"), synonyms)?;
        fs::write(file(folder, "dict.dz"), packed_file)
    }

    #[test]
    fn entries_read_across_chunks_by_headword_form_and_case() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let long = "an entry longer than any one chunk of the text";
        write(
            folder.path(),
            &[
                ("mouse", long),
                ("Polish", "of Poland"),
                ("polish", "shine"),
            ],
            &[("mice", 0), ("polishes", 2)],
        )?;
        let read = |word| -> io::Result<Vec<(String, Match, String)>> {
            let mut text = Text::open(folder.path())?;
            find(folder.path(), word)?
                .into_iter()
                .map(|found| Ok((found.headword.clone(), found.how, text.entry(&found)?)))
                .collect()
        };
        assert_eq!(read("mice")?, [("mouse".into(), Match::Form, long.into())]);
        assert_eq!(read("Mice")?, [("mouse".into(), Match::Form, long.into())]);
        assert_eq!(
            read("polish")?,
            [
                ("Polish".into(), Match::Case, "of Poland".into()),
                ("polish".into(), Match::Same, "shine".into()),
            ]
        );
        assert_eq!(read("zxqv")?, []);
        Ok(())
    }

    #[test]
    fn broken_files_are_an_error() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        write(folder.path(), &[("cat", "a feline")], &[])?;
        let beyond = Found {
            headword: "cat".into(),
            how: Match::Same,
            offset: 1000,
            size: 5,
        };
        assert!(Text::open(folder.path())?.entry(&beyond).is_err());
        fs::write(file(folder.path(), "dict.dz"), "a feline, not packed")?;
        assert!(Text::open(folder.path()).is_err());
        fs::write(file(folder.path(), "idx"), "cat\0abc")?;
        assert!(find(folder.path(), "cat").is_err());
        Ok(())
    }
}
