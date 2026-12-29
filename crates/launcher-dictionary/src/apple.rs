//! The dictionaries turned on in macOS's Dictionary app. Dictionary Services gives an entry as
//! one line of text, whose parts are found here by the marks the dictionaries put between them.

use launcher_core::Section;
use launcher_core::markdown::escape;

use crate::Entry;

/// Parts of speech, which start a section when they follow the pronunciation, or when senses,
/// forms or grammar follow them; elsewhere they're words of a definition.
const KINDS: [&str; 10] = [
    "noun",
    "verb",
    "adjective",
    "adverb",
    "pronoun",
    "preposition",
    "conjunction",
    "determiner",
    "exclamation",
    "abbreviation",
];
/// What follows the senses, each a section.
const NOTES: [&str; 5] = ["PHRASES", "PHRASAL", "DERIVATIVES", "ORIGIN", "USAGE"];

#[cfg(target_os = "macos")]
pub struct Apple;

#[cfg(target_os = "macos")]
impl crate::Source for Apple {
    fn look_up(&self, word: &str) -> crate::LookedUp {
        use objc2_core_foundation::{CFRange, CFString};
        use objc2_core_services::DCSCopyTextDefinition;

        let text = CFString::from_str(word);
        let whole = CFRange {
            location: 0,
            length: text.length(),
        };
        // SAFETY: the range is the text's, and no dictionary means those the user turned on.
        let found = unsafe { DCSCopyTextDefinition(None, &text, whole) };
        found.map_or(crate::LookedUp::NoEntry, |found| {
            crate::LookedUp::Entries(vec![read(word, &found.to_string())])
        })
    }

    fn address(&self, word: &str) -> Option<String> {
        let mut address = String::from("dict://");
        for byte in word.bytes() {
            if byte.is_ascii_alphanumeric() {
                address.push(byte.into());
            } else {
                address.push_str(&format!("%{byte:02X}"));
            }
        }
        Some(address)
    }
}

struct Part {
    title: String,
    /// Each with its Markdown marker, empty for a paragraph.
    texts: Vec<(String, String)>,
}

impl Part {
    fn new(title: &str) -> Self {
        let mut title = title.to_lowercase();
        if let Some(initial) = title.get_mut(..1) {
            initial.make_ascii_uppercase();
        }
        Self {
            title,
            texts: vec![Default::default()],
        }
    }

    fn markdown(&self) -> String {
        self.texts
            .iter()
            .filter(|(_, text)| !text.is_empty())
            .map(|(marker, text)| {
                // A paragraph ends at a blank line; a list goes on without one.
                let end = if marker.is_empty() { "\n\n" } else { "\n" };
                format!("{marker}{}{end}", escape(text))
            })
            .collect()
    }
}

/// Reads an entry such as "cat | kat | noun 1 a small domesticated mammal: they have a cat. •
/// a wild animal. 2 … verb … ORIGIN Old English". Text it doesn't know the shape of stays as it
/// is, so nothing is lost.
fn read(word: &str, text: &str) -> Entry {
    let mut pieces = text.splitn(3, '|').map(str::trim);
    let (headword, pronunciation, body) = match (pieces.next(), pieces.next(), pieces.next()) {
        (Some(headword), Some(pronunciation), Some(body)) => (headword, Some(pronunciation), body),
        _ => (word, None, text.trim()),
    };
    let mut parts = vec![Part::new("Definition")];
    // The number the next sense would have; none in the notes.
    let mut next_sense = Some(1);
    let mut inside = "";
    // Whether a sense may start here, so a number inside an example isn't taken for one.
    let mut between = true;
    let mut words = body.split_whitespace().enumerate().peekable();
    while let Some((index, word)) = words.next() {
        let starts_senses =
            |(_, next): &(usize, &str)| *next == "1" || next.starts_with(['(', '[']);
        if KINDS.contains(&word) && (index == 0 || words.peek().is_some_and(starts_senses)) {
            parts.push(Part::new(word));
            next_sense = Some(1);
            inside = "";
        } else if NOTES.contains(&word) {
            if word == "PHRASAL" && words.next_if(|(_, next)| *next == "VERBS").is_some() {
                parts.push(Part::new("Phrasal verbs"));
            } else {
                parts.push(Part::new(word));
            }
            next_sense = None;
            inside = "";
        } else if let Some(part) = parts.last_mut() {
            if let Some(number) =
                next_sense.filter(|number| word == number.to_string() && (*number == 1 || between))
            {
                part.texts.push((format!("{number}. "), String::new()));
                next_sense = Some(number + 1);
                inside = if number < 10 { "   " } else { "    " };
            } else if word == "•" {
                part.texts.push((format!("{inside}- "), String::new()));
            } else if let Some((_, text)) = part.texts.last_mut() {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(word);
            }
        }
        between = word.ends_with(['.', '!', '?', '’', '”', ')']);
    }
    parts.retain(|part| part.texts.iter().any(|(_, text)| !text.is_empty()));

    let first = parts.first();
    let kind = first
        .map(|part| part.title.to_lowercase())
        .filter(|kind| KINDS.contains(&kind.as_str()));
    let definition = first
        .and_then(|part| {
            // The text before the first sense is the word's forms.
            let numbered = part.texts.iter().find(|(marker, _)| !marker.is_empty());
            numbered.or_else(|| part.texts.first())
        })
        .map_or(body, |(_, text)| definition(text));
    let about = [pronunciation, kind.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    Entry {
        headword: headword.into(),
        definition: definition.into(),
        about,
        sections: parts
            .iter()
            .map(|part| Section::markdown(&part.title, part.markdown()))
            .collect(),
    }
}

/// A sense without the grammar before its definition, such as "[no object]", or the examples
/// after it.
fn definition(sense: &str) -> &str {
    let mut text = sense;
    while let Some((_, rest)) = text
        .strip_prefix('[')
        .and_then(|text| text.split_once(']'))
        .or_else(|| text.strip_prefix('(').and_then(|text| text.split_once(')')))
        .filter(|(_, rest)| !rest.trim().is_empty())
    {
        text = rest.trim_start();
    }
    text.split_once(": ")
        .map_or(text, |(definition, _)| definition)
        .trim_end_matches('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sections(entry: &Entry) -> Vec<(&str, &str)> {
        entry
            .sections
            .iter()
            .map(|section| (section.title.as_str(), section.text.as_str()))
            .collect()
    }

    #[test]
    fn an_entry_splits_into_its_parts_of_speech_senses_and_notes() {
        let entry = read(
            "run",
            "run | rʌn | verb (runs, running) 1 [no object] move at speed: the dog ran | I ran 2 km. \
            • hurry. 2 pass or cause to pass: a verb of motion. noun 1 an act of running. \
            PHRASAL VERBS run into collide with. ORIGIN Old English rinnan.",
        );
        assert_eq!(
            (entry.definition.as_str(), entry.about.as_str()),
            ("move at speed", "rʌn · verb")
        );
        let titles: Vec<&str> = sections(&entry).iter().map(|(title, _)| *title).collect();
        assert_eq!(titles, ["Verb", "Noun", "Phrasal verbs", "Origin"]);
        assert!(entry.sections[0].text.contains("I ran 2 km"));
    }

    #[test]
    fn senses_and_those_inside_them_are_lists() {
        let entry = read("cat", "cat | kat | noun 1 a pet. • a lion. 2 a gossip.");
        assert_eq!(
            sections(&entry),
            [("Noun", "1. a pet\\.\n   - a lion\\.\n2. a gossip\\.\n")]
        );
    }

    #[test]
    fn a_lone_sense_has_no_number() {
        let entry = read(
            "serendipity",
            "serendipity | ˌsɛr(ə)nˈdɪpɪti | noun [mass noun] luck: a fortunate stroke of serendipity.",
        );
        assert_eq!(entry.definition, "luck");
    }

    #[test]
    fn text_of_another_shape_is_kept_whole() {
        let entry = read("foo", "a word of no known shape");
        assert_eq!(
            (entry.definition.as_str(), entry.about.as_str()),
            ("a word of no known shape", "")
        );
        assert_eq!(
            sections(&entry),
            [("Definition", "a word of no known shape\n\n")]
        );
    }
}
