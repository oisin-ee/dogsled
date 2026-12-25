//! A read-only duplex SSH session. The service owns admission and shared follows; the
//! remote command serves them from its local observation socket, not from native state.

#[cfg(test)]
pub(crate) mod fixture;
mod patch;
#[cfg(test)]
mod tests;

use super::{details, ipc, pages, peers};
use crate::drop::Checked;
use crate::error::{Error, Result};
use crate::hosts::Host;
use crate::ledger::Ledger;
use crate::web::agents::{PeerOperation, PeerReply};
use crate::web::producer::Interactive;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read as _, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::{net::UnixStream, process::CommandExt as _};
use std::process::{Child, Command};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

const VERSION: u32 = 1;
const CAPABILITIES: [&str; 7] = [
    "export", "read", "follow", "metrics", "history", "asks", PATCH,
];
/// The peer sends each export after the first as a patch on the one before it.
const PATCH: &str = "export_patch";
const IN_FLIGHT: usize = 16;
const FOLLOW_QUEUE: usize = 4;
const START_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const READ_TIMEOUT: Duration = Duration::from_secs(10);
// Paging adds structural operations to the largest allowed detail or host export.
pub(super) const MESSAGE_LIMIT: usize = 2 * crate::shell::OUTPUT_LIMIT;
const OVERFLOW: &str = "peer follow queue is full";
/// How much of the child's stderr is kept to explain its exit.
const STDERR_PREFIX: usize = 8192;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.into())
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    version: u32,
    capabilities: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stream {
    Detail,
    Activity,
}

impl Stream {
    const fn name(self) -> &'static str {
        match self {
            Self::Detail => "agent detail",
            Self::Activity => "activity",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Route {
    Read {
        pane: String,
        operation: PeerOperation,
    },
    Follow {
        pane: String,
        stream: Stream,
    },
}

fn read_name(operation: &PeerOperation) -> Option<&'static str> {
    Some(match operation {
        PeerOperation::Conversation => "conversation",
        PeerOperation::Screen => "screen",
        PeerOperation::Files => "files",
        PeerOperation::Activity => "activity",
        PeerOperation::Settings => "settings",
        PeerOperation::Inbox => "inbox",
        PeerOperation::Metrics(_) => "metrics",
        PeerOperation::History(_) => "history",
        PeerOperation::Interactive(operation) => match operation {
            Interactive::Ask(command) if command.is_read() => "asks",
            Interactive::Attachment { .. } => "attachment",
            _ => return None,
        },
        _ => return None,
    })
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Export {
        after: peers::Request,
        /// Asked only of a peer that offers `PATCH`; an older one refuses the field.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        patch: bool,
    },
    Read {
        id: u64,
        pane: String,
        operation: PeerOperation,
    },
    Follow {
        id: u64,
        pane: String,
        stream: Stream,
    },
    Cancel {
        id: u64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Message {
    Export {
        value: peers::Export,
    },
    /// The next export, as a change to the last export on this channel.
    Patch {
        patch: patch::Patch,
    },
    Reply {
        id: u64,
        status: u16,
        body: serde_json::Value,
    },
    Item {
        id: u64,
        value: PeerReply,
    },
    End {
        id: u64,
        error: String,
    },
}

fn read<T: DeserializeOwned>(input: &mut impl BufRead) -> Result<T> {
    let mut bounded = input.take(MESSAGE_LIMIT as u64);
    let value = pages::read(&mut bounded, ipc::MAX_FRAME_BYTES)?;
    Ok(serde_json::from_value(value)?)
}

fn write(output: &mut impl Write, message: &impl Serialize) -> Result<()> {
    for page in pages::frames(&serde_json::to_value(message)?, ipc::MAX_FRAME_BYTES)? {
        output.write_all(&page)?;
    }
    output.flush()?;
    Ok(())
}

fn reply_fits(reply: &PeerReply, limit: usize) -> bool {
    // Count serialized bytes without allocating another copy of the body.
    struct Count(usize);
    impl Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_sub(bytes.len())
                .ok_or_else(|| std::io::Error::other("peer reply exceeds its content bound"))?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    serde_json::to_writer(Count(limit), reply).is_ok()
}

fn read_limit(operation: &PeerOperation) -> usize {
    match operation {
        PeerOperation::Interactive(_) => crate::web::producer::INTERACTIVE_LIMIT,
        PeerOperation::Activity => super::live_activity::MAX_FRAME,
        PeerOperation::History(_) => super::history::EXACT_LIMIT_BYTES + ipc::MAX_FRAME_BYTES,
        _ => details::CODEC.wire_limit(),
    }
}

fn follow_limit(stream: Stream) -> usize {
    match stream {
        Stream::Detail => details::CODEC.wire_limit(),
        Stream::Activity => super::live_activity::MAX_FRAME,
    }
}

// The remote writer takes one complete message at a time. A changed export goes first,
// but every reply or follow that queued behind an export gets one turn before the next
// export. On a slow link a new export is often ready as soon as the last one is written,
// and a read waiting behind it would otherwise time out. The other queues drain in
// arrival order. A full follow closes only that stream; nothing waits for capacity while
// holding the session lock.
#[derive(Default)]
struct Outbox {
    state: Mutex<Output>,
    ready: Condvar,
}

#[derive(Default)]
struct Output {
    closed: bool,
    export: Option<peers::Export>,
    export_source: Option<Arc<Lease>>,
    /// The receiver takes exports as patches.
    patch: bool,
    /// The last message taken was an export.
    exported: bool,
    /// Turns that queued messages get before the next export.
    owed: usize,
    slots: HashMap<u64, Slot>,
    order: VecDeque<u64>,
    refusals: VecDeque<Message>,
}

#[derive(Default)]
struct Lease {
    stop: CancellationToken,
    socket: Mutex<Option<UnixStream>>,
}

impl Lease {
    fn attach(&self, socket: &UnixStream) -> Result<()> {
        let mut owned = lock(&self.socket);
        if self.stop.is_cancelled() {
            return Err(invalid("peer request cancelled"));
        }
        *owned = Some(socket.try_clone()?);
        Ok(())
    }

    fn cancel(&self) {
        self.stop.cancel();
        if let Some(socket) = lock(&self.socket).take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

struct Slot {
    lease: Arc<Lease>,
    queue: VecDeque<Message>,
    terminal: bool,
}

impl Outbox {
    fn open(&self, id: u64) -> Option<Arc<Lease>> {
        let mut state = lock(&self.state);
        if state.closed || state.slots.contains_key(&id) {
            state.closed = true;
            self.ready.notify_all();
            return None;
        }
        if state.slots.len() >= IN_FLIGHT {
            if state.refusals.len() >= IN_FLIGHT {
                state.closed = true;
            } else {
                state.refusals.push_back(Message::End {
                    id,
                    error: "too many peer requests".into(),
                });
            }
            self.ready.notify_one();
            return None;
        }
        let lease = Arc::new(Lease::default());
        state.slots.insert(
            id,
            Slot {
                lease: lease.clone(),
                queue: VecDeque::new(),
                terminal: false,
            },
        );
        Some(lease)
    }

    fn export_source(&self, patch: bool) -> Arc<Lease> {
        let mut state = lock(&self.state);
        let lease = Arc::new(Lease::default());
        state.export = None;
        state.patch = patch;
        if let Some(previous) = state.export_source.replace(lease.clone()) {
            previous.cancel();
        }
        lease
    }

    fn export(&self, lease: &Arc<Lease>, value: peers::Export) {
        let mut state = lock(&self.state);
        if state
            .export_source
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, lease))
        {
            state.export = Some(value);
            self.ready.notify_one();
        }
    }

    fn send(&self, id: u64, lease: &Arc<Lease>, item: Message, terminal: bool) {
        let mut state = lock(&self.state);
        let Some(slot) = state.slots.get_mut(&id) else {
            return;
        };
        if slot.terminal || !Arc::ptr_eq(&slot.lease, lease) {
            return;
        }
        let empty = slot.queue.is_empty();
        if slot.queue.len() >= FOLLOW_QUEUE {
            slot.lease.cancel();
            slot.queue.clear();
            slot.queue.push_back(Message::End {
                id,
                error: OVERFLOW.into(),
            });
            slot.terminal = true;
        } else {
            slot.queue.push_back(item);
            slot.terminal = terminal;
        }
        if empty {
            state.order.push_back(id);
        }
        self.ready.notify_one();
    }

    fn cancel(&self, id: u64) {
        let mut state = lock(&self.state);
        if let Some(slot) = state.slots.remove(&id) {
            slot.lease.cancel();
            state.order.retain(|queued| *queued != id);
        }
    }

    fn close(&self) {
        let mut state = lock(&self.state);
        state.closed = true;
        if let Some(lease) = state.export_source.take() {
            lease.cancel();
        }
        for slot in state.slots.values() {
            slot.lease.cancel();
        }
        self.ready.notify_all();
    }

    fn next(&self) -> Option<Message> {
        let mut state = lock(&self.state);
        loop {
            if state.closed {
                return None;
            }
            let queued = state.order.len() + state.refusals.len();
            if queued == 0 {
                state.owed = 0;
            } else if state.exported {
                state.exported = false;
                state.owed = queued;
            }
            if state.owed == 0
                && let Some(value) = state.export.take()
            {
                state.exported = true;
                return Some(Message::Export { value });
            }
            state.owed = state.owed.saturating_sub(1);
            if let Some(id) = state.order.pop_front() {
                let slot = state.slots.get_mut(&id)?;
                let item = slot.queue.pop_front()?;
                if !slot.queue.is_empty() {
                    state.order.push_back(id);
                } else if slot.terminal {
                    state.slots.remove(&id);
                }
                return Some(item);
            }
            if let Some(item) = state.refusals.pop_front() {
                return Some(item);
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

pub(crate) fn serve(ledger: &Ledger) -> Result<()> {
    serve_to(ledger, std::io::stdout().lock())
}

pub(super) fn serve_to(ledger: &Ledger, mut output: impl Write) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let outbox = Arc::new(Outbox::default());
    write(
        &mut output,
        &Hello {
            version: VERSION,
            capabilities: CAPABILITIES.map(str::to_owned).into(),
        },
    )?;
    let receiver = outbox.clone();
    let ledger = ledger.clone();
    thread::spawn(move || {
        let mut input = BufReader::new(std::io::stdin().lock());
        let jobs = Arc::new(tokio::sync::Semaphore::new(IN_FLIGHT));
        while let Ok(request) = read(&mut input) {
            receive_request(request, &ledger, &receiver, &runtime, &jobs);
            if lock(&receiver.state).closed {
                break;
            }
        }
        receiver.close();
        // Cancelled reads can still be unwinding local IPC; do not delay process exit.
        runtime.shutdown_background();
    });
    let result = (|| {
        let mut sent = None;
        while let Some(message) = outbox.next() {
            let message = match message {
                Message::Export { value } if lock(&outbox.state).patch => {
                    patched(&mut sent, value)?
                }
                message => message,
            };
            write(&mut output, &message)?;
        }
        Ok(())
    })();
    outbox.close();
    result
}

/// The export as a patch on `sent`, the last export written, when that is smaller.
fn patched(sent: &mut Option<serde_json::Value>, export: peers::Export) -> Result<Message> {
    let next = serde_json::to_value(&export)?;
    let message = match sent.as_ref().map(|base| patch::between(base, &next)) {
        Some(patch) if patch::size(&patch) < patch::size(&next) => Message::Patch { patch },
        _ => Message::Export { value: export },
    };
    *sent = Some(next);
    Ok(message)
}

fn receive_request(
    request: Request,
    ledger: &Ledger,
    outbox: &Arc<Outbox>,
    runtime: &tokio::runtime::Runtime,
    jobs: &Arc<tokio::sync::Semaphore>,
) {
    match request {
        Request::Export { after, patch } => {
            let lease = outbox.export_source(patch);
            let client = ipc::Client::at(&ledger.dir);
            let outbox = outbox.clone();
            runtime.spawn_blocking(move || {
                let result = (|| -> Result<()> {
                    let socket = client.export_stream(after)?;
                    lease.attach(&socket)?;
                    socket.set_read_timeout(None)?;
                    let mut reader = BufReader::new(socket);
                    loop {
                        outbox.export(&lease, ipc::read_paged(&mut reader)?);
                    }
                })();
                if result.is_err() && !lease.stop.is_cancelled() {
                    outbox.close();
                }
            });
        }
        Request::Read {
            id,
            pane,
            operation,
        } => {
            read_remote(id, pane, operation, ledger, outbox, runtime, jobs);
        }
        Request::Follow { id, pane, stream } => {
            let Some(lease) = outbox.open(id) else {
                return;
            };
            let client = ipc::Client::at(&ledger.dir);
            let outbox = outbox.clone();
            runtime.spawn_blocking(move || {
                let result = follow_remote(&client, &pane, stream, &lease, |value| {
                    outbox.send(id, &lease, Message::Item { id, value }, false);
                });
                if result.is_err() {
                    outbox.send(
                        id,
                        &lease,
                        Message::End {
                            id,
                            error: "peer follow unavailable".into(),
                        },
                        true,
                    );
                }
            });
        }
        Request::Cancel { id } => outbox.cancel(id),
    }
}

fn read_remote(
    id: u64,
    pane: String,
    operation: PeerOperation,
    ledger: &Ledger,
    outbox: &Arc<Outbox>,
    runtime: &tokio::runtime::Runtime,
    jobs: &Arc<tokio::sync::Semaphore>,
) {
    let Some(lease) = outbox.open(id) else {
        return;
    };
    if read_name(&operation).is_none() {
        outbox.send(
            id,
            &lease,
            Message::End {
                id,
                error: "peer operation is not a read".into(),
            },
            true,
        );
        return;
    }
    let Ok(permit) = jobs.clone().try_acquire_owned() else {
        outbox.send(
            id,
            &lease,
            Message::End {
                id,
                error: "too many peer requests".into(),
            },
            true,
        );
        return;
    };
    let limit = read_limit(&operation);
    let state = crate::web::AppState::new(
        tokio::sync::watch::channel(crate::web::PortalState::default()).1,
        7465,
        None,
        crate::web::guard::Token::new(String::new()),
        ledger.clone(),
    );
    let outbox = outbox.clone();
    runtime.spawn_blocking(move || {
        let _permit = permit;
        if lease.stop.is_cancelled() {
            return;
        }
        let runtime = tokio::runtime::Handle::current();
        // A cancelled request loses its slot immediately. Its permit bounds local
        // IPC work until the read completes or its local deadline elapses.
        let result = runtime.block_on(crate::web::agents::peer_read(state, pane, operation));
        let message = match result {
            Ok(reply) if reply_fits(&reply, limit) => Message::Reply {
                id,
                status: reply.status,
                body: reply.body,
            },
            Ok(_) => Message::End {
                id,
                error: "peer reply exceeds its content bound".into(),
            },
            Err(_) => Message::End {
                id,
                error: "peer read unavailable".into(),
            },
        };
        outbox.send(id, &lease, message, true);
    });
}

fn follow_remote(
    client: &ipc::Client,
    pane: &str,
    stream: Stream,
    lease: &Lease,
    publish: impl Fn(PeerReply),
) -> Result<()> {
    let socket = client.follow_socket(pane, stream)?;
    lease.attach(&socket)?;
    let mut reader = BufReader::new(socket);
    let mut previous = None;
    while !lease.stop.is_cancelled() {
        let reply = match stream {
            Stream::Detail => {
                let frame = ipc::read_value::<details::DetailFrame>(&mut reader)?;
                let mut reply = crate::web::agents::event_reply(&frame, pane)?;
                if reply.status == 200 {
                    reply.body["epoch"] = frame.epoch.into();
                }
                reply
            }
            Stream::Activity => {
                let view = ipc::read_activity(&mut reader)
                    .map_err(|_| invalid("peer activity unavailable"))?;
                PeerReply {
                    status: 200,
                    body: serde_json::to_value(view)?,
                }
            }
        };
        if !reply_fits(&reply, follow_limit(stream)) {
            return Err(invalid("peer follow item exceeds its content bound"));
        }
        if previous.as_ref() != Some(&reply.body) {
            previous = Some(reply.body.clone());
            publish(reply);
        }
        reader.get_ref().set_read_timeout(None)?;
    }
    Ok(())
}
// Origin: a registry is shared only by this service's observation socket and workers.
#[derive(Clone, Default)]
pub(crate) struct Registry(Arc<Mutex<HashMap<String, (String, Connection)>>>);

impl std::fmt::Debug for Registry {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Registry")
            .field("hosts", &lock(&self.0).len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub(super) enum Connection {
    Unavailable,
    Older,
    Ready(Arc<Link>),
}

#[derive(Debug, Clone, Copy)]
enum Cause {
    Invalid,
    Unavailable,
    Unsupported,
    Timeout,
    Overflow,
    Refused,
}

#[derive(Debug, Clone)]
pub(super) struct Problem {
    cause: Cause,
    message: String,
}

impl Problem {
    fn new(cause: Cause, message: impl Into<String>) -> Self {
        Self {
            cause,
            message: message.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        match self.cause {
            Cause::Invalid => "invalid",
            Cause::Unavailable => "unavailable",
            Cause::Unsupported => "unsupported",
            Cause::Timeout => "timeout",
            Cause::Overflow => "slow_consumer",
            Cause::Refused => "refused",
        }
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.message.fmt(out)
    }
}

type Routed<T> = std::result::Result<T, Problem>;

impl Registry {
    pub(super) fn set(&self, host: &Host, connection: Connection) {
        lock(&self.0).insert(host.id.clone(), (host.label.clone(), connection));
    }

    pub(super) fn remove(&self, host: &Host) {
        lock(&self.0).remove(&host.id);
    }

    fn find(&self, host: &str, what: &str, capability: &str) -> Routed<Arc<Link>> {
        let entries = lock(&self.0);
        let entry = entries
            .get(host)
            .or_else(|| entries.values().find(|(label, _)| label == host));
        match entry {
            Some((_, Connection::Ready(link))) if link.supports(capability) => Ok(link.clone()),
            Some((label, Connection::Older | Connection::Ready(_))) => Err(Problem::new(
                Cause::Unsupported,
                format!("{label} runs an older dogsled; upgrade it to read {what}"),
            )),
            _ => Err(Problem::new(
                Cause::Unavailable,
                format!("host {host}: peer {what} unavailable"),
            )),
        }
    }

    pub(super) async fn read(
        &self,
        host: &str,
        pane: String,
        operation: PeerOperation,
    ) -> Routed<PeerReply> {
        let name = read_name(&operation)
            .ok_or_else(|| Problem::new(Cause::Invalid, "peer operation is not a read"))?;
        // Older channels cannot decode read variants that they do not advertise.
        let capability = match &operation {
            PeerOperation::Metrics(_)
            | PeerOperation::History(_)
            | PeerOperation::Interactive(Interactive::Ask(_)) => name,
            _ => "read",
        };
        let link = self.find(host, name, capability)?;
        link.read(pane, operation).await
    }

    pub(super) fn follow(&self, host: &str, pane: String, stream: Stream) -> Routed<Follow> {
        self.find(host, stream.name(), "follow")?
            .follow(pane, stream)
    }
}

#[derive(Clone)]
struct Timed {
    reply: Arc<PeerReply>,
    received: Instant,
}

impl Timed {
    fn new(reply: PeerReply) -> Self {
        Self {
            reply: Arc::new(reply),
            received: Instant::now(),
        }
    }

    fn read(&self, activity: bool) -> PeerReply {
        let mut reply = (*self.reply).clone();
        if activity {
            age_activity(&mut reply, self.received.elapsed());
        }
        reply
    }
}

fn age_activity(reply: &mut PeerReply, elapsed: Duration) {
    if let Some(value) = reply.body.pointer_mut("/detail/valid_for_ms")
        && let Some(ms) = value.as_u64()
    {
        *value = ms
            .saturating_sub(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
            .into();
    }
}

type FollowKey = (String, Stream);
struct Fanout {
    key: FollowKey,
    tx: broadcast::Sender<Timed>,
    end: Arc<Mutex<Option<Problem>>>,
    latest: Option<Timed>,
    subscribers: usize,
}

enum Pending {
    Read {
        limit: usize,
        tx: oneshot::Sender<Routed<PeerReply>>,
    },
    Follow(Fanout),
}

#[derive(Default)]
struct LinkState {
    next: u64,
    requests: HashMap<u64, Pending>,
    follows: HashMap<FollowKey, u64>,
    latest_export: Option<peers::Export>,
}

pub(super) struct Link {
    tx: mpsc::Sender<Request>,
    stop: CancellationToken,
    wake: Thread,
    hello: Hello,
    label: String,
    state: Mutex<LinkState>,
    /// The last export received, which the next patch changes. Only the reader thread uses it.
    base: Mutex<Option<serde_json::Value>>,
    /// When the peer last sent any bytes.
    received: Arc<Mutex<Instant>>,
}

impl Link {
    fn supports(&self, capability: &str) -> bool {
        self.hello
            .capabilities
            .iter()
            .any(|name| name == capability)
    }

    fn send(&self, request: Request) -> Routed<()> {
        if !self.stop.is_cancelled() && self.tx.try_send(request).is_ok() {
            Ok(())
        } else {
            self.stop.cancel();
            self.wake.unpark();
            Err(self.problem(Cause::Unavailable, "peer channel unavailable"))
        }
    }

    fn problem(&self, cause: Cause, message: &str) -> Problem {
        Problem::new(cause, format!("host {}: {message}", self.label))
    }

    fn reserve(&self, state: &mut LinkState) -> Routed<u64> {
        if self.stop.is_cancelled() {
            return Err(self.problem(Cause::Unavailable, "peer channel unavailable"));
        }
        if state.requests.len() >= IN_FLIGHT {
            return Err(self.problem(Cause::Refused, "too many peer requests"));
        }
        state.next += 1;
        Ok(state.next)
    }

    async fn read(self: &Arc<Self>, pane: String, operation: PeerOperation) -> Routed<PeerReply> {
        let started = Instant::now();
        let activity = matches!(operation, PeerOperation::Activity);
        let (tx, rx) = oneshot::channel();
        let id = {
            let mut state = lock(&self.state);
            let id = self.reserve(&mut state)?;
            self.send(Request::Read {
                id,
                pane,
                operation: operation.clone(),
            })?;
            state.requests.insert(
                id,
                Pending::Read {
                    limit: read_limit(&operation),
                    tx,
                },
            );
            id
        };
        let _cancel = Ticket {
            link: self.clone(),
            id,
        };
        let mut reply = tokio::select! {
            result = tokio::time::timeout(READ_TIMEOUT, rx) => match result {
                Ok(Ok(result)) => result?,
                Ok(Err(_)) => return Err(self.problem(Cause::Unavailable, "peer channel unavailable")),
                Err(_) => return Err(self.problem(Cause::Timeout, "peer read timed out")),
            },
            () = self.stop.cancelled() => return Err(self.problem(Cause::Unavailable, "peer channel unavailable")),
        };
        if activity {
            age_activity(&mut reply, started.elapsed());
        }
        Ok(reply)
    }

    fn follow(self: &Arc<Self>, pane: String, stream: Stream) -> Routed<Follow> {
        let key = (pane, stream);
        let mut state = lock(&self.state);
        if self.stop.is_cancelled() {
            return Err(self.problem(Cause::Unavailable, "peer channel unavailable"));
        }
        if let Some(id) = state.follows.get(&key).copied()
            && let Some(Pending::Follow(group)) = state.requests.get_mut(&id)
        {
            group.subscribers += 1;
            return Ok(Follow::new(self, id, group));
        }
        let id = self.reserve(&mut state)?;
        let (tx, _) = broadcast::channel(FOLLOW_QUEUE);
        let group = Fanout {
            key: key.clone(),
            tx,
            end: Arc::default(),
            latest: None,
            subscribers: 1,
        };
        self.send(Request::Follow {
            id,
            pane: key.0.clone(),
            stream,
        })?;
        let follow = Follow::new(self, id, &group);
        state.follows.insert(key, id);
        state.requests.insert(id, Pending::Follow(group));
        Ok(follow)
    }

    fn remove(state: &mut LinkState, id: u64) -> Option<Pending> {
        let request = state.requests.remove(&id)?;
        if let Pending::Follow(group) = &request {
            state.follows.remove(&group.key);
        }
        Some(request)
    }

    fn receive(&self, message: Message) -> Result<()> {
        match message {
            Message::Export { value } => {
                if self.supports(PATCH) {
                    *lock(&self.base) = Some(serde_json::to_value(&value)?);
                }
                lock(&self.state).latest_export = Some(value);
                self.wake.unpark();
            }
            Message::Patch { patch } => {
                let mut base = lock(&self.base);
                let previous = base
                    .take()
                    .ok_or_else(|| invalid("peer export patch without an export"))?;
                let next = patch::apply(previous, patch)?;
                let value = peers::Export::deserialize(&next)?;
                *base = Some(next);
                drop(base);
                lock(&self.state).latest_export = Some(value);
                self.wake.unpark();
            }
            Message::Reply { id, status, body } => {
                let pending = Self::remove(&mut lock(&self.state), id);
                match pending {
                    Some(Pending::Read { limit, tx }) => {
                        let reply = PeerReply { status, body };
                        if !(100..=599).contains(&status) || !reply_fits(&reply, limit) {
                            return Err(invalid("invalid peer reply"));
                        }
                        let _ = tx.send(Ok(reply));
                    }
                    Some(Pending::Follow(_)) => return Err(invalid("unexpected peer reply")),
                    None => (), // A locally cancelled request can race a reply.
                }
            }
            Message::Item { id, value } => {
                let stream = match lock(&self.state).requests.get(&id) {
                    Some(Pending::Follow(group)) => group.key.1,
                    Some(Pending::Read { .. }) => {
                        return Err(invalid("unexpected peer follow item"));
                    }
                    None => return Ok(()),
                };
                if !(100..=599).contains(&value.status) || !reply_fits(&value, follow_limit(stream))
                {
                    return Err(invalid("invalid peer follow item"));
                }
                if let Some(Pending::Follow(group)) = lock(&self.state).requests.get_mut(&id) {
                    let item = Timed::new(value);
                    group.latest = Some(item.clone());
                    let _ = group.tx.send(item);
                }
            }
            Message::End { id, error } => {
                let problem = match error.as_str() {
                    OVERFLOW => self.problem(Cause::Overflow, OVERFLOW),
                    "too many peer requests" => {
                        self.problem(Cause::Refused, "too many peer requests")
                    }
                    _ => self.problem(Cause::Unavailable, "peer request ended"),
                };
                match Self::remove(&mut lock(&self.state), id) {
                    Some(Pending::Read { tx, .. }) => {
                        let _ = tx.send(Err(problem));
                    }
                    Some(Pending::Follow(group)) => *lock(&group.end) = Some(problem),
                    None => (),
                }
            }
        }
        Ok(())
    }
}

struct Ticket {
    link: Arc<Link>,
    id: u64,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let mut state = lock(&self.link.state);
        if let Some(Pending::Follow(group)) = state.requests.get_mut(&self.id) {
            group.subscribers -= 1;
            if group.subscribers != 0 {
                return;
            }
        }
        if Link::remove(&mut state, self.id).is_some() && !self.link.stop.is_cancelled() {
            let _ = self.link.send(Request::Cancel { id: self.id });
        }
    }
}

pub(super) struct Follow {
    ticket: Ticket,
    initial: Option<Timed>,
    rx: broadcast::Receiver<Timed>,
    end: Arc<Mutex<Option<Problem>>>,
    stream: Stream,
}

impl Follow {
    fn new(link: &Arc<Link>, id: u64, group: &Fanout) -> Self {
        Self {
            ticket: Ticket {
                link: link.clone(),
                id,
            },
            initial: group.latest.clone(),
            rx: group.tx.subscribe(),
            end: group.end.clone(),
            stream: group.key.1,
        }
    }

    pub async fn next(&mut self) -> Routed<PeerReply> {
        let link = &self.ticket.link;
        if link.stop.is_cancelled() {
            return Err(link.problem(Cause::Unavailable, "peer channel unavailable"));
        }
        let item = if let Some(initial) = self.initial.take() {
            initial
        } else {
            tokio::select! {
                result = self.rx.recv() => match result {
                    Ok(item) => item,
                    Err(broadcast::error::RecvError::Lagged(_)) => return Err(link.problem(Cause::Overflow, OVERFLOW)),
                    Err(broadcast::error::RecvError::Closed) => return Err(lock(&self.end).clone().unwrap_or_else(|| link.problem(Cause::Unavailable, "peer follow ended"))),
                },
                () = link.stop.cancelled() => return Err(link.problem(Cause::Unavailable, "peer channel unavailable")),
            }
        };
        Ok(item.read(self.stream == Stream::Activity))
    }
}

pub(super) enum Start {
    Ready(Box<Session>),
    Older,
}

pub(super) struct Session {
    process: Process,
    pub link: Arc<Link>,
    input: Option<JoinHandle<()>>,
    output: Option<JoinHandle<()>>,
    interests: Option<Vec<Checked>>,
}

impl Session {
    pub fn start(host: &Host, mut command: Command) -> Result<Start> {
        let ssh = (command.get_program() == "ssh").then(|| {
            command
                .get_args()
                .map(|s| s.to_string_lossy().into_owned())
                .collect()
        });
        let (stop, stopped) = UnixStream::pair()?;
        let stopped = Arc::new(stopped);
        // Pipes, like any other child's stdio: Linux cannot reopen a socket by path, so a
        // child that writes to `/dev/stderr` would fail.
        let (child_input, input) = std::io::pipe()?;
        let (output, child_output) = std::io::pipe()?;
        let (errors, child_errors) = std::io::pipe()?;
        let mut input = Held::new(input, &stopped, 0)?;
        let received = Arc::new(Mutex::new(Instant::now()));
        let mut output = BufReader::new(Progress {
            inner: Held::new(output, &stopped, 0)?,
            received: received.clone(),
        });
        let errors = Held::new(errors, &stopped, STDERR_PREFIX)?;
        let child = command
            .stdin(child_input)
            .stdout(child_output)
            .stderr(child_errors)
            .process_group(0)
            .spawn();
        // The command owns the child's ends; only the child may keep them open.
        drop(command);
        let mut process = Process::new(child?, errors, stop, ssh);
        let (hello_tx, hello_rx) = std::sync::mpsc::sync_channel(1);
        let (link_tx, link_rx) = std::sync::mpsc::sync_channel::<Arc<Link>>(1);
        let reader = thread::spawn(move || {
            let hello = pages::frame(&mut output, ipc::MAX_FRAME_BYTES)
                .and_then(|bytes| Ok(serde_json::from_slice::<Hello>(&bytes)?));
            if hello_tx.send(hello).is_err() {
                return;
            }
            let Ok(link) = link_rx.recv() else {
                return;
            };
            while let Ok(message) = read(&mut output) {
                if link.receive(message).is_err() {
                    break;
                }
            }
            link.stop.cancel();
            link.wake.unpark();
        });
        let hello = match hello_rx.recv_timeout(START_TIMEOUT) {
            Ok(Ok(hello)) => hello,
            Ok(Err(_)) => {
                drop(link_tx);
                let started = process.without_hello(&host.label);
                process.stop();
                let _ = reader.join();
                return started;
            }
            Err(_) => {
                drop(link_tx);
                process.stop();
                let _ = reader.join();
                return Err(Error::Deadline("peer channel handshake timed out".into()));
            }
        };
        if hello.version != VERSION || !hello.capabilities.iter().any(|name| name == "export") {
            drop(link_tx);
            process.stop();
            let _ = reader.join();
            return Err(invalid("unsupported peer channel protocol"));
        }
        let (tx, mut rx) = mpsc::channel(IN_FLIGHT * 2);
        let link = Arc::new(Link {
            tx,
            stop: CancellationToken::new(),
            wake: thread::current(),
            hello,
            label: host.label.clone(),
            state: Mutex::default(),
            base: Mutex::default(),
            received,
        });
        link_tx
            .send(link.clone())
            .map_err(|_| invalid("peer channel unavailable"))?;
        let writing = link.clone();
        let writer = thread::spawn(move || {
            while let Some(command) = rx.blocking_recv() {
                if writing.stop.is_cancelled() || write(&mut input, &command).is_err() {
                    break;
                }
            }
            writing.stop.cancel();
            writing.wake.unpark();
        });
        Ok(Start::Ready(Box::new(Self {
            process,
            link,
            input: Some(writer),
            output: Some(reader),
            interests: None,
        })))
    }

    pub fn export(
        &mut self,
        interests: Vec<Checked>,
        cursor: Option<(String, u64)>,
        force: bool,
    ) -> bool {
        if !force && self.interests.as_ref() == Some(&interests) {
            return true;
        }
        let (epoch, local_revision) = cursor
            .filter(|_| !force)
            .map_or((None, None), |(epoch, seq)| (Some(epoch), Some(seq)));
        let after = peers::Request {
            epoch,
            local_revision,
            interests: interests.clone(),
            wait: false,
        };
        let patch = self.link.supports(PATCH);
        if self.link.send(Request::Export { after, patch }).is_err() {
            return false;
        }
        self.interests = Some(interests);
        true
    }

    pub fn take_export(&self) -> Option<peers::Export> {
        lock(&self.link.state).latest_export.take()
    }

    /// Whether the peer sent anything within `window`. A large export on a slow link
    /// streams for longer than one request cadence; only silence means it stopped.
    pub fn streaming(&self, window: Duration) -> bool {
        lock(&self.link.received).elapsed() < window
    }

    pub fn is_closed(&self) -> bool {
        self.link.stop.is_cancelled()
    }

    /// Why this closed session ended, from how its process exited.
    pub fn ended(&mut self) -> Error {
        match self.process.exit() {
            Some((status, stderr)) => crate::hosts::ssh_ended(&self.link.label, status, &stderr),
            None => invalid("peer channel closed"),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.link.stop.cancel();
        // Wake a writer parked on an empty queue, or interrupt one blocked in write.
        let _ = self.link.tx.try_send(Request::Cancel { id: 0 });
        self.process.stop();
        for thread in [self.input.take(), self.output.take()]
            .into_iter()
            .flatten()
        {
            let _ = thread.join();
        }
    }
}

/// The parent's end of one of the child's stdio streams. SSH multiplexing hands the
/// client's descriptors to the shared master, which keeps them until the remote side
/// closes the session, so a stream can stay open long after its child is gone. Every
/// wait on it therefore also ends when the process is stopped.
/// Records when the peer last sent bytes.
struct Progress<R> {
    inner: R,
    received: Arc<Mutex<Instant>>,
}

impl<R: std::io::Read> std::io::Read for Progress<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        if read > 0 {
            *lock(&self.received) = Instant::now();
        }
        Ok(read)
    }
}

struct Held {
    stream: std::fs::File,
    stopped: Arc<UnixStream>,
    /// How many more bytes a read may return once the process is stopped. Only data that
    /// is already buffered is read then.
    residue: usize,
    stopping: bool,
}

impl Held {
    fn new(stream: impl Into<OwnedFd>, stopped: &Arc<UnixStream>, residue: usize) -> Result<Self> {
        use nix::fcntl::{FcntlArg, OFlag, fcntl};
        let stream = stream.into();
        let flags = OFlag::from_bits_retain(
            fcntl(&stream, FcntlArg::F_GETFL).map_err(std::io::Error::from)?,
        );
        fcntl(&stream, FcntlArg::F_SETFL(flags | OFlag::O_NONBLOCK))
            .map_err(std::io::Error::from)?;
        Ok(Self {
            stream: stream.into(),
            stopped: Arc::clone(stopped),
            residue,
            stopping: false,
        })
    }

    /// Wait until the stream is ready for `flags` or the process is stopped.
    fn wait(&mut self, flags: PollFlags) -> std::io::Result<()> {
        let mut fds = [
            PollFd::new(self.stream.as_fd(), flags),
            PollFd::new(self.stopped.as_fd(), PollFlags::POLLIN),
        ];
        match poll(&mut fds, PollTimeout::NONE) {
            Ok(_) | Err(nix::errno::Errno::EINTR) => {}
            Err(error) => return Err(error.into()),
        }
        self.stopping |= fds[1].any().unwrap_or(true);
        Ok(())
    }
}

impl std::io::Read for Held {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        loop {
            self.wait(PollFlags::POLLIN)?;
            let length = if self.stopping {
                buffer.len().min(self.residue)
            } else {
                buffer.len()
            };
            if length == 0 {
                return Ok(0);
            }
            match (&self.stream).read(&mut buffer[..length]) {
                Ok(count) => {
                    if self.stopping {
                        self.residue -= count;
                    }
                    return Ok(count);
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock && self.stopping => {
                    return Ok(0);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                    ) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

impl Write for Held {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        loop {
            self.wait(PollFlags::POLLOUT)?;
            if self.stopping {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            match (&self.stream).write(bytes) {
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                    ) => {}
                result => return result,
            }
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Process {
    child: Child,
    /// The child's status once it is reaped. Its group ID is then free for reuse, so the
    /// group is never signalled again.
    status: Option<std::process::ExitStatus>,
    stderr: Option<JoinHandle<Vec<u8>>>,
    /// Closing it ends every wait on the child's streams.
    stop: Option<UnixStream>,
}

impl Process {
    fn new(child: Child, mut pipe: Held, stop: UnixStream, mut ssh: Option<Vec<String>>) -> Self {
        let stderr = Some(thread::spawn(move || {
            let mut first = Vec::new();
            // The held command can outlive its master. Act on the refusal when
            // SSH emits it, not when the command eventually closes stderr.
            let mut prefix = BufReader::new((&mut pipe).take(STDERR_PREFIX as u64));
            loop {
                let start = first.len();
                match prefix.read_until(b'\n', &mut first) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => (),
                }
                if crate::hosts::ssh::refused(&String::from_utf8_lossy(&first[start..]))
                    && let Some(argv) = ssh.take()
                {
                    crate::hosts::ssh::retire_if_refusing(
                        &crate::shell::System::default(),
                        &argv,
                        crate::budget::Budget::until(crate::budget::Moment::now() + START_TIMEOUT),
                    );
                }
            }
            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
            first
        }));
        Self {
            child,
            status: None,
            stderr,
            stop: Some(stop),
        }
    }

    /// What a child that sent no hello is: an older peer, or a start that failed.
    fn without_hello(&mut self, label: &str) -> Result<Start> {
        match self.exit() {
            Some((2, stderr))
                if stderr
                    .lines()
                    .any(|line| line == "error: unrecognized subcommand 'channel'") =>
            {
                Ok(Start::Older)
            }
            Some((status, stderr)) => Err(crate::hosts::ssh_ended(label, status, &stderr)),
            None => Err(invalid("peer channel handshake failed")),
        }
    }

    /// The exit code and first stderr lines of a child that has exited. A child that only
    /// closed its stdout, or that a signal ended, gives `None`.
    fn exit(&mut self) -> Option<(i32, String)> {
        // EOF can arrive just before waitpid sees exit; wait briefly, never wait
        // indefinitely for a process that only closed its stdout.
        let deadline = Instant::now() + Duration::from_millis(250);
        let mut exit = crate::shell::Exit::watch(self.child.id()).ok()?;
        loop {
            match exit.exited() {
                Ok(true) => break,
                Ok(false) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                _ => return None,
            }
        }
        // The exited child is not reaped yet, so its group ID still names its own group.
        self.reap();
        let status = self.status?.code()?;
        // Its own stderr is buffered by now. Whatever still holds the stream is not the child.
        self.stop.take();
        let stderr = self.stderr.take()?.join().ok()?;
        Some((status, String::from_utf8_lossy(&stderr).into_owned()))
    }

    /// Kill the child's group while the unreaped child reserves its ID, then reap it.
    fn reap(&mut self) {
        if self.status.is_none() {
            let _ = crate::shell::kill_group(self.child.id());
            self.status = self.child.wait().ok();
        }
    }

    fn stop(&mut self) {
        self.reap();
        self.stop.take();
        if let Some(thread) = self.stderr.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.stderr.is_some() {
            self.stop();
        }
    }
}
