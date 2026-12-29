//! Reads the simple HTML that search results and dictionaries come as.

/// A stretch of HTML.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Piece<'a> {
    Text(&'a str),
    /// The character an entity such as `&amp;` stands for.
    Character(char),
    /// A tag's name, with a `/` in front for one that ends an element, without its attributes.
    Tag(&'a str),
}

/// The pieces of `html` in order. What isn't markup, such as a lone `<` or `&`, is text.
pub fn pieces(html: &str) -> impl Iterator<Item = Piece<'_>> {
    let mut rest = html;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        if let Some((piece, after)) = tag(rest).or_else(|| entity(rest)) {
            rest = after;
            return Some(piece);
        }
        // Past the first character, which starts no markup.
        let start = rest.chars().next().map_or(0, char::len_utf8);
        let end = rest
            .get(start..)
            .and_then(|after| after.find(['<', '&']))
            .map_or(rest.len(), |index| start + index);
        let (text, after) = rest.split_at_checked(end).unwrap_or((rest, ""));
        rest = after;
        Some(Piece::Text(text))
    })
}

fn tag(html: &str) -> Option<(Piece<'_>, &str)> {
    let (tag, after) = html
        .strip_prefix('<')
        // A tag starts `<b`, `</b` or `<!--`; `a < b` isn't one.
        .filter(|tag| {
            tag.starts_with(|first: char| first.is_ascii_alphabetic() || "/!".contains(first))
        })
        .and_then(|tag| tag.split_once('>'))?;
    let name = tag.split_whitespace().next().unwrap_or_default();
    Some((Piece::Tag(name), after))
}

fn entity(html: &str) -> Option<(Piece<'_>, &str)> {
    let (name, after) = html.strip_prefix('&')?.split_once(';')?;
    let character = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '–',
        "mdash" => '—',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)?
        }
    };
    Some((Piece::Character(character), after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_told_from_text() {
        assert_eq!(
            pieces("a < b<ol class=\"x\">é&lt;&#39;&#x27;</ol>&c; &").collect::<Vec<_>>(),
            [
                Piece::Text("a "),
                Piece::Text("< b"),
                Piece::Tag("ol"),
                Piece::Text("é"),
                Piece::Character('<'),
                Piece::Character('\''),
                Piece::Character('\''),
                Piece::Tag("/ol"),
                Piece::Text("&c; "),
                Piece::Text("&"),
            ]
        );
    }
}
