//! The dictionaries turned on in macOS's Dictionary app. The public function gives an entry only
//! as one line of text, in which nothing parts a phrase from its definition, so its structure is
//! read from the markup the app draws, which only private functions give.

use launcher_core::Section;
use launcher_core::html::{Piece, pieces};
use launcher_core::markdown::escape;

use crate::Entry;

#[cfg(target_os = "macos")]
pub struct Apple;

#[cfg(target_os = "macos")]
impl crate::Source for Apple {
    fn look_up(&self, word: &str) -> crate::LookedUp {
        use objc2_core_foundation::{CFRange, CFString};
        use objc2_core_services::DCSCopyTextDefinition;

        let query = CFString::from_str(word);
        let whole = CFRange {
            location: 0,
            length: query.length(),
        };
        // SAFETY: the range is the text's, and no dictionary means those the user turned on.
        let found = unsafe { DCSCopyTextDefinition(None, &query, whole) };
        found.map_or(crate::LookedUp::NoEntry, |text| {
            let entry = private::markup(&query, &text)
                .and_then(|markup| read(&markup.to_string()))
                .unwrap_or_else(|| unstructured(word, &text.to_string()));
            crate::LookedUp::Entries(vec![entry])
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

/// Functions of Dictionary Services in no header. They're found by name as they're needed, so
/// a macOS without them still starts the launcher, and shows entries as plain text.
#[cfg(target_os = "macos")]
mod private {
    use std::ffi::{CStr, c_long, c_void};
    use std::mem::transmute;
    use std::ptr::NonNull;

    use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType};

    type ActiveDictionaries = unsafe extern "C" fn() -> *const CFArray<CFType>;
    type CopyRecords =
        unsafe extern "C" fn(&CFType, &CFString, c_long, c_long) -> *mut CFArray<CFType>;
    type CopyData = unsafe extern "C" fn(&CFType, c_long) -> *mut CFString;

    /// How `CopyRecords` compares: the whole word, or a form of it.
    const EXACT: c_long = 0;
    const NO_LIMIT: c_long = 0;
    /// What `CopyData` gives.
    const MARKUP: c_long = 0;
    const TEXT: c_long = 3;

    fn function(name: &CStr) -> Option<NonNull<c_void>> {
        // SAFETY: the name ends in a null.
        NonNull::new(unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) })
    }

    /// The markup of the entry for `query` whose text is `text`. Other entries can come first:
    /// "ran" finds RAN, the navy, before "run".
    pub fn markup(query: &CFString, text: &CFString) -> Option<CFRetained<CFString>> {
        // SAFETY: these are the functions' types.
        let (active_dictionaries, copy_records, copy_data) = unsafe {
            (
                transmute::<NonNull<c_void>, ActiveDictionaries>(function(
                    c"DCSGetActiveDictionaries",
                )?),
                transmute::<NonNull<c_void>, CopyRecords>(function(
                    c"DCSCopyRecordsForSearchString",
                )?),
                transmute::<NonNull<c_void>, CopyData>(function(c"DCSRecordCopyData")?),
            )
        };
        // SAFETY: a `Copy` function's result is ours to release, and may be null.
        let copy = |record: &CFType, kind| unsafe {
            NonNull::new(copy_data(record, kind)).map(|data| CFRetained::from_raw(data))
        };
        // SAFETY: a `Get` function's result isn't ours, so it's retained while it's read.
        let dictionaries =
            unsafe { CFRetained::retain(NonNull::new(active_dictionaries().cast_mut())?) };
        dictionaries.iter().find_map(|dictionary| {
            // SAFETY: as for `copy`.
            let records = unsafe {
                let records = copy_records(&dictionary, query, EXACT, NO_LIMIT);
                CFRetained::from_raw(NonNull::new(records)?)
            };
            let record = records
                .iter()
                .find(|record| copy(record, TEXT).is_some_and(|found| *found == *text))?;
            copy(&record, MARKUP)
        })
    }
}

/// What the text of an element is.
#[derive(Clone, Copy)]
enum Role {
    Headword,
    Pronunciation,
    /// A section's title.
    Title,
    /// A sense's number, or the bullet of one inside it.
    Marker,
    /// What a phrase, phrasal verb or derivative is called.
    Name,
    /// The entry's first definition.
    Definition,
    Text,
    /// Not shown, such as the number that tells "cat 1" from "cat 2".
    Hidden,
}

#[derive(Default)]
struct Part {
    title: String,
    lines: Vec<Line>,
}

/// A paragraph, or an item of a list if it has a marker.
#[derive(Default)]
struct Line {
    /// In Markdown, with its indent.
    marker: String,
    name: String,
    text: String,
}

/// Reads the markup the Oxford dictionaries share, whose classes say what each element is:
/// `se1` holds a part of speech, `df` a definition, `subEntry` a phrase and `l` its name.
#[derive(Default)]
struct Reader {
    headword: String,
    pronunciation: String,
    definition: String,
    /// Text before the first part, such as "(also cat door)".
    before: String,
    parts: Vec<Part>,
    /// Where the text of the phrase being read starts; 0 outside one.
    phrase_indent: usize,
    /// Where the text of the numbered sense being read starts, or of the phrase without one.
    sense_indent: usize,
}

impl Reader {
    /// Starts what an element with these classes starts, and gives the role of its text, or
    /// `None` for that of the element it's in.
    fn open(&mut self, classes: &str) -> Option<Role> {
        let is = |class| classes.split_whitespace().any(|found| found == class);
        if is("hw") {
            Some(Role::Headword)
        } else if is("ty_hom") && self.parts.is_empty() {
            Some(Role::Hidden)
        } else if is("prx") && self.parts.is_empty() {
            Some(Role::Pronunciation)
        // The outermost blocks after the senses, such as the phrases and the origin.
        } else if is("se1") || is("x_xo0") {
            self.parts.push(Part {
                title: String::new(),
                lines: vec![Line {
                    text: std::mem::take(&mut self.before),
                    ..Line::default()
                }],
            });
            self.phrase_indent = 0;
            self.sense_indent = 0;
            Some(Role::Text)
        } else if is("x_xoLblBlk")
            || is("x_blk")
            || (is("pos") && self.phrase_indent == 0)
            || (classes == "gp" && self.in_title())
        {
            Some(Role::Title)
        } else if is("subEntry") {
            self.phrase_indent = self.start_item(0, "- ");
            self.sense_indent = self.phrase_indent;
            Some(Role::Text)
        } else if is("sn") || (is("ty_label") && is("tg_se2")) {
            Some(Role::Marker)
        } else if is("l") {
            Some(Role::Name)
        } else if is("df") && self.definition.is_empty() {
            Some(Role::Definition)
        } else {
            None
        }
    }

    /// Whether only the title of a part was read so far, so a comma is between two parts of speech.
    fn in_title(&self) -> bool {
        self.parts.last().is_some_and(|part| {
            !part.title.is_empty() && part.lines.iter().all(|line| line.text.is_empty())
        })
    }

    /// Gives where the item's text starts.
    fn start_item(&mut self, indent: usize, marker: &str) -> usize {
        let marker = format!("{:indent$}{marker}", "");
        let width = marker.len();
        if let Some(part) = self.parts.last_mut() {
            part.lines.push(Line {
                marker,
                ..Line::default()
            });
        }
        width
    }

    fn text(&mut self, role: Role, text: &str) {
        let Some(part) = self.parts.last_mut() else {
            match role {
                Role::Headword => self.headword.push_str(text),
                Role::Pronunciation => self.pronunciation.push_str(text),
                Role::Hidden => {}
                _ => self.before.push_str(text),
            }
            return;
        };
        match role {
            Role::Title => part.title.push_str(text),
            Role::Marker => {
                let marker = text.trim();
                if marker.parse::<u32>().is_ok() {
                    self.sense_indent = self.start_item(self.phrase_indent, &format!("{marker}. "));
                } else if !marker.is_empty() {
                    self.start_item(self.sense_indent, "- ");
                }
            }
            _ => {
                if matches!(role, Role::Definition) {
                    self.definition.push_str(text);
                }
                if let Some(line) = part.lines.last_mut() {
                    match role {
                        Role::Name => line.name.push_str(text),
                        _ => line.text.push_str(text),
                    }
                }
            }
        }
    }
}

/// `None` for an entry with other markup, such as those of the Apple Dictionary.
fn read(markup: &str) -> Option<Entry> {
    let mut reader = Reader::default();
    // The roles of the elements the text is in, outermost first.
    let mut roles = Vec::new();
    for piece in pieces(markup) {
        let role = roles.last().copied();
        match piece {
            Piece::Tag {
                name: "span",
                attributes,
            } => {
                let role = reader.open(classes(attributes)).or(role);
                roles.push(role.unwrap_or(Role::Text));
            }
            Piece::Tag { name: "/span", .. } => {
                roles.pop();
            }
            Piece::Tag { .. } => {}
            Piece::Text(text) => reader.text(role.unwrap_or(Role::Hidden), text),
            Piece::Character(character) => reader.text(
                role.unwrap_or(Role::Hidden),
                character.encode_utf8(&mut [0; 4]),
            ),
        }
    }
    reader.entry()
}

fn classes(attributes: &str) -> &str {
    attributes
        .split_once("class=\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map_or("", |(classes, _)| classes)
}

impl Reader {
    fn entry(self) -> Option<Entry> {
        let first = self.parts.first()?;
        let headword = one_line(&self.headword);
        if headword.is_empty() {
            return None;
        }
        let mut definition = one_line(&self.definition);
        if definition.is_empty() {
            // A thesaurus has none.
            definition = first
                .lines
                .iter()
                .map(|line| one_line(&line.text))
                .find(|text| !text.is_empty())?;
        }
        let about = [
            one_line(self.pronunciation.trim_matches([' ', '|'])),
            one_line(&first.title),
        ];
        Some(Entry {
            headword,
            definition: definition.trim_end_matches('.').into(),
            about: about
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
            sections: self
                .parts
                .iter()
                .map(|part| Section::markdown(part.title(), part.markdown()))
                .filter(|section| !section.text.is_empty())
                .collect(),
        })
    }
}

impl Part {
    fn title(&self) -> String {
        let mut title = one_line(&self.title).to_lowercase();
        if title.is_empty() {
            return "Definition".into();
        }
        if let Some(initial) = title.get_mut(..1) {
            initial.make_ascii_uppercase();
        }
        title
    }

    fn markdown(&self) -> String {
        self.lines
            .iter()
            .filter_map(|Line { marker, name, text }| {
                let name = Some(escape(&one_line(name)))
                    .filter(|name| !name.is_empty())
                    .map(|name| format!("**{name}**"));
                let text = Some(escape(&one_line(text))).filter(|text| !text.is_empty());
                let line = name.into_iter().chain(text).collect::<Vec<_>>().join(" ");
                // A paragraph ends at a blank line; a list goes on without one.
                let end = if marker.is_empty() { "\n\n" } else { "\n" };
                (!line.is_empty()).then(|| format!("{marker}{line}{end}"))
            })
            .collect()
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An entry kept whole, as nothing says what its parts are.
fn unstructured(word: &str, text: &str) -> Entry {
    // The first line of an entry that has several is its headword.
    let (headword, body) = text.trim().split_once('\n').unwrap_or((word, text));
    let body = one_line(body);
    Entry {
        headword: headword.trim().into(),
        definition: body
            .split_once(". ")
            .map_or(&*body, |(first, _)| first)
            .trim_end_matches('.')
            .into(),
        about: String::new(),
        sections: vec![Section::markdown("Definition", escape(&body))],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry with the words around its senses, in the Oxford dictionaries' markup.
    fn oxford(head: &str, body: &str) -> String {
        format!(
            r#"<html><head><meta charset="UTF-8" /></head><body><d:entry d:title="x" class="entry"><span class="hg x_xh0">{head}</span>{body}</d:entry></body></html>"#
        )
    }

    const CAT: &str = r#"<span role="text" class="hw">cat<span class="gp ty_hom tg_hw"> 1 </span></span><span class="prx"> | <span class="ph t_IPA">kat</span> | </span>"#;

    fn sections(entry: &Entry) -> Vec<(&str, &str)> {
        entry
            .sections
            .iter()
            .map(|section| (section.title.as_str(), section.text.as_str()))
            .collect()
    }

    fn entry(head: &str, body: &str) -> Entry {
        match read(&oxford(head, body)) {
            Some(entry) => entry,
            None => panic!("no entry"),
        }
    }

    #[test]
    fn each_phrase_is_an_item_that_starts_with_its_name() {
        let cat = entry(
            CAT,
            r#"<span class="sg"><span class="se1 x_xd0"><span class="posg x_xdh"><span class="pos"><span class="gp tg_pos">noun </span></span></span><span class="msDict x_xd1 t_core"><span class="df">a pet<span class="gp tg_df">. </span></span></span></span></span><span class="subEntryBlock x_xo0 t_phrases"><span class="gp x_xoLblBlk ty_label tg_subEntryBlock">PHRASES </span><span class="subEntry x_xo1"><span class="x_xoh"><span class="l">the cat's hat </span><span class="vg"><span class="gp tg_vg">(</span>also <span class="v">the cat's coat</span><span class="gp tg_vg">) </span></span></span><span class="msDict x_xo2 t_core"><span class="df">a fine thing</span><span class="gp tg_df">: </span><span class="eg"><span class="ex"> it's the cat's hat</span><span class="gp tg_eg">. </span></span><span class="etym x_xo3"><span class="gp tg_etym">[</span>1920s<span class="gp tg_etym">]</span></span></span></span><span class="subEntry x_xo1"><span class="l x_xoh">cat got it? </span><span class="se2 x_xo2"><span class="x_xoh"><span class="gp ty_label tg_se2"> 1 </span></span><span class="msDict x_xo2sub t_first"><span class="df">asked of the silent. </span></span><span class="msDict x_xo2sub hasSn t_subsense"><span class="gp sn tg_msDict"> • </span><span class="df">asked of the lost. </span></span></span></span></span>"#,
        );
        assert_eq!(
            sections(&cat),
            [
                ("Noun", "a pet\\.\n\n"),
                (
                    "Phrases",
                    "- **the cat\\'s hat** \\(also the cat\\'s coat\\) a fine thing\\: it\\'s the cat\\'s hat\\. \\[1920s\\]\n\
                     - **cat got it\\?**\n  1. asked of the silent\\.\n     - asked of the lost\\.\n"
                ),
            ]
        );
    }

    #[test]
    fn senses_and_those_inside_them_are_lists_under_each_part_of_speech() {
        let cat = entry(
            CAT,
            r#"<span class="sg"><span class="se1 x_xd0"><span class="posg x_xdh"><span class="pos">noun </span></span><span class="se2 x_xd1 hasSn"><span class="gp x_xdh sn ty_label tg_se2">  1 </span><span class="msDict x_xd1sub t_first"><span class="lg"><span class="reg">informal </span></span><span class="df">a pet &amp; friend<span class="gp tg_df">. </span></span></span><span class="msDict x_xd1sub hasSn t_subsense"><span class="gp sn tg_msDict">  • </span><span class="df">a lion. </span></span></span><span class="se2 x_xd1 hasSn"><span class="gp x_xdh sn ty_label tg_se2">  2 </span><span class="msDict x_xd1sub t_first"><span class="df">a noun of 3 letters. </span></span></span></span><span class="se1 x_xd0"><span class="posg x_xdh"><span class="pos">verb </span><span class="infg">(cats) </span></span><span class="msDict x_xd1 t_core"><span class="df">raise. </span></span></span></span><span class="etym x_xo0"><span class="gp x_xoLblBlk ty_label tg_etym">ORIGIN </span><span class="x_xo1">Old English.</span></span><span class="note x_xo0"><span class="lbl x_blk">USAGE </span>Use with care.</span>"#,
        );
        assert_eq!(
            (&*cat.headword, &*cat.definition, &*cat.about),
            ("cat", "a pet & friend", "kat · noun")
        );
        assert_eq!(
            sections(&cat),
            [
                (
                    "Noun",
                    "1. informal a pet \\& friend\\.\n   - a lion\\.\n2. a noun of 3 letters\\.\n"
                ),
                ("Verb", "\\(cats\\) raise\\.\n\n"),
                ("Origin", "Old English\\.\n\n"),
                ("Usage", "Use with care\\.\n\n"),
            ]
        );
    }

    #[test]
    fn a_words_other_spelling_and_a_missing_part_of_speech_are_kept() {
        let flap = entry(
            r#"<span class="hw">cat flap </span><span class="vg">(also <span class="v">cat door</span>) </span>"#,
            r#"<span class="sg"><span class="se1 x_xd0"><span class="msDict x_xd1 t_core"><span class="df">a small door. </span></span></span></span>"#,
        );
        assert_eq!((&*flap.definition, &*flap.about), ("a small door", ""));
        assert_eq!(
            sections(&flap),
            [("Definition", "\\(also cat door\\) a small door\\.\n\n")]
        );
    }

    #[test]
    fn parts_of_speech_that_share_their_senses_share_a_title() {
        let few = entry(
            r#"<span class="hw">few </span>"#,
            r#"<span class="sg"><span class="se1 x_xd0"><span class="posg x_xdh"><span class="pos"><span class="gp tg_pos">determiner</span></span><span class="gp">, </span><span class="pos"><span class="gp tg_pos">adjective </span></span></span><span class="msDict x_xd1 t_core"><span class="df">not many. </span></span></span></span>"#,
        );
        assert_eq!(
            sections(&few),
            [("Determiner, adjective", "not many\\.\n\n")]
        );
    }

    #[test]
    fn an_entry_with_other_markup_is_kept_whole() {
        assert_eq!(
            read("<d:entry id=\"x\"><h1>iThing</h1><p>A thing.</p></d:entry>"),
            None
        );
        let thing = unstructured("ithing", "iThing\nA thing. It has 2 parts.");
        assert_eq!(
            (&*thing.headword, &*thing.definition),
            ("iThing", "A thing")
        );
        assert_eq!(
            sections(&thing),
            [("Definition", "A thing\\. It has 2 parts\\.")]
        );
    }
}
