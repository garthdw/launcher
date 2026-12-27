//! Finds names by their letters, for every plugin that searches by name.

use icu_normalizer::properties::{CanonicalCombiningClassMap, CanonicalDecomposition, Decomposed};

const MATCH: i32 = 16;
const WORD_START: i32 = 12;
/// Below `WORD_START`, so "ss" prefers System Settings to Chess.
const CONSECUTIVE: i32 = 4;
const GAP_START: i32 = 3;
const GAP_EXTEND: i32 = 1;

/// One query, matched against many names.
pub struct Matcher {
    /// Folded and without spaces.
    query: Vec<char>,
    scratch: Scratch,
}

impl Matcher {
    /// Spaces in `query` are ignored, so "studio code" matches as well.
    pub fn new(query: &str) -> Self {
        Self {
            query: folded(query).chars().collect(),
            scratch: Scratch::default(),
        }
    }

    /// How well the query's letters match `name` in order, or `None` if they don't.
    /// Matches at word starts, which acronyms hit, and runs of consecutive letters score higher;
    /// gaps and longer names score lower.
    pub fn score(&mut self, name: &str) -> Option<i32> {
        let (first, rest) = self.query.split_first()?;
        // Most names don't match; this spares them the scoring below.
        if !contains_in_order(name, &self.query) {
            return None;
        }
        let Scratch {
            folded,
            bonuses,
            best,
            next,
        } = &mut self.scratch;
        folded.clear();
        bonuses.clear();
        let mut previous: Option<char> = None;
        for current in letters(name) {
            let word_start = previous.is_none_or(|previous| {
                !previous.is_alphanumeric() || (previous.is_lowercase() && current.is_uppercase())
            });
            folded.push(fold(current));
            bonuses.push(if word_start { WORD_START } else { 0 });
            previous = Some(current);
        }

        // `best[index]`: the best score with the current query letter matched at `name[index]`.
        best.clear();
        best.extend(
            folded
                .iter()
                .zip(bonuses.iter())
                .map(|(character, bonus)| (character == first).then_some(MATCH + bonus)),
        );
        for letter in rest {
            next.clear();
            next.resize(folded.len(), None);
            // The best earlier match with at least one letter skipped before `index`.
            let mut across_gap: Option<i32> = None;
            for index in 0..folded.len() {
                if index >= 2 {
                    across_gap = across_gap
                        .map(|score| score - GAP_EXTEND)
                        .max(best[index - 2].map(|score| score - GAP_START));
                }
                if folded[index] != *letter {
                    continue;
                }
                let consecutive = index
                    .checked_sub(1)
                    .and_then(|previous| best[previous])
                    .map(|score| score + CONSECUTIVE);
                next[index] = consecutive
                    .max(across_gap)
                    .map(|score| score + MATCH + bonuses[index]);
            }
            std::mem::swap(best, next);
        }
        // Only a tie-breaker between similar matches, so it stays small next to a word start.
        let length_penalty = i32::try_from(folded.len() / 2).unwrap_or(i32::MAX);
        best.iter()
            .flatten()
            .max()
            .map(|score| score.saturating_sub(length_penalty))
    }

    /// A score as a share of the best `score` gives the query, its start of a name with nothing
    /// after: 100 for that, about 90 for the start of a short name, lower for gaps and mid-word
    /// letters. Word starts past the first can push past 100; they're capped.
    pub fn relevance(&self, score: i32) -> u8 {
        let consecutive = i32::try_from(self.query.len().saturating_sub(1)).unwrap_or(i32::MAX);
        let best = consecutive
            .saturating_mul(MATCH + CONSECUTIVE)
            .saturating_add(MATCH + WORD_START);
        u8::try_from((score.max(0).saturating_mul(100) / best).min(100)).unwrap_or(100)
    }
}

/// Buffers `score` reuses from one name to the next.
#[derive(Default)]
struct Scratch {
    folded: Vec<char>,
    bonuses: Vec<i32>,
    best: Vec<Option<i32>>,
    next: Vec<Option<i32>>,
}

/// Whether the folded `query`'s letters appear in `name` in order, the condition for `score`
/// to find a match.
fn contains_in_order(name: &str, query: &[char]) -> bool {
    let mut letters = letters(name).map(fold);
    query
        .iter()
        .all(|letter| letters.any(|character| character == *letter))
}

/// What a `Matcher` looks for: the same for every way of typing a query that finds the same names.
pub fn folded(query: &str) -> String {
    letters(query)
        .filter(|character| !character.is_whitespace())
        .map(fold)
        .collect()
}

/// The characters of `text`, less accents written as characters of their own.
fn letters(text: &str) -> impl Iterator<Item = char> {
    text.chars().filter(|character| !is_accent(*character))
}

/// In lower case and without accents, so "cafe" finds Café.
fn fold(character: char) -> char {
    if character.is_ascii() {
        return character.to_ascii_lowercase();
    }
    let mut letter = character.to_lowercase().next().unwrap_or(character);
    // Each step takes off one accent. Other characters come apart too, such as Hangul syllables
    // into their letters, and stay whole.
    while let Decomposed::Expansion(base, accent) = CanonicalDecomposition::new().decompose(letter)
        && is_accent(accent)
    {
        letter = base;
    }
    letter
}

fn is_accent(character: char) -> bool {
    !character.is_ascii() && CanonicalCombiningClassMap::new().get_u8(character) != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(name: &str, query: &str) -> Option<i32> {
        Matcher::new(query).score(name)
    }

    #[test]
    fn letters_must_be_in_order() {
        assert_eq!(matches("Safari", "fas"), None);
        assert_eq!(matches("Safari", ""), None);
        assert!(matches("Safari", "SAF").is_some());
        assert!(matches("Visual Studio Code", "studio code").is_some());
    }

    #[test]
    fn word_start_beats_mid_word() {
        assert!(matches("Text Edit", "e") > matches("Tbe Edit", "b"));
        assert!(
            matches("TextEdit", "e") > matches("Tbe Edit", "b"),
            "camel-case hump"
        );
        assert!(
            matches("System Settings", "ss") > matches("Chess", "ss"),
            "word starts beat a consecutive run mid-word"
        );
    }

    #[test]
    fn non_ascii_names_dont_panic() {
        assert!(matches("Ünïcødé Äpp", "üä").is_some());
        assert!(matches("İstanbul", "i").is_some());
    }

    #[test]
    fn accents_dont_matter() {
        let plain = matches("Cafe Bar", "cafeb");
        assert!(plain.is_some());
        for name in ["Café Bar", "Cafe\u{301} Bar", "CAFÉ Bar"] {
            for query in ["cafeb", "caféb", "cafe\u{301}b"] {
                assert_eq!(matches(name, query), plain, "{query:?} in {name:?}");
            }
        }
        assert!(matches("Việt", "viet").is_some(), "two accents on a letter");
        assert_eq!(matches("한글", "하"), None, "a syllable isn't an accent");
    }

    #[test]
    fn scores_are_pinned() {
        let cases = [
            ("Safari", "saf", Some(65)),
            ("Safari", "safari", Some(125)),
            ("Safari", "sri", Some(56)),
            ("Safari", "fas", None),
            ("Safari", "x", None),
            ("Safe Exam Browser", "saf", Some(60)),
            ("Safe Exam Browser", "seb", Some(64)),
            ("Visual Studio Code", "vsc", Some(59)),
            ("Visual Studio Code", "studio code", Some(204)),
            ("Visual Studio Code", "vscode", Some(119)),
            ("System Settings", "ss", Some(41)),
            ("Screen Sharing", "ss", Some(41)),
            ("Chess", "ss", Some(34)),
            ("TextEdit", "e", Some(24)),
            ("TextEdit", "ted", Some(67)),
            ("Notes", "e", Some(14)),
            ("Preview", "pi", Some(36)),
            ("Pixelmator Pro", "pp", Some(37)),
            ("1Password", "1pass", Some(104)),
            ("zoom.us", "us", Some(45)),
            ("Annotate Hosts", "notes", Some(72)),
            ("Ünïcødé Äpp", "üä", Some(42)),
            ("İstanbul", "ist", Some(64)),
        ];
        for (name, query, expected) in cases {
            assert_eq!(matches(name, query), expected, "{query:?} in {name:?}");
        }
    }
}
