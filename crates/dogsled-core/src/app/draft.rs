//! Unsent conversation input, outside the transcript cache. Review quotes and Chat edit
//! the same session-bound text. Only Send consumes a revision.
pub use DraftImage as Image;

use super::{AgentKey, Effect, Event, Model, render, thread};
use crux_core::Command;
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Key {
    pub target: AgentKey,
    pub session: String,
}

pub(super) type Drafts = BTreeMap<Key, Draft>;

#[derive(Default)]
pub(super) struct Draft {
    pub text: String,
    pub images: Vec<Attachment>,
    pub revision: u64,
    pub recall: Option<usize>,
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftImage {
    pub id: u64,
    pub name: String,
}

pub(super) struct Attachment {
    pub image: Image,
    pub path: String,
}

impl Draft {
    pub fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.recall = None;
    }
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageDraft {
    pub target: AgentKey,
    pub generation: u64,
    pub text: String,
    pub revision: u64,
}

pub(super) fn view(model: &Model) -> Option<MessageDraft> {
    let key = model.thread.key()?;
    let draft = model.drafts.get(key);
    Some(MessageDraft {
        target: key.target.clone(),
        generation: model.thread.generation(),
        text: draft.map_or_else(String::new, |d| d.text.clone()),
        revision: draft.map_or(0, |d| d.revision),
    })
}

pub(super) fn writable_key<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a Key> {
    model
        .thread
        .key()
        .filter(|key| key.target == *target && thread::healthy(model, key))
}

pub(super) fn edit(
    model: &mut Model,
    target: &AgentKey,
    generation: u64,
    text: String,
) -> Command<Effect, Event> {
    let Some(key) = writable_key(model, target)
        .filter(|_| model.thread.generation() == generation)
        .cloned()
    else {
        return Command::done();
    };
    let draft = model.drafts.entry(key).or_default();
    draft.text = text;
    draft.changed();
    render()
}

pub(super) fn append(model: &mut Model, target: AgentKey, quote: &str) -> bool {
    let Some(key) = writable_key(model, &target).cloned() else {
        return false;
    };
    let draft = model.drafts.entry(key).or_default();
    if !draft.text.is_empty() {
        draft.text.push_str("\n\n");
    }
    draft.text.push_str(quote);
    draft.changed();
    true
}
