//! One selected ask. The inbox names the open revision, and the core confirms
//! that document in the selected agent’s current detail session before editing.

use std::collections::BTreeMap;

use crux_core::Command;
use dogsled_contract::{
    NoError,
    asks::Ask as Document,
    documents::{Attachment, DiffView},
    endpoints::{AskPath, AskRefused},
    inbox::{InboxItem, InboxKind},
};
use facet::Facet;
use serde::{Deserialize, Serialize};

use super::{
    AgentKey, Effect, Entrance, Event as AppEvent, Model,
    inbox::{
        Demand, DismissKind, ItemKey, dismiss,
        resolve::{self, Resolved},
    },
    media, render, session,
};
use crate::request_failure::RequestFailure;

mod drafts;
pub(super) mod form;
mod notes;
mod project;
mod reads;
#[cfg(test)]
mod tests;
mod writes;

pub use form::{
    ContentView, FieldInput, FieldView, ImageSource, MediaPlacement, MediaView, NoteView,
    OptionView, Weight,
};
pub use notes::{Change, Diff, Editor, IMAGE_LIMIT, IMAGE_REFUSED, Line, Note, NoteImage, Tab};
pub(super) use project::view;
pub use project::{
    AskAction, AskBlock, AskData, AskDocument, AskOutcome, AskPassage, AskSettled, AskView,
};
pub(super) use reads::sync;
pub use writes::{AskFailure, AskRefusal, AskSubmission};

type Cmd = Command<Effect, AppEvent>;
type Read<T> = Result<T, RequestFailure<NoError>>;
type Write<T> = Result<T, RequestFailure<AskRefused>>;

#[derive(Facet, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AskKey {
    pub host: String,
    pub id: String,
}

impl From<&AskKey> for AskPath {
    fn from(key: &AskKey) -> Self {
        Self {
            host: key.host.clone(),
            id: key.id.clone(),
        }
    }
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskControl {
    pub key: AskKey,
    pub generation: u64,
}

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum AskOutcomeKind {
    Approve,
    RequestChanges,
    SendAnswers,
    Reject,
}

impl From<AskOutcomeKind> for dogsled_contract::asks::OutcomeKind {
    fn from(kind: AskOutcomeKind) -> Self {
        match kind {
            AskOutcomeKind::Approve => Self::Approve,
            AskOutcomeKind::RequestChanges => Self::RequestChanges,
            AskOutcomeKind::SendAnswers => Self::SendAnswers,
            AskOutcomeKind::Reject => Self::Reject,
        }
    }
}

impl From<dogsled_contract::asks::OutcomeKind> for AskOutcomeKind {
    fn from(kind: dogsled_contract::asks::OutcomeKind) -> Self {
        match kind {
            dogsled_contract::asks::OutcomeKind::Approve => Self::Approve,
            dogsled_contract::asks::OutcomeKind::RequestChanges => Self::RequestChanges,
            dogsled_contract::asks::OutcomeKind::SendAnswers => Self::SendAnswers,
            dogsled_contract::asks::OutcomeKind::Reject => Self::Reject,
        }
    }
}

/// Echo the displayed control on every action and the editor instance on note callbacks.
#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum AskIntent {
    Retry,
    Tab(Tab),
    Choose {
        field: String,
        label: String,
    },
    EditText {
        field: String,
        text: String,
    },
    EditOptionNote {
        field: String,
        label: String,
        note: String,
    },
    EditGeneral {
        text: String,
    },
    EditReason {
        reason: String,
    },
    SaveAnswers,
    SaveGeneral,
    BeginNote {
        start_line: u32,
        end_line: u32,
    },
    EditNote {
        id: String,
    },
    NoteComment {
        editor: u64,
        text: String,
    },
    CancelNote {
        editor: u64,
    },
    SaveNote {
        editor: u64,
    },
    DeleteNote {
        id: String,
    },
    UploadNoteImages {
        editor: u64,
        files: Vec<Vec<u8>>,
    },
    RemoveNoteImage {
        editor: u64,
        index: u32,
    },
    QuoteNote {
        editor: u64,
    },
    UploadAnswerImages {
        field: String,
        files: Vec<Vec<u8>>,
    },
    RemoveAnswerImage {
        field: String,
        index: u32,
    },
    ShowImage {
        name: String,
    },
    SendOutcome(AskOutcomeKind),
}

pub use AskEvent as Event;
pub use AskIntent as Intent;

#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum AskEvent {
    Act {
        control: AskControl,
        intent: AskIntent,
    },
    #[serde(skip)]
    #[facet(skip)]
    Completed {
        #[facet(opaque)]
        stamp: Stamp,
        #[facet(opaque)]
        reply: Box<Completion>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    sequence: u64,
    credential: u64,
    key: AskKey,
}

#[derive(Clone)]
pub enum Completion {
    Loaded(Read<Document>),
    Diffed(Read<DiffView>),
    Written(Write<Document>),
    Uploaded(Read<Attachment>),
    Image(String, media::Fetched),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    key: AskKey,
    pane: Option<String>,
}

#[derive(Default)]
pub(crate) struct State {
    sequence: u64,
    generation: u64,
    target: Option<Target>,
    read: reads::DocumentRead,
    diff: reads::DiffRead,
    tab: Tab,
    draft: drafts::Draft,
    images: BTreeMap<String, reads::Image>,
    writes: BTreeMap<AskKey, writes::Pending>,
    submission: AskSubmission,
    closed: BTreeMap<AskKey, u64>,
}

impl State {
    fn next(&mut self) -> u64 {
        self.sequence = self.sequence.wrapping_add(1);
        self.sequence
    }

    fn stamp(&mut self, credential: u64, key: AskKey) -> Stamp {
        Stamp {
            sequence: self.next(),
            credential,
            key,
        }
    }

    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn select(&mut self, target: Option<Target>) {
        if self.target != target {
            self.target = target;
            self.read = reads::DocumentRead::default();
            self.diff = reads::DiffRead::default();
            self.tab = Tab::Plan;
            self.draft = drafts::Draft::default();
            self.images.clear();
            self.submission = AskSubmission::Idle;
            self.bump();
        }
    }
}

pub(super) fn clear(state: &mut State) {
    *state = State {
        sequence: state.sequence,
        generation: state.generation.wrapping_add(1),
        ..State::default()
    };
}

fn published<'a>(model: &'a Model, key: &AskKey) -> Option<&'a InboxItem> {
    resolve::items(model)
        .iter()
        .find(|item| item.kind == InboxKind::Ask && item.host == key.host && item.id == key.id)
}

pub(super) fn hidden(model: &Model, item: &InboxItem) -> bool {
    item.kind == InboxKind::Ask
        && model.ask.closed.iter().any(|(key, revision)| {
            item.host == key.host && item.id == key.id && item.revision <= *revision
        })
}

pub(super) fn first_open(model: &Model, target: &AgentKey) -> Option<Resolved> {
    let item = resolve::items(model).iter().find(|item| {
        item.kind == InboxKind::Ask
            && item.host == target.host
            && item.pane == target.pane
            && !dismiss::hidden(model, item)
    })?;
    Some(Resolved::Ask {
        host: item.host.clone(),
        id: item.id.clone(),
        pane: Some(item.pane.clone()),
    })
}

fn selected(model: &Model) -> Option<Target> {
    match resolve::resolve(model) {
        Resolved::Ask { host, id, pane } => Some(Target {
            key: AskKey { host, id },
            pane,
        }),
        // Keep the result visible on Chat until another pending item or navigation replaces it.
        Resolved::None => match &model.inbox.demand {
            Demand::Lead(agent) => model
                .ask
                .target
                .as_ref()
                .filter(|target| {
                    target.key.host == agent.host
                        && target.pane.as_ref() == Some(&agent.pane)
                        && model.ask.closed.contains_key(&target.key)
                })
                .cloned(),
            _ => None,
        },
        _ => None,
    }
}

fn allowed(model: &Model) -> bool {
    let Some(target) = model.ask.target.as_ref() else {
        return false;
    };
    let Some(doc) = model.ask.read.value.as_ref() else {
        return false;
    };
    let Some(item) = published(model, &target.key) else {
        return false;
    };
    let agent = AgentKey {
        host: target.key.host.clone(),
        pane: doc.pane.clone(),
    };
    resolve::admitted(model)
        && resolve::inbox_current(model)
        && reads::readable(model, &target.key.host)
        && !resolve::host_gap(model, &target.key.host)
        && resolve::inventory(model, &agent).is_some()
        && model
            .ask
            .read
            .confirmed_in(resolve::detail_session(model, &agent))
        && target.pane.as_ref().is_none_or(|pane| pane == &doc.pane)
        && item.pane == doc.pane
        && doc
            .latest()
            .is_some_and(|revision| item.revision == u64::from(revision.n))
        && !doc.is_closed()
        && !hidden(model, item)
}

fn writable(model: &Model) -> bool {
    allowed(model)
        && model.ask.target.as_ref().is_some_and(|t| {
            !model.ask.writes.contains_key(&t.key)
                && !dismiss::pending(model, DismissKind::Ask, &t.key.host, &t.key.id)
        })
}

pub(super) fn can_dismiss(model: &Model, item: &ItemKey) -> bool {
    let key = AskKey {
        host: item.host.clone(),
        id: item.id.clone(),
    };
    !model.ask.writes.contains_key(&key)
        && item.revision > 0
        && u32::try_from(item.revision).is_ok()
        && published(model, &key).is_some_and(|published| !hidden(model, published))
        && model
            .ask
            .target
            .as_ref()
            .filter(|t| t.key == key)
            .is_none_or(|_| {
                model.ask.read.value.as_ref().is_none_or(|doc| {
                    !doc.is_closed()
                        && doc
                            .latest()
                            .is_some_and(|revision| u64::from(revision.n) <= item.revision)
                })
            })
}

pub(super) fn stale_dismissal(model: &mut Model, item: &ItemKey) {
    if model
        .ask
        .target
        .as_ref()
        .is_some_and(|t| t.key.host == item.host && t.key.id == item.id)
    {
        model.ask.submission = AskSubmission::Failed(writes::stale());
        model.ask.read.invalidate();
    }
}

pub(super) fn settle_dismissal(model: &mut Model, item: &ItemKey) {
    let key = AskKey {
        host: item.host.clone(),
        id: item.id.clone(),
    };
    if model.ask.target.as_ref().is_some_and(|t| t.key == key) {
        model.ask.read.invalidate();
    }
    model.ask.closed.insert(key, item.revision);
}

fn complete(stamp: Stamp, reply: Completion) -> AppEvent {
    AppEvent::Ask(Event::Completed {
        stamp,
        reply: Box::new(reply),
    })
}

pub(super) fn update(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::Act { control, intent }
            if model.session.entrance == Entrance::Portal
                && model.ask.generation == control.generation
                && model
                    .ask
                    .target
                    .as_ref()
                    .is_some_and(|t| t.key == control.key) =>
        {
            drafts::act(model, intent)
        }
        Event::Completed { stamp, reply } if stamp.credential == model.session.identity() => {
            match *reply {
                Completion::Loaded(result) => reads::loaded(model, &stamp, result),
                Completion::Diffed(result) => reads::diffed(model, &stamp, result),
                Completion::Image(name, result) => reads::fetched(model, &stamp, &name, result),
                Completion::Written(result) => writes::written(model, &stamp, result),
                Completion::Uploaded(result) => writes::uploaded(model, &stamp, result),
            }
        }
        _ => Cmd::done(),
    }
}
