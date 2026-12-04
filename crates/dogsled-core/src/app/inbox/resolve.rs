//! What the demand resolves to, from F1's accepted data, and the guards of each write.

use dogsled_contract::{
    agents::{AgentEvent, AgentView, DetailSession},
    inbox::{InboxItem, InboxKind},
    questions::Pending,
};

use super::{AgentKey, Demand, Entrance, ItemKey, Model, PendingRef, prompt};
use crate::live::Freshness;

/// The detail that the demand resolves to now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) enum Resolved {
    None,
    Question(Wanted),
    Review(AgentKey, String),
    Prompt(AgentKey),
}

/// The question that a detail wants: one ID, or the first of a pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) struct Wanted {
    pub(super) host: String,
    pub(super) pane: Option<String>,
    pub(in crate::app) id: Option<String>,
}

pub(in crate::app) fn items(model: &Model) -> &[InboxItem] {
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

pub(in crate::app) fn inventory<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a AgentView> {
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
        Some(Ok(event)) if selected(model, target) && event.pane == target.pane => Some(event),
        _ => None,
    }
}

/// The detail session that the selection holds for `target`, available or not. Unknown is
/// `None`.
pub(in crate::app) fn selected_detail<'a>(
    model: &'a Model,
    target: &AgentKey,
) -> Option<&'a DetailSession> {
    model
        .live
        .selection
        .session
        .as_ref()
        .filter(|_| selected(model, target))
}

/// The detail session of `target`, if it is selected and its session is known.
pub(super) fn selected_session<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a str> {
    match selected_detail(model, target) {
        Some(DetailSession::Available(session)) => Some(session),
        _ => None,
    }
}

/// The current detail session of `target`, which alone authorizes a write: `target` is
/// selected, its newest event names an available session, and the selection holds that same
/// session (`web/src/agent_view.rs:747–761`). An unavailable session authorizes nothing.
pub(in crate::app) fn detail_session<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a str> {
    let DetailSession::Available(session) = &selected_event(model, target)?.session else {
        return None;
    };
    (selected_session(model, target) == Some(session.as_str())).then_some(session.as_str())
}

pub(super) fn terminal(model: &Model, target: &AgentKey) -> prompt::Terminal {
    prompt::terminal(inventory(model, target), selected_event(model, target))
}

pub(in crate::app) fn reachable(model: &Model, host: &str) -> bool {
    model
        .live
        .publications
        .board()
        .is_some_and(|board| board.hosts.iter().any(|h| h.label == host && h.reachable))
}

pub(in crate::app) fn host_gap(model: &Model, host: &str) -> bool {
    model
        .live
        .publications
        .inbox
        .iter()
        .flat_map(|inbox| &inbox.gaps)
        .any(|gap| gap.host == host)
}

/// The portal shows the admitted identity, and its portal and inventory are current.
pub(in crate::app) fn admitted(model: &Model) -> bool {
    let lanes = &model.live.publications.lanes;
    model.session.entrance == Entrance::Portal
        && lanes.portal == Freshness::Current
        && lanes.agents == Freshness::Current
}

pub(in crate::app) fn inbox_current(model: &Model) -> bool {
    model.live.publications.lanes.inbox == Freshness::Current
}

/// The host's question list may be read now.
pub(in crate::app) fn readable(model: &Model, host: &str) -> bool {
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
        Demand::None | Demand::RecordedReview { .. } => None,
        Demand::Review { host, id, pane } => {
            let pane = super::super::review::pane(model, host, id, pane.as_deref())?;
            let target = AgentKey {
                host: host.clone(),
                pane,
            };
            asked(model, &target).then(|| pane_of(&target))
        }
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

/// The confirmed list holds no wanted question. Loading, a delay or a failure is not
/// absence.
fn confirmed_none(model: &Model, wanted: &Wanted) -> bool {
    model.inbox.list.as_ref().is_some_and(|list| {
        list.key.host == wanted.host
            && list.confirmed
            && list.request.is_none()
            && list.error.is_none()
    }) && find(model, wanted).is_none()
}

/// A lead's own pending work, in main's order: a review, its first question, its terminal
/// prompt. A blocked *ending* is not a prompt.
fn automatic(model: &Model, target: &AgentKey) -> Resolved {
    if let Some(id) = super::super::review::first_open(model, target) {
        return Resolved::Review(target.clone(), id);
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

pub(in crate::app) fn resolve(model: &Model) -> Resolved {
    match &model.inbox.demand {
        Demand::None | Demand::RecordedReview { .. } => Resolved::None,
        Demand::Review { host, id, pane } => {
            let Some(pane) = super::super::review::pane(model, host, id, pane.as_deref()) else {
                return Resolved::None;
            };
            let target = AgentKey {
                host: host.clone(),
                pane,
            };
            if super::super::review::eligible(model, &target, id) {
                Resolved::Review(target, id.clone())
            } else {
                automatic(model, &target)
            }
        }
        Demand::Lead(target) => automatic(model, target),
        Demand::Question { host, id, pane } => {
            let pane = pane.clone().or_else(|| known_pane(model, host, id));
            let wanted = Wanted {
                host: host.clone(),
                pane: pane.clone(),
                id: Some(id.clone()),
            };
            // Settled here, or closed elsewhere as a confirmed list says: the pane's review,
            // its next question or its prompt takes its place (`web/src/agent_view.rs:1572–1604`).
            let settled = settled(model, host, id);
            if !settled && (pane.is_none() || !confirmed_none(model, &wanted)) {
                return Resolved::Question(wanted);
            }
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
/// inbox gap, the agent in the inventory with a current detail session, and a list that
/// this session confirmed in this read window.
pub(super) fn form_writable(model: &Model, pending: &Pending) -> bool {
    let target = AgentKey {
        host: pending.host.clone(),
        pane: pending.pane.clone(),
    };
    let Some(session) = detail_session(model, &target) else {
        return false;
    };
    let inbox = &model.inbox;
    let confirmed = inbox.list.as_ref().is_some_and(|list| {
        list.key.host == pending.host
            && list.key.pane.as_deref() == Some(pending.pane.as_str())
            && list.key.window == inbox.window
            && list.key.session == Some(DetailSession::Available(session.to_owned()))
            && list.confirmed
            && list.request.is_none()
            && list.error.is_none()
    });
    admitted(model)
        && inbox_current(model)
        && reachable(model, &pending.host)
        && !host_gap(model, &pending.host)
        && inventory(model, &target).is_some()
        && confirmed
}

/// A panel key or a reply may go to the shown prompt: the agent is blocked, in the inventory,
/// and its detail session is current.
pub(super) fn prompt_writable(model: &Model, target: &AgentKey) -> bool {
    admitted(model)
        && reachable(model, &target.host)
        && inventory(model, target).is_some()
        && detail_session(model, target).is_some()
        && terminal(model, target).blocked
}

/// A Home card's inline key: `item` is still the first item of a shown card, a prompt that
/// the inbox publishes at this revision, and its agent still publishes exactly this allowed
/// option (`web/src/app.rs:1141–1153,1187–1205`). Another prompt at that pane is not it.
pub(super) fn inline_key(model: &Model, item: &ItemKey, key: &str) -> bool {
    let target = AgentKey {
        host: item.host.clone(),
        pane: item.pane.clone(),
    };
    let same = |host: &str, pane: &str, id: &str, revision: u64| {
        host == item.host && pane == item.pane && id == item.id && revision == item.revision
    };
    let primary = model.home.needs().iter().any(|card| {
        card.items.first().is_some_and(|first| {
            first.kind == crate::app::home::NeedKind::Prompt
                && same(&first.host, &first.pane, &first.id, first.revision)
        }) && card
            .keys
            .iter()
            .any(|offered| offered.allowed && offered.key == key)
    });
    primary
        && admitted(model)
        && inbox_current(model)
        && reachable(model, &item.host)
        && prompt::allowed_key(key)
        && items(model).iter().any(|published| {
            published.kind == InboxKind::Prompt
                && same(
                    &published.host,
                    &published.pane,
                    &published.id,
                    published.revision,
                )
        })
        && inventory(model, &target)
            .and_then(|agent| agent.blocked.as_ref())
            .is_some_and(|prompt| prompt.options.iter().any(|option| option.key == key))
}
