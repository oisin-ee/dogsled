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
//! # One terminal result per attempt
//!
//! A loss (`Disconnected`), a framing fault (`InvalidReply`), or a frame that this client
//! rejects ends the attempt. The first of them retires it: its lanes go stale with the typed
//! loss reason, the selection moves to a fresh ID, and the core decides once. Every later
//! result for that socket, a close code included, is ignored.
//!
//! When the core rejects a frame itself, it retires the socket and asks for `Reconnect` at
//! once, before any close of that socket can arrive. A refusal that the gateway sent after
//! that frame is lost this way. The next attempt may find it again; if it does not, the budget
//! below still ends the stream.
//!
//! # The start of a socket
//!
//! A socket starts with its first valid publication, a portal or an inbox frame. The core
//! decides this; the shell sees only text. Before that publication, each of these failures
//! costs one reconnect of the credential generation's [`MAX_UNPROVEN_RECONNECTS`], with or
//! without a token: a dial that fails, a loss with or without a close code that no probe
//! accounts for, a rejected text, a binary frame, and a text that decodes but is not a
//! publication. That last text also retires the socket. A refusal that probes is charged when
//! its probe releases the reconnect. Without a token there is no silent refusal: the count
//! alone decides. When the budget is spent, the stream ends with `Retry(Live)`. A publication
//! restores the budget. No path reconnects without this bound.
//!
//! # Refusal and the probe
//!
//! A refusal is close code 4401, close code 4403 on a socket that may have used a superseded
//! credential, or a loss after `Authenticate` and before the attempt's first publication.
//! Close code 4403 on a socket that opened with the current credential denies the entrance.
//!
//! Every refusal parks the socket and probes: one board read with the current credential. A
//! 401 asks for sign-in and a 403 denies the entrance. A 200, a 5xx, a transport error or an
//! unreadable 200 releases one reconnect, unless the credential generation has spent its
//! [`MAX_UNPROVEN_RECONNECTS`]; then the stream ends with `Retry(Live)`. A refresh replaces a
//! pending probe read at once, so only an answer for the current credential decides.
//!
//! The budget belongs to the credential generation: a publication or a new generation restores
//! it, so a new token gets its own probe before any stop decision. While the probe is pending,
//! the connection is `Verifying` and offers `Retry(Board)`, which replaces the probe read.
//!
//! With a token, `Retry(Live)` probes first and opens only after a 200. A stream that ended
//! because it was refused or unverified opens again by itself when a new credential generation
//! arrives. A stream that the user or the shell stopped does not.
//!
//! The core ends the stream itself (sign-in required, denial, a new identity, or a terminal
//! error): it drops the consumer, so the bridge refuses later deliveries, and asks the shell
//! to `Close`. A stream that the shell ends without a `Close`, or with `Stopped`, is a terminal
//! error that offers `Retry(Live)`.
//!
//! # The shell's duties
//!
//! 1. Keep each `Open { id, url }` request until its `Close`. Before every dial, allocate a
//!    new socket number, higher than every earlier one of that stream. When the socket opens,
//!    deliver `Opened { socket }` from the `open` event, before any other result of that
//!    socket. A dial that fails or times out has no `open` event: report it as
//!    `Disconnected { socket, code: None }`, with no `Opened`.
//! 2. Deliver each text message as `Text { socket, text }`, and a binary message as
//!    `InvalidReply { socket }`. The browser cannot set `Authorization` on the upgrade; the
//!    bearer goes out in the core's `Authenticate` frame. Never write a frame that the core did
//!    not emit.
//! 3. Report the end of a socket once, from its `close` event, as
//!    `Disconnected { socket, code }`. `code` is the event's code when the peer sent one
//!    (4401, 4403 and others), and `None` for 1005, 1006 and 1015. Never report an end from the
//!    `error` event: it fires before `close`. Never report the reason text.
//! 4. Bound the dial, and the time from `open` to the socket's first `Text`. The core, not
//!    the shell, decides whether that text is a publication (see "The start of a socket").
//!    At the first chance after either deadline, close the socket and report
//!    `Disconnected { socket, code: None }`; ignore its later `close` event.
//! 5. On `Write { id, socket, frames }`, queue the frames on that socket and call `send()` for
//!    each in order, one write after the other. Then resolve the request with `Sent`. `send()`
//!    hands bytes to the browser; it proves no delivery. If `send()` throws or the socket is
//!    not open, stop sending on it and wait a short bound for its `close` event (duty 3); at the
//!    first chance after that bound, report `Disconnected { socket, code: None }`.
//! 6. On `Reconnect { id, socket }`, drop the queue of `socket`, close it if it is still open,
//!    ignore its later events, and resolve with `Sent`. `close()` does not take back bytes
//!    that `send()` accepted. Arm one [`RETRY_MS`] timer for the stream, even if `socket` is
//!    already gone; then dial (duty 1).
//! 7. On `Close { id }`, cancel the timer, the dial, the queues and the callbacks of the
//!    stream, close its socket, and resolve with `Closed`. Deliver nothing more on its `Open`.
//! 8. No timer fires at an exact time. Act on each bound and on the timer at the first chance
//!    after its deadline, and check them again when a suspended tab resumes: a deadline that
//!    passed during the suspension fires at the first chance after the resume.
//! 9. If the shell must stop the stream by itself, deliver `Stopped` once on its `Open`
//!    request. Never deliver `Stopped` for the loss of a socket. Without a WebSocket, deliver
//!    `Unsupported`.
//!
//! Each reducer step emits at most one `Write`, so a shell that keeps one FIFO writer per
//! connection sends the frames in the order that the core decided them.
//!
//! # Home
//!
//! Home reprojects after an accepted board (read or published), an accepted portal event or
//! inbox frame, and a retired connection, whose lanes go stale. A detail frame does not
//! reproject it. An accepted inbox anchors the ages of its items at Home's last clock.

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
    region::{RequestError, ViewError},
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

/// How many reconnects the probes of one credential generation may release before an attempt
/// publishes. Then the stream ends with `Retry(Live)`, which probes again before it opens.
pub const MAX_UNPROVEN_RECONNECTS: u32 = 3;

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
    /// The shell stopped the stream without a `Close`. The core ends it with `Retry(Live)`.
    Stopped,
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
    /// A refusal parked the stream until a board read checks the credential. The error's
    /// action, `Retry(Board)`, replaces that read.
    Verifying(ViewError),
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
    /// The connection was lost: the data shown is kept, and this is why it may be old.
    Stale(RequestError),
    /// No current data: the server published that it cannot observe this lane, or the
    /// connection was lost. The error says which.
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
    /// The credential generation when it opened. A later refresh writes a new
    /// `Authenticate`, so a close may describe this one or a newer one.
    credential: u64,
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

/// What a probe releases when it answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resume {
    /// The refused socket of the current stream reconnects.
    Reconnect(u64),
    /// `Retry(Live)` opens a new stream.
    Open,
}

/// The answer of a board read, for a pending probe. 401 and 403 end the identity instead.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Probed {
    /// 200.
    Accepted,
    /// 5xx, a transport error or an unreadable 200.
    Indeterminate,
}

/// Shared live state that a slice reads. Only this module changes it.
#[derive(Default)]
pub(crate) struct State {
    next_stream: u64,
    stream: Option<Stream>,
    ended: Option<LiveEnd>,
    /// A probe read is pending. It releases what waits for it, if anything still does: `None`
    /// when a newer socket opened meanwhile.
    probe: Option<Option<Resume>>,
    /// Reconnects that probes released for this credential generation since the last
    /// publication.
    unproven: u32,
    pub(crate) publications: Publications,
    pub(crate) selection: Selection,
    pub(crate) conversations: Conversations,
}

impl State {
    pub(crate) fn selection(&self) -> Option<&AgentAddress> {
        self.selection.address.as_ref()
    }

    /// The selected history, once this selection confirmed its session, and unless the agent
    /// has since named another session.
    pub(crate) fn selected_history(&self) -> Option<&History> {
        let address = self.selection.address.as_ref()?;
        self.conversations
            .history(address)
            .filter(|history| self.selection.shows(&history.session))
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
        // A parked socket, or `Retry(Live)`, waits for its probe.
        let connection = match (&self.stream, self.ended, self.probe) {
            (_, _, Some(Some(_))) => LiveConnection::Verifying(messages::verifying()),
            (None, Some(reason), _) => LiveConnection::Ended(messages::live_ended(reason)),
            (None, None, _) => LiveConnection::Closed,
            (Some(stream), _, _) if stream.attempt.is_some() => LiveConnection::Connected,
            (Some(stream), _, _) if stream.lost => LiveConnection::Reconnecting,
            (Some(_), _, _) => LiveConnection::Connecting,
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

/// A read's board, ordered with the live boards by its stamp. Only an accepted board
/// reprojects Home: a late, older read changes nothing.
pub(crate) fn read_board(model: &mut Model, board: BoardView, stamp: ObservationStamp) {
    if model.live.publications.read(board, &stamp) {
        app::home::project(model);
    }
}

/// End the stream and forget the identity's live data. Counters stay, to fence late results.
pub(crate) fn reset(model: &mut Model) -> Command<Effect, Event> {
    let command = close(&mut model.live);
    let live = &mut model.live;
    live.ended = None;
    live.probe = None;
    live.unproven = 0;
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

/// An explicit retry after a terminal error: a new stream. With a token, a probe checks the
/// credential first, and the stream opens after a 200.
pub(crate) fn retry(model: &mut Model) -> Command<Effect, Event> {
    if model.live.ended.take().is_none() {
        return Command::done();
    }
    model.live.unproven = 0;
    if model.session.token().is_none() {
        return open(model).and(render());
    }
    model.live.probe = Some(Some(Resume::Open));
    app::read_board(model).and(render())
}

/// A new credential generation of the same identity. Its reconnect budget is full. A stream
/// that was refused or unverified opens again; an open socket authenticates again.
pub(crate) fn renewed(model: &mut Model) -> Command<Effect, Event> {
    model.live.unproven = 0;
    if matches!(
        model.live.ended,
        Some(LiveEnd::Refused | LiveEnd::Unverified | LiveEnd::Unpublished)
    ) {
        model.live.ended = None;
        return open(model);
    }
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

/// A board read answered without asking for sign-in or denying: it settles a pending probe
/// and releases what waited for it.
pub(crate) fn probed(model: &mut Model, answer: Probed) -> Command<Effect, Event> {
    let live = &mut model.live;
    let Some(resume) = live.probe.take() else {
        return Command::done();
    };
    match (resume, answer) {
        (None, _) => Command::done(),
        (Some(Resume::Reconnect(socket)), _) => {
            let Some(id) = live.stream.as_ref().map(|stream| stream.id) else {
                return Command::done();
            };
            // The credential's budget is spent: stop, with a retry that probes again.
            if live.unproven >= MAX_UNPROVEN_RECONNECTS {
                return end(model, LiveEnd::Refused);
            }
            live.unproven = live.unproven.saturating_add(1);
            reconnect(id, socket)
        }
        (Some(Resume::Open), Probed::Accepted) => open(model),
        (Some(Resume::Open), Probed::Indeterminate) => {
            live.ended = Some(LiveEnd::Unverified);
            Command::done()
        }
    }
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
        LiveResult::Stopped => end(model, LiveEnd::Stopped),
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
    // A pending probe still settles, but the socket that it would release is gone.
    if let Some(resume) = &mut live.probe {
        *resume = None;
    }
    // A newer connection without a reported loss retires the old one first.
    let retired = stream.attempt.is_some();
    if retired {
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
        credential: model.session.credential(),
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
    if retired {
        app::home::project(model);
    }
    credentials.and(render())
}

fn disconnected(model: &mut Model, socket: u64, code: Option<u16>) -> Command<Effect, Event> {
    let current = model.session.credential();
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
    // A dial that failed, or a socket that never published, proves nothing.
    let proven = attempt.is_some_and(|attempt| attempt.published);
    // A close code describes the current credential only if the socket opened with it. A
    // refresh on that socket may have raced the close of an older credential.
    let current = attempt.is_some_and(|attempt| attempt.credential == current);
    stream.last_socket = Some(stream.last_socket.map_or(socket, |last| last.max(socket)));
    let id = stream.id;
    retire(live);
    app::home::project(model);
    match code {
        Some(CLOSE_FORBIDDEN) if current => app::deny(model),
        Some(CLOSE_FORBIDDEN | CLOSE_UNAUTHENTICATED) => refused(model, socket),
        _ if silent_refusal => refused(model, socket),
        _ if proven => reconnect(id, socket).and(render()),
        _ => unproven(model, id, socket),
    }
}

/// A start of `socket` failed before its first publication, and no probe accounts for it:
/// charge it to the credential generation's budget, with or without a token. When the budget
/// is spent, the stream ends with `Retry(Live)`.
fn unproven(model: &mut Model, stream: u64, socket: u64) -> Command<Effect, Event> {
    if model.live.unproven >= MAX_UNPROVEN_RECONNECTS {
        return end(model, LiveEnd::Unpublished);
    }
    model.live.unproven = model.live.unproven.saturating_add(1);
    reconnect(stream, socket).and(render())
}

/// The gateway may have refused the credential: park the socket and probe the current
/// credential, even one that an earlier probe accepted, since it may have expired since. The
/// answer decides (`probed`).
fn refused(model: &mut Model, socket: u64) -> Command<Effect, Event> {
    if model.live.stream.is_none() {
        return Command::done();
    }
    model.live.probe = Some(Some(Resume::Reconnect(socket)));
    // A pending read was sent with the current credential: it is the probe.
    app::read_board(model).and(render())
}

/// A frame that this client rejects: retire the connection and connect again. Before the
/// socket's first publication, the reconnect is charged to the budget.
fn reject(model: &mut Model, socket: u64) -> Command<Effect, Event> {
    let Some(stream) = &model.live.stream else {
        return Command::done();
    };
    let id = stream.id;
    let proven = stream
        .attempt
        .as_ref()
        .is_some_and(|attempt| attempt.published);
    retire(&mut model.live);
    app::home::project(model);
    if proven {
        reconnect(id, socket).and(render())
    } else {
        unproven(model, id, socket)
    }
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
    live.publications.lost(&messages::connection_lost());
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
    let mut publication = true;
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
            if result.is_ok() {
                model.home.inbox_received();
            }
            live.publications.inbox(result);
        }
        // Detail answers a selection, which goes out only after a publication: before one,
        // this text did not start the socket.
        _ if !attempt.published => return reject(model, socket),
        detail => {
            publication = false;
            // The inbox follows the selected agent's events in order, before they apply.
            if let ServerFrame::Agent { id, event } = &detail
                && *id == live.selection.id
                && let Some(address) = &live.selection.address
            {
                let changed = live
                    .selection
                    .session
                    .as_ref()
                    .is_some_and(|session| *session != event.session);
                model.inbox.agent_event(address, event, changed);
            }
            match &detail {
                ServerFrame::Agent { id, .. } if *id == live.selection.id => {
                    model.thread.agent_frame = model.thread.agent_frame.wrapping_add(1)
                }
                ServerFrame::Conversation { id, .. } if *id == live.selection.id => {
                    model.thread.history_frame = model.thread.history_frame.wrapping_add(1)
                }
                ServerFrame::Activity { id, view } if *id == live.selection.id => {
                    if let Some(address) = &live.selection.address {
                        model.thread.activity_frame(
                            *id,
                            Some(view),
                            &address.pane,
                            live.selection.session.as_ref(),
                        );
                    }
                }
                ServerFrame::ActivityUnavailable { id } if *id == live.selection.id => {
                    model.thread.activity_frame(*id, None, "", None)
                }
                _ => {}
            }
            live.selection.receive(detail, &mut live.conversations);
        }
    }
    // A publication proves the credential on this socket: the budget is full again.
    if attempt.published {
        live.unproven = 0;
    }
    if board {
        app::show_board(model);
    }
    if publication {
        app::home::project(model);
    }
    // The first publication of the attempt releases the selection; a history that needed a
    // reset moved it to a fresh ID. Either way the latest selection goes out once.
    send_selection(&mut model.live).and(render())
}

/// End the stream with an error that it does not retry by itself.
fn end(model: &mut Model, reason: LiveEnd) -> Command<Effect, Event> {
    // A pending probe still settles, but nothing waits for it any more.
    if let Some(resume) = &mut model.live.probe {
        *resume = None;
    }
    retire(&mut model.live);
    let command = close(&mut model.live);
    model.live.ended = Some(reason);
    app::home::project(model);
    command.and(render())
}

#[cfg(test)]
mod tests;
