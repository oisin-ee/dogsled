//! Wire types shared by documents that the owner reads: the title and plain text of
//! Markdown, the owner's notes on line ranges, the line diff of two revisions, and
//! uploaded images.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Whether `source` opens with a heading. A document that does already shows its title.
#[must_use]
pub fn opens_with_heading(source: &str) -> bool {
    matches!(
        Parser::new(source).next(),
        Some(Event::Start(Tag::Heading { .. }))
    )
}

/// The first Markdown heading supplies the document title, without inline markup.
#[must_use]
pub fn plan_title(source: &str) -> Option<String> {
    let mut title = None::<String>;
    for event in Parser::new(source) {
        match event {
            Event::Start(Tag::Heading { .. }) => title = Some(String::new()),
            Event::End(TagEnd::Heading(_)) => {
                return title.filter(|title| !title.trim().is_empty());
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(title) = &mut title {
                    title.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak if title.is_some() => {
                if let Some(title) = &mut title {
                    title.push(' ');
                }
            }
            _ => {}
        }
    }
    None
}

/// A single line of visible Markdown text, without inline or block markup.
#[must_use]
pub fn markdown_line(source: &str) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let boundary = |tag| {
        matches!(
            tag,
            TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::CodeBlock
                | TagEnd::TableCell
        )
    };
    let mut plain = String::new();
    for event in Parser::new_ext(source, options) {
        match event {
            Event::Text(text) | Event::Code(text) => plain.push_str(&text),
            Event::Start(tag) if boundary(tag.to_end()) => plain.push(' '),
            Event::End(tag) if boundary(tag) => plain.push(' '),
            Event::SoftBreak | Event::HardBreak | Event::Rule => plain.push(' '),
            _ => {}
        }
    }
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A part of Markdown prose that the owner can note on its own: a top-level block, or one
/// item of a top-level list. Lines count from 1 and both ends are included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    pub start_line: usize,
    pub end_line: usize,
    /// Markdown that shows the passage on its own. An item of a numbered list keeps the
    /// number that the whole list gives it.
    pub text: String,
}

/// The passages of Markdown, in source order. Lines that show nothing, such as link
/// reference definitions and blank lines, belong to no passage.
#[must_use]
pub fn passages(source: &str) -> Vec<Passage> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let lines: Vec<&str> = source.split('\n').collect();
    let starts: Vec<usize> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let mut passages = Vec::new();
    let mut push = |range: Range<usize>, number: Option<u64>| {
        let line = |offset: usize| starts.partition_point(|&start| start <= offset);
        let first = line(range.start);
        let mut last = line(range.end.saturating_sub(1).max(range.start));
        while last > first && lines[last - 1].trim().is_empty() {
            last -= 1;
        }
        let mut text = lines[first - 1..last].join("\n");
        if let Some(number) = number {
            text = renumbered(&text, number);
        }
        passages.push(Passage {
            start_line: first,
            end_line: last,
            text,
        });
    };
    let mut depth = 0_usize;
    // Inside a top-level list: the number of its next item, or `None` in a bullet list.
    let mut list = None::<Option<u64>>;
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                let top = depth == 0;
                let item = depth == 1 && list.is_some();
                depth += 1;
                match tag {
                    Tag::List(start) if top => list = Some(start),
                    Tag::Item if item => {
                        let number = list.flatten();
                        if let Some(Some(next)) = &mut list {
                            *next = next.saturating_add(1);
                        }
                        push(range, number);
                    }
                    _ if top => push(range, None),
                    _ => {}
                }
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    list = None;
                }
            }
            Event::Rule if depth == 0 => push(range, None),
            _ => {}
        }
    }
    passages
}

/// The list item, which starts with its marker, with `number` in place of its own number.
/// A list numbers its items from the first item's number, whatever the later items say.
fn renumbered(item: &str, number: u64) -> String {
    let indent = item.len() - item.trim_start_matches(' ').len();
    let digits = item[indent..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    format!("{}{number}{}", &item[..indent], &item[indent + digits..])
}

/// A comment on a line range of one revision. Lines count from 1 and both ends
/// are included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: String,
    pub revision: u32,
    pub start_line: usize,
    pub end_line: usize,
    /// The text of the lines the comment is about.
    pub quote: String,
    pub comment: String,
    /// Absolute paths of attachment images, as `POST /api/attachments` returned
    /// them.
    #[serde(default)]
    pub images: Vec<String>,
}

/// How a line differs between two revisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Same,
    Added,
    Removed,
}

/// One line of a diff. `old` and `new` are 1-based line numbers; an added line
/// has no `old` and a removed line has no `new`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineChange {
    pub kind: ChangeKind,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: String,
}

/// The line diff between two revisions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffView {
    pub from: u32,
    pub to: u32,
    pub changes: Vec<LineChange>,
}

/// Answer of `POST /api/attachments`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// The absolute path of the stored image.
    pub path: String,
}

#[cfg(test)]
mod tests {
    use super::{opens_with_heading, passages, plan_title};

    #[test]
    fn only_a_leading_heading_opens_a_document() {
        assert!(opens_with_heading(
            "\n# Practice kit handoff\n\nKatrin packs."
        ));
        assert!(opens_with_heading("A *setext* title\n================\n"));
        assert!(!opens_with_heading("Intro.\n\n# Later heading"));
        assert!(!opens_with_heading(""));
    }

    #[test]
    fn plan_title_uses_the_first_heading_without_inline_markup() {
        assert_eq!(
            plan_title(
                "Intro.\n\n## Typed **SQLite** `state` [store](https://example.com)\n\n# Later heading"
            ),
            Some("Typed SQLite state store".to_owned())
        );
        assert_eq!(
            plan_title("A *setext* title\n================\n"),
            Some("A setext title".to_owned())
        );
    }

    #[test]
    fn plan_title_requires_a_nonempty_heading() {
        assert_eq!(plan_title("A plan without a heading."), None);
        assert_eq!(plan_title("#\n\n# Later heading"), None);
        assert_eq!(plan_title("```md\n# Not a heading\n```\n"), None);
        assert_eq!(plan_title(""), None);
    }

    #[test]
    fn passages_split_top_level_blocks_and_list_items() {
        let source = "# Plan\n\nFirst line\nsecond line.\n\n- one\n  - nested\n- two\n\n\
            1. first\n1. second\n\n```sh\nmake\n\nmake test\n```\n\n\
            | a | b |\n| --- | --- |\n| 1 | 2 |\n\n[ref]: https://example.com\n\n---";
        let found = passages(source);
        let found: Vec<_> = found
            .iter()
            .map(|passage| (passage.start_line, passage.end_line, passage.text.as_str()))
            .collect();
        let expected: [(usize, usize, &str); 9] = [
            (1, 1, "# Plan"),
            (3, 4, "First line\nsecond line."),
            (6, 7, "- one\n  - nested"),
            (8, 8, "- two"),
            (10, 10, "1. first"),
            (11, 11, "2. second"),
            (13, 17, "```sh\nmake\n\nmake test\n```"),
            (19, 21, "| a | b |\n| --- | --- |\n| 1 | 2 |"),
            (25, 25, "---"),
        ];
        assert_eq!(found, expected);
    }
}
