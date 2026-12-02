//! The portal's live protocol. The shell moves opaque text; the core owns the rest.
//!
//! One logical stream (`Open`) lives while the portal is shown. The shell connects it at once,
//! and connects it again only when the core sends `Reconnect`, after [`RETRY_MS`] and under a
//! new socket number. Each physical attempt starts unstamped and unpublished:
//!
//! - with a token, the first write after `Opened` is `Authenticate` and nothing else;
//! - on either entrance, the selection `Open` goes out only after the attempt's first valid
//!   publication, and it is always the latest selection;
//! - a refresh writes a new `Authenticate` on the open socket and reopens nothing.
//!
//! A loss, or a frame that this client rejects, retires the attempt: its lanes go stale, the
//! selection moves to a fresh ID, and the core sends `Reconnect`. A refused credential (close
//! code 4401, or a loss after `Authenticate` and before the first publication) first gets one
//! board read with the current credential, at most once per credential generation: 401 asks
//! for sign-in, any other answer reconnects. Close code 4403 denies the entrance.
//!
//! The core ends the stream itself (sign-in required, denial, a new identity, or a terminal
//! error): it drops the consumer, so the bridge refuses later deliveries, and asks the shell
//! to `Close`. A stream that the shell ends without a `Close` is a terminal error.
//!
//! Each reducer step emits at most one `Write`, so a shell that keeps one FIFO writer per
//! connection sends the frames in the order that the core decided them.

use crux_core::Command;
use dogsled_contract::{
    BoardView,
    agents::AgentAddress,
    live::{CLOSE_FORBIDDEN, CLOSE_UNAUTHENTICATED, ClientFrame, ServerFrame},
};
use facet::Facet;
use futures::{
    StreamExt,
    channel::oneshot,
    future::{self, Either},
};
use serde::{Deserialize, Serialize};

use crate::{
    api_request::ObservationStamp,
    app::{self, Effect, Entrance, Event, Model, render},
    messages::{self, LiveEnd},
    region::RequestError,
};

mod conversations;
mod publication;
mod selection;

pub(crate) use conversations::{Conversations, History};
pub(crate) use publication::Publications;
use publication::Stamp;
pub(crate) use selection::Selection;

/// How long the shell waits after `Reconnect` before it connects again.
pub const RETRY_MS: u64 = 2_000;

/// No Debug: a `Write` can hold an `Authenticate` frame with a bearer token.
///
/// The shell keeps one FIFO writer per connection. It queues the frames of each `Write` in
/// the order in which the core emitted the `Write`s, and sends each frame after the previous
/// one was sent. When a connection is gone, or retired by `Reconnect` or `Close`, the shell
/// drops its queued frames and never replays them on a later connection.
#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum LiveOperation {
    /// A stream: connect `url` now, and again only on `Reconnect`, until `Close`. Each
    /// connection gets a new, higher `socket` number, reported in its results. Ending this
    /// stream without a `Close` tells the core that live updates stopped.
    Open { id: u64, url: String },
    /// One-shot: queue `frames`, in order, on connection `socket` of stream `id`.
    Write {
        id: u64,
        socket: u64,
        frames: Vec<String>,
    },
    /// One-shot: drop connection `socket` of stream `id` if it is still open, with its queued
    /// frames, then connect the stream again after [`RETRY_MS`].
    Reconnect { id: u64, socket: u64 },
    /// One-shot: close stream `id` and stop connecting it.
    Close { id: u64 },
}

#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum LiveResult {
    Opened {
        socket: u64,
    },
    Text {
        socket: u64,
        text: String,
    },
    /// The connection ended. `code` is the peer's WebSocket close code, if it sent one: the
    /// gateway uses `CLOSE_UNAUTHENTICATED` (4401) and `CLOSE_FORBIDDEN` (4403).
    Disconnected {
        socket: u64,
        code: Option<u16>,
    },
    /// The acknowledgement of a `Write` or `Reconnect`.
    Sent,
    /// The acknowledgement of a `Close`.
    Closed,
    /// Connection `socket` received a frame that is not text, or that the transport could
    /// not decode. The core retires that connection.
    InvalidReply {
        socket: u64,
    },
    /// This shell cannot keep a live connection.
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
    /// The board of the last read or publication. A snapshot without it marks it unavailable.
    pub board: Freshness,
    pub agents: Freshness,
    /// The repository catalogue.
    pub catalogue: Freshness,
}

/// The selected history's shape. Its turns, session and cursor stay in the core.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryView {
    pub revision: u64,
    pub turns: u32,
    pub truncated: bool,
}

/// The selected conversation: its history, its failure, or both.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversationView {
    pub history: Option<HistoryView>,
    /// The server could not read the history; a retained one is still shown.
    pub unavailable: Option<RequestError>,
}

/// One physical connection of the stream.
struct Attempt {
    socket: u64,
    stamp: Stamp,
    published: bool,
    /// `Authenticate` was its first write.
    authenticated: bool,
    last_sent: Option<u64>,
}

/// The logical stream. Dropping it drops `_stop`, which ends the consumer.
struct Stream {
    id: u64,
    _stop: oneshot::Sender<()>,
    last_socket: Option<u64>,
    attempt: Option<Attempt>,
    lost: bool,
    /// A refused connection that waits for the board read before it reconnects.
    parked: Option<u64>,
}

/// Shared live state that a slice reads. Only this module changes it.
#[derive(Default)]
pub(crate) struct State {
    next_stream: u64,
    stream: Option<Stream>,
    ended: Option<RequestError>,
    /// The credential generation whose refusal a board read already checked.
    revalidated: Option<u64>,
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

    /// The selected conversation, once it has a history or a failure.
    pub(crate) fn conversation_view(&self) -> Option<ConversationView> {
        self.selection.address.as_ref()?;
        let history = self.selected_history().map(|history| HistoryView {
            revision: history.cursor.revision,
            turns: u32::try_from(history.turns.len()).unwrap_or(u32::MAX),
            truncated: history.truncated,
        });
        let unavailable = self
            .selection
            .transcript_unavailable
            .then(|| messages::not_observed("History unavailable"));
        (history.is_some() || unavailable.is_some()).then_some(ConversationView {
            history,
            unavailable,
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
        let lanes = self.publications.lanes.clone();
        LiveView {
            connection,
            portal: lanes.portal,
            inbox: lanes.inbox,
            board: lanes.board,
            agents: lanes.agents,
            catalogue: lanes.catalogue,
        }
    }
}

/// A read's board, ordered with the live boards by its stamp.
pub(crate) fn read_board(
    model: &mut Model,
    board: BoardView,
    stamp: ObservationStamp,
    live_boards: u64,
) {
    model.live.publications.read(board, stamp, live_boards);
}

/// End the stream and forget the identity's live data. Counters stay, to fence late results.
pub(crate) fn reset(model: &mut Model) -> Command<Effect, Event> {
    let command = close(&mut model.live);
    let live = &mut model.live;
    live.ended = None;
    live.revalidated = None;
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
        parked: None,
    });
    Command::new(move |ctx| async move {
        let mut results = ctx.stream_from_shell(LiveOperation::Open { id, url });
        let mut stopped = stopped;
        loop {
            match future::select(results.next(), &mut stopped).await {
                Either::Left((Some(result), _)) => {
                    ctx.send_event(Event::LiveDone { stream: id, result });
                }
                // The shell ended the stream without a `Close`.
                Either::Left((None, _)) => {
                    ctx.send_event(Event::LiveEnded { stream: id });
                    break;
                }
                // The core dropped the stream's sender; the bridge then refuses further
                // deliveries on this effect.
                Either::Right(_) => break,
            }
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

/// The board read answered without asking for sign-in: a parked connection reconnects.
pub(crate) fn resume(model: &mut Model) -> Command<Effect, Event> {
    let Some(stream) = &mut model.live.stream else {
        return Command::done();
    };
    stream
        .parked
        .take()
        .map_or_else(Command::done, |socket| reconnect(stream.id, socket))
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

fn reconnect(stream: u64, socket: u64) -> Command<Effect, Event> {
    Command::request_from_shell(LiveOperation::Reconnect { id: stream, socket })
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
    let current_socket = current.attempt.as_ref().map(|attempt| attempt.socket);
    match result {
        LiveResult::Opened { socket } => opened(model, socket),
        LiveResult::Text { socket, text } if current_socket == Some(socket) => {
            receive_text(model, socket, &text)
        }
        LiveResult::InvalidReply { socket } if current_socket == Some(socket) => {
            reject(model, socket)
        }
        LiveResult::Disconnected { socket, code } => disconnected(model, socket, code),
        LiveResult::Unsupported => end(model, LiveEnd::Unsupported),
        LiveResult::Text { .. }
        | LiveResult::InvalidReply { .. }
        | LiveResult::Sent
        | LiveResult::Closed => Command::done(),
    }
}

/// The shell ended the stream without a `Close`: end it, once, with a retry.
pub(crate) fn ended(model: &mut Model, stream: u64) -> Command<Effect, Event> {
    if model.live.stream.as_ref().map(|current| current.id) != Some(stream) {
        return Command::done();
    }
    end(model, LiveEnd::Stopped)
}

fn opened(model: &mut Model, socket: u64) -> Command<Effect, Event> {
    let live = &mut model.live;
    let Some(stream) = &mut live.stream else {
        return Command::done();
    };
    if stream.last_socket.is_some_and(|last| socket <= last) {
        return Command::done();
    }
    stream.last_socket = Some(socket);
    stream.parked = None;
    // A newer connection without a reported loss retires the old one first.
    if stream.attempt.is_some() {
        retire(live);
    }
    live.selection.connected();
    let Some(stream) = &mut live.stream else {
        return Command::done();
    };
    let token = model.session.token();
    stream.attempt = Some(Attempt {
        socket,
        stamp: Stamp::default(),
        published: false,
        authenticated: token.is_some(),
        last_sent: None,
    });
    // With a token, the first write is `Authenticate` and nothing else.
    let credentials = token.map_or_else(Command::done, |token| {
        write(
            stream.id,
            socket,
            &[ClientFrame::Authenticate {
                token: token.to_owned(),
            }],
        )
    });
    credentials.and(render())
}

fn disconnected(model: &mut Model, socket: u64, code: Option<u16>) -> Command<Effect, Event> {
    let live = &mut model.live;
    let Some(stream) = &mut live.stream else {
        return Command::done();
    };
    let attempt = stream
        .attempt
        .as_ref()
        .filter(|attempt| attempt.socket == socket);
    let unseen = stream.last_socket.is_none_or(|last| socket > last);
    if attempt.is_none() && !unseen {
        return Command::done();
    }
    // Lost after `Authenticate` and before any publication: the gateway may have refused it.
    let silent_refusal = attempt.is_some_and(|attempt| attempt.authenticated && !attempt.published);
    stream.last_socket = Some(stream.last_socket.map_or(socket, |last| last.max(socket)));
    let id = stream.id;
    retire(live);
    match code {
        Some(CLOSE_FORBIDDEN) => app::deny(model),
        Some(CLOSE_UNAUTHENTICATED) => refused(model, socket, true),
        _ if silent_refusal => refused(model, socket, false),
        _ => reconnect(id, socket).and(render()),
    }
}

/// The gateway may have refused the credential. One board read with the current credential
/// decides, once per credential generation; until it answers, the connection waits.
fn refused(model: &mut Model, socket: u64, confirmed: bool) -> Command<Effect, Event> {
    let generation = model.session.credential();
    let Some(stream) = &mut model.live.stream else {
        return Command::done();
    };
    if model.live.revalidated == Some(generation) {
        // A read already accepted this credential.
        let id = stream.id;
        return if confirmed {
            end(model, LiveEnd::Refused)
        } else {
            reconnect(id, socket).and(render())
        };
    }
    stream.parked = Some(socket);
    model.live.revalidated = Some(generation);
    app::read_board(model).and(render())
}

/// A frame that this client rejects: retire the connection and connect again.
fn reject(model: &mut Model, socket: u64) -> Command<Effect, Event> {
    let Some(id) = model.live.stream.as_ref().map(|stream| stream.id) else {
        return Command::done();
    };
    retire(&mut model.live);
    reconnect(id, socket).and(render())
}

/// Retire the current connection: its lanes are no longer current, the selection moves to a
/// fresh ID once, and its detail is unavailable until the next connection.
fn retire(live: &mut State) {
    let Some(stream) = &mut live.stream else {
        return;
    };
    stream.lost = true;
    if stream.attempt.take().is_some() {
        live.selection.lost();
    }
    live.publications.lost();
}

/// Apply one text frame of the current attempt.
fn receive_text(model: &mut Model, socket: u64, text: &str) -> Command<Effect, Event> {
    let Ok(frame) = serde_json::from_str::<ServerFrame>(text) else {
        return reject(model, socket);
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
        ServerFrame::Portal { event } => {
            if !attempt.stamp.accept(&event) {
                return reject(model, socket);
            }
            attempt.published = true;
            board = live.publications.portal(event);
        }
        ServerFrame::Inbox { result } => {
            attempt.published = true;
            live.publications.inbox(result);
        }
        detail => live.selection.receive(detail, &mut live.conversations),
    }
    if board {
        app::show_board(model);
    }
    // The first publication of the attempt releases the selection; a history that needed a
    // reset moved it to a fresh ID. Either way the latest selection goes out once.
    send_selection(&mut model.live).and(render())
}

/// End the stream with an error that it does not retry by itself.
fn end(model: &mut Model, reason: LiveEnd) -> Command<Effect, Event> {
    retire(&mut model.live);
    let command = close(&mut model.live);
    model.live.ended = Some(messages::live_ended(reason));
    command.and(render())
}

#[cfg(test)]
mod tests;
