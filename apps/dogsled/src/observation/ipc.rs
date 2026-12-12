//! Newline-delimited JSON over `observation.sock`. Requests are versioned operations that
//! select domains; a response is the selection from one revision, in one or more frames,
//! or an explicit error object.

#[cfg(test)]
mod tests;

use super::{Frame, Published, VERSION, history, peer_channel};
use crate::error::{Error, Result};
use crate::fd_budget::FdBudget;
use crate::ledger::Ledger;
use crate::service::{Event, accept};
use crate::web::agents::{PeerOperation, PeerReply};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

/// The size of one frame, not of one reply. A larger reply has more frames.
pub(crate) const MAX_FRAME_BYTES: usize = 1024 * 1024;
const MAX_REQUEST_BYTES: usize = crate::web::producer::INTERACTIVE_LIMIT;
const NOT_RUNNING: &str = "observation unavailable: dogsled serve is not running";
const TIMEOUT: Duration = Duration::from_secs(5);
const REFUSAL_TIMEOUT: Duration = Duration::from_secs(1);
const SOCKET: &str = "observation.sock";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Current,
    Subscribe,
    Peer,
    ExportSubscribe,
    PeerRead,
    PeerFollow,
    Retry,
    CheckHost,
    Detail,
    Activity,
    ActivitySubscribe,
    ActivityCommand,
    Settings,
    Interactive,
    History,
}

impl Operation {
    const fn name(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Subscribe => "subscribe",
            Self::Peer => "peer",
            Self::ExportSubscribe => "export_subscribe",
            Self::PeerRead => "peer_read",
            Self::PeerFollow => "peer_follow",
            Self::Retry => "retry",
            Self::CheckHost => "check_host",
            Self::Detail => "detail",
            Self::Activity => "activity",
            Self::ActivitySubscribe => "activity_subscribe",
            Self::ActivityCommand => "activity_command",
            Self::Settings => "settings",
            Self::Interactive => "interactive",
            Self::History => "history",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u32,
    operation: Operation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    peer: Option<super::peers::Request>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pane: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    activity: Option<super::live_activity::Command>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    settings: Option<super::settings::Command>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    interactive: Option<crate::web::producer::Interactive>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    routed: Option<peer_channel::Route>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history: Option<history::Query>,
    /// Absent: the whole publication.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    select: Option<Chosen>,
}

/// Domain names of one selection. `sources` and `gaps` always travel with them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Chosen {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub local: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub views: BTreeSet<String>,
}

/// What one reader needs. The cost of a reply follows this, not the publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Select {
    /// For the `observation` command and readers that pass the publication on.
    All,
    Domains(Chosen),
}

impl Select {
    pub fn views<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        Self::Domains(Chosen {
            local: BTreeSet::new(),
            views: names.into_iter().map(str::to_owned).collect(),
        })
    }

    pub fn local<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        Self::Domains(Chosen {
            local: names.into_iter().map(str::to_owned).collect(),
            views: BTreeSet::new(),
        })
    }

    fn chosen(&self) -> Option<Chosen> {
        match self {
            Self::All => None,
            Self::Domains(chosen) => Some(chosen.clone()),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct RetryAck {
    retry_token: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Failure {
    error: FailureDetail,
}

#[derive(Debug, Serialize, Deserialize)]
struct FailureDetail {
    code: String,
    message: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Reply<T> {
    Publication(T),
    Failure(Failure),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HistoryReply {
    Reply(history::Reply),
    Failure(history::Failure),
}

impl From<std::result::Result<history::Reply, history::Failure>> for HistoryReply {
    fn from(result: std::result::Result<history::Reply, history::Failure>) -> Self {
        match result {
            Ok(reply) => Self::Reply(reply),
            Err(failure) => Self::Failure(failure),
        }
    }
}

impl HistoryReply {
    fn into_result(self) -> std::result::Result<history::Reply, history::Failure> {
        match self {
            Self::Reply(reply) => Ok(reply),
            Self::Failure(failure) => Err(failure),
        }
    }
}

/// Owns both local endpoints and joins their transport tasks before releasing the lifetime lock.
#[derive(Debug)]
pub(crate) struct Server {
    stop: CancellationToken,
    thread: Option<JoinHandle<Result<()>>>,
    events: Option<mpsc::Sender<Event>>,
    budget: FdBudget,
    meters: Option<[accept::Meter; 2]>,
    lock: File,
    path: PathBuf,
    state: PathBuf,
    interests: super::peers::Interests,
    details: super::details::Interests,
    activity: Option<(
        super::live_activity::Commands,
        super::live_activity::ActivityFeed,
    )>,
    settings: super::settings::Authority,
    dirty: Option<crate::service::wake::Dirty>,
    /// Pi's producer endpoint, answered beside the observation socket.
    producer: Option<PathBuf>,
    channels: peer_channel::Registry,
}

impl Server {
    pub fn new(state: &Path) -> Result<Self> {
        std::fs::create_dir_all(state)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(state.join("observation.lock"))?;
        lock.try_lock().map_err(|error| {
            Error::Invalid(format!("observation publisher already owned: {error}"))
        })?;
        Ok(Self {
            stop: CancellationToken::new(),
            thread: None,
            events: None,
            budget: FdBudget::current()?,
            meters: None,
            lock,
            path: super::socket_path(state, SOCKET)?,
            state: state.to_owned(),
            interests: super::peers::Interests::default(),
            details: super::details::Interests::default(),
            activity: None,
            settings: super::settings::Authority::default(),
            dirty: None,
            producer: None,
            channels: peer_channel::Registry::default(),
        })
    }

    pub fn branches(
        &mut self,
        interests: super::peers::Interests,
        dirty: crate::service::wake::Dirty,
    ) {
        self.interests = interests;
        self.dirty = Some(dirty);
    }

    pub fn details(&mut self, interests: super::details::Interests) {
        self.details = interests;
    }

    /// The Pi settings this socket serves; agent details stamp what they publish.
    pub fn settings(&mut self, settings: super::settings::Authority) {
        self.settings = settings;
    }

    pub fn activity(
        &mut self,
        commands: super::live_activity::Commands,
        feed: super::live_activity::ActivityFeed,
    ) {
        self.activity = Some((commands, feed));
    }

    pub fn peers(&mut self, channels: peer_channel::Registry) {
        self.channels = channels;
    }

    pub(crate) fn supervise(&mut self, budget: FdBudget, events: mpsc::Sender<Event>) {
        self.budget = budget;
        self.events = Some(events);
    }

    pub(crate) fn meters(&self) -> impl Iterator<Item = &accept::Meter> {
        self.meters.iter().flatten()
    }

    pub fn bind(&mut self, receiver: watch::Receiver<Option<Arc<Frame>>>) -> Result<()> {
        if self.producer.is_some() {
            return Err(Error::Invalid("observation endpoint already bound".into()));
        }
        let budget = self.budget;
        if budget.observation == 0 || budget.producer == 0 {
            return Err(Error::Invalid(
                "open file limit is too low for the observation and producer sockets".into(),
            ));
        }
        self.path = super::socket_path(&self.state, SOCKET)?;
        let path = &self.path;
        let (runtime, listener) = bind_observation(path)
            .map_err(|error| Error::Invalid(format!("bind observation socket: {error}")))?;
        // Every host answers Pi's producer routes here, whether or not it runs the portal.
        let producer = crate::web::producer::bind(&self.state).and_then(|(socket, listener)| {
            let _entered = runtime.enter();
            match tokio::net::UnixListener::from_std(listener) {
                Ok(listener) => Ok((socket, listener)),
                Err(error) => {
                    let _ = std::fs::remove_file(&socket);
                    Err(error.into())
                }
            }
        });
        let (producer_path, producer_listener) = match producer {
            Ok(ready) => ready,
            Err(error) => {
                let _ = std::fs::remove_file(path);
                return Err(Error::Invalid(format!("bind producer socket: {error}")));
            }
        };
        let stop = self.stop.clone();
        let interactive = crate::web::producer::interactive_state(&self.state, stop.clone());
        let producer = crate::web::producer::Producer::serve(&self.state, stop.clone());
        let observation_meter = accept::Meter::new(
            "observation",
            budget.observation + budget.refusals,
            self.dirty.clone(),
        );
        let producer_meter = accept::Meter::new("producer", budget.producer, self.dirty.clone());
        self.meters = Some([observation_meter.clone(), producer_meter.clone()]);
        let interests = self.interests.clone();
        let dirty = self.dirty.clone();
        let details = self.details.clone();
        let services = Services {
            activity: self.activity.clone(),
            settings: self.settings.clone(),
            interactive: interactive.clone(),
            channels: self.channels.clone(),
            ledger: Ledger::new(self.state.clone()),
        };
        let events = self.events.clone();
        let observation = serve(
            (listener, budget, observation_meter),
            receiver,
            stop.clone(),
            interests,
            dirty,
            details,
            services,
        );
        let producer = crate::web::producer::run(
            accept::Capped::new(producer_listener, producer_meter),
            producer,
            interactive,
        );
        let thread = std::thread::Builder::new()
            .name("dogsled-ipc".into())
            .spawn(move || {
                let result = runtime.block_on(transports(stop, observation, producer));
                if let Err(error) = &result {
                    if let Some(events) = events {
                        let _ = events.send(Event::ServerStopped);
                    } else {
                        eprintln!("dogsled: {error}");
                    }
                }
                result
            });
        match thread {
            Ok(thread) => self.thread = Some(thread),
            Err(error) => {
                let _ = std::fs::remove_file(path);
                let _ = std::fs::remove_file(producer_path);
                self.meters = None;
                return Err(error.into());
            }
        }
        self.producer = Some(producer_path);
        Ok(())
    }

    pub(crate) fn finish(&mut self) -> Result<()> {
        self.stop.cancel();
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| Error::Invalid("local server thread failed".into()))??;
        }
        Ok(())
    }
}

fn bind_observation(path: &Path) -> Result<(tokio::runtime::Runtime, tokio::net::UnixListener)> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_socket() => std::fs::remove_file(path)?,
        Ok(_) => {
            return Err(Error::Invalid(
                "observation endpoint is not a socket".into(),
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
    }
    let listener = std::os::unix::net::UnixListener::bind(path)?;
    let setup = || -> Result<_> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _entered = runtime.enter();
            tokio::net::UnixListener::from_std(listener)?
        };
        Ok((runtime, listener))
    };
    setup().inspect_err(|_| {
        let _ = std::fs::remove_file(path);
    })
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.finish();
        if let Some(path) = self.producer.take() {
            let _ = std::fs::remove_file(&self.path);
            let _ = std::fs::remove_file(path);
        }
        // Release copies inherited by a concurrent fork before exec, as Ledger's lock does.
        let _ = self.lock.unlock();
    }
}

#[derive(Clone)]
struct Services {
    activity: Option<(
        super::live_activity::Commands,
        super::live_activity::ActivityFeed,
    )>,
    settings: super::settings::Authority,
    interactive: crate::web::AppState,
    channels: peer_channel::Registry,
    ledger: Ledger,
}

async fn transports(
    stop: CancellationToken,
    observation: impl std::future::Future<Output = std::io::Result<()>> + Send + 'static,
    producer: impl std::future::Future<Output = std::io::Result<()>> + Send + 'static,
) -> Result<()> {
    let observation_stop = stop.clone();
    let mut observation = tokio::spawn(async move {
        accept::supervise("observation", &observation_stop, observation).await
    });
    let mut producer =
        tokio::spawn(async move { accept::supervise("producer", &stop, producer).await });
    let (name, exited, sibling, other) = tokio::select! {
        result = &mut observation => ("observation", result, "producer", producer),
        result = &mut producer => ("producer", result, "observation", observation),
    };
    other.abort();
    let other = other.await;
    let joined = |name, error| Error::Invalid(format!("{name} server task failed: {error}"));
    exited.map_err(|error| joined(name, error))??;
    match other {
        Ok(result) => result,
        Err(error) if error.is_cancelled() => Ok(()),
        Err(error) => Err(joined(sibling, error)),
    }
}

async fn serve(
    listener: (tokio::net::UnixListener, FdBudget, accept::Meter),
    receiver: watch::Receiver<Option<Arc<Frame>>>,
    stop: CancellationToken,
    interests: super::peers::Interests,
    dirty: Option<crate::service::wake::Dirty>,
    details: super::details::Interests,
    services: Services,
) -> std::io::Result<()> {
    let (listener, budget, meter) = listener;
    let mut accept = accept::Acceptor::new(meter.clone());
    let mut observed = receiver.clone();
    let mut observing = true;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut clients = tokio::task::JoinSet::new();
    let mut refusals = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            () = stop.cancelled() => break,
            _ = tick.tick() => {
                let frame = observed.borrow_and_update().clone();
                services.settings.observe(|| frame.as_ref().filter(|_| observing).map(|frame| frame.published.as_ref()));
            },
            changed = observed.changed(), if observing => {
                observing = changed.is_ok();
                let frame = observed.borrow_and_update().clone();
                services.settings.observe(|| frame.as_ref().filter(|_| observing).map(|frame| frame.published.as_ref()));
            },
            result = clients.join_next(), if !clients.is_empty() => { let _ = result; },
            result = refusals.join_next(), if !refusals.is_empty() => { let _ = result; },
            ((socket, _), active) = accept.accept(|| listener.accept()),
                if clients.len() < budget.observation || refusals.len() < budget.refusals => {
                if clients.len() < budget.observation {
                    let receiver = receiver.clone();
                    let interests = interests.clone();
                    let dirty = dirty.clone();
                    let details = details.clone();
                    let services = services.clone();
                    clients.spawn(async move {
                        let _active = active;
                        connection(socket, receiver, interests, dirty, details, services).await;
                    });
                } else {
                    meter.refused();
                    eprintln!(
                        "dogsled observation accept: client refused: MAX_CLIENTS ({}) reached",
                        budget.observation
                    );
                    refusals.spawn(async move {
                        let _active = active;
                        refuse(socket, budget.observation).await;
                    });
                }
            }
        }
    }
    clients.abort_all();
    refusals.abort_all();
    while clients.join_next().await.is_some() {}
    while refusals.join_next().await.is_some() {}
    Ok(())
}

/// Say why a connection is refused. The request is read first: closing a socket with
/// unread data can reset the client's read before it sees the failure.
async fn refuse(socket: tokio::net::UnixStream, max_clients: usize) {
    let _ = tokio::time::timeout(REFUSAL_TIMEOUT, request(&socket)).await;
    let _ = failure(
        &socket,
        "busy",
        &format!("dogsled serve is already serving {max_clients} clients"),
    )
    .await;
}

async fn request(socket: &tokio::net::UnixStream) -> Result<Request> {
    let mut bytes = Vec::new();
    loop {
        socket.readable().await?;
        let mut chunk = [0; 8192];
        match socket.try_read(&mut chunk) {
            Ok(0) => return Err(Error::Invalid("observation request disconnected".into())),
            Ok(count) => {
                bytes.extend_from_slice(
                    chunk
                        .get(..count)
                        .ok_or_else(|| Error::Invalid("invalid request length".into()))?,
                );
                if bytes.len() > MAX_REQUEST_BYTES {
                    return Err(Error::Invalid("observation request too large".into()));
                }
                if bytes.contains(&b'\n') {
                    let request: Request = serde_json::from_slice(&bytes)?;
                    if bytes.len() > super::settings::MAX_BODY
                        && !matches!(request.operation, Operation::Interactive)
                    {
                        return Err(Error::Invalid("observation request too large".into()));
                    }
                    return Ok(request);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => (),
            Err(error) => return Err(error.into()),
        }
    }
}

async fn write(socket: &tokio::net::UnixStream, mut bytes: &[u8]) -> Result<()> {
    tokio::time::timeout(TIMEOUT, async {
        while !bytes.is_empty() {
            socket.writable().await?;
            match socket.try_write(bytes) {
                Ok(0) => return Err(std::io::Error::from(std::io::ErrorKind::WriteZero)),
                Ok(count) => bytes = &bytes[count..],
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => (),
                Err(error) => return Err(error),
            }
        }
        Ok::<_, std::io::Error>(())
    })
    .await
    .map_err(|_| Error::Invalid("observation subscriber write timed out".into()))??;
    Ok(())
}

/// Each frame has its own deadline, so a large reply needs progress, not one fast write.
async fn write_frames(socket: &tokio::net::UnixStream, frames: &[Vec<u8>]) -> Result<()> {
    for frame in frames {
        write(socket, frame).await?;
    }
    Ok(())
}

async fn failure(socket: &tokio::net::UnixStream, code: &str, message: &str) -> Result<()> {
    let mut bytes = serde_json::to_vec(&Failure {
        error: FailureDetail {
            code: code.into(),
            message: message.into(),
        },
    })?;
    bytes.push(b'\n');
    write(socket, &bytes).await
}

async fn connection(
    socket: tokio::net::UnixStream,
    receiver: watch::Receiver<Option<Arc<Frame>>>,
    interests: super::peers::Interests,
    dirty: Option<crate::service::wake::Dirty>,
    details: super::details::Interests,
    services: Services,
) {
    let (operation, result) = match tokio::time::timeout(TIMEOUT, request(&socket)).await {
        Ok(Ok(request)) => (
            request.operation.name(),
            respond(
                socket, receiver, interests, dirty, details, services, request,
            )
            .await,
        ),
        _ => (
            "request",
            failure(&socket, "invalid", "invalid observation request").await,
        ),
    };
    if let Err(error) = result {
        eprintln!("dogsled observation {operation}: {error}");
    }
}

async fn respond(
    socket: tokio::net::UnixStream,
    mut receiver: watch::Receiver<Option<Arc<Frame>>>,
    interests: super::peers::Interests,
    dirty: Option<crate::service::wake::Dirty>,
    details: super::details::Interests,
    services: Services,
    request: Request,
) -> Result<()> {
    if request.version != VERSION {
        return failure(
            &socket,
            "unsupported",
            "unsupported observation protocol version",
        )
        .await;
    }
    if matches!(request.operation, Operation::History) {
        return history_connection(&socket, services.ledger, request.history).await;
    }
    if matches!(
        request.operation,
        Operation::PeerRead | Operation::PeerFollow
    ) {
        let Some(host) = request.host else {
            return failure(&socket, "invalid", "missing peer host").await;
        };
        return routed(
            &socket,
            &services.channels,
            host,
            request.operation,
            request.routed,
        )
        .await;
    }
    if matches!(request.operation, Operation::Interactive) {
        let Some(command) = request.interactive else {
            return failure(&socket, "invalid", "missing interactive command").await;
        };
        let reply = crate::web::producer::interactive(services.interactive, command).await?;
        let mut bytes = serde_json::to_vec(&reply)?;
        bytes.push(b'\n');
        return write(&socket, &bytes).await;
    }
    if matches!(request.operation, Operation::Settings) {
        let frame = receiver.borrow().clone();
        let publication = frame
            .as_ref()
            .filter(|_| receiver.has_changed().is_ok())
            .map(|frame| frame.published.as_ref());
        if matches!(
            request.settings.as_ref(),
            Some(super::settings::Command::Publish(_))
        ) {
            services.settings.refresh_bindings(publication);
        } else {
            services.settings.observe(|| publication);
        }
        // Binding reconciliation is synchronous. A settings stream can live for days.
        drop(frame);
        return settings_connection(&socket, request, services.settings).await;
    }
    if matches!(request.operation, Operation::ActivityCommand) {
        return activity_command(
            &socket,
            request,
            services.activity.map(|(commands, _)| commands),
        )
        .await;
    }
    if matches!(
        request.operation,
        Operation::Activity | Operation::ActivitySubscribe
    ) {
        return activity_connection(&socket, services.activity.map(|(_, feed)| feed), request)
            .await;
    }
    if matches!(request.operation, Operation::Detail) {
        let Some(pane) = request.pane.as_deref() else {
            return failure(&socket, "invalid", "missing detail pane").await;
        };
        return detail_connection(&socket, &mut receiver, details, dirty, pane).await;
    }
    if matches!(request.operation, Operation::Retry | Operation::CheckHost) {
        let frame = receiver.borrow().clone();
        let join_active = matches!(request.operation, Operation::CheckHost);
        return retry_command(&socket, frame, request.host, dirty.as_ref(), join_active).await;
    }
    if matches!(
        request.operation,
        Operation::Peer | Operation::ExportSubscribe
    ) {
        let Some(peer) = request.peer else {
            return failure(&socket, "invalid", "missing peer request").await;
        };
        let exchange = (interests, dirty);
        if matches!(request.operation, Operation::ExportSubscribe) {
            return export_subscription(&socket, &mut receiver, exchange, peer).await;
        }
        return peer_connection(&socket, &mut receiver, exchange, peer).await;
    }
    respond_publication(&socket, &mut receiver, request).await
}

async fn history_connection(
    socket: &tokio::net::UnixStream,
    ledger: Ledger,
    query: Option<history::Query>,
) -> Result<()> {
    let Some(query) = query else {
        return failure(socket, "invalid", "missing history query").await;
    };
    // Neither SQLite nor encoding a large exact record should block the socket runtime.
    let frames = tokio::task::spawn_blocking(move || {
        let reply = HistoryReply::from(history::read(&ledger, &query));
        super::pages::frames(&serde_json::to_value(reply)?, MAX_FRAME_BYTES)
    })
    .await
    .map_err(|error| Error::Invalid(format!("history reader failed: {error}")))
    .flatten()
    .or_else(|error| {
        let reply = HistoryReply::Failure(history::Failure::Unavailable(error.to_string()));
        super::pages::frames(&serde_json::to_value(reply)?, MAX_FRAME_BYTES)
    })?;
    write_frames(socket, &frames).await
}

async fn respond_publication(
    socket: &tokio::net::UnixStream,
    receiver: &mut watch::Receiver<Option<Arc<Frame>>>,
    request: Request,
) -> Result<()> {
    loop {
        if receiver.has_changed().is_err() {
            return failure(socket, "unavailable", "observation publisher disconnected").await;
        }
        // Release the watch borrow before writing: readers cannot delay publication.
        // The reply holds this revision until its last frame: a newer publication cannot
        // mix into it, and a slow reader delays no one else.
        let frame = receiver.borrow_and_update().clone();
        match frame {
            Some(frame) => write_frames(socket, &frame.reply(request.select.as_ref())?).await?,
            None => return failure(socket, "unavailable", "observation unavailable").await,
        }
        if matches!(request.operation, Operation::Current | Operation::Retry)
            || !updated(socket, receiver).await?
        {
            return Ok(());
        }
    }
}

/// A lease starts capture immediately; worker changes wake only this pane's subscribers.
async fn detail_connection(
    socket: &tokio::net::UnixStream,
    receiver: &mut watch::Receiver<Option<Arc<Frame>>>,
    interests: super::details::Interests,
    dirty: Option<crate::service::wake::Dirty>,
    pane: &str,
) -> Result<()> {
    let Ok(_interest) = interests.register(pane, dirty) else {
        return failure(socket, "invalid", "invalid detail pane").await;
    };
    let channels = receiver
        .borrow_and_update()
        .as_ref()
        .map(|frame| frame.details.clone());
    let Some(channels) = channels else {
        return failure(socket, "unavailable", "observation unavailable").await;
    };
    let Some(mut payloads) = channels.subscribe(pane) else {
        return failure(socket, "unavailable", "agent detail unavailable").await;
    };
    let mut sent = None;
    loop {
        if receiver.has_changed().is_err() {
            return failure(socket, "unavailable", "observation publisher disconnected").await;
        }
        let frame = receiver.borrow_and_update().clone();
        let Some(frame) = frame else {
            return failure(socket, "unavailable", "observation unavailable").await;
        };
        let identity = selected_agent(&frame.published, pane)?;
        if identity.is_none()
            && frame
                .published
                .views
                .get("portal")
                .and_then(|view| view.pointer("/data/agents"))
                .is_some_and(serde_json::Value::is_array)
        {
            let missing = super::details::CODEC.encode(&super::details::Detail::unavailable(
                None,
                "agent unavailable",
            ))?;
            write_detail(socket, &frame.published, None, false, None, &missing).await?;
            return Ok(());
        }
        let payload = payloads.borrow_and_update().clone();
        // The worker can finish while a new native observation is still being projected.
        // Never pair its session with metadata from a different publication session.
        let terminals = frame
            .published
            .local
            .get("terminals")
            .filter(|_| {
                !frame
                    .published
                    .gaps
                    .iter()
                    .any(|gap| gap.domain == "terminals" || gap.domain == "host")
            })
            .map(|value| serde_json::from_value::<crate::probe::Terminals>(value.clone()))
            .transpose()?;
        let session = terminals
            .as_ref()
            .and_then(|terminals| terminals.agents.iter().find(|agent| agent.pane == pane))
            .and_then(super::details::Session::of);
        if let Some(payload) = payload.filter(|payload| payload.detail.session == session) {
            let signature = (payload.reference.revision, identity.clone());
            if sent.as_ref() != Some(&signature) {
                write_detail(
                    socket,
                    &frame.published,
                    identity,
                    true,
                    Some(&payload.reference.parts),
                    &payload.bytes,
                )
                .await?;
                sent = Some(signature);
            }
        }
        // The next wake takes its own frame; do not pin this one while idle.
        drop(frame);
        tokio::select! {
            changed = payloads.changed() => {
                if changed.is_err() {
                    return Ok(());
                }
            },
            changed = updated(socket, receiver) => {
                if !changed? {
                    return Ok(());
                }
            },
        }
    }
}

/// Resolve retry intent against one frozen publication before queueing its command.
async fn retry_command(
    socket: &tokio::net::UnixStream,
    frame: Option<Arc<Frame>>,
    host: Option<String>,
    dirty: Option<&crate::service::wake::Dirty>,
    join_active: bool,
) -> Result<()> {
    let (Some(host), Some(dirty)) = (host, dirty) else {
        return failure(socket, "unavailable", "peer observer unavailable").await;
    };
    let Some(frame) = frame else {
        return failure(socket, "unavailable", "observation unavailable").await;
    };
    let reports: Vec<crate::hosts::HostReport> = super::read::view(&frame.published, "hosts")?;
    let selected = reports
        .iter()
        .find(|report| report.host.id == host)
        .or_else(|| reports.iter().find(|report| report.host.label == host));
    let Some(selected) = selected.filter(|report| join_active || !report.host.is_local()) else {
        return failure(socket, "unknown_host", &format!("unknown host {host}")).await;
    };
    let retry_token = if selected.host.is_local() {
        dirty.mark(crate::service::wake::LOCAL);
        format!("local-{}", crate::ledger::now_ms())
    } else {
        dirty.retry_peer(selected.host.id.clone(), join_active)
    };
    let mut bytes = serde_json::to_vec(&RetryAck { retry_token })?;
    bytes.push(b'\n');
    write(socket, &bytes).await
}

async fn settings_connection(
    socket: &tokio::net::UnixStream,
    request: Request,
    authority: super::settings::Authority,
) -> Result<()> {
    use super::settings::{Command, Failure};
    let Some(pane) = request.pane else {
        return failure(socket, "invalid_settings", "missing settings pane").await;
    };
    let Some(command) = request.settings else {
        return failure(socket, "invalid_settings", "missing settings command").await;
    };
    if let Command::Subscribe(evidence) = command {
        let subscription = authority.subscribe(&pane, &evidence);
        let initial: std::result::Result<(), Failure> =
            subscription.as_ref().map(|_| ()).map_err(Clone::clone);
        let mut bytes = serde_json::to_vec(&initial)?;
        bytes.push(b'\n');
        write(socket, &bytes).await?;
        let Ok(mut requests) = subscription else {
            return Ok(());
        };
        loop {
            tokio::select! {
                request = requests.recv() => {
                    let Some(request) = request else { return Ok(()); };
                    let mut bytes = serde_json::to_vec(&request)?;
                    bytes.push(b'\n');
                    write(socket, &bytes).await?;
                }
                ready = socket.readable() => {
                    ready?;
                    let mut byte = [0];
                    match socket.try_read(&mut byte) {
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => (),
                        _ => return Ok(()),
                    }
                }
            }
        }
    }
    let result = authority.execute(pane, command).await;
    let mut bytes = serde_json::to_vec(&result)?;
    bytes.push(b'\n');
    write(socket, &bytes).await
}

async fn activity_command(
    socket: &tokio::net::UnixStream,
    request: Request,
    activity: Option<super::live_activity::Commands>,
) -> Result<()> {
    use dogsled_contract::agents::ActivityCode;
    let result = match (request.pane, request.activity, activity) {
        (Some(pane), Some(command), Some(activity)) => activity.send(pane, command).await,
        (_, _, None) => Err(super::live_activity::error(
            ActivityCode::UpstreamUnavailable,
            "activity authority unavailable",
        )),
        _ => Err(super::live_activity::error(
            ActivityCode::InvalidRequest,
            "missing activity command",
        )),
    };
    let mut bytes = serde_json::to_vec(&result)?;
    bytes.push(b'\n');
    write(socket, &bytes).await
}

async fn activity_connection(
    socket: &tokio::net::UnixStream,
    feed: Option<super::live_activity::ActivityFeed>,
    request: Request,
) -> Result<()> {
    let Some(pane) = request.pane else {
        return failure(socket, "invalid_request", "missing activity pane").await;
    };
    if super::live_activity::validate_pane(&pane).is_err() {
        return failure(socket, "invalid_request", "invalid activity pane").await;
    }
    let Some(mut receiver) = feed else {
        return failure(
            socket,
            "upstream_unavailable",
            "activity authority unavailable",
        )
        .await;
    };
    loop {
        if receiver.has_changed().is_err() {
            return failure(
                socket,
                "upstream_unavailable",
                "activity publisher disconnected",
            )
            .await;
        }
        let frame = receiver.borrow_and_update().clone();
        if let Some(activity) = frame.current_view(&pane)? {
            let mut bytes = serde_json::to_vec(&activity)?;
            bytes.push(b'\n');
            write(socket, &bytes).await?;
        } else if !frame.bound.contains(&pane)
            && frame.bindings_measured_ms.is_some_and(|measured| {
                crate::ledger::now_ms().saturating_sub(measured)
                    < super::live_activity::NATIVE_TTL_MS
            })
        {
            return failure(socket, "agent_missing", "agent is absent").await;
        } else {
            return failure(
                socket,
                "upstream_unavailable",
                "activity binding unavailable",
            )
            .await;
        }
        if matches!(request.operation, Operation::Activity)
            || !updated(socket, &mut receiver).await?
        {
            return Ok(());
        }
    }
}

type BranchExchange = (super::peers::Interests, Option<crate::service::wake::Dirty>);

fn register_interests(
    (interests, dirty): BranchExchange,
    peer: &super::peers::Request,
) -> Result<()> {
    if interests.register(&peer.interests)?
        && let Some(dirty) = dirty
    {
        dirty.mark(crate::service::wake::BRANCHES);
    }
    Ok(())
}

async fn write_export(socket: &tokio::net::UnixStream, frame: &Frame) -> Result<()> {
    let export =
        super::peers::Export::of(&frame.published).into_wire_value(crate::shell::OUTPUT_LIMIT)?;
    write_frames(socket, &super::pages::frames(&export, MAX_FRAME_BYTES)?).await
}

async fn export_subscription(
    socket: &tokio::net::UnixStream,
    receiver: &mut watch::Receiver<Option<Arc<Frame>>>,
    exchange: BranchExchange,
    mut cursor: super::peers::Request,
) -> Result<()> {
    if register_interests(exchange, &cursor).is_err() {
        return failure(socket, "invalid", "invalid branch interests").await;
    }
    loop {
        let frame = receiver.borrow_and_update().clone();
        if let Some(frame) = frame
            && (cursor.epoch.as_ref() != Some(&frame.published.epoch)
                || cursor.local_revision != Some(frame.published.local_revision))
        {
            write_export(socket, &frame).await?;
            cursor.epoch = Some(frame.published.epoch.clone());
            cursor.local_revision = Some(frame.published.local_revision);
        }
        if !updated(socket, receiver).await? {
            return Ok(());
        }
    }
}

async fn routed(
    socket: &tokio::net::UnixStream,
    channels: &peer_channel::Registry,
    host: String,
    operation: Operation,
    route: Option<peer_channel::Route>,
) -> Result<()> {
    use peer_channel::Route;
    match (operation, route) {
        (Operation::PeerRead, Some(Route::Read { pane, operation })) => {
            let result = tokio::select! {
                result = channels.read(&host, pane, operation) => result,
                closed = subscriber_closed(socket) => return closed,
            };
            match result {
                Ok(reply) => write_peer_reply(socket, &reply).await,
                Err(error) => failure(socket, error.code(), &error.to_string()).await,
            }
        }
        (Operation::PeerFollow, Some(Route::Follow { pane, stream })) => {
            let mut follow = match channels.follow(&host, pane, stream) {
                Ok(follow) => follow,
                Err(error) => return failure(socket, error.code(), &error.to_string()).await,
            };
            loop {
                let result = tokio::select! {
                    result = follow.next() => result,
                    closed = subscriber_closed(socket) => return closed,
                };
                match result {
                    Ok(reply) => write_peer_reply(socket, &reply).await?,
                    Err(error) => return failure(socket, error.code(), &error.to_string()).await,
                }
            }
        }
        _ => failure(socket, "invalid", "invalid routed peer operation").await,
    }
}

async fn write_peer_reply(socket: &tokio::net::UnixStream, reply: &PeerReply) -> Result<()> {
    write_frames(
        socket,
        &super::pages::frames(&serde_json::to_value(reply)?, MAX_FRAME_BYTES)?,
    )
    .await
}

async fn subscriber_closed(socket: &tokio::net::UnixStream) -> Result<()> {
    let mut byte = [0];
    loop {
        socket.readable().await?;
        match socket.try_read(&mut byte) {
            Ok(0) => return Ok(()),
            Ok(_) => {
                return Err(Error::Invalid(
                    "unexpected observation subscriber data".into(),
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => (),
            Err(error) => return Err(error.into()),
        }
    }
}

async fn peer_connection(
    socket: &tokio::net::UnixStream,
    receiver: &mut watch::Receiver<Option<Arc<Frame>>>,
    exchange: BranchExchange,
    peer: super::peers::Request,
) -> Result<()> {
    if register_interests(exchange, &peer).is_err() {
        return failure(socket, "invalid", "invalid branch interests").await;
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        let frame = receiver.borrow_and_update().clone();
        let Some(frame) = frame else {
            return failure(socket, "unavailable", "observation unavailable").await;
        };
        if !peer.wait
            || peer.epoch.as_ref() != Some(&frame.published.epoch)
            || peer.local_revision != Some(frame.published.local_revision)
            || tokio::time::Instant::now() >= deadline
        {
            return write_export(socket, &frame).await;
        }
        match tokio::time::timeout_at(deadline, updated(socket, receiver)).await {
            Ok(Ok(false)) => return Ok(()),
            Ok(Err(error)) => return Err(error),
            _ => (),
        }
    }
}

fn selected_agent(
    publication: &Published,
    pane: &str,
) -> Result<Option<dogsled_contract::agents::AgentView>> {
    let Some(agents) = publication
        .views
        .get("portal")
        .and_then(|view| view.pointer("/data/agents"))
        .and_then(serde_json::Value::as_array)
    else {
        return Ok(None);
    };
    agents
        .iter()
        .find(|agent| {
            agent["host"].as_str() == Some(crate::hosts::LOCAL)
                && agent["pane"].as_str() == Some(pane)
        })
        .map(|agent| serde_json::from_value(agent.clone()).map_err(Into::into))
        .transpose()
}

/// Serialize only the small envelope; the immutable content bytes are shared by viewers.
async fn write_detail(
    socket: &tokio::net::UnixStream,
    publication: &Published,
    agent: Option<dogsled_contract::agents::AgentView>,
    found: bool,
    parts: Option<&dogsled_contract::agents::DetailRevisions>,
    content: &[u8],
) -> Result<()> {
    let mut header = serde_json::to_vec(&serde_json::json!({
        "version": VERSION, "epoch": publication.epoch, "revision": publication.revision, "found": found, "agent": agent, "parts": parts
    }))?;
    header.pop();
    header.extend_from_slice(b",\"detail\":");
    write(socket, &header).await?;
    write(socket, content).await?;
    write(socket, b"}\n").await
}

/// Observe peer closure even when there are no new publications, releasing its client slot.
async fn updated<T: Send + Sync>(
    socket: &tokio::net::UnixStream,
    receiver: &mut watch::Receiver<T>,
) -> Result<bool> {
    loop {
        tokio::select! {
            changed = receiver.changed() => return Ok(changed.is_ok()),
            readable = socket.readable() => {
                readable?;
                let mut byte = [0];
                match socket.try_read(&mut byte) {
                    Ok(0) => return Ok(false),
                    Ok(_) => return Err(Error::Invalid("unexpected observation subscriber data".into())),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => (),
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
}

/// This client has only a socket path. It cannot discover, derive, lock, or repair state.
#[derive(Debug, Clone)]
pub(crate) struct Client {
    state: PathBuf,
}

impl Client {
    pub fn at(state: &Path) -> Self {
        Self {
            state: state.to_owned(),
        }
    }

    fn connect(&self) -> Result<UnixStream> {
        let not_running = || Error::Invalid(NOT_RUNNING.into());
        // A long state path resolves its socket through the state directory itself, so a
        // missing state directory is the same fact as a missing socket: nothing serves it.
        let path = super::socket_path(&self.state, SOCKET).map_err(|error| match error {
            Error::Io(io) if io.kind() == std::io::ErrorKind::NotFound => not_running(),
            other => other,
        })?;
        UnixStream::connect(path).map_err(|error| {
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) {
                not_running()
            } else {
                unavailable(&error)
            }
        })
    }

    fn open(
        &self,
        operation: Operation,
        pane: Option<&str>,
        select: Option<Chosen>,
    ) -> Result<UnixStream> {
        let mut socket = self.connect()?;
        socket
            .set_write_timeout(Some(TIMEOUT))
            .map_err(|error| unavailable(&error))?;
        socket
            .set_read_timeout(Some(TIMEOUT))
            .map_err(|error| unavailable(&error))?;
        serde_json::to_writer(
            &mut socket,
            &Request {
                version: VERSION,
                operation,
                peer: None,
                host: None,
                pane: pane.map(str::to_owned),
                activity: None,
                settings: None,
                interactive: None,
                routed: None,
                history: None,
                select,
            },
        )?;
        socket
            .write_all(b"\n")
            .map_err(|error| unavailable(&error))?;
        Ok(socket)
    }

    pub fn retry(&self, host: &str) -> Result<String> {
        self.request_retry(host, Operation::Retry)
    }

    pub fn check_host(&self, host: &str) -> Result<String> {
        self.request_retry(host, Operation::CheckHost)
    }

    fn request_retry(&self, host: &str, operation: Operation) -> Result<String> {
        let mut socket = self.connect()?;
        socket.set_write_timeout(Some(TIMEOUT))?;
        socket.set_read_timeout(Some(TIMEOUT))?;
        serde_json::to_writer(
            &mut socket,
            &Request {
                version: VERSION,
                operation,
                peer: None,
                host: Some(host.into()),
                pane: None,
                activity: None,
                settings: None,
                interactive: None,
                routed: None,
                history: None,
                select: None,
            },
        )?;
        socket.write_all(b"\n")?;
        let mut line = String::new();
        BufReader::new(socket)
            .take(MAX_FRAME_BYTES as u64 + 1)
            .read_line(&mut line)?;
        if let Ok(failure) = serde_json::from_str::<Failure>(&line) {
            return Err(if failure.error.code == "unknown_host" {
                Error::UnknownMachine(host.into())
            } else {
                Error::Invalid(failure.error.message)
            });
        }
        let ack: RetryAck = serde_json::from_str(&line).map_err(|_| {
            Error::Invalid("observation unavailable: invalid retry acknowledgment".into())
        })?;
        Ok(ack.retry_token)
    }

    pub fn history(
        &self,
        query: &history::Query,
    ) -> std::result::Result<history::Reply, history::Failure> {
        let exchange = || -> Result<Reply<HistoryReply>> {
            let socket = self.send(&Request {
                version: VERSION,
                operation: Operation::History,
                peer: None,
                host: None,
                pane: None,
                activity: None,
                settings: None,
                interactive: None,
                routed: None,
                history: Some(query.clone()),
                select: None,
            })?;
            let mut reader = BufReader::new(socket).take(peer_channel::MESSAGE_LIMIT as u64);
            let value = super::pages::read(&mut reader, MAX_FRAME_BYTES)?;
            Ok(serde_json::from_value(value)?)
        };
        match exchange().map_err(|error| history::Failure::Unavailable(error.to_string()))? {
            Reply::Publication(reply) => reply.into_result(),
            Reply::Failure(failure) => Err(history::Failure::Unavailable(
                if failure.error.code == "invalid" {
                    "this dogsled serve does not support history; upgrade it".into()
                } else {
                    format!(
                        "observation {}: {}",
                        failure.error.code, failure.error.message
                    )
                },
            )),
        }
    }

    pub fn peer(&self, request: super::peers::Request) -> Result<super::peers::Export> {
        let socket = self.export_socket(Operation::Peer, request)?;
        read_paged(&mut BufReader::new(socket))
    }

    pub(super) fn export_stream(&self, request: super::peers::Request) -> Result<UnixStream> {
        self.export_socket(Operation::ExportSubscribe, request)
    }

    fn export_socket(
        &self,
        operation: Operation,
        request: super::peers::Request,
    ) -> Result<UnixStream> {
        self.send(&Request {
            version: VERSION,
            operation,
            peer: Some(request),
            host: None,
            pane: None,
            activity: None,
            settings: None,
            interactive: None,
            routed: None,
            history: None,
            select: None,
        })
    }

    fn send(&self, request: &Request) -> Result<UnixStream> {
        self.send_with(request, Some(TIMEOUT))
    }

    /// Darwin refuses socket options once the peer has shut down (EINVAL), so every option is
    /// set before the request: a reply that has already arrived is never lost to one.
    fn send_with(&self, request: &Request, read: Option<Duration>) -> Result<UnixStream> {
        let mut socket = self.connect()?;
        socket.set_read_timeout(read)?;
        socket.set_write_timeout(Some(TIMEOUT))?;
        serde_json::to_writer(&mut socket, request)?;
        socket.write_all(b"\n")?;
        Ok(socket)
    }

    pub fn peer_read(&self, host: &str, pane: &str, operation: PeerOperation) -> Result<PeerReply> {
        let socket = self.route(
            host,
            Operation::PeerRead,
            peer_channel::Route::Read {
                pane: pane.into(),
                operation,
            },
            Some(peer_channel::READ_TIMEOUT + TIMEOUT),
        )?;
        read_paged(&mut BufReader::new(socket))
    }

    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the first caller is added in P2")
    )]
    pub fn peer_history(
        &self,
        host: &str,
        query: &history::Query,
    ) -> std::result::Result<history::Reply, history::Failure> {
        let reply = self
            .peer_read(host, "", PeerOperation::History(query.clone()))
            .map_err(|error| history::Failure::Unavailable(error.to_string()))?;
        if !(200..300).contains(&reply.status) {
            let status = reply.status;
            let cause = reply.body.get("error").unwrap_or(&reply.body);
            return Err(history::Failure::Unavailable(format!(
                "host {host}: peer history returned status {status}: {cause}"
            )));
        }
        serde_json::from_value::<HistoryReply>(reply.body)
            .map_err(|error| history::Failure::Unavailable(error.to_string()))?
            .into_result()
    }

    pub fn peer_follow(
        &self,
        host: &str,
        pane: &str,
        stream: peer_channel::Stream,
    ) -> Result<PeerFollow> {
        let socket = self.route(
            host,
            Operation::PeerFollow,
            peer_channel::Route::Follow {
                pane: pane.into(),
                stream,
            },
            None,
        )?;
        Ok(PeerFollow {
            reader: BufReader::new(socket),
        })
    }

    fn route(
        &self,
        host: &str,
        operation: Operation,
        routed: peer_channel::Route,
        read: Option<Duration>,
    ) -> Result<UnixStream> {
        self.send_with(
            &Request {
                version: VERSION,
                operation,
                peer: None,
                host: Some(host.into()),
                pane: None,
                activity: None,
                settings: None,
                interactive: None,
                routed: Some(routed),
                history: None,
                select: None,
            },
            read,
        )
    }

    pub(super) fn follow_socket(
        &self,
        pane: &str,
        stream: peer_channel::Stream,
    ) -> Result<UnixStream> {
        let operation = match stream {
            peer_channel::Stream::Detail => Operation::Detail,
            peer_channel::Stream::Activity => Operation::ActivitySubscribe,
        };
        self.open(operation, Some(pane), None)
    }

    fn settings_socket(&self, pane: &str, command: super::settings::Command) -> Result<UnixStream> {
        let mut socket = self.connect()?;
        socket.set_write_timeout(Some(TIMEOUT))?;
        socket.set_read_timeout(Some(super::settings::WAIT + Duration::from_secs(2)))?;
        serde_json::to_writer(
            &mut socket,
            &Request {
                version: VERSION,
                operation: Operation::Settings,
                peer: None,
                host: None,
                pane: Some(pane.into()),
                activity: None,
                settings: Some(command),
                interactive: None,
                routed: None,
                history: None,
                select: None,
            },
        )?;
        socket.write_all(b"\n")?;
        Ok(socket)
    }

    /// Route an owner action to the same serve process that owns Pi's waiters.
    pub fn interactive(
        &self,
        command: crate::web::producer::Interactive,
    ) -> Result<crate::web::agents::PeerReply> {
        let mut socket = self.connect()?;
        socket.set_write_timeout(Some(TIMEOUT))?;
        socket.set_read_timeout(Some(TIMEOUT))?;
        serde_json::to_writer(
            &mut socket,
            &Request {
                version: VERSION,
                operation: Operation::Interactive,
                peer: None,
                host: None,
                pane: None,
                activity: None,
                settings: None,
                interactive: Some(command),
                routed: None,
                history: None,
                select: None,
            },
        )?;
        socket.write_all(b"\n")?;
        let mut bytes = Vec::new();
        BufReader::new(socket)
            .take(crate::web::producer::INTERACTIVE_LIMIT as u64 + 1)
            .read_until(b'\n', &mut bytes)?;
        if bytes.len() > crate::web::producer::INTERACTIVE_LIMIT || bytes.last() != Some(&b'\n') {
            return Err(Error::Invalid("invalid interactive reply".into()));
        }
        if let Ok(failure) = serde_json::from_slice::<Failure>(&bytes) {
            return Err(Error::Invalid(failure.error.message));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn settings(
        &self,
        pane: &str,
        command: super::settings::Command,
    ) -> std::result::Result<dogsled_contract::models::AgentSettings, super::settings::Failure>
    {
        let exchange = || -> Result<_> {
            let socket = self.settings_socket(pane, command)?;
            let mut bytes = Vec::new();
            BufReader::new(socket)
                .take(super::settings::MAX_BODY as u64 + 1)
                .read_until(b'\n', &mut bytes)?;
            if bytes.len() > super::settings::MAX_BODY || bytes.last() != Some(&b'\n') {
                return Err(Error::Invalid("invalid settings reply".into()));
            }
            Ok(serde_json::from_slice::<std::result::Result<_, _>>(&bytes)?)
        };
        exchange().map_err(|error| {
            super::settings::Failure::new("settings_unavailable", &error.to_string())
        })?
    }

    pub fn settings_subscribe(
        &self,
        pane: &str,
        evidence: dogsled_contract::agents::ProducerEvidence,
    ) -> std::result::Result<SettingsSubscription, super::settings::Failure> {
        let connect = || -> Result<_> {
            let socket =
                self.settings_socket(pane, super::settings::Command::Subscribe(evidence))?;
            let mut reader = BufReader::new(socket);
            let mut bytes = Vec::new();
            (&mut reader)
                .take(super::settings::MAX_BODY as u64 + 1)
                .read_until(b'\n', &mut bytes)?;
            if bytes.len() > super::settings::MAX_BODY || bytes.last() != Some(&b'\n') {
                return Err(Error::Invalid("invalid settings subscription".into()));
            }
            let result: std::result::Result<(), super::settings::Failure> =
                serde_json::from_slice(&bytes)?;
            // Darwin refuses socket options once the peer has shut down (EINVAL); such a peer
            // sends nothing more, so the reader drains what it already sent and sees EOF.
            if let Err(error) = reader
                .get_ref()
                .set_read_timeout(Some(Duration::from_millis(100)))
                && error.kind() != std::io::ErrorKind::InvalidInput
            {
                return Err(error.into());
            }
            Ok(result.map(|()| SettingsSubscription {
                reader,
                bytes: Vec::new(),
            }))
        };
        connect().map_err(|error| {
            super::settings::Failure::new("settings_unavailable", &error.to_string())
        })?
    }

    pub fn activity_command(
        &self,
        pane: &str,
        command: super::live_activity::Command,
    ) -> std::result::Result<
        dogsled_contract::agents::ActivityAck,
        dogsled_contract::agents::ActivityError,
    > {
        use dogsled_contract::agents::ActivityCode;
        let exchange = || -> Result<_> {
            let mut socket = self.connect()?;
            socket.set_write_timeout(Some(TIMEOUT))?;
            socket.set_read_timeout(Some(TIMEOUT))?;
            serde_json::to_writer(
                &mut socket,
                &Request {
                    version: VERSION,
                    operation: Operation::ActivityCommand,
                    peer: None,
                    host: None,
                    pane: Some(pane.into()),
                    activity: Some(command),
                    settings: None,
                    interactive: None,
                    routed: None,
                    history: None,
                    select: None,
                },
            )?;
            socket.write_all(b"\n")?;
            let mut bytes = Vec::new();
            BufReader::new(socket)
                .take(super::live_activity::MAX_BODY as u64 + 1)
                .read_until(b'\n', &mut bytes)?;
            if bytes.len() > super::live_activity::MAX_BODY || bytes.last() != Some(&b'\n') {
                return Err(Error::Invalid("invalid activity acknowledgment".into()));
            }
            Ok(serde_json::from_slice::<std::result::Result<_, _>>(&bytes)?)
        };
        exchange().map_err(|failure| {
            super::live_activity::error(ActivityCode::UpstreamUnavailable, &failure.to_string())
        })?
    }

    pub fn activity(
        &self,
        pane: &str,
    ) -> std::result::Result<
        dogsled_contract::agents::ActivityView,
        dogsled_contract::agents::ActivityError,
    > {
        let socket = self
            .open(Operation::Activity, Some(pane), None)
            .map_err(|error| activity_transport_error(&error))?;
        read_activity(&mut BufReader::new(socket))
    }

    pub fn activity_subscribe(
        &self,
        pane: &str,
    ) -> std::result::Result<
        Subscription<dogsled_contract::agents::ActivityView>,
        dogsled_contract::agents::ActivityError,
    > {
        let socket = self
            .open(Operation::ActivitySubscribe, Some(pane), None)
            .map_err(|error| activity_transport_error(&error))?;
        let mut reader = BufReader::new(
            socket
                .try_clone()
                .map_err(|error| activity_transport_error(&error))?,
        );
        let publication = read_activity(&mut reader)?;
        Ok(start_subscription(socket, reader, publication))
    }

    pub fn current(&self, select: &Select) -> Result<Published> {
        read(&mut BufReader::new(self.open(
            Operation::Current,
            None,
            select.chosen(),
        )?))
    }

    /// A standalone command can run without an observer, or before its first frame.
    /// Other transport or decoding failures must not look like an empty publication.
    pub fn current_if_published(&self, select: &Select) -> Result<Option<Published>> {
        match self.current(select) {
            Ok(published) => Ok(Some(published)),
            Err(Error::Invalid(detail))
                if matches!(
                    detail.as_str(),
                    NOT_RUNNING | "observation unavailable: observation unavailable"
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    pub fn subscribe(&self, select: &Select) -> Result<Subscription> {
        self.subscription(Operation::Subscribe, None, select.chosen())
    }

    pub fn detail(&self, pane: &str) -> Result<Subscription<super::details::DetailFrame>> {
        self.subscription(Operation::Detail, Some(pane), None)
    }

    fn subscription<T: Wire>(
        &self,
        operation: Operation,
        pane: Option<&str>,
        select: Option<Chosen>,
    ) -> Result<Subscription<T>> {
        let socket = self.open(operation, pane, select)?;
        let mut reader = BufReader::new(socket.try_clone()?);
        let publication = read_value::<T>(&mut reader)?;
        Ok(start_subscription(socket, reader, publication))
    }
}

fn start_subscription<T: Wire>(
    socket: UnixStream,
    mut reader: BufReader<UnixStream>,
    publication: T,
) -> Subscription<T> {
    let publication = Arc::new(publication);
    // The first publication is authoritative even when the publisher closes after it.
    // Darwin refuses socket options once the peer has shut down (EINVAL); Linux accepts
    // them and the receiver then reads EOF. Both are a disconnect after one publication.
    let (status, receiving) = match socket.set_read_timeout(None) {
        Ok(()) => (Status::Connected, true),
        Err(error) => (Status::Disconnected(error.to_string()), false),
    };
    let shared = Arc::new((
        Mutex::new(Connection {
            publication,
            status,
            generation: 0,
        }),
        Condvar::new(),
    ));
    let output = Arc::clone(&shared);
    let thread = receiving.then(|| std::thread::spawn(move || receive(&mut reader, &output)));
    Subscription {
        socket,
        shared,
        thread,
        seen: 0,
    }
}

pub(crate) struct SettingsSubscription {
    reader: BufReader<UnixStream>,
    bytes: Vec<u8>,
}

impl SettingsSubscription {
    pub fn next(&mut self) -> Result<Option<super::settings::Request>> {
        let remaining = super::settings::MAX_BODY.saturating_sub(self.bytes.len()) + 1;
        match (&mut self.reader)
            .take(remaining as u64)
            .read_until(b'\n', &mut self.bytes)
        {
            Ok(0) => return Err(Error::Invalid("settings subscription closed".into())),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
            Ok(_) => (),
        }
        if self.bytes.len() > super::settings::MAX_BODY || self.bytes.last() != Some(&b'\n') {
            return Err(Error::Invalid("invalid settings request frame".into()));
        }
        let request = serde_json::from_slice(&self.bytes)?;
        self.bytes.clear();
        Ok(Some(request))
    }
}

fn activity_transport_error(
    error: &impl std::fmt::Display,
) -> dogsled_contract::agents::ActivityError {
    super::live_activity::error(
        dogsled_contract::agents::ActivityCode::UpstreamUnavailable,
        &error.to_string(),
    )
}

/// Keep protocol refusal codes typed across the socket boundary, separate from I/O loss.
pub(super) fn read_activity(
    reader: &mut BufReader<UnixStream>,
) -> std::result::Result<
    dogsled_contract::agents::ActivityView,
    dogsled_contract::agents::ActivityError,
> {
    use dogsled_contract::agents::ActivityCode;
    let invalid =
        |message: &str| super::live_activity::error(ActivityCode::UpstreamInvalid, message);
    let mut bytes = Vec::new();
    reader
        .take(super::live_activity::MAX_FRAME as u64 + 1)
        .read_until(b'\n', &mut bytes)
        .map_err(|error| activity_transport_error(&error))?;
    if bytes.is_empty() {
        return Err(super::live_activity::error(
            ActivityCode::UpstreamUnavailable,
            "activity publisher disconnected",
        ));
    }
    if bytes.last() != Some(&b'\n') || bytes.len() > super::live_activity::MAX_FRAME {
        return Err(invalid("invalid activity frame"));
    }
    let reply: Reply<dogsled_contract::agents::ActivityView> =
        serde_json::from_slice(&bytes).map_err(|_| invalid("invalid activity frame"))?;
    match reply {
        Reply::Publication(view)
            if view.valid() && view.version == super::live_activity::VERSION =>
        {
            Ok(view)
        }
        Reply::Publication(_) => Err(invalid("invalid activity revision or version")),
        Reply::Failure(failure) => {
            let code = match failure.error.code.as_str() {
                "agent_missing" => ActivityCode::AgentMissing,
                "invalid_request" => ActivityCode::InvalidRequest,
                "upstream_unavailable" => ActivityCode::UpstreamUnavailable,
                _ => ActivityCode::UpstreamInvalid,
            };
            Err(super::live_activity::error(code, &failure.error.message))
        }
    }
}

fn unavailable(error: &std::io::Error) -> Error {
    Error::Invalid(format!("observation unavailable: {error}"))
}

/// Ordered replies. Dropping the reader releases this client's interest.
#[derive(Debug)]
pub(crate) struct PeerFollow {
    reader: BufReader<UnixStream>,
}

impl PeerFollow {
    #[cfg(test)]
    pub(super) fn read_timeout(&self, timeout: Duration) {
        self.reader
            .get_ref()
            .set_read_timeout(Some(timeout))
            .unwrap();
    }

    /// Interrupt a blocked receive and release this client's follow on drop.
    pub fn cancel_on_drop(&self) -> Result<PeerFollowCancel> {
        Ok(PeerFollowCancel(self.reader.get_ref().try_clone()?))
    }

    pub fn recv(&mut self) -> Result<PeerReply> {
        read_paged(&mut self.reader)
    }
}

pub(crate) struct PeerFollowCancel(UnixStream);

impl Drop for PeerFollowCancel {
    fn drop(&mut self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

pub(super) fn read_paged<T: serde::de::DeserializeOwned>(
    reader: &mut impl std::io::BufRead,
) -> Result<T> {
    let mut bounded = reader.take(peer_channel::MESSAGE_LIMIT as u64);
    let value = super::pages::read(&mut bounded, MAX_FRAME_BYTES)?;
    if let Ok(failure) = Failure::deserialize(&value) {
        return Err(Error::Invalid(format!(
            "observation {}: {}",
            failure.error.code, failure.error.message
        )));
    }
    Ok(serde_json::from_value(value)?)
}

fn read(reader: &mut BufReader<UnixStream>) -> Result<Published> {
    read_value(reader)
}

pub(crate) trait Wire:
    serde::de::DeserializeOwned + std::fmt::Debug + Clone + Send + Sync + 'static
{
    const MAX_BYTES: usize;
    /// A framed reply has no size bound; `MAX_BYTES` bounds each of its frames.
    const FRAMED: bool = false;
    const VERSION: u32 = VERSION;
    fn version(&self) -> u32;
    fn epoch(&self) -> &str;
    fn revision(&self) -> u64;
    fn follows(&self, previous: &Self) -> bool {
        self.epoch() == previous.epoch() && self.revision() > previous.revision()
    }
    fn valid(&self) -> bool {
        !self.epoch().is_empty() && self.revision() > 0
    }
}

impl Wire for Published {
    const MAX_BYTES: usize = MAX_FRAME_BYTES;
    const FRAMED: bool = true;
    fn version(&self) -> u32 {
        self.version
    }
    fn epoch(&self) -> &str {
        &self.epoch
    }
    fn revision(&self) -> u64 {
        self.revision
    }
    fn valid(&self) -> bool {
        !self.epoch.is_empty() && self.revision > 0 && self.local_revision > 0
    }
}

impl Wire for dogsled_contract::agents::ActivityView {
    const MAX_BYTES: usize = super::live_activity::MAX_FRAME;
    const VERSION: u32 = super::live_activity::VERSION;
    fn version(&self) -> u32 {
        self.version
    }
    fn epoch(&self) -> &str {
        &self.epoch
    }
    fn revision(&self) -> u64 {
        self.revision
    }
}

impl Wire for super::details::DetailFrame {
    const MAX_BYTES: usize = super::details::CODEC.wire_limit();
    fn version(&self) -> u32 {
        self.version
    }
    fn epoch(&self) -> &str {
        &self.epoch
    }
    fn revision(&self) -> u64 {
        self.revision
    }
    fn follows(&self, previous: &Self) -> bool {
        // This revision stamps the main observation, not the independent detail stream.
        // Several ordered worker captures can share the same metadata publication.
        self.epoch == previous.epoch && self.revision >= previous.revision
    }
}

pub(super) fn read_value<T: Wire>(reader: &mut BufReader<UnixStream>) -> Result<T> {
    if T::FRAMED {
        let value = super::pages::read(reader, T::MAX_BYTES)?;
        return accept(serde_json::from_value(value)?);
    }
    let bytes = super::pages::frame(reader, T::MAX_BYTES)?;
    accept(super::details::Codec::decode::<Reply<T>>(
        &bytes,
        T::MAX_BYTES,
    )?)
}

fn accept<T: Wire>(reply: Reply<T>) -> Result<T> {
    match reply {
        Reply::Publication(value) => {
            if value.version() != T::VERSION {
                return Err(Error::Invalid(
                    "unsupported observation protocol version".into(),
                ));
            }
            if !value.valid() {
                return Err(Error::Invalid("invalid observation revision".into()));
            }
            Ok(value)
        }
        Reply::Failure(failure) => Err(Error::Invalid(format!(
            "observation {}: {}",
            failure.error.code, failure.error.message
        ))),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Status {
    Connected,
    Disconnected(String),
}

/// A retained publication is not current after its publisher disconnects.
#[derive(Debug, Clone)]
pub(crate) struct Connection<T = Published> {
    pub publication: Arc<T>,
    pub status: Status,
    generation: u64,
}

type Shared<T> = Arc<(Mutex<Connection<T>>, Condvar)>;

#[derive(Debug)]
pub(crate) struct Subscription<T = Published> {
    socket: UnixStream,
    shared: Shared<T>,
    thread: Option<JoinHandle<()>>,
    seen: u64,
}

impl<T: Wire> Subscription<T> {
    pub fn current(&self) -> Connection<T> {
        self.shared
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Wait for replacement or disconnect. Timeout returns the retained connection state.
    pub fn changed(&mut self, timeout: Duration) -> Connection<T> {
        let (mutex, changed) = &*self.shared;
        let state = mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (state, _) = changed
            .wait_timeout_while(state, timeout, |state| {
                state.generation == self.seen && state.status == Status::Connected
            })
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.seen = state.generation;
        state.clone()
    }
}

impl<T> Drop for Subscription<T> {
    fn drop(&mut self) {
        let _ = self.socket.shutdown(std::net::Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn receive<T: Wire>(reader: &mut BufReader<UnixStream>, shared: &Shared<T>) {
    loop {
        let result = read_value::<T>(reader);
        let mut state = shared
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = result.and_then(|value| {
            if value.follows(&state.publication) {
                Ok(value)
            } else {
                Err(Error::Invalid(
                    "observation publication is out of order".into(),
                ))
            }
        });
        match result {
            Ok(value) => state.publication = Arc::new(value),
            Err(error) => state.status = Status::Disconnected(error.to_string()),
        }
        state.generation = state.generation.wrapping_add(1);
        shared.1.notify_all();
        if matches!(state.status, Status::Disconnected(_)) {
            break;
        }
    }
}
