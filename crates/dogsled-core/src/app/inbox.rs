//! The inbox detail: one terminal prompt, and the owner's writes on it. An ask opens its own
//! detail ([`crate::app::ask`]); the inbox only routes to it.
//!
//! # Inputs
//!
//! The inbox keeps no inbox, inventory or board of its own. It reads F1's accepted inbox, agent
//! inventory, board and lanes, and the selected agent's newest event. It reads the selected
//! prompt's screen itself (`GetAgentScreen`). After every event the app calls [`sync`], which
//! issues a read only when its key changed: identity, target, read window, detail session or
//! trigger. A clock tick, an unrelated agent or a conversation splice reads nothing.
//!
//! # Writes
//!
//! Each detail write intent carries its target and [`InboxView::generation`], as read from the
//! view that produced it. The generation moves with the detail, its writability, its current
//! detail session and the shown prompt, so an intent of a replaced agent at the same pane is
//! stale. Another generation, a busy latch, or a target that is not current, admitted and
//! confirmed by its current detail session sends nothing. An unavailable detail session
//! authorizes no write. A Home inline key is not a detail write: it names its card's first
//! item, which must still be that card's first item, at the same revision, with that option. A write is never replayed.
//! Only a refusal of the current identity ends admission. A transport failure, a 5xx or an
//! unreadable success is unconfirmed: the draft stays, and the owner checks before sending
//! again. A blocked *ending* is not a terminal prompt: only a blocked state opens the prompt.
//!
//! # The shell's duties
//!
//! 1. Send `Observe` when the detail changes: none, a lead's own detail, an ask, or the lead's
//!    conversation shown instead of the pending item that the view named.
//! 2. Select the pane of the shown prompt with the app's `Select`, only when it changes. Keys
//!    stay disabled until that agent's event arrives.
//! 3. Put [`InboxView::generation`], as read when the owner acted, in each detail write
//!    intent and reply edit.
//! 4. A Home inline key sends `InlineKey` with its card's first item. It does not navigate or
//!    select.

pub use InboxDemand as Demand;
pub use InboxEvent as Event;

use std::collections::BTreeMap;

use crux_core::Command;
use dogsled_contract::{NoError, agents::Screen};
use facet::Facet;
use serde::{Deserialize, Serialize};

use super::{AgentKey, Effect, Entrance, Event as AppEvent, Model, render};
use crate::{
    region::{Refresh, Submission},
    request_failure::RequestFailure,
};

pub(super) mod dismiss;
mod project;
mod prompt;
mod reads;
pub(super) mod resolve;
mod writes;

pub(crate) use prompt::allowed_key;
pub(crate) use reads::{sync, sync_reads};

/// The inbox's events. Every public variant stays before the skipped ones.
#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum InboxEvent {
    /// What the shell shows in the detail.
    Observe { demand: Demand },
    /// "Try again" on the shown failed read. Never repeats a write.
    Retry { generation: u64 },
    /// One key of the shown prompt's panel to its terminal.
    SendKey {
        target: AgentKey,
        key: String,
        generation: u64,
    },
    /// One option key of a Home card's first item, a terminal prompt.
    InlineKey { item: ItemKey, key: String },
    /// Close one published Needs you item without sending a reply.
    Dismiss { item: DismissKey },
    /// The reply draft of the shown prompt.
    EditReply {
        target: AgentKey,
        text: String,
        generation: u64,
    },
    /// Send the reply draft as the answer of the target's terminal prompt.
    SendReply { target: AgentKey, generation: u64 },
    #[serde(skip)]
    #[facet(skip)]
    Dismissed {
        #[facet(opaque)]
        fence: Fence,
        #[facet(opaque)]
        item: DismissKey,
        #[facet(opaque)]
        result: Box<dismiss::Outcome>,
    },
    #[serde(skip)]
    #[facet(skip)]
    KeySent {
        #[facet(opaque)]
        fence: Fence,
        #[facet(opaque)]
        target: AgentKey,
        #[facet(opaque)]
        inline: bool,
        #[facet(opaque)]
        result: Box<Result<(), RequestFailure<NoError>>>,
    },
    #[serde(skip)]
    #[facet(skip)]
    ScreenRead {
        #[facet(opaque)]
        fence: Fence,
        #[facet(opaque)]
        target: AgentKey,
        #[facet(opaque)]
        window: u64,
        #[facet(opaque)]
        result: Box<Result<Screen, RequestFailure<NoError>>>,
    },
    #[serde(skip)]
    #[facet(skip)]
    ReplySent {
        #[facet(opaque)]
        fence: Fence,
        #[facet(opaque)]
        target: AgentKey,
        #[facet(opaque)]
        result: Box<Result<(), RequestFailure<NoError>>>,
    },
}

/// What a completion was sent with: its request, the inbox identity and the device identity epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fence {
    request: u64,
    identity: u64,
    credential: u64,
}

/// An inbox item as a Home card shows it: its host, pane, ID and revision.
#[derive(Facet, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ItemKey {
    pub host: String,
    pub pane: String,
    pub id: String,
    pub revision: u64,
}

/// A dismissible item, fenced by its published kind, revision and occurrence.
#[derive(Facet, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DismissKey {
    pub item: ItemKey,
    pub kind: DismissKind,
    pub occurrence: Option<String>,
}

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(C)]
pub enum DismissKind {
    Blocked,
    Idle,
    Ask,
}

/// The core's action and write feedback for one Needs you item.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DismissControl {
    pub key: DismissKey,
    pub allowed: bool,
    pub state: Submission,
}

/// What the detail shows.
#[derive(Facet, Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum InboxDemand {
    /// No detail.
    #[default]
    None,
    /// A lead's own detail: its pending work opens by itself, in main's order.
    Lead(AgentKey),
    /// The lead's conversation, instead of the pending item that the view named. Another
    /// pending item still takes its place.
    Conversation {
        target: AgentKey,
        instead_of: PendingRef,
    },
    /// A link to an ask; its document can still be read after it closes.
    Ask {
        host: String,
        id: String,
        pane: Option<String>,
    },
}

impl Demand {
    /// The host, and the pane when it is known.
    pub(super) fn target(&self) -> Option<(&str, Option<&str>)> {
        match self {
            Self::None => None,
            Self::Lead(target) | Self::Conversation { target, .. } => {
                Some((&target.host, Some(&target.pane)))
            }
            Self::Ask { host, pane, .. } => Some((host, pane.as_deref())),
        }
    }
}

/// The identity of an automatic pending item.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum PendingRef {
    Prompt,
    Ask(String),
}

/// The inbox detail, at the portal only.
#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InboxView {
    /// The shell echoes it in each write intent.
    pub generation: u64,
    pub prompt: Option<PromptView>,
    /// The inline keys that are in flight or failed, by target.
    pub keys: Vec<KeyFeedback>,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyFeedback {
    pub target: AgentKey,
    pub state: Submission,
}

/// A terminal prompt of a blocked agent.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptView {
    pub target: AgentKey,
    pub title: String,
    /// The current session's screen text.
    pub screen: Option<String>,
    pub screen_refresh: Refresh,
    /// Neutral status while the screen is missing or delayed.
    pub screen_note: Option<String>,
    /// The published options, then Esc, Enter, ↑ and ↓.
    pub keys: Vec<PanelKey>,
    pub reply: String,
    pub reply_write: Submission,
    /// The panel key of this prompt that is in flight or failed.
    pub key_write: Submission,
    pub writable: bool,
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelKey {
    pub key: String,
    pub text: String,
    /// The accessible name of a glyph.
    pub label: Option<String>,
    pub allowed: bool,
}

/// Private inbox state.
#[derive(Default)]
pub(crate) struct Inbox {
    /// Moves on each identity end: it fences completions.
    identity: u64,
    /// Counts requests. It survives identity ends, as a fence.
    requests: u64,
    generation: u64,
    marker: Option<reads::Marker>,
    pub(super) demand: Demand,
    /// Moves when the demand's target changes, and when its host becomes readable again.
    pub(super) window: u64,
    readable: bool,
    dismissals: BTreeMap<DismissKey, dismiss::Write>,
    /// Home's inline keys, by target.
    keys: BTreeMap<AgentKey, writes::KeyWrite>,
    prompt: prompt::Prompt,
    screen_refresh: Refresh,
}

impl Inbox {
    fn screen_writable(&self) -> bool {
        self.readable && self.screen_refresh == Refresh::Idle
    }

    fn next_request(&mut self) -> u64 {
        self.requests = self.requests.wrapping_add(1);
        self.requests
    }

    pub(crate) fn inbox_received(&mut self, view: &dogsled_contract::inbox::InboxView) {
        dismiss::prune(self, view);
    }

    /// The selected agent's newest event, before the selection applies it.
    pub(crate) fn agent_event(
        &mut self,
        address: &dogsled_contract::agents::AgentAddress,
        event: &dogsled_contract::agents::AgentEvent,
        session_changed: bool,
    ) {
        if self.prompt.target.as_ref() == Some(&AgentKey::from(address)) {
            self.prompt.event(event, session_changed);
        }
    }
}

/// Forget the identity's drafts, screens and outstanding work. The shell's demand and
/// clock stay; the fences move.
pub(crate) fn clear(inbox: &mut Inbox) {
    *inbox = Inbox {
        identity: inbox.identity.wrapping_add(1),
        requests: inbox.requests,
        generation: inbox.generation.wrapping_add(1),
        demand: match std::mem::take(&mut inbox.demand) {
            Demand::Conversation { target, .. } => Demand::Lead(target),
            demand => demand,
        },
        window: inbox.window.wrapping_add(1),
        prompt: inbox.prompt.cleared(),
        ..Inbox::default()
    };
}

/// The view, only at the portal.
pub(crate) fn view(model: &Model) -> Option<InboxView> {
    (model.session.entrance == Entrance::Portal).then(|| project::view(model))
}

pub(crate) fn update(event: Event, model: &mut Model) -> Command<Effect, AppEvent> {
    match event {
        Event::Observe { demand } => {
            if model.inbox.demand == demand {
                return Command::done();
            }
            // Another target reads in a new window; the same target keeps its reads.
            if model.inbox.demand.target() != demand.target() {
                model.inbox.window = model.inbox.window.wrapping_add(1);
            }
            model.inbox.demand = demand;
            render()
        }
        Event::Retry { generation } => reads::retry(model, generation),
        Event::SendKey { .. } | Event::SendReply { .. } if !model.inbox.screen_writable() => {
            Command::done()
        }
        Event::SendKey {
            target,
            key,
            generation,
        } => writes::send_key(model, target, key, generation),
        Event::InlineKey { item, key } => writes::inline_key(model, &item, key),
        Event::Dismiss { item } => dismiss::start(model, item),
        Event::EditReply {
            target,
            text,
            generation,
        } => writes::edit_reply(model, &target, text, generation),
        Event::SendReply { target, generation } => writes::send_reply(model, target, generation),
        Event::Dismissed {
            fence,
            item,
            result,
        } => dismiss::complete(model, fence, item, *result),
        Event::KeySent {
            fence,
            target,
            inline,
            result,
        } => writes::key_sent(model, fence, &target, inline, *result),
        Event::ScreenRead {
            fence,
            target,
            window,
            result,
        } => reads::screen_read(model, fence, &target, window, *result),
        Event::ReplySent {
            fence,
            target,
            result,
        } => writes::reply_sent(model, fence, &target, *result),
    }
}

#[cfg(test)]
pub(super) mod tests;
