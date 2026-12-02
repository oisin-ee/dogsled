//! The portal's live protocol. The shell moves opaque text; the core owns the rest.
//!
//! One logical stream (`Open`) lives while the portal is shown. The shell connects it, and
//! after a loss it connects it again after [`RETRY_MS`], under a new socket number. Each
//! physical attempt starts unstamped and unpublished:
//!
//! - with a token, the first write after `Opened` is `Authenticate` and nothing else;
//! - on either entrance, the selection `Open` goes out only after the attempt's first valid
//!   publication, and it is always the latest selection;
//! - a refresh writes a new `Authenticate` on the open socket and reopens nothing.
//!
//! The core ends the stream itself (sign-in required, denial, a new identity, or a terminal
//! error): it drops the consumer, so the bridge refuses later deliveries, and asks the shell
//! to `Close`.

use crux_core::Command;
use dogsled_contract::{
    BoardView,
    agents::AgentAddress,
    live::{ClientFrame, ServerFrame},
};
use facet::Facet;
use futures::{
    StreamExt,
    channel::oneshot,
    future::{self, Either},
};
use serde::{Deserialize, Serialize};

use crate::{
    app::{Effect, Entrance, Event, Model, render, show_board as show},
    messages::{self, LiveEnd},
    region::RequestError,
};

mod conversations;
mod publication;
mod selection;

pub(crate) use conversations::{Conversations, History};
pub(crate) use publication::Publications;
use publication::{Rejection, Stamp};
pub(crate) use selection::Selection;

/// How long the shell waits before it connects a lost stream again.
pub const RETRY_MS: u64 = 2_000;

/// No Debug: a `Write` can hold an `Authenticate` frame with a bearer token.
#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum LiveOperation {
    /// A stream: connect `url` and keep it connected until `Close`. Each connection gets a
    /// new, higher `socket` number, reported in `Opened`, `Text` and `Disconnected`.
    Open { id: u64, url: String },
    /// One-shot: send `frames` in order on connection `socket` of stream `id`. Drop them if
    /// that connection is gone; never replay them on a later one.
    Write {
        id: u64,
        socket: u64,
        frames: Vec<String>,
    },
    /// One-shot: close stream `id` and stop connecting it.
    Close { id: u64 },
}

#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum LiveResult {
    Opened { socket: u64 },
    Text { socket: u64, text: String },
    Disconnected { socket: u64 },
    Sent,
    Closed,
    InvalidReply,
    Unsupported,
}

impl crux_core::capability::Operation for LiveOperation {
    type Output = LiveResult;
}

/// The connection, as the shell shows it.
#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum LiveConnection {
    #[default]
    Closed,
    Connecting,
    Connected,
    /// Lost; the shell connects again.
    Reconnecting,
    /// Ended by an error that a retry does not fix by itself.
    Ended(RequestError),
}

/// How current a lane's data is. A lost connection keeps the data and marks it stale.
#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum Freshness {
    #[default]
    Waiting,
    Current,
    Stale,
    /// The server published that it cannot observe this lane.
    Unavailable(RequestError),
}

#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveView {
    pub connection: LiveConnection,
    pub portal: Freshness,
    pub inbox: Freshness,
}

/// The opaque conversation cursor, not a credential.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CursorView {
    pub token: String,
    pub revision: u64,
}

/// The selected conversation's shape. The turns stay in the core.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversationView {
    pub session: String,
    pub cursor: CursorView,
    pub turns: u32,
    pub truncated: bool,
    /// The server could not read the history; the retained one is shown.
    pub unavailable: Option<RequestError>,
}

/// One physical connection of the stream.
struct Attempt {
    socket: u64,
    stamp: Stamp,
    published: bool,
    last_sent: Option<u64>,
}

/// The logical stream. Dropping it drops `_stop`, which ends the consumer.
struct Stream {
    id: u64,
    _stop: oneshot::Sender<()>,
    last_socket: Option<u64>,
    attempt: Option<Attempt>,
    lost: bool,
}

/// Shared live state that a slice reads. Only this module changes it.
#[derive(Default)]
pub(crate) struct State {
    next_stream: u64,
    stream: Option<Stream>,
    ended: Option<RequestError>,
    pub(crate) publications: Publications,
    pub(crate) selection: Selection,
    pub(crate) conversations: Conversations,
}

impl State {
    pub(crate) fn selection(&self) -> Option<&AgentAddress> {
        self.selection.address.as_ref()
    }

    /// The selected history, unless the agent has since named another session.
    pub(crate) fn selected_history(&self) -> Option<&History> {
        let address = self.selection.address.as_ref()?;
        self.conversations
            .history(address)
            .filter(|history| self.selection.session_matches(&history.session))
    }

    pub(crate) fn conversation_view(&self) -> Option<ConversationView> {
        let history = self.selected_history()?;
        Some(ConversationView {
            session: history.session.clone(),
            cursor: CursorView {
                token: history.cursor.token.clone(),
                revision: history.cursor.revision,
            },
            turns: u32::try_from(history.turns.len()).unwrap_or(u32::MAX),
            truncated: history.truncated,
            unavailable: self
                .selection
                .transcript_error
                .clone()
                .map(|message| messages::not_observed("History unavailable", message)),
        })
    }

    pub(crate) fn view(&self) -> LiveView {
        let connection = match (&self.stream, &self.ended) {
            (None, Some(error)) => LiveConnection::Ended(error.clone()),
            (None, None) => LiveConnection::Closed,
            (Some(stream), _) if stream.attempt.is_some() => LiveConnection::Connected,
            (Some(stream), _) if stream.lost => LiveConnection::Reconnecting,
            (Some(_), _) => LiveConnection::Connecting,
        };
        LiveView {
            connection,
            portal: self.publications.portal_lane.clone(),
            inbox: self.publications.inbox_lane.clone(),
        }
    }
}

/// The first read's board, before any publication.
pub(crate) fn show_board(model: &mut Model, board: BoardView) {
    model.live.publications.read(board);
}

/// End the stream and forget the identity's live data. Counters stay, to fence late results.
pub(crate) fn reset(model: &mut Model) -> Command<Effect, Event> {
    let command = close(&mut model.live);
    let live = &mut model.live;
    live.ended = None;
    live.publications = Publications::default();
    live.conversations = Conversations::default();
    live.selection = Selection {
        id: live.selection.id.wrapping_add(1),
        ..Selection::default()
    };
    command
}

fn close(live: &mut State) -> Command<Effect, Event> {
    live.stream.take().map_or_else(Command::done, |stream| {
        Command::request_from_shell(LiveOperation::Close { id: stream.id })
            .then_send(|_| Event::LiveAck)
    })
}

/// Open the stream once the portal is shown, unless it is open or ended.
pub(crate) fn open(model: &mut Model) -> Command<Effect, Event> {
    let live = &mut model.live;
    if model.session.entrance != Entrance::Portal || live.stream.is_some() || live.ended.is_some() {
        return Command::done();
    }
    live.next_stream = live.next_stream.wrapping_add(1);
    let id = live.next_stream;
    let url = live_url(model.session.api_url());
    let (stop, stopped) = oneshot::channel::<()>();
    live.stream = Some(Stream {
        id,
        _stop: stop,
        last_socket: None,
        attempt: None,
        lost: false,
    });
    Command::new(move |ctx| async move {
        let mut results = ctx.stream_from_shell(LiveOperation::Open { id, url });
        let mut stopped = stopped;
        // The consumer ends when the core drops the stream's sender; the bridge then
        // refuses further deliveries on this effect.
        while let Either::Left((Some(result), _)) =
            future::select(results.next(), &mut stopped).await
        {
            ctx.send_event(Event::LiveDone { stream: id, result });
        }
    })
}

/// The WebSocket address of the API origin.
fn live_url(api_url: &str) -> String {
    let origin = api_url.trim_end_matches('/');
    let origin = origin
        .strip_prefix("https://")
        .map(|rest| format!("wss://{rest}"))
        .or_else(|| {
            origin
                .strip_prefix("http://")
                .map(|rest| format!("ws://{rest}"))
        })
        .unwrap_or_else(|| origin.to_owned());
    format!("{origin}/api/live")
}

/// An explicit retry after a terminal error: a new stream.
pub(crate) fn retry(model: &mut Model) -> Command<Effect, Event> {
    if model.live.ended.take().is_none() {
        return Command::done();
    }
    model.live.selection.reconnect();
    open(model).and(render())
}

/// A refreshed token for the same identity: authenticate the open socket again.
pub(crate) fn authenticate(model: &Model) -> Command<Effect, Event> {
    let (Some(token), Some(stream)) = (model.session.token(), &model.live.stream) else {
        return Command::done();
    };
    let Some(attempt) = &stream.attempt else {
        // The next connection authenticates with the new token.
        return Command::done();
    };
    write(
        stream.id,
        attempt.socket,
        &[ClientFrame::Authenticate {
            token: token.to_owned(),
        }],
    )
}

pub(crate) fn select(model: &mut Model, address: Option<AgentAddress>) -> Command<Effect, Event> {
    let live = &mut model.live;
    if live.selection.address == address {
        return Command::done();
    }
    live.selection.select(address, &mut live.conversations);
    send_selection(live).and(render())
}

/// Send the latest selection on a published attempt, once per selection ID.
fn send_selection(live: &mut State) -> Command<Effect, Event> {
    let Some(stream) = &mut live.stream else {
        return Command::done();
    };
    let Some(attempt) = stream.attempt.as_mut().filter(|attempt| attempt.published) else {
        return Command::done();
    };
    if attempt.last_sent == Some(live.selection.id) {
        return Command::done();
    }
    attempt.last_sent = Some(live.selection.id);
    write(
        stream.id,
        attempt.socket,
        &[live.selection.frame(&live.conversations)],
    )
}

fn write(stream: u64, socket: u64, frames: &[ClientFrame]) -> Command<Effect, Event> {
    let frames = frames
        .iter()
        .map(|frame| serde_json::to_string(frame).expect("a client frame serializes"))
        .collect();
    Command::request_from_shell(LiveOperation::Write {
        id: stream,
        socket,
        frames,
    })
    .then_send(|_| Event::LiveAck)
}

pub(crate) fn receive(
    model: &mut Model,
    stream: u64,
    result: LiveResult,
) -> Command<Effect, Event> {
    let Some(current) = model
        .live
        .stream
        .as_mut()
        .filter(|current| current.id == stream)
    else {
        return Command::done();
    };
    match result {
        LiveResult::Opened { socket } => {
            if current.last_socket.is_some_and(|last| socket <= last) {
                return Command::done();
            }
            current.last_socket = Some(socket);
            current.attempt = Some(Attempt {
                socket,
                stamp: Stamp::default(),
                published: false,
                last_sent: None,
            });
            // With a token, the first write is `Authenticate` and nothing else.
            let credentials = model.session.token().map_or_else(Command::done, |token| {
                write(
                    stream,
                    socket,
                    &[ClientFrame::Authenticate {
                        token: token.to_owned(),
                    }],
                )
            });
            credentials.and(render())
        }
        LiveResult::Text { socket, text } => {
            if current.attempt.as_ref().map(|attempt| attempt.socket) != Some(socket) {
                return Command::done();
            }
            receive_text(model, &text)
        }
        LiveResult::Disconnected { socket } => {
            let current_attempt = current.attempt.as_ref().map(|attempt| attempt.socket);
            let unseen = current.last_socket.is_none_or(|last| socket > last);
            if current_attempt != Some(socket) && !unseen {
                return Command::done();
            }
            current.last_socket = Some(current.last_socket.map_or(socket, |last| last.max(socket)));
            current.attempt = None;
            current.lost = true;
            model.live.publications.lost();
            model.live.selection.reconnect();
            render()
        }
        LiveResult::InvalidReply => end(model, LiveEnd::InvalidReply),
        LiveResult::Unsupported => end(model, LiveEnd::Unsupported),
        LiveResult::Sent | LiveResult::Closed => Command::done(),
    }
}

/// Apply one text frame of the current attempt.
fn receive_text(model: &mut Model, text: &str) -> Command<Effect, Event> {
    let Ok(frame) = serde_json::from_str::<ServerFrame>(text) else {
        return end(model, LiveEnd::InvalidReply);
    };
    let live = &mut model.live;
    let Some(attempt) = live
        .stream
        .as_mut()
        .and_then(|stream| stream.attempt.as_mut())
    else {
        return Command::done();
    };
    let mut board = false;
    match frame {
        ServerFrame::Portal { event } => match attempt.stamp.check(&event) {
            Err(Rejection::Invalid) => return end(model, LiveEnd::InvalidReply),
            Err(Rejection::OutOfOrder) => return Command::done(),
            Ok(()) => {
                attempt.published = true;
                board = live.publications.portal(event);
            }
        },
        ServerFrame::Inbox { result } => {
            attempt.published = true;
            live.publications.inbox(result);
        }
        detail => live.selection.receive(detail, &mut live.conversations),
    }
    if board {
        show(model);
    }
    // The first publication of the attempt releases the selection; a history that needed a
    // reset moved it to a fresh ID. Either way the latest selection goes out once.
    send_selection(&mut model.live).and(render())
}

/// End the stream with an error that it does not retry by itself.
fn end(model: &mut Model, reason: LiveEnd) -> Command<Effect, Event> {
    let command = close(&mut model.live);
    model.live.publications.lost();
    model.live.ended = Some(messages::live_ended(reason));
    command.and(render())
}

#[cfg(test)]
mod tests;
