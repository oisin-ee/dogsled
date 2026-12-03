//! What the demand resolves to, from F1's accepted data, and the guards of each write.

use dogsled_contract::{
    agents::{AgentEvent, AgentView, DetailSession},
    inbox::{InboxItem, InboxKind},
    questions::Pending,
};

use super::{AgentKey, Demand, Entrance, Model, PendingRef, prompt};
use crate::live::Freshness;

/// The detail that the demand resolves to now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Resolved {
    None,
    Question(Wanted),
    Review(AgentKey, String),
    Prompt(AgentKey),
}

/// The question that a detail wants: one ID, or the first of a pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wanted {
    pub(super) host: String,
    pub(super) pane: Option<String>,
    pub(super) id: Option<String>,
}

pub(super) fn items(model: &Model) -> &[InboxItem] {
    published(&model.live)
}

/// The accepted inbox's items.
pub(super) fn published(live: &crate::live::State) -> &[InboxItem] {
    live.publications
        .inbox
        .as_ref()
        .map_or(&[], |inbox| inbox.items.as_slice())
}

fn at(item: &InboxItem, target: &AgentKey) -> bool {
    item.host == target.host && item.pane == target.pane
}

pub(super) fn settled(model: &Model, host: &str, id: &str) -> bool {
    model
        .inbox
        .resolved
        .iter()
        .any(|key| key.host == host && key.id == id)
}

pub(super) fn inventory<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a AgentView> {
    model
        .live
        .publications
        .agents
        .iter()
        .flatten()
        .find(|agent| agent.host == target.host && agent.pane == target.pane)
}

fn selected(model: &Model, target: &AgentKey) -> bool {
    model
        .live
        .selection()
        .is_some_and(|address| address.host == target.host && address.pane == target.pane)
}

/// The selected agent's newest event, if the selection is `target`.
pub(super) fn selected_event<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a AgentEvent> {
    match &model.live.selection.agent {
        Some(Ok(event)) if selected(model, target) => Some(event),
        _ => None,
    }
}

/// The detail session of `target`, if it is selected and its session is known.
pub(super) fn selected_session<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a str> {
    match &model.live.selection.session {
        Some(DetailSession::Available(session)) if selected(model, target) => Some(session),
        _ => None,
    }
}

pub(super) fn terminal(model: &Model, target: &AgentKey) -> prompt::Terminal {
    prompt::terminal(inventory(model, target), selected_event(model, target))
}

pub(super) fn reachable(model: &Model, host: &str) -> bool {
    model
        .live
        .publications
        .board()
        .is_some_and(|board| board.hosts.iter().any(|h| h.label == host && h.reachable))
}

fn host_gap(model: &Model, host: &str) -> bool {
    model
        .live
        .publications
        .inbox
        .iter()
        .flat_map(|inbox| &inbox.gaps)
        .any(|gap| gap.host == host)
}

/// The portal shows the admitted identity, and its portal and inventory are current.
pub(super) fn admitted(model: &Model) -> bool {
    let lanes = &model.live.publications.lanes;
    model.session.entrance == Entrance::Portal
        && lanes.portal == Freshness::Current
        && lanes.agents == Freshness::Current
}

pub(super) fn inbox_current(model: &Model) -> bool {
    model.live.publications.lanes.inbox == Freshness::Current
}

/// The host's question list may be read now.
pub(super) fn readable(model: &Model, host: &str) -> bool {
    model.session.entrance == Entrance::Portal
        && model.live.publications.lanes.portal == Freshness::Current
        && inbox_current(model)
        && reachable(model, host)
}

/// The pane of a question that the inbox or the list names.
fn known_pane(model: &Model, host: &str, id: &str) -> Option<String> {
    let listed = model
        .inbox
        .list
        .iter()
        .filter(|list| list.key.host == host)
        .flat_map(|list| list.pending.iter().flatten())
        .find(|pending| pending.id == id)
        .map(|pending| pending.pane.clone());
    items(model)
        .iter()
        .find(|item| item.kind == InboxKind::Question && item.host == host && item.id == id)
        .map(|item| item.pane.clone())
        .or(listed)
}

/// The unsettled questions that the inbox names at `target`.
fn asked(model: &Model, target: &AgentKey) -> bool {
    items(model).iter().any(|item| {
        item.kind == InboxKind::Question
            && at(item, target)
            && !settled(model, &item.host, &item.id)
    })
}

/// The question list that the demand reads, whatever the list says.
pub(super) fn reading(model: &Model) -> Option<Wanted> {
    let pane_of = |target: &AgentKey| Wanted {
        host: target.host.clone(),
        pane: Some(target.pane.clone()),
        id: None,
    };
    match &model.inbox.demand {
        Demand::None => None,
        Demand::Lead(target) | Demand::Conversation { target, .. } => {
            asked(model, target).then(|| pane_of(target))
        }
        Demand::Question { host, id, pane } => {
            let pane = pane.clone().or_else(|| known_pane(model, host, id));
            if !settled(model, host, id) {
                return Some(Wanted {
                    host: host.clone(),
                    pane,
                    id: Some(id.clone()),
                });
            }
            let target = AgentKey {
                host: host.clone(),
                pane: pane?,
            };
            asked(model, &target).then(|| pane_of(&target))
        }
    }
}

/// The wanted question in the host's last list, unless a write settled it.
pub(super) fn find<'a>(model: &'a Model, wanted: &Wanted) -> Option<&'a Pending> {
    let list = model
        .inbox
        .list
        .as_ref()
        .filter(|list| list.key.host == wanted.host)?;
    list.pending.as_ref()?.iter().find(|pending| {
        wanted.id.as_ref().is_none_or(|id| *id == pending.id)
            && wanted
                .pane
                .as_ref()
                .is_none_or(|pane| *pane == pending.pane)
            && !settled(model, &pending.host, &pending.id)
    })
}

/// The confirmed list holds no wanted question.
fn confirmed_none(model: &Model, wanted: &Wanted) -> bool {
    model
        .inbox
        .list
        .as_ref()
        .is_some_and(|list| list.key.host == wanted.host && list.confirmed)
        && find(model, wanted).is_none()
}

/// A lead's own pending work, in main's order: a review, its first question, its terminal
/// prompt. A blocked *ending* is not a prompt.
fn automatic(model: &Model, target: &AgentKey) -> Resolved {
    if let Some(item) = items(model)
        .iter()
        .find(|item| item.kind == InboxKind::Review && at(item, target))
    {
        return Resolved::Review(target.clone(), item.id.clone());
    }
    let wanted = Wanted {
        host: target.host.clone(),
        pane: Some(target.pane.clone()),
        id: None,
    };
    if asked(model, target) && !confirmed_none(model, &wanted) {
        return Resolved::Question(wanted);
    }
    if terminal(model, target).blocked {
        Resolved::Prompt(target.clone())
    } else {
        Resolved::None
    }
}

pub(super) fn resolve(model: &Model) -> Resolved {
    match &model.inbox.demand {
        Demand::None => Resolved::None,
        Demand::Lead(target) => automatic(model, target),
        Demand::Question { host, id, pane } => {
            let pane = pane.clone().or_else(|| known_pane(model, host, id));
            if !settled(model, host, id) {
                return Resolved::Question(Wanted {
                    host: host.clone(),
                    pane,
                    id: Some(id.clone()),
                });
            }
            // Settled here: the next request of its pane, or the conversation, takes its place.
            pane.map_or(Resolved::None, |pane| {
                automatic(
                    model,
                    &AgentKey {
                        host: host.clone(),
                        pane,
                    },
                )
            })
        }
        Demand::Conversation { target, instead_of } => {
            let automatic = automatic(model, target);
            if reference(model, &automatic).as_ref() == Some(instead_of) {
                Resolved::None
            } else {
                automatic
            }
        }
    }
}

/// The identity of a resolved detail, as `Demand::Conversation` names it.
pub(super) fn reference(model: &Model, resolved: &Resolved) -> Option<PendingRef> {
    match resolved {
        Resolved::None => None,
        Resolved::Question(wanted) => find(model, wanted)
            .map(|pending| pending.id.clone())
            .or_else(|| {
                let target = AgentKey {
                    host: wanted.host.clone(),
                    pane: wanted.pane.clone()?,
                };
                items(model)
                    .iter()
                    .find(|item| item.kind == InboxKind::Question && at(item, &target))
                    .map(|item| item.id.clone())
            })
            .or_else(|| wanted.id.clone())
            .map(PendingRef::Question),
        Resolved::Review(_, id) => Some(PendingRef::Review(id.clone())),
        Resolved::Prompt(_) => Some(PendingRef::Prompt),
    }
}

/// An answer or a rejection may go: admitted, current lanes, a reachable host without an
/// inbox gap, the agent in the inventory and selected with an event, and a confirmed list.
pub(super) fn form_writable(model: &Model, pending: &Pending) -> bool {
    let target = AgentKey {
        host: pending.host.clone(),
        pane: pending.pane.clone(),
    };
    let confirmed = model.inbox.list.as_ref().is_some_and(|list| {
        list.key.host == pending.host
            && list.confirmed
            && list.request.is_none()
            && list.error.is_none()
    });
    admitted(model)
        && inbox_current(model)
        && reachable(model, &pending.host)
        && !host_gap(model, &pending.host)
        && inventory(model, &target).is_some()
        && selected_event(model, &target).is_some()
        && confirmed
}

/// A key or a reply may go to the shown prompt.
pub(super) fn prompt_writable(model: &Model, target: &AgentKey) -> bool {
    admitted(model)
        && reachable(model, &target.host)
        && inventory(model, target).is_some()
        && selected_event(model, target).is_some()
        && terminal(model, target).blocked
}

/// A Home card's inline key: the item is still a prompt of `target`, its agent still
/// publishes exactly this option, and the key is allowed.
pub(super) fn inline_key(model: &Model, target: &AgentKey, key: &str) -> bool {
    admitted(model)
        && inbox_current(model)
        && reachable(model, &target.host)
        && prompt::allowed_key(key)
        && items(model)
            .iter()
            .any(|item| item.kind == InboxKind::Prompt && at(item, target))
        && inventory(model, target)
            .and_then(|agent| agent.blocked.as_ref())
            .is_some_and(|prompt| prompt.options.iter().any(|option| option.key == key))
}
