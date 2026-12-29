//! A detail's sections as the HTML that Qt's rich text shows.

use std::fmt::Write;

use launcher_core::{Block, ListItem, Section, Span, plain_text};

use crate::view::SectionView;

pub fn section(section: &Section) -> SectionView {
    let blocks = section.blocks();
    let mut html = format!(
        "<p style=\"margin:0; font-size:11px; font-weight:600\">{}</p>",
        escape(&section.title.to_uppercase())
    );
    let last = blocks.len().saturating_sub(1);
    for (index, block) in blocks.iter().enumerate() {
        // Blocks sit apart by less than a line, and sections by more.
        write_block(&mut html, block, if index == last { 16 } else { 6 });
    }
    SectionView {
        html,
        copied: plain_text(&blocks),
    }
}

/// Markdown such as a setting's description, as HTML.
pub fn markdown(text: &str) -> String {
    let blocks = Section::markdown("", text).blocks();
    let last = blocks.len().saturating_sub(1);
    let mut html = String::new();
    for (index, block) in blocks.iter().enumerate() {
        write_block(&mut html, block, if index == last { 0 } else { 6 });
    }
    html
}

/// `text` with nothing HTML would read as markup, its line breaks kept.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\n' => escaped.push_str("<br>"),
            _ => escaped.push(character),
        }
    }
    escaped
}

fn write_block(html: &mut String, block: &Block, below: u8) {
    match block {
        Block::Paragraph(text) => push(
            html,
            format_args!("<p style=\"margin:0 0 {below}px\">{}</p>", spans(text)),
        ),
        // `pre-wrap` keeps the lines and their indents, and wraps those too long for the panel.
        Block::Code(code) => push(
            html,
            format_args!(
                "<p style=\"margin:0 0 {below}px; white-space:pre-wrap; font-family:monospace\">{}</p>",
                escape(code)
            ),
        ),
        Block::List(items) => {
            for (index, item) in items.iter().enumerate() {
                let below = if index + 1 == items.len() { below } else { 0 };
                write_item(html, item, below);
            }
        }
        Block::Table { header, rows } => {
            push(
                html,
                format_args!("<table cellspacing=\"0\" style=\"margin:0 0 {below}px\">"),
            );
            write_table_row(html, header, true);
            for row in rows {
                write_table_row(html, row, false);
            }
            html.push_str("</table>");
        }
        Block::Image { path, description } => {
            let address = url::Url::from_file_path(path)
                .ok()
                .filter(|_| path.is_file());
            let shown = match address {
                Some(address) => format!("<img src=\"{}\">", escape(address.as_str())),
                None => {
                    launcher_core::log!("can't read the image {}", path.display());
                    escape(description)
                }
            };
            push(
                html,
                format_args!("<p style=\"margin:0 0 {below}px\">{shown}</p>"),
            );
        }
    }
}

/// A row of its own table, so the text hangs beside its marker, which Qt's own lists would choose.
fn write_item(html: &mut String, item: &ListItem, below: u8) {
    let indent = u32::from(item.depth) * 22;
    push(
        html,
        format_args!(
            "<table cellspacing=\"0\" style=\"margin:0 0 {below}px {indent}px\"><tr>\
             <td width=\"22\">{}</td><td>{}</td></tr></table>",
            escape(&item.marker),
            spans(&item.spans)
        ),
    );
}

fn write_table_row(html: &mut String, cells: &[Vec<Span>], header: bool) {
    html.push_str("<tr>");
    for cell in cells {
        let text = spans(cell);
        // Not `<th>`, which Qt centres.
        let text = if header {
            format!("<b>{text}</b>")
        } else {
            text
        };
        push(
            html,
            format_args!("<td style=\"padding-right:20px\">{text}</td>"),
        );
    }
    html.push_str("</tr>");
}

fn spans(spans: &[Span]) -> String {
    let mut html = String::new();
    for span in spans {
        let mut text = escape(&span.text);
        for (on, tag) in [
            (span.style.code, "code"),
            (span.style.italic, "i"),
            (span.style.bold, "b"),
        ] {
            if on {
                text = format!("<{tag}>{text}</{tag}>");
            }
        }
        if let Some(link) = &span.link {
            text = format!("<a href=\"{}\">{text}</a>", escape(link));
        }
        html.push_str(&text);
    }
    html
}

fn push(html: &mut String, text: std::fmt::Arguments) {
    if html.write_fmt(text).is_err() {
        // Writing to a `String` doesn't fail.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_from_outside_stays_text() {
        let shown = section(&Section::mono("<b>", "{\n  \"a\": \"<script>&\"\n}"));
        assert!(shown.html.contains("&lt;B&gt;"), "{}", shown.html);
        assert!(
            shown
                .html
                .contains("{<br>  &quot;a&quot;: &quot;&lt;script&gt;&amp;&quot;<br>}"),
            "{}",
            shown.html
        );
        assert_eq!(shown.copied, "{\n  \"a\": \"<script>&\"\n}");
    }

    #[test]
    fn markdown_keeps_its_styles_links_and_tables() {
        let shown = section(&Section::markdown(
            "Notes",
            "**bold** [`code`](https://example.com/?a=1&b=2)\n\n- one\n  - two\n\n| a | b |\n|---|---|\n| 1 | 2 |",
        ));
        for expected in [
            "<b>bold</b>",
            "<a href=\"https://example.com/?a=1&amp;b=2\"><code>code</code></a>",
            "22px\"><tr>",
            "<b>a</b>",
            "<td style=\"padding-right:20px\">2</td>",
        ] {
            assert!(
                shown.html.contains(expected),
                "no {expected} in {}",
                shown.html
            );
        }
        assert!(shown.copied.ends_with("a\tb\n1\t2"), "{}", shown.copied);
    }
}
