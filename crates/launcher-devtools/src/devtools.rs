mod colour;

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::{
    STANDARD, STANDARD_PAD_INDIFFERENT, URL_SAFE_PAD_INDIFFERENT,
};
use colour::Colour;
use launcher_core::{Action, Icon, Item, Plugin, Section, first_word};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::de::IgnoredAny;
use sha2::Digest;
use uuid::Uuid;

pub const NAME: &str = "Developer tools";

/// Small conversions developers reach for, such as base64. Each answers only a query it can't
/// mistake: a keyword and the text to work on, or pasted text that can only be what it decodes.
pub struct DevTools;

impl Plugin for DevTools {
    fn name(&self) -> &str {
        NAME
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        answers(query).iter().map(Answer::item).collect()
    }

    fn keyword<'a>(&self, query: &'a str) -> Option<&'a str> {
        first_word(query).filter(|word| {
            ["encode", "decode", "hash"]
                .into_iter()
                .chain(HASHES.iter().map(|hash| hash.keyword))
                .any(|keyword| word.eq_ignore_ascii_case(keyword))
        })
    }

    /// The whole of the text ↵ copies, which the row shows on one line or sums up.
    fn detail(&mut self, _query: &str, item: &Item) -> Vec<Section> {
        match &item.action {
            Action::Copy(text) => vec![Section::mono(item.subtitle.as_str(), text.as_str())],
            _ => Vec::new(),
        }
    }
}

/// `encode <text>` shows the text in each encoding, `decode <text>` what it decodes to in each
/// it can be, and `hash <text>` each hash of it, or one hash's keyword, such as `md5 <text>`, that
/// hash. `uuid` alone shows a new v4 and v7. Pasted text, with no keyword, decodes only where it
/// can't be anything else, and a colour shows in its other forms.
fn answers(query: &str) -> Vec<Answer> {
    if query.eq_ignore_ascii_case("uuid") {
        return [("UUID v4", Uuid::new_v4()), ("UUID v7", Uuid::now_v7())]
            .into_iter()
            .map(|(what, uuid)| Answer::new(uuid.to_string(), what.into(), 100))
            .collect();
    }
    if let Some(text) = argument(query, "hash") {
        return HASHES.iter().map(|hash| hash.answer(text)).collect();
    }
    if let Some(answer) = HASHES
        .iter()
        .find_map(|hash| Some(hash.answer(argument(query, hash.keyword)?)))
    {
        return vec![answer];
    }
    if let Some(text) = argument(query, "encode") {
        ENCODINGS
            .iter()
            .map(|encoding| {
                Answer::new(
                    (encoding.encode)(text),
                    format!("{} encoded", encoding.name),
                    100,
                )
            })
            .filter(|answer| answer.text != text)
            .collect()
    } else if let Some(text) = argument(query, "decode") {
        ENCODINGS
            .iter()
            .filter_map(|encoding| encoding.decoded(text, 100))
            .collect()
    } else {
        ENCODINGS
            .iter()
            .filter(|encoding| (encoding.unmistakable)(query))
            .filter_map(|encoding| encoding.decoded(query, encoding.pasted_relevance))
            .chain(json(query))
            .chain(colour(query))
            .collect()
    }
}

/// Text a tool made from the query, which ↵ copies.
struct Answer {
    /// What the row shows: the text, or a summary of text too long for one line.
    title: String,
    text: String,
    /// What the tool did, such as "Base64 decoded".
    what: String,
    icon: Icon,
    relevance: u8,
}

impl Answer {
    /// An answer whose row shows its text.
    fn new(text: String, what: String, relevance: u8) -> Self {
        Self {
            title: text.clone(),
            text,
            what,
            icon: Icon::Code,
            relevance,
        }
    }

    fn item(&self) -> Item {
        Item {
            title: self.title.clone(),
            subtitle: self.what.clone(),
            icon: self.icon.clone(),
            action: Action::Copy(self.text.clone()),
            has_detail: true,
            relevance: self.relevance,
        }
    }
}

/// The text after `keyword` and whitespace, as `hello` in `encode hello`; the keyword in any
/// case.
fn argument<'a>(query: &'a str, keyword: &str) -> Option<&'a str> {
    let (word, text) = query.split_once(char::is_whitespace)?;
    let text = text.trim_start();
    (word.eq_ignore_ascii_case(keyword) && !text.is_empty()).then_some(text)
}

/// A way of writing text in other characters, such as base64.
struct Encoding {
    name: &'static str,
    encode: fn(&str) -> String,
    /// What `encoded` decodes to, which may not be text.
    decode: fn(&str) -> Option<String>,
    /// Whether pasted text can only be this encoding, so it decodes without `decode`.
    unmistakable: fn(&str) -> bool,
    /// How sure an unmistakable paste is, as some decode by chance.
    pasted_relevance: u8,
}

const ENCODINGS: [Encoding; 2] = [
    Encoding {
        name: "Base64",
        encode: base64_encode,
        decode: base64_decode,
        unmistakable: unmistakable_base64,
        pasted_relevance: 60,
    },
    Encoding {
        name: "URL",
        encode: url_encode,
        decode: url_decode,
        unmistakable: unmistakable_url,
        pasted_relevance: 100,
    },
];

impl Encoding {
    /// What `encoded` holds, when it's text other than `encoded` itself.
    fn decoded(&self, encoded: &str, relevance: u8) -> Option<Answer> {
        let text = (self.decode)(encoded)?;
        (text != encoded && is_text(&text))
            .then(|| Answer::new(text, format!("{} decoded", self.name), relevance))
    }
}

/// Standard base64, padded.
fn base64_encode(text: &str) -> String {
    STANDARD.encode(text)
}

/// Standard or URL-safe base64, padded or not.
fn base64_decode(encoded: &str) -> Option<String> {
    let engine = if encoded.contains(['-', '_']) {
        URL_SAFE_PAD_INDIFFERENT
    } else {
        STANDARD_PAD_INDIFFERENT
    };
    String::from_utf8(engine.decode(encoded).ok()?).ok()
}

/// Short strings and lowercase or capitalised words decode as base64 too often by chance.
fn unmistakable_base64(query: &str) -> bool {
    let letters_only = query.bytes().all(|byte| byte.is_ascii_alphabetic());
    let mixed_case = query
        .chars()
        .skip(1)
        .any(|letter| letter.is_ascii_uppercase())
        && query.bytes().any(|byte| byte.is_ascii_lowercase());
    query.len() >= 8 && (!letters_only || mixed_case)
}

/// URL encoding leaves only RFC 3986's unreserved characters as they are, so the text fits in
/// any part of a URL.
const RESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

fn url_encode(text: &str) -> String {
    utf8_percent_encode(text, RESERVED).to_string()
}

/// A `+` stays a `+`, as only form data writes a space as one.
fn url_decode(encoded: &str) -> Option<String> {
    Some(percent_decode_str(encoded).decode_utf8().ok()?.into_owned())
}

/// A percent escape, such as `%20`, and no spaces, which encoded text doesn't have: a query with
/// any, such as `base64 a%20b`, is for something else.
fn unmistakable_url(query: &str) -> bool {
    let escapes = query.as_bytes().windows(3).any(|window| {
        matches!(window, [b'%', high, low] if high.is_ascii_hexdigit() && low.is_ascii_hexdigit())
    });
    escapes && !query.contains(char::is_whitespace)
}

/// A digest of text's UTF-8 bytes, such as SHA-256.
struct Hash {
    name: &'static str,
    keyword: &'static str,
    /// The digest in lowercase hex.
    digest: fn(&str) -> String,
}

const HASHES: [Hash; 3] = [
    Hash {
        name: "MD5",
        keyword: "md5",
        digest: hex_digest::<md5::Md5>,
    },
    Hash {
        name: "SHA-1",
        keyword: "sha1",
        digest: hex_digest::<sha1::Sha1>,
    },
    Hash {
        name: "SHA-256",
        keyword: "sha256",
        digest: hex_digest::<sha2::Sha256>,
    },
];

impl Hash {
    fn answer(&self, text: &str) -> Answer {
        Answer::new((self.digest)(text), self.name.into(), 100)
    }
}

fn hex_digest<D: Digest>(text: &str) -> String {
    D::digest(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A pasted JSON object or array, pretty-printed and minified, leaving out the form it's
/// already in. The pretty-printed row says what the JSON holds, as its lines don't fit one.
fn json(query: &str) -> Vec<Answer> {
    // Scalars, such as `12`, are for the calculator.
    let summary = match query.chars().next() {
        Some('{') => serde_json::from_str::<HashMap<String, IgnoredAny>>(query)
            .map(|object| count(object.len(), "Object", "key")),
        Some('[') => serde_json::from_str::<Vec<IgnoredAny>>(query)
            .map(|array| count(array.len(), "Array", "item")),
        _ => return Vec::new(),
    };
    let Ok(summary) = summary else {
        return Vec::new();
    };
    let pretty = Answer {
        title: summary,
        ..Answer::new(reformat(query, true), "JSON pretty-printed".into(), 100)
    };
    let minified = Answer::new(reformat(query, false), "JSON minified".into(), 100);
    [pretty, minified]
        .into_iter()
        .filter(|answer| answer.text != query)
        .collect()
}

/// A colour in hex, RGB and HSL, leaving out the form it's already in, each row showing a
/// swatch.
fn colour(query: &str) -> Vec<Answer> {
    let Some(colour) = Colour::parse(query) else {
        return Vec::new();
    };
    let [red, green, blue, alpha] = colour.bytes();
    let icon = Icon::Colour {
        red,
        green,
        blue,
        alpha,
    };
    [
        (colour.hex(), "Hex"),
        (colour.rgb(), "RGB"),
        (colour.hsl(), "HSL"),
    ]
    .into_iter()
    .filter(|(text, _)| text != query)
    .map(|(text, what)| Answer {
        icon: icon.clone(),
        ..Answer::new(text, what.into(), 100)
    })
    .collect()
}

/// Such as "Object · 2 keys" or "Array · 1 item".
fn count(entries: usize, kind: &str, entry: &str) -> String {
    let plural = if entries == 1 { "" } else { "s" };
    format!("{kind} · {entries} {entry}{plural}")
}

/// Valid `json` with its whitespace replaced: two spaces of indent when `pretty`, none
/// otherwise. Reformatting the text rather than a parsed value keeps every number as written,
/// such as `1e3` or integers past 2⁶⁴, and the keys in their order.
fn reformat(json: &str, pretty: bool) -> String {
    let mut formatted = String::with_capacity(json.len());
    let mut depth = 0_usize;
    let new_line = |formatted: &mut String, depth: usize| {
        if pretty {
            formatted.push('\n');
            formatted.extend(std::iter::repeat_n("  ", depth));
        }
    };
    let mut characters = json.chars().peekable();
    let (mut in_string, mut escaped) = (false, false);
    while let Some(character) = characters.next() {
        if in_string {
            formatted.push(character);
            match character {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match character {
            '"' => {
                in_string = true;
                formatted.push(character);
            }
            '{' | '[' => {
                formatted.push(character);
                while characters.next_if(|next| next.is_whitespace()).is_some() {}
                let close = if character == '{' { '}' } else { ']' };
                if let Some(close) = characters.next_if_eq(&close) {
                    formatted.push(close);
                } else {
                    depth += 1;
                    new_line(&mut formatted, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                new_line(&mut formatted, depth);
                formatted.push(character);
            }
            ',' => {
                formatted.push(character);
                new_line(&mut formatted, depth);
            }
            ':' => formatted.push_str(if pretty { ": " } else { ":" }),
            _ if character.is_whitespace() => {}
            _ => formatted.push(character),
        }
    }
    formatted
}

/// Whether decoded `text` reads as text: no control characters but line breaks and tabs.
fn is_text(text: &str) -> bool {
    !text
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\n' | '\r' | '\t'))
}

#[cfg(test)]
mod tests {
    use launcher_core::plain_text;

    use super::*;

    /// The title, subtitle and relevance of each row for `query`.
    fn rows(query: &str) -> Vec<(String, String, u8)> {
        DevTools
            .query(query)
            .into_iter()
            .map(|item| (item.title, item.subtitle, item.relevance))
            .collect()
    }

    fn row(title: &str, subtitle: &str, relevance: u8) -> Vec<(String, String, u8)> {
        vec![(title.into(), subtitle.into(), relevance)]
    }

    fn row_pair(
        first: (&str, &str),
        second: (&str, &str),
        relevance: u8,
    ) -> Vec<(String, String, u8)> {
        [first, second]
            .into_iter()
            .map(|(title, subtitle)| (title.into(), subtitle.into(), relevance))
            .collect()
    }

    #[test]
    fn encode_shows_each_encoding() {
        assert_eq!(
            rows("encode a b&c=d/é~-._"),
            row_pair(
                ("YSBiJmM9ZC/DqX4tLl8=", "Base64 encoded"),
                ("a%20b%26c%3Dd%2F%C3%A9~-._", "URL encoded"),
                100
            ),
            "URL encoding leaves only the unreserved characters"
        );
        assert_eq!(
            rows("Encode   ü"),
            row_pair(("w7w=", "Base64 encoded"), ("%C3%BC", "URL encoded"), 100)
        );
        let items = DevTools.query("encode hello");
        assert_eq!(
            items
                .iter()
                .map(|item| (&item.icon, &item.action))
                .collect::<Vec<_>>(),
            [(&Icon::Code, &Action::Copy("aGVsbG8=".into()))],
            "an encoding that changes nothing shows nothing"
        );
    }

    #[test]
    fn decode_shows_each_encoding_the_text_can_be() {
        assert_eq!(
            rows("decode aGk="),
            row("hi", "Base64 decoded", 100),
            "too short to decode unasked"
        );
        assert_eq!(
            rows("decode a b%2Bc"),
            row("a b+c", "URL decoded", 100),
            "spaces as well, when asked"
        );
        assert_eq!(
            rows("decode aGVsbG8%3D"),
            row("aGVsbG8=", "URL decoded", 100)
        );
        assert_eq!(rows("decode hello"), [], "nothing to decode");
    }

    #[test]
    fn keywords_are_known_in_any_case() {
        for (query, keyword) in [
            ("encode hello", Some("encode")),
            ("Decode ", Some("Decode")),
            ("md5 hello", Some("md5")),
            ("hash", None),
            ("hello encode", None),
        ] {
            assert_eq!(DevTools.keyword(query), keyword, "{query}");
        }
    }

    #[test]
    fn a_keyword_alone_or_another_word_does_nothing() {
        for query in [
            "encode",
            "encode ",
            "decode",
            "encodex hello",
            "base64 hello",
        ] {
            assert_eq!(rows(query), [], "{query}");
        }
    }

    #[test]
    fn hash_shows_each_hash() {
        assert_eq!(
            copies("hash abc"),
            [
                ("MD5".into(), "900150983cd24fb0d6963f7d28e17f72".into()),
                (
                    "SHA-1".into(),
                    "a9993e364706816aba3e25717850c26c9cd0d89d".into()
                ),
                (
                    "SHA-256".into(),
                    "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into()
                ),
            ]
        );
        assert_eq!(
            copies("Hash  hello world").first(),
            Some(&("MD5".into(), "5eb63bbbe01eeed093cb22bb8f5acdc3".into())),
            "the text from its first character"
        );
    }

    #[test]
    fn a_hash_keyword_shows_that_hash() {
        assert_eq!(
            rows("md5 abc"),
            row("900150983cd24fb0d6963f7d28e17f72", "MD5", 100)
        );
        assert_eq!(
            rows("SHA1 abc"),
            row("a9993e364706816aba3e25717850c26c9cd0d89d", "SHA-1", 100)
        );
        assert_eq!(
            rows("sha256 abc"),
            row(
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                "SHA-256",
                100
            )
        );
        for query in ["hash", "md5", "sha256 ", "sha-256 abc", "hashes abc"] {
            assert_eq!(rows(query), [], "{query}");
        }
    }

    #[test]
    fn uuid_shows_a_new_v4_and_v7() {
        let versions = |query| {
            copies(query)
                .into_iter()
                .map(|(what, text)| {
                    let uuid = Uuid::parse_str(&text).ok()?;
                    (uuid.hyphenated().to_string() == text).then(|| (what, uuid.get_version_num()))
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            versions("uuid"),
            [Some(("UUID v4".into(), 4)), Some(("UUID v7".into(), 7))],
            "lowercase and hyphenated"
        );
        assert_eq!(versions("UUID").len(), 2);
        assert_ne!(copies("uuid"), copies("uuid"), "new ones every time");
        for query in ["uuid x", "uuids", "uui"] {
            assert_eq!(rows(query), [], "{query}");
        }
    }

    #[test]
    fn a_uuids_detail_is_the_one_it_shows() {
        let mut devtools = DevTools;
        let items = devtools.query("uuid");
        assert_eq!(items.len(), 2);
        let detail: Vec<(String, String)> = items
            .iter()
            .flat_map(|item| devtools.detail("uuid", item))
            .map(|section| (section.title.clone(), plain_text(&section.blocks())))
            .collect();
        assert_eq!(detail, copies_of(&items));
    }

    /// The subtitle of each item and the text it copies.
    fn copies_of(items: &[Item]) -> Vec<(String, String)> {
        items
            .iter()
            .filter_map(|item| match &item.action {
                Action::Copy(text) => Some((item.subtitle.clone(), text.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_colour_shows_its_other_forms_with_a_swatch() {
        assert_eq!(
            rows("#ff8800"),
            row_pair(
                ("rgb(255, 136, 0)", "RGB"),
                ("hsl(32, 100%, 50%)", "HSL"),
                100
            )
        );
        assert_eq!(
            rows("rgb(255 136 0)"),
            [
                ("#ff8800".into(), "Hex".into(), 100),
                ("rgb(255, 136, 0)".into(), "RGB".into(), 100),
                ("hsl(32, 100%, 50%)".into(), "HSL".into(), 100),
            ],
            "the comma form, when written without commas"
        );
        let icons: Vec<Icon> = DevTools
            .query("#ff880080")
            .into_iter()
            .map(|item| item.icon)
            .collect();
        let half_orange = Icon::Colour {
            red: 255,
            green: 136,
            blue: 0,
            alpha: 128,
        };
        assert_eq!(icons, [half_orange.clone(), half_orange]);
    }

    #[test]
    fn leaves_what_only_looks_like_a_colour() {
        for query in ["#hashtag", "#1", "deadbeef", "rgb", "#ff8800 is orange"] {
            assert_eq!(rows(query), [], "{query}");
        }
    }

    #[test]
    fn decodes_base64() {
        assert_eq!(
            rows("aGVsbG8gd29ybGQ="),
            row("hello world", "Base64 decoded", 60)
        );
        assert_eq!(
            rows("aGVsbG8gd29ybGQ"),
            row("hello world", "Base64 decoded", 60),
            "without its padding"
        );
        assert_eq!(
            rows("PDw_Pz8-Pg"),
            row("<<???>>", "Base64 decoded", 60),
            "URL-safe"
        );
        assert_eq!(
            rows("PDw/Pz8+Pg=="),
            row("<<???>>", "Base64 decoded", 60),
            "standard"
        );
    }

    #[test]
    fn the_detail_holds_all_of_the_text() {
        let query = "bGluZSBvbmUKbGluZSB0d28=";
        let mut devtools = DevTools;
        let items = devtools.query(query);
        let detail: Vec<(String, String)> = items
            .iter()
            .flat_map(|item| devtools.detail(query, item))
            .map(|section| (section.title.clone(), plain_text(&section.blocks())))
            .collect();
        assert_eq!(
            detail,
            [("Base64 decoded".into(), "line one\nline two".into())]
        );
    }

    #[test]
    fn each_row_has_its_own_detail() {
        let query = "encode a b";
        let mut devtools = DevTools;
        let items = devtools.query(query);
        let detail: Vec<(String, String)> = items
            .iter()
            .flat_map(|item| devtools.detail(query, item))
            .map(|section| (section.title.clone(), plain_text(&section.blocks())))
            .collect();
        assert_eq!(
            detail,
            [
                ("Base64 encoded".into(), "YSBi".into()),
                ("URL encoded".into(), "a%20b".into())
            ]
        );
    }

    #[test]
    fn leaves_what_only_looks_like_base64() {
        for query in [
            // Too short, or lowercase or capitalised words.
            "aGk=",
            "xanthops",
            "Reminder",
            "ABCDEFGH",
            "deadbeef",
            // Bytes that aren't UTF-8, or are control characters.
            "12345678",
            "/w==/w==",
            "AAECAwQFBgc=",
            // Not base64, or two alphabets mixed.
            "hello world",
            "2 + 2 * 3",
            "PDw/Pz8-Pg",
            "0 10 * * *",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJhZGEifQ.c2ln",
        ] {
            assert_eq!(rows(query), [], "{query}");
        }
    }

    #[test]
    fn url_decodes_percent_escapes() {
        assert_eq!(
            rows("https://example.com/?q=caf%C3%A9%20au%20lait"),
            row("https://example.com/?q=café au lait", "URL decoded", 100)
        );
        assert_eq!(
            rows("a+b%2Bc"),
            row("a+b+c", "URL decoded", 100),
            "a plus stays, as only forms write a space as one"
        );
        assert_eq!(rows("line%0Atwo"), row("line\ntwo", "URL decoded", 100));
    }

    #[test]
    fn leaves_percent_signs_that_escape_nothing() {
        for query in [
            "50%",
            "50% of 30",
            "100%zz",
            "%2",
            // Not UTF-8, or a control character.
            "%FF%FE",
            "a%00b",
            // Text with spaces isn't encoded, unless `decode` says it is.
            "encode %20",
            "base64 a%20b",
        ] {
            assert!(
                rows(query).iter().all(|(_, what, _)| what != "URL decoded"),
                "{query}"
            );
        }
    }

    /// The subtitle of each row for `query`, and the text it copies.
    fn copies(query: &str) -> Vec<(String, String)> {
        copies_of(&DevTools.query(query))
    }

    fn copy_pair(pretty: &str, minified: &str) -> Vec<(String, String)> {
        vec![
            ("JSON pretty-printed".into(), pretty.into()),
            ("JSON minified".into(), minified.into()),
        ]
    }

    #[test]
    fn pasted_json_shows_pretty_printed_and_minified() {
        let pretty = "{\n  \"b\": [1, 2.50, 1e3],\n  \"a\": {}\n}";
        assert_eq!(
            copies(r#"{"b":[1,2.50,1e3],  "a":{ }}"#),
            copy_pair(
                "{\n  \"b\": [\n    1,\n    2.50,\n    1e3\n  ],\n  \"a\": {}\n}",
                r#"{"b":[1,2.50,1e3],"a":{}}"#
            ),
            "numbers keep their text, keys their order, and empty containers stay together"
        );
        assert_eq!(
            copies(pretty).last(),
            Some(&(
                "JSON minified".into(),
                r#"{"b":[1,2.50,1e3],"a":{}}"#.into()
            ))
        );
    }

    #[test]
    fn the_pretty_printed_row_summarises_the_json() {
        assert_eq!(
            rows(r#"{"b":[1,2.50,1e3],  "a":{ }}"#),
            row_pair(
                ("Object · 2 keys", "JSON pretty-printed"),
                (r#"{"b":[1,2.50,1e3],"a":{}}"#, "JSON minified"),
                100
            ),
            "the minified row shows the JSON itself, which fits one line"
        );
        assert_eq!(
            rows(r#"[ {"a": 1} ]"#).first(),
            Some(&("Array · 1 item".into(), "JSON pretty-printed".into(), 100))
        );
    }

    #[test]
    fn json_strings_keep_their_spaces_and_escapes() {
        assert_eq!(
            copies(r#"[ "a , b", "say \"hi\" : \\" ]"#),
            copy_pair(
                "[\n  \"a , b\",\n  \"say \\\"hi\\\" : \\\\\"\n]",
                r#"["a , b","say \"hi\" : \\"]"#
            )
        );
    }

    #[test]
    fn json_already_in_a_form_shows_only_the_other() {
        assert_eq!(
            copies("[1,2]"),
            [("JSON pretty-printed".into(), "[\n  1,\n  2\n]".into())]
        );
        assert_eq!(
            copies("[18446744073709551616]"),
            [(
                "JSON pretty-printed".into(),
                "[\n  18446744073709551616\n]".into()
            )],
            "an integer past 2⁶⁴ keeps every digit"
        );
        assert_eq!(rows("[]"), [], "nothing to reformat");
    }

    #[test]
    fn leaves_what_isnt_a_json_object_or_array() {
        for query in [
            "{",
            "[1, 2",
            "{\"a\": 1} trailing",
            "{a: 1}",
            "\"just a string\"",
            "12",
            "[1, 2] + [3]",
        ] {
            assert_eq!(rows(query), [], "{query}");
        }
    }
}
