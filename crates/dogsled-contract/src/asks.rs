//! Wire types for the portal's asks.
//!
//! An agent asks its owner with `end_turn` ask, and its turn ends. The ask is one document:
//! plan prose, open questions, or both, in the order the agent wrote them. A plan ask comes
//! from a Markdown file. Each open question in it is a fenced block with the info string
//! `question` ([`QUESTION_FENCE`]) that holds one question in the form shape of
//! [`Question`]. A questions-only ask comes from a form ([`QuestionSet`]). The owner answers
//! the questions, adds notes on the prose, and sends one outcome. The outcome reaches the
//! agent's dogsled inbox.

use std::fmt::{self, Write as _};
use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

use crate::documents::{Annotation, plan_title};
use crate::questions::{self, Question, QuestionKind, QuestionSet, ResponseItem};

/// The info string of a fenced block that holds one open question.
pub const QUESTION_FENCE: &str = "question";

/// One part of an ask, in the order the agent wrote it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Block {
    /// Plan text. Its lines count from 1 in the revision's content, and both ends are
    /// included, so a note on these lines anchors in that revision.
    Prose {
        start_line: usize,
        end_line: usize,
        text: String,
        /// The local images of the text that the agent's host saved for the portal, one per
        /// source. The text keeps each source as the agent wrote it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<SavedImage>,
    },
    /// One open question. It is boxed, as a question is much larger than prose.
    Question { question: Box<Question> },
}

/// A local image of plan prose, saved on the agent's host when the agent asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedImage {
    /// The image source as the prose writes it.
    pub src: String,
    /// Where the agent's host serves the saved copy: `/api/attachments/<name>`.
    pub attachment: String,
}

/// One Markdown image of a prose text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProseImage {
    /// The bytes of the whole image in the text, such as `![alt](src "title")`.
    pub range: Range<usize>,
    pub src: String,
    /// The plain text of the image's description.
    pub alt: String,
    pub title: String,
}

/// The Markdown images of a prose text, in order. An image inside the description of
/// another image is part of that description, and an image in code is code.
#[must_use]
pub fn prose_images(text: &str) -> Vec<ProseImage> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut images = Vec::new();
    let mut open: Option<ProseImage> = None;
    let mut depth = 0_usize;
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) => {
                if open.is_none() {
                    open = Some(ProseImage {
                        range,
                        src: dest_url.into_string(),
                        alt: String::new(),
                        title: title.into_string(),
                    });
                } else {
                    depth += 1;
                }
            }
            Event::End(TagEnd::Image) => {
                if depth > 0 {
                    depth -= 1;
                } else if let Some(image) = open.take() {
                    images.push(image);
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(image) = &mut open {
                    image.alt.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(image) = &mut open {
                    image.alt.push(' ');
                }
            }
            _ => {}
        }
    }
    images
}

/// Why a document or a form does not make an ask. Nothing is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskError {
    /// The document has no text, or the form has no question.
    Empty,
    /// The `question` block that starts on `line` is not one question.
    Block { line: usize, error: String },
    /// The question has no `id`. `line` is 0 in a form.
    NoId { line: usize },
    /// An earlier question already uses `id`.
    Repeated { id: String, line: usize },
    /// The question's `type` is not single, multi, text, image or info.
    Kind { kind: String, line: usize },
}

/// " on line n", or nothing for a question of a form.
fn on_line(line: usize) -> String {
    if line == 0 {
        String::new()
    } else {
        format!(" on line {line}")
    }
}

impl fmt::Display for AskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("the ask is empty: give plan text or at least one question"),
            Self::Block { line, error } => write!(
                f,
                "the {QUESTION_FENCE} block on line {line} is not one question: {error}"
            ),
            Self::NoId { line } => write!(f, "the question{} has no id", on_line(*line)),
            Self::Repeated { id, line } => {
                write!(f, "the question{} repeats the id {id:?}", on_line(*line))
            }
            Self::Kind { kind, line } => write!(
                f,
                "the question{} has the type {kind:?}; use single, multi, text, image or info",
                on_line(*line)
            ),
        }
    }
}

impl std::error::Error for AskError {}

/// The blocks of a plan document: its prose and its `question` blocks, in order. Blank lines
/// between blocks belong to no block. A `question` fence inside another code block is prose.
///
/// # Errors
///
/// An empty document, a block that is not one question, a question without an id or with an
/// unknown type, or a repeated id.
pub fn document_blocks(content: &str) -> Result<Vec<Block>, AskError> {
    if content.trim().is_empty() {
        return Err(AskError::Empty);
    }
    let lines: Vec<&str> = content.lines().collect();
    let mut blocks = Vec::new();
    let mut ids = Vec::new();
    let mut next = 1;
    for fence in question_fences(content) {
        push_prose(&mut blocks, &lines, next, fence.first - 1);
        let question: Question =
            serde_json::from_str(&fence.body).map_err(|error| AskError::Block {
                line: fence.first,
                error: error.to_string(),
            })?;
        check(&question, fence.first, &mut ids)?;
        blocks.push(Block::Question {
            question: Box::new(question),
        });
        next = fence.last + 1;
    }
    push_prose(&mut blocks, &lines, next, lines.len());
    Ok(blocks)
}

/// The blocks of a questions-only ask: one per question of the form, in order.
///
/// # Errors
///
/// A form without a question, a question without an id or with an unknown type, or a
/// repeated id.
pub fn form_blocks(form: &QuestionSet) -> Result<Vec<Block>, AskError> {
    if form.questions.is_empty() {
        return Err(AskError::Empty);
    }
    let mut ids = Vec::new();
    form.questions
        .iter()
        .map(|question| {
            check(question, 0, &mut ids)?;
            Ok(Block::Question {
                question: Box::new(question.clone()),
            })
        })
        .collect()
}

/// The title of a plan ask: its first heading, or else the file name of its path.
#[must_use]
pub fn document_title(content: &str, path: &str) -> String {
    plan_title(content).unwrap_or_else(|| {
        path.rsplit(['/', '\\'])
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(path)
            .to_owned()
    })
}

/// The title of a questions-only ask: the form's title, or else "Questions".
#[must_use]
pub fn form_title(form: &QuestionSet) -> String {
    form.title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("Questions")
        .to_owned()
}

/// One fenced `question` block: its first and last lines, counted from 1, and its text.
struct Fence {
    first: usize,
    last: usize,
    body: String,
}

fn question_fences(content: &str) -> Vec<Fence> {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(content.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let line = |offset: usize| starts.partition_point(|&start| start <= offset);
    let mut fences = Vec::new();
    let mut open: Option<(usize, String)> = None;
    for (event, range) in Parser::new_ext(content, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                if info.split_whitespace().next() == Some(QUESTION_FENCE) {
                    open = Some((range.start, String::new()));
                }
            }
            Event::Text(text) => {
                if let Some((_, body)) = &mut open {
                    body.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((start, body)) = open.take() {
                    fences.push(Fence {
                        first: line(start),
                        last: line(range.end.saturating_sub(1).max(start)),
                        body,
                    });
                }
            }
            _ => {}
        }
    }
    fences
}

/// Add lines `from..=to` as prose, without their leading and trailing blank lines.
fn push_prose(blocks: &mut Vec<Block>, lines: &[&str], from: usize, to: usize) {
    let blank = |line: usize| lines[line - 1].trim().is_empty();
    let mut first = from;
    let mut last = to.min(lines.len());
    while first <= last && blank(first) {
        first += 1;
    }
    while last >= first && blank(last) {
        last -= 1;
    }
    if first > last {
        return;
    }
    blocks.push(Block::Prose {
        start_line: first,
        end_line: last,
        text: lines[first - 1..last].join("\n"),
        images: Vec::new(),
    });
}

fn check(question: &Question, line: usize, ids: &mut Vec<String>) -> Result<(), AskError> {
    if question.id.trim().is_empty() {
        return Err(AskError::NoId { line });
    }
    if let QuestionKind::Other(kind) = &question.kind {
        return Err(AskError::Kind {
            kind: kind.clone(),
            line,
        });
    }
    if ids.contains(&question.id) {
        return Err(AskError::Repeated {
            id: question.id.clone(),
            line,
        });
    }
    ids.push(question.id.clone());
    Ok(())
}

/// Whether a question takes an answer. An info question only shows its content.
fn takes_answer(question: &Question) -> bool {
    question.kind != QuestionKind::Info
}

/// One ask, with everything the owner added to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    pub id: String,
    /// The Herdr pane of the asking agent.
    pub pane: String,
    /// The harness session of the asking agent.
    pub session: String,
    pub cwd: String,
    /// The plan file's path, as the agent named it. An ask without plan text has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub title: String,
    /// The text that frames a questions-only ask: its form's description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The asked revisions, oldest first. Revision numbers start at 1. A questions-only ask
    /// has one revision.
    pub revisions: Vec<AskRevision>,
    /// The owner's draft notes on the prose. They all point at the latest revision.
    #[serde(default)]
    pub notes: Vec<Annotation>,
    /// The owner's draft answers, one per question ID, in the shape the question form sends.
    #[serde(default)]
    pub answers: Vec<ResponseItem>,
    /// The owner's note on the ask as a whole.
    #[serde(default)]
    pub general: String,
    /// What the owner sent. An ask with an outcome is closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    /// When a new turn of the agent withdrew the ask before an outcome. A withdrawn ask is
    /// closed. The next revision of the same path takes its drafts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withdrawn_ms: Option<u64>,
    /// When the owner closed the ask without an outcome. A dismissed ask is closed, and the
    /// agent gets nothing. The next ask of the same path starts a new ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissed_ms: Option<u64>,
}

/// One asked version of the document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskRevision {
    pub n: u32,
    /// The Markdown text of the plan file. It is empty in a questions-only ask.
    pub content: String,
    /// The prose and the questions, in order.
    pub blocks: Vec<Block>,
    pub submitted_ms: u64,
}

impl AskRevision {
    /// The questions of the revision, in order.
    pub fn questions(&self) -> impl Iterator<Item = &Question> {
        self.blocks.iter().filter_map(|block| match block {
            Block::Question { question } => Some(question.as_ref()),
            Block::Prose { .. } => None,
        })
    }
}

impl Ask {
    /// The latest revision.
    #[must_use]
    pub fn latest(&self) -> Option<&AskRevision> {
        self.revisions.last()
    }

    /// Whether the ask has plan text. Only a plan ask takes notes, Approve and Request
    /// changes; only an ask without plan text takes Send answers.
    #[must_use]
    pub const fn is_plan(&self) -> bool {
        self.path.is_some()
    }

    /// Whether the ask has an outcome, was withdrawn or was dismissed.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.outcome.is_some() || self.withdrawn_ms.is_some() || self.dismissed_ms.is_some()
    }

    /// The questions of the latest revision that take an answer, in order.
    pub fn questions(&self) -> impl Iterator<Item = &Question> {
        self.latest()
            .into_iter()
            .flat_map(AskRevision::questions)
            .filter(|question| takes_answer(question))
    }

    /// The answer that counts for `question`: the owner's draft, or the question's
    /// recommendation when the owner has no draft for it. A draft the owner cleared leaves
    /// the question open.
    #[must_use]
    pub fn answer(&self, question: &Question) -> Option<ResponseItem> {
        if let Some(draft) = self.answers.iter().rev().find(|a| a.id == question.id) {
            return questions::has_answer(draft).then(|| draft.clone());
        }
        let recommended = ResponseItem {
            id: question.id.clone(),
            value: question.recommended.clone()?,
            attachments: None,
        };
        questions::has_answer(&recommended).then_some(recommended)
    }

    /// The questions with no answer that counts, in order.
    #[must_use]
    pub fn open_questions(&self) -> Vec<&Question> {
        self.questions()
            .filter(|question| self.answer(question).is_none())
            .collect()
    }

    /// Whether `kind` applies to the ask now.
    ///
    /// # Errors
    ///
    /// A closed ask; an outcome that does not fit the ask; or Approve while a question has
    /// no answer that counts.
    pub fn check_outcome(&self, kind: OutcomeKind, revision: u32) -> Result<(), OutcomeRefusal> {
        if self.is_closed() {
            return Err(OutcomeRefusal::Closed);
        }
        self.check_revision(revision)?;
        let fits = match kind {
            OutcomeKind::Approve | OutcomeKind::RequestChanges => self.is_plan(),
            OutcomeKind::SendAnswers => !self.is_plan(),
            OutcomeKind::Reject => true,
        };
        if !fits {
            return Err(OutcomeRefusal::Unfit);
        }
        let open = self.open_questions();
        if kind == OutcomeKind::Approve && !open.is_empty() {
            return Err(OutcomeRefusal::Unanswered(
                open.iter().map(|question| question.id.clone()).collect(),
            ));
        }
        Ok(())
    }

    /// Whether `revision` is the latest revision. The owner read `revision`, so a closing
    /// write for it must not close a newer revision that the owner has not seen.
    ///
    /// # Errors
    ///
    /// [`OutcomeRefusal::Stale`] when the ask has a newer revision.
    pub fn check_revision(&self, revision: u32) -> Result<(), OutcomeRefusal> {
        let latest = self.latest().map_or(0, |latest| latest.n);
        if revision == latest {
            Ok(())
        } else {
            Err(OutcomeRefusal::Stale { latest })
        }
    }

    /// What the agent reads when the owner sends `kind`, with the reason of a rejection.
    /// It names the outcome first, then the answers, the notes and the general note.
    #[must_use]
    pub fn outcome_text(&self, kind: OutcomeKind, reason: &str) -> String {
        let path = self.path.as_deref().unwrap_or_default();
        let revision = self.latest().map_or(0, |latest| latest.n);
        let head = match kind {
            OutcomeKind::Reject => {
                let reason = if reason.trim().is_empty() {
                    "No reason given."
                } else {
                    reason
                };
                return format!(
                    "User rejected the ask. Do not treat this as approval.\n\nReason: {reason}"
                );
            }
            OutcomeKind::Approve => {
                format!("User approved the plan {path} (revision {revision}).")
            }
            OutcomeKind::RequestChanges => format!(
                "User requested changes to the plan {path} (revision {revision}). Change the file, then ask again with end_turn ask and the same document."
            ),
            OutcomeKind::SendAnswers => "User answered the questions.".to_owned(),
        };
        let mut parts = vec![head];
        let asked: Vec<Question> = self.questions().cloned().collect();
        if !asked.is_empty() {
            let answers: Vec<ResponseItem> = asked.iter().filter_map(|q| self.answer(q)).collect();
            parts.push(format!(
                "Answered responses:\n{}",
                questions::answered_summary(&asked, &answers)
            ));
        }
        if let Some(notes) = notes_text(&self.notes) {
            parts.push(notes);
        }
        if !self.general.trim().is_empty() {
            parts.push(format!("General note:\n{}", self.general));
        }
        parts.join("\n\n")
    }

    /// What the outcome's inbox record says about the ask, beside its text.
    #[must_use]
    pub fn reference(&self, outcome: OutcomeKind) -> AskRef {
        AskRef {
            ask: self.id.clone(),
            revision: self.latest().map_or(0, |latest| latest.n),
            path: self.path.clone(),
            outcome,
        }
    }

    /// The row of the ask in a list of `host`.
    #[must_use]
    pub fn summary(&self, host: &str) -> AskSummary {
        AskSummary {
            host: host.to_owned(),
            id: self.id.clone(),
            pane: self.pane.clone(),
            session: self.session.clone(),
            path: self.path.clone(),
            title: self.title.clone(),
            revision: self.latest().map_or(0, |latest| latest.n),
            questions: self.questions().count(),
            open: self.open_questions().len(),
            notes: self.notes.len(),
            outcome: self.outcome.as_ref().map(|outcome| outcome.kind),
            withdrawn_ms: self.withdrawn_ms,
            dismissed_ms: self.dismissed_ms,
            updated_ms: self.latest().map_or(0, |latest| latest.submitted_ms),
        }
    }
}

/// The notes as the agent reads them: each quote, its plan lines and the comment, then the
/// images of all notes.
fn notes_text(notes: &[Annotation]) -> Option<String> {
    if notes.is_empty() {
        return None;
    }
    let mut blocks = Vec::new();
    for note in notes {
        let mut block = String::new();
        for line in note.quote.lines() {
            let _ = writeln!(block, "> {line}");
        }
        let _ = writeln!(block, "plan lines {}-{}", note.start_line, note.end_line);
        block.push_str(&note.comment);
        blocks.push(block);
    }
    let images: Vec<&str> = notes
        .iter()
        .flat_map(|note| note.images.iter().map(String::as_str))
        .collect();
    if !images.is_empty() {
        let mut block = String::from("Reference images:");
        for image in images {
            let _ = write!(block, "\n- {image}");
        }
        blocks.push(block);
    }
    Some(format!("Notes:\n\n{}", blocks.join("\n\n")))
}

/// What the owner sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeKind {
    /// A plan ask with every question answered.
    Approve,
    /// A plan ask: the agent changes the file and asks again.
    RequestChanges,
    /// An ask without plan text.
    SendAnswers,
    /// Any ask, with an optional reason. It is never approval.
    Reject,
}

/// Why an outcome does not apply to an ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutcomeRefusal {
    /// The ask already has an outcome, or a new turn withdrew it.
    Closed,
    /// Approve and Request changes need plan text; Send answers needs an ask without it.
    Unfit,
    /// Approve while these questions have no answer that counts.
    Unanswered(Vec<String>),
    /// The owner read an older revision than `latest`. Nothing was sent.
    Stale { latest: u32 },
}

impl OutcomeRefusal {
    /// The status `dogsled web` answers with.
    #[must_use]
    pub const fn status(&self) -> u16 {
        match self {
            Self::Closed => 409,
            Self::Unfit => 400,
            Self::Unanswered(_) => 422,
            Self::Stale { .. } => 412,
        }
    }
}

impl fmt::Display for OutcomeRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("the ask is closed"),
            Self::Unfit => f.write_str(
                "Approve and Request changes need plan text; Send answers needs an ask without it",
            ),
            Self::Unanswered(ids) => {
                write!(f, "these questions have no answer: {}", ids.join(", "))
            }
            Self::Stale { latest } => write!(f, "the ask has a newer revision, {latest}"),
        }
    }
}

impl std::error::Error for OutcomeRefusal {}

/// What the owner sent. A closed ask keeps it, with the text the agent got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub kind: OutcomeKind,
    /// The reason of a rejection.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// The text the agent got: [`Ask::outcome_text`].
    pub text: String,
    pub decided_ms: u64,
    /// Autonomous mode sent it, with the recommended answers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub autonomous: bool,
}

/// What an outcome's inbox record says about its ask, beside the text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskRef {
    pub ask: String,
    pub revision: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub outcome: OutcomeKind,
}

/// One row of `GET /api/hosts/{host}/asks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskSummary {
    #[serde(default = "crate::inbox::local_host")]
    pub host: String,
    pub id: String,
    pub pane: String,
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub title: String,
    pub revision: u32,
    /// The questions of the latest revision that take an answer.
    pub questions: usize,
    /// Those of them with no answer that counts.
    pub open: usize,
    pub notes: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<OutcomeKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withdrawn_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissed_ms: Option<u64>,
    /// When the latest revision was asked.
    pub updated_ms: u64,
}

/// Answer of `GET /api/hosts/{host}/asks`: the open asks, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskList {
    pub asks: Vec<AskSummary>,
    #[serde(default)]
    pub gaps: Vec<crate::inbox::HostGap>,
}

/// Body of `PUT /api/hosts/{host}/asks/{id}/notes`: the whole draft list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotesBody {
    pub notes: Vec<Annotation>,
}

/// Body of `PUT /api/hosts/{host}/asks/{id}/general`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralBody {
    pub general: String,
}

/// Body of `PUT /api/hosts/{host}/asks/{id}/answers`: every draft answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnswersBody {
    pub answers: Vec<ResponseItem>,
}

/// Body of `POST /api/hosts/{host}/asks/{id}/outcome`. The outcome uses the saved drafts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutcomeBody {
    pub kind: OutcomeKind,
    /// The revision the owner read. A newer revision refuses the outcome with 412.
    pub revision: u32,
    /// The reason of a rejection.
    #[serde(default)]
    pub reason: String,
}

/// Body of `POST /api/hosts/{host}/asks/{id}/dismiss`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DismissBody {
    /// The revision the owner read. A newer revision refuses the dismissal with 412.
    pub revision: u32,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const PLAN: &str = "# Typed SQLite state store

Replace the JSON files.

```question
{\"id\": \"in-flight\", \"type\": \"single\", \"question\": \"How do we keep a ticket?\",
 \"options\": [\"Stop admission\", \"Write both\"], \"recommended\": \"Stop admission\"}
```

## Risks

````markdown
```question
{\"id\": \"example\", \"type\": \"text\", \"question\": \"Only an example\"}
```
````

```question
{\"id\": \"checks\", \"type\": \"multi\", \"question\": \"Which checks?\", \"options\": [\"Round trip\", \"Import\"]}
```
Last line.
";

    fn plan_ask() -> Ask {
        Ask {
            id: "a1".into(),
            pane: "w1:p1".into(),
            session: "s1".into(),
            cwd: "/repo".into(),
            path: Some("docs/PLAN.md".into()),
            title: document_title(PLAN, "docs/PLAN.md"),
            description: None,
            revisions: vec![AskRevision {
                n: 1,
                content: PLAN.into(),
                blocks: document_blocks(PLAN).expect("the plan"),
                submitted_ms: 5,
            }],
            notes: Vec::new(),
            answers: Vec::new(),
            general: String::new(),
            outcome: None,
            withdrawn_ms: None,
            dismissed_ms: None,
        }
    }

    #[test]
    fn a_plan_with_two_question_blocks_is_three_prose_blocks_and_two_questions() {
        let blocks = document_blocks(PLAN).expect("the plan");
        let shape: Vec<String> = blocks
            .iter()
            .map(|block| match block {
                Block::Prose {
                    start_line,
                    end_line,
                    ..
                } => format!("prose {start_line}-{end_line}"),
                Block::Question { question } => format!("question {}", question.id),
            })
            .collect();
        assert_eq!(
            shape,
            [
                "prose 1-3",
                "question in-flight",
                "prose 10-16",
                "question checks",
                "prose 21-21",
            ]
        );
        let Block::Prose { text, .. } = &blocks[2] else {
            panic!("prose")
        };
        assert!(text.starts_with("## Risks") && text.contains("Only an example"));
        assert_eq!(
            document_title(PLAN, "docs/PLAN.md"),
            "Typed SQLite state store"
        );
        assert_eq!(document_title("No heading.", "docs/PLAN.md"), "PLAN.md");
    }

    #[test]
    fn prose_images_name_each_image_with_its_bytes_and_skip_code() {
        let text = "Intro ![The *coach* view](shots/coach.png \"Coach\") and text.\n\n![](../a b.png)\n\n`![not](code.png)`\n\n[![badge](b.png)](https://x)\n";
        let images = prose_images(text);
        let found: Vec<_> = images
            .iter()
            .map(|image| {
                (
                    &text[image.range.clone()],
                    image.src.as_str(),
                    image.alt.as_str(),
                    image.title.as_str(),
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                (
                    "![The *coach* view](shots/coach.png \"Coach\")",
                    "shots/coach.png",
                    "The coach view",
                    "Coach"
                ),
                ("![badge](b.png)", "b.png", "badge", ""),
            ],
            "a destination with a space is not an image"
        );
    }

    #[test]
    fn saved_images_round_trip_and_an_older_block_has_none() {
        let block = Block::Prose {
            start_line: 1,
            end_line: 1,
            text: "![a](a.png)".into(),
            images: vec![SavedImage {
                src: "a.png".into(),
                attachment: "/api/attachments/x.png".into(),
            }],
        };
        let json = serde_json::to_string(&block).expect("json");
        assert_eq!(serde_json::from_str::<Block>(&json).expect("block"), block);
        let older: Block = serde_json::from_value(
            json!({"kind": "prose", "start_line": 1, "end_line": 1, "text": "A"}),
        )
        .expect("older block");
        assert!(matches!(older, Block::Prose { images, .. } if images.is_empty()));
    }

    #[test]
    fn a_bad_document_is_refused_with_its_line() {
        assert_eq!(document_blocks(" \n"), Err(AskError::Empty));
        let bad = "Intro\n\n```question\n{\"id\": \"a\", \"type\": \"single\"\n```\n";
        assert!(matches!(
            document_blocks(bad),
            Err(AskError::Block { line: 3, .. })
        ));
        let repeated = "```question\n{\"id\": \"a\", \"type\": \"text\", \"question\": \"A\"}\n```\n\n```question\n{\"id\": \"a\", \"type\": \"text\", \"question\": \"B\"}\n```\n";
        assert_eq!(
            document_blocks(repeated),
            Err(AskError::Repeated {
                id: "a".into(),
                line: 5
            })
        );
        let unknown =
            "```question\n{\"id\": \"a\", \"type\": \"rank\", \"question\": \"A\"}\n```\n";
        assert_eq!(
            document_blocks(unknown).map_err(|e| e.to_string()),
            Err(
                "the question on line 1 has the type \"rank\"; use single, multi, text, image or info"
                    .into()
            )
        );
        let form: QuestionSet = serde_json::from_value(json!({"questions": [
            {"id": " ", "type": "text", "question": "A"}
        ]}))
        .expect("the form");
        assert_eq!(form_blocks(&form), Err(AskError::NoId { line: 0 }));
    }

    #[test]
    fn approve_needs_an_answer_for_every_question_and_a_recommendation_counts() {
        let mut ask = plan_ask();
        assert_eq!(
            ask.check_outcome(OutcomeKind::Approve, 1),
            Err(OutcomeRefusal::Unanswered(vec!["checks".into()]))
        );
        assert_eq!(
            ask.check_outcome(OutcomeKind::SendAnswers, 1),
            Err(OutcomeRefusal::Unfit)
        );
        ask.answers = vec![
            ResponseItem {
                id: "in-flight".into(),
                value: json!(""),
                attachments: None,
            },
            ResponseItem {
                id: "checks".into(),
                value: json!(["Import"]),
                attachments: None,
            },
        ];
        assert_eq!(
            ask.check_outcome(OutcomeKind::Approve, 1),
            Err(OutcomeRefusal::Unanswered(vec!["in-flight".into()])),
            "a cleared recommendation leaves its question open"
        );
        ask.answers.remove(0);
        assert_eq!(ask.check_outcome(OutcomeKind::Approve, 1), Ok(()));
        ask.withdrawn_ms = Some(9);
        assert_eq!(
            ask.check_outcome(OutcomeKind::Reject, 1),
            Err(OutcomeRefusal::Closed)
        );
        ask.withdrawn_ms = None;
        assert_eq!(
            ask.check_outcome(OutcomeKind::Approve, 0),
            Err(OutcomeRefusal::Stale { latest: 1 }),
            "an outcome for an older revision does not close the latest"
        );
        ask.dismissed_ms = Some(10);
        assert_eq!(
            ask.check_outcome(OutcomeKind::Reject, 1),
            Err(OutcomeRefusal::Closed),
            "a dismissed ask takes no outcome"
        );
    }

    #[test]
    fn the_outcome_text_names_the_outcome_then_answers_notes_and_general_note() {
        let mut ask = plan_ask();
        ask.answers = vec![ResponseItem {
            id: "checks".into(),
            value: json!(["Import"]),
            attachments: None,
        }];
        ask.notes = vec![Annotation {
            id: "n1".into(),
            revision: 1,
            start_line: 3,
            end_line: 3,
            quote: "Replace the JSON files.".into(),
            comment: "Keep the certificates.".into(),
            images: vec!["/tmp/a.png".into()],
        }];
        ask.general = "Ship it.".into();
        let text = ask.outcome_text(OutcomeKind::Approve, "");
        assert!(text.starts_with(
            "User approved the plan docs/PLAN.md (revision 1).\n\nAnswered responses:\n- How do we keep a ticket?: Stop admission\n- Which checks?: Import\n\nStructured response data:"
        ), "{text}");
        assert!(text.ends_with(
            "Notes:\n\n> Replace the JSON files.\nplan lines 3-3\nKeep the certificates.\n\nReference images:\n- /tmp/a.png\n\nGeneral note:\nShip it."
        ), "{text}");
        assert_eq!(
            ask.outcome_text(OutcomeKind::Reject, " "),
            "User rejected the ask. Do not treat this as approval.\n\nReason: No reason given."
        );
        assert_eq!(
            ask.reference(OutcomeKind::Approve),
            AskRef {
                ask: "a1".into(),
                revision: 1,
                path: Some("docs/PLAN.md".into()),
                outcome: OutcomeKind::Approve,
            }
        );
    }

    #[test]
    fn an_ask_round_trips() {
        let ask = plan_ask();
        let back: Ask =
            serde_json::from_str(&serde_json::to_string(&ask).expect("json")).expect("ask");
        assert_eq!(ask, back);
        let summary = ask.summary("local");
        assert_eq!(
            (summary.questions, summary.open, summary.revision),
            (2, 1, 1)
        );
    }
}
