//! Wire types shared by documents that the owner reads: the title and plain text of
//! Markdown, the owner's notes on line ranges, the line diff of two revisions, and
//! uploaded images.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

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
    use super::plan_title;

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
}
