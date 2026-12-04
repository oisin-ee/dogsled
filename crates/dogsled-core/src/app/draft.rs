//! Unsent conversation text, independent of the terminal reply and review annotations.
use super::{AgentKey, Effect, Entrance, Event, Model, render};
use crux_core::Command;
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(super) type Drafts = BTreeMap<AgentKey, String>;

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageDraft {
    pub target: AgentKey,
    pub generation: u64,
    pub text: String,
}

pub(super) fn view(model: &Model) -> Option<MessageDraft> {
    if model.session.entrance != Entrance::Portal {
        return None;
    }
    let target = AgentKey::from(model.live.selection()?);
    Some(MessageDraft {
        generation: model.live.selection.id,
        text: model.drafts.get(&target).cloned().unwrap_or_default(),
        target,
    })
}

pub(super) fn edit(
    model: &mut Model,
    target: &AgentKey,
    generation: u64,
    text: String,
) -> Command<Effect, Event> {
    if model.session.entrance != Entrance::Portal
        || model.live.selection.id != generation
        || model.live.selection().map(AgentKey::from).as_ref() != Some(target)
    {
        return Command::done();
    }
    if text.is_empty() {
        model.drafts.remove(target);
    } else {
        model.drafts.insert(target.clone(), text);
    }
    render()
}

pub(super) fn append(model: &mut Model, target: AgentKey, quote: &str) {
    let text = model.drafts.entry(target).or_default();
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str(quote);
}
