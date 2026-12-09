//! What the demand resolves to, from F1's accepted data, and the guards of each write.

use dogsled_contract::inbox::{InboxItem, InboxKind};

use super::{AgentKey, Demand, Entrance, ItemKey, Model, PendingRef, prompt};
use crate::live::Freshness;

/// The detail that the demand resolves to now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) enum Resolved {
    None,
    Ask {
        host: String,
        id: String,
        pane: Option<String>,
    },
    Prompt(AgentKey),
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

pub(in crate::app) use crate::app::{
    admitted, detail_session, inventory, reachable, selected_event, selected_session,
};

pub(in crate::app) fn blocked(model: &Model, target: &AgentKey) -> bool {
    terminal(model, target).blocked
}

pub(super) fn terminal(model: &Model, target: &AgentKey) -> prompt::Terminal {
    prompt::terminal(inventory(model, target), selected_event(model, target))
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

pub(in crate::app) fn inbox_current(model: &Model) -> bool {
    model.live.publications.lanes.inbox == Freshness::Current
}

/// The host's details may be read now.
pub(in crate::app) fn readable(model: &Model, host: &str) -> bool {
    model.session.entrance == Entrance::Portal
        && model.live.publications.lanes.portal == Freshness::Current
        && inbox_current(model)
        && reachable(model, host)
}

/// A lead's own pending work: its first open ask, then its terminal prompt. A blocked
/// *ending* is not a prompt.
fn automatic(model: &Model, target: &AgentKey) -> Resolved {
    if let Some(ask) = super::super::ask::first_open(model, target) {
        return ask;
    }
    if terminal(model, target).blocked {
        Resolved::Prompt(target.clone())
    } else {
        Resolved::None
    }
}

pub(in crate::app) fn resolve(model: &Model) -> Resolved {
    match &model.inbox.demand {
        Demand::None => Resolved::None,
        Demand::Ask { host, id, pane } => Resolved::Ask {
            host: host.clone(),
            id: id.clone(),
            pane: pane.clone(),
        },
        Demand::Lead(target) => automatic(model, target),
        Demand::Conversation { target, instead_of } => {
            let automatic = automatic(model, target);
            if reference(&automatic).as_ref() == Some(instead_of) {
                Resolved::None
            } else {
                automatic
            }
        }
    }
}

/// The identity of a resolved detail, as `Demand::Conversation` names it.
pub(super) fn reference(resolved: &Resolved) -> Option<PendingRef> {
    match resolved {
        Resolved::None => None,
        Resolved::Ask { id, .. } => Some(PendingRef::Ask(id.clone())),
        Resolved::Prompt(_) => Some(PendingRef::Prompt),
    }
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
/// option. Another prompt at that pane is not it.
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
