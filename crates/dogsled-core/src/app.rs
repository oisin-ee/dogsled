//! The `Dogsled` app: the portal's session, its first typed read and its live protocol.
//!
//! It has no screen yet. Each screen slice adds one module and one event variant; see
//! "Slices" below.

use crux_core::{
    App, Command,
    macros::effect,
    render::{self, RenderOperation},
};
use dogsled_contract::{BoardView, NoError, agents::AgentAddress};
use facet::Facet;
use serde::{Deserialize, Serialize};

use crate::{
    api_request::ObservationStamp,
    live::{self, LiveOperation, LiveResult, LiveView},
    region::{Recovery, region},
    request_failure::RequestFailure,
};

pub mod ask;
mod draft;
pub mod home;
pub mod inbox;
pub mod lead;
mod lead_start;
mod media;
pub mod review;
mod session;
pub mod team;
pub mod thread;

pub use crate::api_request::PortalHttp;
pub use draft::MessageDraft;
pub use session::{Entrance, valid_device_token};
pub(crate) use session::{deny, require_pair};

/// Events from the shell, and the core's own results, which a shell cannot construct.
///
/// Every public variant stays before the skipped ones: serde numbers variants by declaration
/// and the generated shells by the public variants alone, so the tags agree only that way.
// No Debug: `Session` can carry the device token.
#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum Event {
    /// Begin an identity for this API origin, retiring the previous one.
    Start {
        api_url: String,
    },
    /// Restore the origin's device token once, echoing the current start fence.
    Session {
        start: u64,
        credential: Option<String>,
    },
    /// Follow one agent's detail and conversation, or none.
    Select(Option<AgentKey>),
    Recover(Recovery),
    /// Home: what needs the owner, the leads, and the hosts. See the module docs of `home`.
    Home(home::Event),
    /// The inbox detail: a question form or a terminal prompt, and the owner's writes on
    /// them. See the module docs of `inbox`.
    Inbox(inbox::Event),
    Review(review::Event),
    EditMessageDraft {
        target: AgentKey,
        generation: u64,
        text: String,
    },

    Thread(thread::Event),
    Team(team::Event),
    Lead(lead::Event),
    Ask(ask::Event),

    #[serde(skip)]
    #[facet(skip)]
    LeadAccepted {
        #[facet(opaque)]
        stamp: lead_start::Stamp,
        #[facet(opaque)]
        result: Box<lead_start::Result>,
    },

    #[serde(skip)]
    #[facet(skip)]
    BoardRead {
        #[facet(opaque)]
        read: session::Read,
        #[facet(opaque)]
        result: Box<Result<(BoardView, ObservationStamp), RequestFailure<NoError>>>,
    },
    #[serde(skip)]
    #[facet(skip)]
    LiveDone {
        #[facet(opaque)]
        stream: u64,
        #[facet(opaque)]
        result: LiveResult,
    },
    /// The shell ended the `Open` stream without a `Close`.
    #[serde(skip)]
    #[facet(skip)]
    LiveEnded {
        #[facet(opaque)]
        stream: u64,
    },
    /// The acknowledgement of a one-shot `Write`, `Reconnect` or `Close`. Losses arrive on
    /// the stream.
    #[serde(skip)]
    #[facet(skip)]
    LiveAck,
}

#[effect(facet_typegen)]
pub enum Effect {
    Http(PortalHttp),
    Live(LiveOperation),
    Render(RenderOperation),
}

/// An agent by host and pane: the shell's form of the contract's `AgentAddress`.
#[derive(Facet, Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AgentKey {
    pub host: String,
    pub pane: String,
}

impl From<AgentKey> for AgentAddress {
    fn from(key: AgentKey) -> Self {
        Self {
            host: key.host,
            pane: key.pane,
        }
    }
}

impl From<&AgentAddress> for AgentKey {
    fn from(address: &AgentAddress) -> Self {
        Self {
            host: address.host.clone(),
            pane: address.pane.clone(),
        }
    }
}

/// The counts of the last board, from the first read or a later publication. Slices
/// project what they show from the private board.
#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BoardSummary {
    pub generated_ms: u64,
    pub hosts: u32,
    pub repositories: u32,
    pub rows: u32,
}

impl From<&BoardView> for BoardSummary {
    fn from(board: &BoardView) -> Self {
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Self {
            generated_ms: board.generated_ms,
            hosts: count(board.hosts.len()),
            repositories: count(board.repos.len()),
            rows: count(board.repos.iter().map(|repo| repo.rows.len()).sum()),
        }
    }
}
region!(BoardRegion, BoardSummary);

/// The root view. It holds no token, no raw frame and no conversation turns, because the
/// native bridge serializes all of it on each render.
#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ViewModel {
    pub entrance: Entrance,
    /// The start generation that waits for its restored session: the shell echoes it in
    /// `Session { start }`.
    pub restore: Option<u64>,
    /// Requests held under a previous identity must be cancelled.
    pub identity: u64,
    pub board: BoardRegion,
    pub live: LiveView,
    pub selection: Option<AgentKey>,
    pub conversation: Option<live::ConversationView>,
    /// Home, at the portal only. The list and a host's details are present only while the
    /// shell observes them.
    pub home: Option<home::HomeView>,
    /// The inbox detail, at the portal only. Its form or prompt is present only while the
    /// shell's demand resolves to one.
    pub inbox: Option<inbox::InboxView>,
    pub ask: Option<ask::AskView>,
    pub review: Option<review::ReviewView>,
    pub review_list_error: Option<review::ListError>,
    pub message_draft: Option<MessageDraft>,
    pub thread: Option<thread::ThreadView>,
    pub team: Option<team::TeamView>,
    pub lead: Option<lead::View>,
}

/// Private state. Slices read `session` and `live`; neither leaves the core.
#[derive(Default)]
pub struct Model {
    pub(crate) session: session::Session,
    pub(crate) board: BoardRegion,
    pub(crate) live: live::State,
    pub(crate) home: home::Home,
    pub(crate) inbox: inbox::Inbox,
    pub(crate) ask: ask::State,
    pub(crate) review: review::State,
    drafts: draft::Drafts,
    team: team::State,
    starts: lead_start::State,
    lead: lead::State,
    pub(crate) thread: thread::State,
}

#[derive(Default)]
pub struct Dogsled;

impl App for Dogsled {
    type Event = Event;
    type Model = Model;
    type ViewModel = ViewModel;
    type Effect = Effect;

    fn update(&self, event: Event, model: &mut Model) -> Command<Effect, Event> {
        // The shell's one clock also ages the shown form.
        let clock = match &event {
            Event::Home(home::Event::Clock { now_ms }) => inbox::clock(model, *now_ms)
                .and(thread::clock(model, *now_ms))
                .and(team::clock(model, *now_ms)),
            _ => Command::done(),
        };
        let command = match event {
            Event::Start { api_url } => session::start(model, api_url),
            Event::Session { start, credential } => session::restore(model, start, credential),
            Event::Select(key) => live::select(model, key.map(AgentAddress::from)),
            Event::Recover(recovery) => session::recover(model, recovery),
            Event::Home(event) => home::update(event, model),
            Event::Inbox(event) => inbox::update(event, model),
            Event::Thread(event) => thread::update(model, event),
            Event::Lead(event) => lead::update(model, event),
            Event::Team(event) => team::update(model, event),
            Event::LeadAccepted { stamp, result } => lead_start::accepted(model, stamp, *result),
            Event::Ask(event) => ask::update(event, model),
            Event::Review(event) => review::update(event, model),
            Event::EditMessageDraft {
                target,
                generation,
                text,
            } => draft::edit(model, &target, generation, text),
            Event::BoardRead { read, result } => session::board_read(model, read, *result),
            Event::LiveDone { stream, result } => live::receive(model, stream, result),
            Event::LiveEnded { stream } => live::ended(model, stream),
            Event::LiveAck => Command::done(),
            // Slices: each adds `Event::X(event) => x::update(event, model)` here.
        };
        // Refresh both host lists before the inbox resolves its screen and write generation.
        clock
            .and(command)
            .and(inbox::sync_reads(model))
            .and(ask::sync(model))
            .and(review::sync(model))
            .and(inbox::sync(model))
            .and(thread::sync(model))
            .and(team::sync(model))
            .and(lead::sync(model))
    }

    fn view(&self, model: &Model) -> ViewModel {
        ViewModel {
            entrance: model.session.entrance,
            restore: model.session.restore(),
            identity: model.session.identity(),
            board: model.board.clone(),
            live: model.live.view(),
            selection: model.live.selection().map(AgentKey::from),
            conversation: model.live.conversation_view(),
            home: home::view(model),
            inbox: inbox::view(model),
            ask: ask::view(model),
            review: review::view(model),
            review_list_error: review::list_error(model),
            message_draft: draft::view(model),
            thread: thread::view(model),
            team: team::view(model),
            lead: lead::view(model),
        }
    }
}

/// Preserve the HTTP failure case without showing wire prose or inventing a retry.
fn owner_error<D, F: From<crate::region::RequestError>>(
    failure: RequestFailure<D>,
    title: &str,
    refused: &str,
    unavailable: &str,
    declared: impl FnOnce(D) -> F,
) -> F {
    use crate::{messages, region::RequestError};
    let refused = || messages::error(title, refused, None);
    let unconfirmed = || messages::error(title, unavailable, None);
    let common = match failure {
        RequestFailure::Declared(d) => return declared(d),
        RequestFailure::NotFound => RequestError::NotFound { view: refused() },
        RequestFailure::SignedOut { message } => RequestError::SignedOut {
            view: refused(),
            message,
        },
        RequestFailure::Denied { message } => RequestError::Denied {
            view: refused(),
            message,
        },
        RequestFailure::BadInput { message } => RequestError::BadInput {
            view: refused(),
            message,
        },
        RequestFailure::RateLimited { message } => RequestError::RateLimited {
            view: refused(),
            message,
        },
        RequestFailure::Unavailable { message } => RequestError::Unavailable {
            view: unconfirmed(),
            message,
        },
        RequestFailure::Transport { .. } => RequestError::Offline {
            view: unconfirmed(),
        },
        RequestFailure::Malformed { .. } => RequestError::InvalidReply {
            view: unconfirmed(),
        },
    };
    F::from(common)
}
pub(crate) fn inventory<'a>(
    model: &'a Model,
    target: &AgentKey,
) -> Option<&'a dogsled_contract::agents::AgentView> {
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
pub(crate) fn selected_event<'a>(
    model: &'a Model,
    target: &AgentKey,
) -> Option<&'a dogsled_contract::agents::AgentEvent> {
    match &model.live.selection.agent {
        Some(Ok(event)) if selected(model, target) && event.pane == target.pane => Some(event),
        _ => None,
    }
}

/// The detail session that the selection holds for `target`, available or not. Unknown is
/// `None`.
pub(crate) fn selected_detail<'a>(
    model: &'a Model,
    target: &AgentKey,
) -> Option<&'a dogsled_contract::agents::DetailSession> {
    model
        .live
        .selection
        .session
        .as_ref()
        .filter(|_| selected(model, target))
}

/// The detail session of `target`, if it is selected and its session is known.
pub(crate) fn selected_session<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a str> {
    match selected_detail(model, target) {
        Some(dogsled_contract::agents::DetailSession::Available(session)) => Some(session),
        _ => None,
    }
}

/// The current detail session of `target`, which alone authorizes a write: `target` is
/// selected, its newest event names an available session, and the selection holds that same
/// session. An unavailable session authorizes nothing.
pub(crate) fn detail_session<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a str> {
    let dogsled_contract::agents::DetailSession::Available(session) =
        &selected_event(model, target)?.session
    else {
        return None;
    };
    (selected_session(model, target) == Some(session.as_str())).then_some(session.as_str())
}

pub(crate) fn reachable(model: &Model, host: &str) -> bool {
    model
        .live
        .publications
        .board()
        .is_some_and(|board| board.hosts.iter().any(|h| h.label == host && h.reachable))
}

/// The portal shows the admitted identity, and its portal and inventory are current.
pub(crate) fn admitted(model: &Model) -> bool {
    let lanes = &model.live.publications.lanes;
    model.session.entrance == Entrance::Portal
        && lanes.portal == live::Freshness::Current
        && lanes.agents == live::Freshness::Current
}

/// Show the newest board, from the first read or a later publication.
pub(crate) fn show_board(model: &mut Model) {
    if let Some(board) = model.live.publications.board() {
        crate::region::settle(&mut model.board, Ok(BoardSummary::from(board)));
    }
}

pub(crate) fn render() -> Command<Effect, Event> {
    render::render()
}

#[cfg(test)]
mod tests;
