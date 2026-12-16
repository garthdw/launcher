use base64::Engine;
use base64::engine::general_purpose::{
    STANDARD, STANDARD_PAD_INDIFFERENT, URL_SAFE_PAD_INDIFFERENT,
};
use launcher_core::{Action, Icon, Item, Plugin, Section};

pub const NAME: &str = "Developer tools";

/// Small conversions developers reach for, such as base64. Each answers only a query it can't
/// mistake: a keyword and the text to work on, or pasted text that can only be what it decodes.
pub struct DevTools;

impl Plugin for DevTools {
    fn name(&self) -> &'static str {
        NAME
    }

    fn query(&mut self, query: &str) -> Vec<Item> {
        answers(query).map(|answer| answer.item()).collect()
    }

    /// The whole result, which the row shows on one line.
    fn detail(&mut self, query: &str, item: &Item) -> Vec<Section> {
        answers(query)
            .find(|answer| matches!(&item.action, Action::Copy(text) if *text == answer.text))
            .map(|answer| vec![Section::mono(answer.what, answer.text)])
            .unwrap_or_default()
    }
}

fn answers(query: &str) -> impl Iterator<Item = Answer> {
    [base64_encoded(query), base64_decoded(query)]
        .into_iter()
        .flatten()
}

/// Text a tool made from the query, which ↵ copies.
struct Answer {
    text: String,
    /// What the tool did, such as "Base64 decoded".
    what: &'static str,
    relevance: u8,
}

impl Answer {
    fn item(&self) -> Item {
        Item {
            title: self.text.clone(),
            subtitle: self.what.into(),
            icon: Icon::Code,
            action: Action::Copy(self.text.clone()),
            has_detail: true,
            relevance: self.relevance,
        }
    }
}

/// The text after `keyword` and whitespace, as `hello` in `base64 hello`; the keyword in any
/// case.
fn argument<'a>(query: &'a str, keyword: &str) -> Option<&'a str> {
    let (word, text) = query.split_once(char::is_whitespace)?;
    let text = text.trim_start();
    (word.eq_ignore_ascii_case(keyword) && !text.is_empty()).then_some(text)
}

/// `base64 <text>`: the text's UTF-8 in standard base64, padded.
fn base64_encoded(query: &str) -> Option<Answer> {
    Some(Answer {
        text: STANDARD.encode(argument(query, "base64")?),
        what: "Base64 encoded",
        relevance: 100,
    })
}

/// Pasted base64, standard or URL-safe, padded or not, that decodes to text.
fn base64_decoded(query: &str) -> Option<Answer> {
    // Short strings and lowercase or capitalised words decode too often by chance.
    let letters_only = query.bytes().all(|byte| byte.is_ascii_alphabetic());
    let mixed_case = query
        .chars()
        .skip(1)
        .any(|letter| letter.is_ascii_uppercase())
        && query.bytes().any(|byte| byte.is_ascii_lowercase());
    if query.len() < 8 || (letters_only && !mixed_case) {
        return None;
    }
    let engine = if query.contains(['-', '_']) {
        URL_SAFE_PAD_INDIFFERENT
    } else {
        STANDARD_PAD_INDIFFERENT
    };
    let text = String::from_utf8(engine.decode(query).ok()?).ok()?;
    if text
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\n' | '\r' | '\t'))
    {
        return None;
    }
    Some(Answer {
        text,
        what: "Base64 decoded",
        // Text that decodes cleanly is very likely base64, but a word could still do so by chance.
        relevance: 60,
    })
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

    #[test]
    fn encodes_base64() {
        assert_eq!(
            rows("base64 hello world"),
            row("aGVsbG8gd29ybGQ=", "Base64 encoded", 100)
        );
        assert_eq!(rows("Base64   ü"), row("w7w=", "Base64 encoded", 100));
        let items = DevTools.query("base64 hello");
        assert_eq!(
            items.first().map(|item| (&item.icon, &item.action)),
            Some((&Icon::Code, &Action::Copy("aGVsbG8=".into())))
        );
    }

    #[test]
    fn the_keyword_alone_encodes_nothing() {
        assert_eq!(rows("base64"), []);
        assert_eq!(rows("base64 "), []);
        assert_eq!(rows("base64x hello"), []);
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
}
