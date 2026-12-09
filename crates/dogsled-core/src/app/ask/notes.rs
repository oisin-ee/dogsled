//! The plan side of an ask: its tabs, the line diff of two revisions, and the owner's notes
//! on the prose with their images.

use dogsled_contract::documents::{Annotation, ChangeKind, DiffView};
use facet::Facet;
use serde::{Deserialize, Serialize};

use crate::app::media::AttachmentState;
use crate::region::RequestError;

#[derive(Facet, Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Tab {
    #[default]
    Plan,
    Changes,
    Notes,
}

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Change {
    Same,
    Added,
    Removed,
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub change: Change,
    pub old: Option<u64>,
    pub new: Option<u64>,
    pub text: String,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum Diff {
    Waiting,
    Loading,
    Failed(RequestError),
    Ready {
        from: u32,
        to: u32,
        lines: Vec<Line>,
    },
}

impl From<&DiffView> for Diff {
    fn from(value: &DiffView) -> Self {
        Self::Ready {
            from: value.from,
            to: value.to,
            lines: value
                .changes
                .iter()
                .map(|l| Line {
                    change: match l.kind {
                        ChangeKind::Same => Change::Same,
                        ChangeKind::Added => Change::Added,
                        ChangeKind::Removed => Change::Removed,
                    },
                    old: l.old.map(|n| n as u64),
                    new: l.new.map(|n| n as u64),
                    text: l.text.clone(),
                })
                .collect(),
        }
    }
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub start_line: u64,
    pub end_line: u64,
    pub quote: String,
    pub comment: String,
    pub images: Vec<String>,
}

impl From<&Annotation> for Note {
    fn from(a: &Annotation) -> Self {
        Self {
            id: a.id.clone(),
            start_line: a.start_line as u64,
            end_line: a.end_line as u64,
            quote: a.quote.clone(),
            comment: a.comment.clone(),
            images: a.images.clone(),
        }
    }
}

/// The note that the owner edits. Dialog and file callbacks echo its instance.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Editor {
    pub instance: u64,
    pub note: Note,
}

/// An image of a note, by its name on the asking host.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteImage {
    pub name: String,
    pub state: AttachmentState,
}

/// The note in the editor. The instance moves when the editor opens.
pub(in crate::app) struct Draft {
    pub(in crate::app) instance: u64,
    pub(in crate::app) note: Annotation,
}

/// A note as a quoted passage of the owner's message draft.
pub(in crate::app) fn quoted(note: &Annotation) -> String {
    let text = note
        .quote
        .lines()
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{text}\n(plan lines {}–{})", note.start_line, note.end_line)
}

/// The largest image that the owner can attach. A shell need not read a larger file.
pub const IMAGE_LIMIT: usize = 10 * 1024 * 1024;

/// Why an attached image was refused.
pub const IMAGE_REFUSED: &str = "Use a PNG, JPEG or WebP image of at most 10 MiB.";

/// A PNG, JPEG or WebP image no larger than [`IMAGE_LIMIT`].
pub(in crate::app) fn valid_image(bytes: &[u8]) -> bool {
    bytes.len() <= IMAGE_LIMIT
        && (bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes.starts_with(&[0xff, 0xd8, 0xff])
            || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")))
}
