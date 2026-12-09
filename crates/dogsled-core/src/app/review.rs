//! One selected review. A host list confirms the pane, producer session and revision;
//! the selected live agent confirms the owner's authority. Neither source suffices alone.
//!
//! The shell observes one inbox demand, including for recorded links. Echo the visible
//! control on every action and the editor instance on file and dialog callbacks. Send a
//! batch of image bytes once; the reducer checks each file and sends the next only on success.
//! Use the shared selected message draft for quoted passages, never the terminal reply draft.
//! A decision success confirms host storage only, not receipt by the submitting agent.
pub use ReviewEvent as Event;
pub use ReviewIntent as Intent;

use super::{
    AgentKey, Effect, Entrance, Event as AppEvent, Model, draft,
    inbox::{
        Demand, DismissKind, ItemKey, dismiss,
        resolve::{self, Resolved},
    },
    media, render,
};
use crate::request_failure::RequestFailure;
use crux_core::Command;
use dogsled_contract::{
    NoError,
    reviews::{Attachment, DiffView, Review, ReviewList, ReviewSummary},
};
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub(super) mod editor;
mod project;
mod reads;
#[cfg(test)]
mod tests;
mod writes;
pub use project::ListError;
pub use project::{
    Actions, Change, Diff, Editor, Feedback, Image, Line, Note, Outcome, ReviewView, Status,
};
pub(super) use project::{list_error, view};
pub(super) use reads::sync;
pub(super) fn recorded_readable(model: &Model, host: &str) -> bool {
    reads::readable(model, host, true)
}

type Cmd = Command<Effect, AppEvent>;
type Reply<T> = Result<T, RequestFailure<NoError>>;

#[derive(Facet, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Key {
    pub host: String,
    pub id: String,
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Control {
    pub key: Key,
    pub generation: u64,
}

#[derive(Facet, Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Tab {
    #[default]
    Plan,
    Changes,
    Notes,
}

/// Echo the displayed control. Dialog and file callbacks must also echo the editor instance.
#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum ReviewIntent {
    Tab(Tab),
    Retry,
    Begin {
        quote: String,
        start_line: u32,
        end_line: u32,
    },
    Edit {
        id: String,
    },
    Comment {
        editor: u64,
        text: String,
    },
    Cancel {
        editor: u64,
    },
    Save {
        editor: u64,
    },
    Delete {
        id: String,
    },
    ShowImage {
        name: String,
    },
    Upload {
        editor: u64,
        files: Vec<Vec<u8>>,
    },
    RemoveImage {
        editor: u64,
        index: u32,
    },
    Quote {
        editor: u64,
    },
    EditGeneral {
        text: String,
    },
    BlurGeneral,
    Approve {
        notes: Option<String>,
    },
    RequestChanges,
}

#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum ReviewEvent {
    Act {
        control: Control,
        intent: Intent,
    },
    /// Retry the host list when a lead has no selected review to carry a control.
    RetryList {
        host: String,
        request: u64,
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
enum Owner {
    Host(String),
    Review(Key),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    owner: Owner,
    sequence: u64,
    identity: u64,
    credential: u64,
}

#[derive(Clone)]
pub enum Completion {
    List(Reply<ReviewList>),
    Document(Reply<Review>),
    Diff(Reply<DiffView>),
    Written(Reply<Review>),
    Uploaded(Reply<Attachment>),
    Image(String, media::Fetched),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    key: Key,
    pane: Option<String>,
    recorded: bool,
}

impl Target {
    fn agent(&self) -> Option<AgentKey> {
        Some(AgentKey {
            host: self.key.host.clone(),
            pane: self.pane.clone()?,
        })
    }
}

#[derive(Default)]
pub(crate) struct State {
    sequence: u64,
    identity: u64,
    generation: u64,
    attempt: u64,
    list: reads::List,
    target: Option<Target>,
    doc: reads::Document,
    diff: reads::Changes,
    tab: Tab,
    editor: Option<editor::Draft>,
    general: String,
    images: BTreeMap<String, editor::Resource>,
    writes: BTreeMap<Key, writes::Pending>,
    feedback: Option<Feedback>,
    settled: BTreeSet<Key>,
    marker: Option<reads::Marker>,
    recorded_here: Option<Key>,
}

impl State {
    const fn next(&mut self) -> u64 {
        self.sequence = self.sequence.wrapping_add(1);
        self.sequence
    }
    const fn stamp(&mut self, credential: u64, owner: Owner) -> Stamp {
        Stamp {
            owner,
            sequence: self.next(),
            identity: self.identity,
            credential,
        }
    }
    const fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
    fn dismiss_editor(&mut self) {
        self.editor = None;
        // Leaving the editor cancels unsent files. A file already sent may exist on the host,
        // but its late reply cannot attach to a replacement editor or keep it locked.
        if let Some(t) = &self.target
            && self
                .writes
                .get(&t.key)
                .is_some_and(|p| p.uploads().is_some())
        {
            self.writes.remove(&t.key);
        }
    }

    fn leave(&mut self) {
        self.dismiss_editor();
        self.doc = reads::Document::default();
        self.diff = reads::Changes::default();
        self.general.clear();
        self.tab = Tab::Plan;
        self.images.clear();
        self.feedback = None;
        self.recorded_here = None;
        self.bump();
    }
}

pub(super) fn clear(state: &mut State) {
    *state = State {
        sequence: state.sequence,
        identity: state.identity.wrapping_add(1),
        generation: state.generation.wrapping_add(1),
        ..State::default()
    };
}

fn rows<'a>(model: &'a Model, host: &str) -> Option<&'a [ReviewSummary]> {
    let list = &model.review.list;
    list.key.as_ref().filter(|k| k.host == host)?;
    list.value.as_deref()
}

fn summary<'a>(model: &'a Model, key: &Key) -> Option<&'a ReviewSummary> {
    rows(model, &key.host)?.iter().find(|r| r.id == key.id)
}

pub(super) fn pane(model: &Model, host: &str, id: &str, given: Option<&str>) -> Option<String> {
    given
        .or_else(|| {
            rows(model, host)?
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.pane.as_str())
        })
        .or_else(|| {
            resolve::items(model)
                .iter()
                .find(|r| {
                    r.host == host
                        && r.id == id
                        && r.kind == dogsled_contract::inbox::InboxKind::Review
                })
                .map(|r| r.pane.as_str())
        })
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub(super) fn eligible(model: &Model, target: &AgentKey, id: &str) -> bool {
    let key = Key {
        host: target.host.clone(),
        id: id.to_owned(),
    };
    !model.review.settled.contains(&key)
        && (!model.review.list.confirmed_for(&target.host)
            || summary(model, &key).is_some_and(|r| {
                r.pane == target.pane && r.decision.is_none() && r.dismissed_ms.is_none()
            }))
}

pub(super) fn first_open(model: &Model, target: &AgentKey) -> Option<String> {
    let first = rows(model, &target.host).into_iter().flatten().find(|r| {
        r.pane == target.pane
            && r.decision.is_none()
            && r.dismissed_ms.is_none()
            && eligible(model, target, &r.id)
    });
    if model.review.list.confirmed_for(&target.host) {
        return first.map(|r| r.id.clone());
    }
    resolve::items(model)
        .iter()
        .find(|r| {
            r.host == target.host
                && r.pane == target.pane
                && r.kind == dogsled_contract::inbox::InboxKind::Review
                && eligible(model, target, &r.id)
        })
        .map(|r| r.id.clone())
        .or_else(|| first.map(|r| r.id.clone()))
}

/// A pending document consumes the inbox resolver. Only a direct link without a
/// resolved item (unknown pane, closed or absent), or a recorded link, needs no handoff.
fn selected(model: &Model) -> Option<Target> {
    match resolve::resolve(model) {
        Resolved::Review(agent, id) => {
            return Some(Target {
                key: Key {
                    host: agent.host,
                    id,
                },
                pane: Some(agent.pane),
                recorded: false,
            });
        }
        Resolved::Question(_) | Resolved::Prompt(_) | Resolved::Ask { .. } => return None,
        Resolved::None => {}
    }
    let (host, id, pane, recorded) = match &model.inbox.demand {
        Demand::RecordedReview { host, id } => (host, id, None, true),
        Demand::Review {
            host,
            id,
            pane: given,
        } => (host, id, pane(model, host, id, given.as_deref()), false),
        // Keep the outcome on the lead until navigation or another pending item replaces it.
        Demand::Lead(agent) => {
            return model
                .review
                .target
                .as_ref()
                .filter(|t| {
                    model.review.recorded_here.as_ref() == Some(&t.key)
                        && t.key.host == agent.host
                        && t.pane.as_ref() == Some(&agent.pane)
                })
                .cloned();
        }
        _ => return None,
    };
    Some(Target {
        key: Key {
            host: host.clone(),
            id: id.clone(),
        },
        pane,
        recorded,
    })
}

pub(super) fn can_dismiss(model: &Model, item: &ItemKey) -> bool {
    let key = Key {
        host: item.host.clone(),
        id: item.id.clone(),
    };
    let target = AgentKey {
        host: item.host.clone(),
        pane: item.pane.clone(),
    };
    eligible(model, &target, &item.id)
        && model
            .review
            .writes
            .get(&key)
            .is_none_or(writes::Pending::accepts_decision)
        && (!model.review.list.confirmed_for(&item.host)
            || summary(model, &key).is_some_and(|row| row.revisions as u64 == item.revision))
}

pub(super) fn settle_dismissal(model: &mut Model, item: &ItemKey) {
    let key = Key {
        host: item.host.clone(),
        id: item.id.clone(),
    };
    model.review.writes.remove(&key);
    model.review.settled.insert(key);
    model.review.attempt = model.review.attempt.wrapping_add(1);
}

fn dismiss_pending(model: &Model, key: &Key) -> bool {
    dismiss::pending(model, DismissKind::Review, &key.host, &key.id)
}

fn permit(model: &Model) -> bool {
    let state = &model.review;
    let Some(target) = state.target.as_ref().filter(|t| !t.recorded) else {
        return false;
    };
    let Some(row) = summary(model, &target.key) else {
        return false;
    };
    let agent = AgentKey {
        host: target.key.host.clone(),
        pane: row.pane.clone(),
    };
    state.list.confirmed_for(&agent.host)
        && state.doc.current()
        && target.pane.as_ref() == Some(&row.pane)
        && row.decision.is_none()
        && row.dismissed_ms.is_none()
        && !state.settled.contains(&target.key)
        && resolve::admitted(model)
        && resolve::detail_session(model, &agent).is_some()
        && resolve::inventory(model, &agent).is_some()
        && reads::readable(model, &agent.host, false)
        && state.doc.value.as_ref().is_some_and(|doc| {
            reads::matches(row, doc) && doc.decision.is_none() && doc.dismissed_ms.is_none()
        })
}

fn complete(stamp: Stamp, reply: Completion) -> AppEvent {
    AppEvent::Review(Event::Completed {
        stamp,
        reply: Box::new(reply),
    })
}

pub(super) fn update(event: Event, model: &mut Model) -> Cmd {
    match event {
        Event::Act { control, intent }
            if model.session.entrance == Entrance::Portal
                && model.review.generation == control.generation
                && model
                    .review
                    .target
                    .as_ref()
                    .is_some_and(|t| t.key == control.key) =>
        {
            editor::act(model, intent)
        }
        Event::Act { .. } => Cmd::done(),
        Event::RetryList { host, request } => {
            if list_error(model).is_some_and(|e| e.host == host && e.request == request) {
                model.review.attempt = model.review.attempt.wrapping_add(1);
                render()
            } else {
                Cmd::done()
            }
        }
        Event::Completed { stamp, reply } if stamp.identity == model.review.identity => {
            match *reply {
                Completion::List(result) => reads::listed(model, &stamp, result),
                Completion::Document(result) => reads::loaded(model, &stamp, result),
                Completion::Diff(result) => reads::diffed(model, &stamp, result),
                Completion::Written(result) => writes::written(model, &stamp, result),
                Completion::Uploaded(result) => writes::uploaded(model, &stamp, result),
                Completion::Image(name, fetched) => editor::fetched(model, &stamp, &name, fetched),
            }
        }
        Event::Completed { .. } => Cmd::done(),
    }
}
