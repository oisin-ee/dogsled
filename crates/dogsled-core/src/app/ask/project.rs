use dogsled_contract::{
    asks::{Block, OutcomeKind},
    documents::passages,
    questions::{Question, QuestionKind, answer_text},
};
use facet::Facet;
use serde::{Deserialize, Serialize};

use super::{
    AskControl, AskOutcomeKind, AskSubmission, Document, Model, published, reads, writable, writes,
};
use crate::{
    app::{
        ask::{Diff, Editor, FieldInput, FieldView, Note, NoteImage as Image, Tab, form},
        inbox::{DismissControl, dismiss},
    },
    region::{Refresh, region},
};

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum AskBlock {
    Prose {
        start_line: u64,
        end_line: u64,
        text: String,
        /// The same text in the parts that a native shell shows and notes one at a time.
        passages: Vec<AskPassage>,
    },
    Question {
        field: Box<FieldView>,
        answered: bool,
        image_answer: Option<Vec<String>>,
    },
}

/// A Markdown block of plan prose, or one item of a top-level list. Its lines count in the
/// revision, and a note on them anchors in that revision.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskPassage {
    pub start_line: u64,
    pub end_line: u64,
    /// Markdown that shows this passage on its own.
    pub text: String,
}

/// A question of the previous revision that the latest revision no longer asks: the agent
/// settled it, usually by turning the answer into plan text.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskSettled {
    pub id: String,
    pub question: String,
    /// The answer that counted, or `None` when the owner gave none.
    pub answer: Option<String>,
}

/// One outcome button. A disabled button shows its hint.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskAction {
    pub kind: AskOutcomeKind,
    pub enabled: bool,
    pub hint: Option<String>,
}

const APPROVE_NEEDS_ANSWERS: &str = "Approve needs every answer.";

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskOutcome {
    pub kind: AskOutcomeKind,
    pub reason: String,
    pub text: String,
    pub decided_ms: u64,
    pub autonomous: bool,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskData {
    pub pane: String,
    pub title: String,
    pub description: Option<String>,
    pub path: Option<String>,
    pub revision: u32,
    pub has_previous: bool,
    pub blocks: Vec<AskBlock>,
    /// From revision 2 of a plan: the questions that the previous revision asked and the
    /// latest does not.
    pub settled: Vec<AskSettled>,
    pub answered: u32,
    pub total: u32,
    pub notes: Vec<Note>,
    pub general: String,
    pub reason: String,
    pub outcome: Option<AskOutcome>,
    pub withdrawn: bool,
    pub dismissed: bool,
}
region!(AskDocument, Box<AskData>);

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AskView {
    pub control: AskControl,
    pub pane: Option<String>,
    pub lead: Option<String>,
    pub repository: Option<String>,
    /// How long ago this exact ask was asked, for example "Asked 12m ago". None while the
    /// inbox is not current or no longer publishes the ask.
    pub age: Option<String>,
    pub document: AskDocument,
    pub tab: Tab,
    pub diff: Option<Diff>,
    pub editor: Option<Editor>,
    pub images: Vec<Image>,
    pub writable: bool,
    /// The outcomes that fit the ask, in footer order. Approve stays listed, disabled, until
    /// every question has an answer.
    pub outcomes: Vec<AskAction>,
    pub dismiss: Option<DismissControl>,
    pub submission: AskSubmission,
}

fn data(model: &Model, doc: &Document, host: &str) -> Option<AskData> {
    let revision = doc.latest()?;
    let draft = &model.ask.draft;
    let mut ordinal = 0_u32;
    let blocks = revision
        .blocks
        .iter()
        .map(|block| match block {
            Block::Prose {
                start_line,
                end_line,
                text,
            } => AskBlock::Prose {
                start_line: *start_line as u64,
                end_line: *end_line as u64,
                text: text.clone(),
                passages: passages(text)
                    .into_iter()
                    .map(|passage| AskPassage {
                        start_line: (start_line + passage.start_line - 1) as u64,
                        end_line: (start_line + passage.end_line - 1) as u64,
                        text: passage.text,
                    })
                    .collect(),
            },
            Block::Question { question } => {
                ordinal = ordinal.saturating_add(1);
                let mut field = form::field(
                    host,
                    ordinal,
                    question,
                    &draft.values(question),
                    draft.attempted,
                );
                let image_answer = (question.kind == QuestionKind::Image).then(|| {
                    field.input = FieldInput::Info;
                    draft
                        .answer(&question.id)
                        .and_then(|answer| answer.attachments.as_ref())
                        .cloned()
                        .unwrap_or_default()
                });
                AskBlock::Question {
                    field: Box::new(field),
                    answered: writes::answered(draft, question),
                    image_answer,
                }
            }
        })
        .collect();
    let settled = match doc.revisions.as_slice() {
        [.., previous, latest] if doc.is_plan() => previous
            .questions()
            .filter(|question| question.kind != QuestionKind::Info)
            .filter(|question| !latest.questions().any(|kept| kept.id == question.id))
            .map(|question| AskSettled {
                id: question.id.clone(),
                question: question.question.clone(),
                answer: settled_answer(draft, question),
            })
            .collect(),
        _ => Vec::new(),
    };
    let count = |count| u32::try_from(count).unwrap_or(u32::MAX);
    Some(AskData {
        pane: doc.pane.clone(),
        title: doc.title.clone(),
        description: doc.description.clone(),
        path: doc.path.clone(),
        revision: revision.n,
        has_previous: doc.is_plan() && doc.revisions.len() > 1,
        blocks,
        settled,
        answered: count(
            doc.questions()
                .filter(|question| writes::answered(draft, question))
                .count(),
        ),
        total: count(doc.questions().count()),
        notes: doc.notes.iter().map(Note::from).collect(),
        general: draft.general.clone(),
        reason: draft.reason.clone(),
        outcome: doc.outcome.as_ref().map(|outcome| AskOutcome {
            kind: outcome.kind.into(),
            reason: outcome.reason.clone(),
            text: outcome.text.clone(),
            decided_ms: outcome.decided_ms,
            autonomous: outcome.autonomous,
        }),
        withdrawn: doc.withdrawn_ms.is_some(),
        dismissed: doc.dismissed_ms.is_some(),
    })
}

/// The answer that counts, as `writes::answered` counts it: the owner's, else the
/// recommendation.
fn settled_answer(draft: &super::drafts::Draft, question: &Question) -> Option<String> {
    let value = draft
        .answer(&question.id)
        .map(|answer| &answer.value)
        .or(question.recommended.as_ref())?;
    writes::answered(draft, question).then(|| answer_text(value))
}

pub(in crate::app) fn view(model: &Model) -> Option<AskView> {
    let state = &model.ask;
    let target = state.target.as_ref()?;
    let item = published(model, &target.key);
    let read = &state.read;
    let document = match read
        .value
        .as_ref()
        .and_then(|doc| data(model, doc, &target.key.host))
    {
        Some(data) => AskDocument::Ready {
            data: Box::new(data),
            refresh: read.refresh.clone(),
        },
        None => match &read.refresh {
            Refresh::Failed(error) => AskDocument::Failed(error.clone()),
            _ => AskDocument::Loading,
        },
    };
    let pane = target
        .pane
        .clone()
        .or_else(|| item.map(|item| item.pane.clone()))
        .or_else(|| read.value.as_ref().map(|doc| doc.pane.clone()));
    let writable = writable(model);
    let outcomes = read
        .value
        .as_ref()
        .filter(|_| writable)
        .map(|doc| {
            [
                OutcomeKind::Approve,
                OutcomeKind::RequestChanges,
                OutcomeKind::SendAnswers,
                OutcomeKind::Reject,
            ]
            .into_iter()
            .filter(|kind| writes::fits(doc, *kind))
            .map(|kind| {
                let enabled =
                    kind != OutcomeKind::Approve || writes::permits(doc, &state.draft, kind);
                AskAction {
                    kind: kind.into(),
                    enabled,
                    hint: (!enabled).then(|| APPROVE_NEEDS_ANSWERS.to_owned()),
                }
            })
            .collect()
        })
        .unwrap_or_default();
    let diff = (state.tab == Tab::Changes).then(|| match &state.diff.value {
        Some(Ok(diff)) => Diff::from(diff),
        Some(Err(error)) => Diff::Failed(error.clone()),
        None if reads::readable(model, &target.key.host) => Diff::Loading,
        None => Diff::Waiting,
    });
    // The lead's own title, as its Leads row and thread header name it; a generated
    // agent name such as `lead-r-…` is only the last resort.
    let lead = pane
        .as_ref()
        .and_then(|pane| {
            crate::app::AgentKey {
                host: target.key.host.clone(),
                pane: pane.clone(),
            }
            .title(model, None)
        })
        .or_else(|| item.and_then(|item| item.agent_title.clone()));
    Some(AskView {
        control: AskControl {
            key: target.key.clone(),
            generation: state.generation,
        },
        pane,
        lead,
        // "dogsled", not "github.com/oisin-ee/dogsled", as in the approved ask mocks.
        repository: item
            .and_then(|item| item.repository.as_deref())
            .map(|repository| crate::app::home::navigation::repository_name(repository).to_owned()),
        age: item.and_then(|item| crate::app::thread::asked(model, item.age_ms)),
        document,
        tab: state.tab,
        diff,
        writable,
        outcomes,
        editor: state.draft.editor.as_ref().map(|draft| Editor {
            instance: draft.instance,
            note: Note::from(&draft.note),
        }),
        images: state
            .images
            .iter()
            .filter(|(name, _)| reads::named(model, name))
            .map(|(name, image)| Image {
                name: name.clone(),
                state: image.state.clone(),
            })
            .collect(),
        dismiss: item.and_then(|item| dismiss::control(model, item)),
        submission: if state.writes.contains_key(&target.key) {
            AskSubmission::Pending
        } else {
            state.submission.clone()
        },
    })
}
