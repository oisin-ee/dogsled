//! Publication and routine lanes have independent clocks. Stop requests wake cleanup.
//! Publication runs on the loop itself; each action lane runs on its own thread, so a slow sweep
//! never delays a check-in or an admission.

use crate::config::Policy;
use crate::error::{Error, Result};
use crate::fd_budget::FdBudget;
use crate::hosts::Fleet;
use crate::ledger::{Ledger, now_ms};
use crate::node::Node;
use crate::shell::System;
use crate::{items, work};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub(crate) mod accept;

#[path = "observation/wake.rs"]
pub(crate) mod wake;

/// The action lanes, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    Watchdog,
    Admission,
    Children,
    Handoff,
    Inbox,
    Retention,
    Quota,
    Metrics,
}

const LANES: [Lane; 8] = [
    Lane::Watchdog,
    Lane::Admission,
    Lane::Children,
    Lane::Handoff,
    Lane::Inbox,
    Lane::Retention,
    Lane::Quota,
    Lane::Metrics,
];

impl Lane {
    const fn name(self) -> &'static str {
        match self {
            Self::Watchdog => "watchdog",
            Self::Admission => "admission",
            Self::Children => "children",
            Self::Handoff => "handoff",
            Self::Inbox => "inbox",
            Self::Retention => "retention",
            Self::Quota => "quota",
            Self::Metrics => "metrics",
        }
    }
}

#[derive(Default)]
struct LaneDiagnostics {
    unrecorded: std::collections::BTreeMap<&'static str, (Option<String>, String)>,
    sockets: std::collections::BTreeMap<&'static str, (u64, Option<String>)>,
}

impl LaneDiagnostics {
    fn record(&mut self, ledger: &Ledger, name: &'static str, error: Option<&str>) -> bool {
        match crate::store::write(ledger, |tx| {
            crate::tables::record_lane(tx, name, error, now_ms())
        }) {
            Ok(changed) => {
                self.unrecorded.remove(name);
                if changed {
                    if let Some(error) = error {
                        eprintln!("dogsled service lane {name}: {error}");
                    } else {
                        eprintln!("dogsled service lane {name}: recovered");
                    }
                }
                true
            }
            Err(recording_error) => {
                let current = (error.map(str::to_owned), recording_error.to_string());
                let previous = self.unrecorded.get(name);
                if previous.map(|old| &old.0) != Some(&current.0)
                    && let Some(error) = error
                {
                    eprintln!("dogsled service lane {name}: {error}");
                }
                if previous.map(|old| &old.1) != Some(&current.1) {
                    eprintln!(
                        "dogsled service lane {name}: cannot record lane status: {}",
                        current.1
                    );
                }
                self.unrecorded.insert(name, current);
                false
            }
        }
    }

    fn action(&mut self, ledger: &Ledger, lane: Lane, result: Result<()>) {
        let error = result.err().map(|error| error.to_string());
        self.record(ledger, lane.name(), error.as_deref());
    }

    fn sockets<'a>(&mut self, ledger: &Ledger, meters: impl Iterator<Item = &'a accept::Meter>) {
        for meter in meters {
            self.socket(ledger, meter);
        }
    }

    fn socket(&mut self, ledger: &Ledger, meter: &accept::Meter) {
        let counts = meter.counts();
        let previous = self.sockets.get(meter.name);
        let seen = previous.map_or(0, |(errors, _)| *errors);
        // Sample errors even if a successful accept already ended the failure. Keep the
        // failure until the next sample so that it can appear in the published lanes.
        let error = (counts.failing || counts.errors != seen)
            .then_some(counts.last_error)
            .flatten();
        if previous.is_none_or(|(_, previous)| *previous != error)
            && !self.record(ledger, meter.name, error.as_deref())
        {
            return;
        }
        self.sockets.insert(meter.name, (counts.errors, error));
    }
}

#[derive(Debug)]
pub(crate) enum Event {
    Finished(usize, Result<()>),
    LeadsFinished(Result<()>),
    ServerStopped,
    /// A durable request (cleanup or quota refresh) may be pending.
    Wake,
    Swept(Result<()>),
    Observe,
    /// A newer release is installed. Finish the running lanes, then exit for the restart.
    Restart,
}

/// Check for releases on a thread of its own; a slow download never delays a lane.
fn updates(node: &Node<'_>, policy: &Policy, once: bool, send: &mpsc::Sender<Event>) {
    if once || policy.update.mode == crate::config::UpdateMode::Off {
        return;
    }
    let settings = policy.update.clone();
    let dir = node.ledger.dir.clone();
    let send = send.clone();
    std::thread::spawn(move || {
        crate::update::watch(&settings, &dir, &|| {
            let _ = send.send(Event::Restart);
        });
    });
}

/// Wake the loop without waiting for its publication interval. The ledger request is durable;
/// this socket is only a local notification. Dropping the listener joins its thread.
struct Listener {
    socket: std::os::unix::net::UnixDatagram,
    stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    path: std::path::PathBuf,
}

impl Listener {
    fn start(ledger: &Ledger, send: mpsc::Sender<Event>) -> Result<Self> {
        std::fs::create_dir_all(&ledger.dir)?;
        let path = ledger.dir.join(crate::sweep::SOCKET);
        match std::fs::remove_file(&path) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        let socket = std::os::unix::net::UnixDatagram::bind(&path)?;
        let reader = socket.try_clone()?;
        let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = stopped.clone();
        let thread = std::thread::spawn(move || {
            let mut bytes = [0; 16];
            while reader.recv(&mut bytes).is_ok() {
                if done.load(std::sync::atomic::Ordering::Acquire)
                    || send.send(Event::Wake).is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            socket,
            stopped,
            thread: Some(thread),
            path,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stopped
            .store(true, std::sync::atomic::Ordering::Release);
        let _ = self.socket.send_to(b"stop", &self.path);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

fn actions(
    ledger: &Ledger,
    policy: &Policy,
    home: String,
    lane: Lane,
    published: Arc<crate::observation::Published>,
    release_retries: &crate::launch::ReleaseRetries,
    branch_probes: &std::sync::Mutex<crate::done::BranchProbes>,
) -> Result<()> {
    let shell = System::default();
    if lane == Lane::Retention {
        // Orphan cleanup must still run when the publication or persistent store fails.
        crate::temporary::sweep(&crate::temporary::root())?;
    }
    if lane == Lane::Handoff {
        return crate::done::handoff(ledger, &shell, now_ms());
    }
    if lane == Lane::Metrics {
        return crate::metrics::lane(ledger, &home, &published);
    }
    let fleet = crate::hosts::ActionFleet::new(&shell, ledger, policy, home, published)?;
    if lane == Lane::Quota {
        return crate::quota::lane(&fleet, now_ms());
    }
    if lane == Lane::Retention {
        // Retention owns its synchronization too; no other service lane is required.
        crate::launch::release_owned(&fleet, release_retries, now_ms())?;
        branch_probes
            .lock()
            .map_err(|_| Error::Invalid("retained branch schedule unavailable".into()))?
            .run(ledger, &shell, now_ms())?;
        items::retire_gone_branches(ledger, now_ms(), None)?;
        return crate::jobs::expire(ledger, now_ms());
    }
    match lane {
        Lane::Watchdog => {
            let now = now_ms();
            let reports = fleet.reports()?;
            crate::watchdog::tick(&fleet, &reports, now)?;
            items::reconcile(ledger, &reports, now)
        }
        Lane::Admission => work::tick(&fleet, release_retries, now_ms()),
        Lane::Children => crate::sweep::children(&fleet, now_ms()),
        Lane::Inbox => crate::inbox::tick(&fleet, now_ms()),
        Lane::Quota | Lane::Handoff | Lane::Retention | Lane::Metrics => Ok(()),
    }
}

pub fn serve(node: &Node<'_>, policy: &Policy, interval: Duration, once: bool) -> Result<()> {
    let budget = FdBudget::raise()?;
    node.ledger
        .with_lock("service", || run(node, policy, interval, once, budget))
}

/// One `--once` pass imports the handoffs this pass made: children follows the handoff lane.
/// The continuous service needs no order; the next children pass imports later handoffs.
fn ready(lane: Lane, completed: [bool; LANES.len()]) -> bool {
    lane != Lane::Children
        || LANES
            .iter()
            .zip(completed)
            .any(|(other, done)| *other == Lane::Handoff && done)
}

struct Workers {
    release_retries: Arc<crate::launch::ReleaseRetries>,
    branch_probes: Arc<std::sync::Mutex<crate::done::BranchProbes>>,
    handles: [Option<std::thread::JoinHandle<()>>; LANES.len()],
    completed: [bool; LANES.len()],
    /// A newer release is installed: start nothing new, and exit once the lanes finish.
    /// Durable state is in the ledger, so the new process takes up queued work.
    draining: bool,
}

impl Workers {
    fn new(release_retries: Arc<crate::launch::ReleaseRetries>) -> Self {
        Self {
            release_retries,
            branch_probes: Arc::default(),
            handles: Default::default(),
            completed: [false; LANES.len()],
            draining: false,
        }
    }

    fn drained(&self) -> bool {
        self.draining && self.handles.iter().all(Option::is_none)
    }

    /// Start eligible lanes without coupling their scheduling to publication or input.
    fn start(
        &mut self,
        node: &Node<'_>,
        policy: &Policy,
        once: bool,
        send: &mpsc::Sender<Event>,
        source: &crate::observation::Publisher,
    ) -> Result<()> {
        if self.draining {
            return Ok(());
        }
        let published = source.current()?;
        for (index, lane) in LANES.iter().enumerate() {
            if !once || (!self.completed[index] && ready(*lane, self.completed)) {
                self.spawn(index, node, policy, send, &published);
            }
        }
        Ok(())
    }

    /// Durable requests outlive their wake, so they are reread on every wake and every pass.
    /// A quota refresh starts the quota lane now unless it is running; the result says whether
    /// a cleanup pass is requested.
    fn requests(
        &mut self,
        node: &Node<'_>,
        policy: &Policy,
        once: bool,
        send: &mpsc::Sender<Event>,
        source: &crate::observation::Publisher,
    ) -> Result<bool> {
        if self.draining {
            return Ok(false);
        }
        if !once && crate::quota::pending(node.ledger)? {
            let index = LANES
                .iter()
                .position(|lane| *lane == Lane::Quota)
                .ok_or_else(|| Error::Invalid("quota lane missing".into()))?;
            if self.handles[index].is_none() {
                self.spawn(index, node, policy, send, &source.current()?);
            }
        }
        crate::sweep::pending(node.ledger)
    }

    fn spawn(
        &mut self,
        lane: usize,
        node: &Node<'_>,
        policy: &Policy,
        send: &mpsc::Sender<Event>,
        published: &Arc<crate::observation::Published>,
    ) {
        if self.handles[lane].is_some() {
            return;
        }
        let mut ledger = node.ledger.clone();
        ledger.budget = crate::budget::Budget::default();
        let policy = policy.clone();
        let home = node.home.to_owned();
        let send = send.clone();
        let published = Arc::clone(published);
        let release_retries = Arc::clone(&self.release_retries);
        let branch_probes = Arc::clone(&self.branch_probes);
        self.handles[lane] = Some(std::thread::spawn(move || {
            let _ = send.send(Event::Finished(
                lane,
                actions(
                    &ledger,
                    &policy,
                    home,
                    LANES[lane],
                    published,
                    &release_retries,
                    &branch_probes,
                ),
            ));
        }));
    }

    fn finished(&mut self, lane: usize) -> Result<()> {
        if let Some(handle) = self.handles[lane].take() {
            handle
                .join()
                .map_err(|_| Error::Invalid("service action worker failed".into()))?;
        }
        self.completed[lane] = true;
        Ok(())
    }
}

struct Exchange {
    peers: crate::observation::peers_runtime::Observers,
    branches: crate::observation::peers::Branches,
    interests: crate::observation::peers::Interests,
    diagnostics: crate::observation::diagnostics::Diagnostics,
    details: crate::observation::details::Collector,
    activity: crate::observation::live_activity::Handle,
    dirty: wake::Dirty,
    timings: crate::observation::timing::PassTimings,
}

fn publish(
    node: &Node<'_>,
    collector: &mut crate::observation::collect::Collector,
    publisher: &mut crate::observation::Publisher,
    herdr: &mut wake::Herdr,
    cycle: (u8, bool),
    exchange: &mut Exchange,
    fleet: &Fleet<'_>,
) -> Result<()> {
    let (domains, once) = cycle;
    let Exchange {
        peers,
        branches,
        interests,
        diagnostics,
        details,
        activity,
        dirty,
        timings,
    } = exchange;
    let now = now_ms();
    let collection = crate::store::observing(|| -> Result<_> {
        let started = Instant::now();
        let gaps = if domains & (wake::LOCAL | wake::BRANCHES) != 0 {
            branches.observe(node, &interests.current()?, now)?
        } else {
            branches.gaps()
        };
        timings.phase("branches", started.elapsed());
        let started = Instant::now();
        let mut collection = if domains & wake::LOCAL == wake::LOCAL {
            collector.collect(node, now)
        } else if domains & (wake::LEDGER | wake::BRANCHES) != 0 {
            collector.refresh(node, now, false)
        } else {
            crate::observation::collect::Collection {
                input: collector.publication(now),
                sample: Ok(()),
                timings: Vec::new(),
            }
        };
        timings.phase("collect", started.elapsed());
        for (name, elapsed) in collection.timings.drain(..) {
            timings.phase(name, elapsed);
        }
        let results = branches.results();
        if !results.is_empty() {
            collection
                .input
                .local
                .insert("branches".into(), serde_json::to_value(&results)?);
            if let Some(measured) = results.iter().map(|result| result.measured_ms).max() {
                collection
                    .input
                    .sources
                    .local
                    .insert("branches".into(), measured);
            }
        }
        collection.input.gaps.extend(gaps);
        let started = Instant::now();
        let result = peers.compose(fleet, &mut collection.input, now, collector.reports());
        timings.phase("peers.compose", started.elapsed());
        result?;
        activity.observe(&collection.input)?;
        let started = Instant::now();
        let result = details.refresh(&mut collection.input, dirty);
        timings.phase("details.refresh", started.elapsed());
        result?;
        Ok(collection)
    })?;
    let started = Instant::now();
    herdr.interests(collector.panes());
    timings.phase("herdr.interests", started.elapsed());
    let started = Instant::now();
    let result = diagnostics.publish(publisher, collection.input, now, |line| eprintln!("{line}"));
    timings.phase("publish.replace", started.elapsed());
    result?;
    if once {
        collection.sample?;
    }
    Ok(())
}

struct Observation {
    publisher: crate::observation::Publisher,
    server: crate::observation::ipc::Server,
    autonomy: Option<crate::autonomy::Panes>,
    collector: crate::observation::collect::Collector,
    exchange: Exchange,
    _commits: Option<wake::Commits>,
    herdr: wake::Herdr,
}

impl Observation {
    fn new(
        node: &Node<'_>,
        interval: Duration,
        dirty: &wake::Dirty,
        budget: FdBudget,
        events: mpsc::Sender<Event>,
    ) -> Result<Self> {
        let mut publisher = crate::observation::Publisher::new()?;
        let mut server = crate::observation::ipc::Server::new(&node.ledger.dir)?;
        server.supervise(budget, events);
        let channels = crate::observation::peer_channel::Registry::default();
        server.peers(channels.clone());
        let interests = crate::observation::peers::Interests::default();
        server.branches(interests.clone(), dirty.clone());
        let (commands, feed, activity) = crate::observation::live_activity::Authority::spawn(
            publisher.epoch().into(),
            System::default(),
        )?;
        let details = crate::observation::details::Collector::with_activity(feed.clone())?;
        let collector = crate::observation::collect::Collector::with_activity(feed.clone());
        server.activity(commands, feed);
        server.details(details.interests.clone());
        publisher.details(details.payloads.clone());
        server.bind(publisher.subscribe())?;
        let commits = match wake::Commits::start(node.ledger, dirty.clone()) {
            Ok(listener) => Some(listener),
            Err(error) => {
                eprintln!("dogsled service: observation commit wake unavailable: {error}");
                None
            }
        };
        Ok(Self {
            publisher,
            server,
            autonomy: None,
            collector,
            exchange: Exchange {
                peers: crate::observation::peers_runtime::Observers::new(channels),
                branches: crate::observation::peers::Branches::default(),
                interests,
                diagnostics: crate::observation::diagnostics::Diagnostics::default(),
                details,
                activity,
                dirty: dirty.clone(),
                timings: crate::observation::timing::PassTimings::default(),
            },
            _commits: commits,
            herdr: wake::Herdr::start(dirty.clone(), interval),
        })
    }

    /// A failed pass must not stop the lanes: admission, handoff and the watchdog do not
    /// depend on it. Readers get the last domains with a gap that names the failure, and the
    /// next pass tries again. `--once` has no next pass, so it returns the failure.
    fn settle(&mut self, refreshed: Result<()>, once: bool) -> Result<()> {
        let Err(error) = refreshed else {
            return Ok(());
        };
        if once {
            return Err(error);
        }
        let reported = self.exchange.diagnostics.fail(
            &mut self.publisher,
            &error.to_string(),
            now_ms(),
            |line| eprintln!("{line}"),
        );
        if let Err(unreported) = reported {
            eprintln!("dogsled service: observation pass failed: {error}; {unreported}");
        }
        Ok(())
    }

    /// The earliest of the schedule and the first baseline sample.
    fn due(next: Instant, baseline: Option<Instant>) -> Instant {
        baseline.map_or(next, |at| next.min(at))
    }

    fn timed_refresh(
        &mut self,
        node: &Node<'_>,
        policy: &Policy,
        dirty: &wake::Dirty,
        cycle: (u8, bool),
        scheduled: bool,
    ) -> Result<()> {
        let (domains, once) = cycle;
        self.exchange.timings.pass(
            domains
                | if scheduled {
                    crate::observation::timing::SCHEDULED
                } else {
                    0
                },
        );
        let result = self.refresh(
            node,
            policy,
            dirty,
            (
                if scheduled {
                    domains | wake::LOCAL
                } else {
                    domains
                },
                once,
            ),
        );
        self.exchange.timings.flush(Instant::now(), |line| {
            let sockets = self
                .server
                .meters()
                .map(accept::Meter::timing)
                .collect::<Vec<_>>()
                .join("; ");
            eprintln!("{line} sockets: {sockets}");
        });
        result
    }

    fn refresh(
        &mut self,
        node: &Node<'_>,
        policy: &Policy,
        dirty: &wake::Dirty,
        cycle: (u8, bool),
    ) -> Result<()> {
        let (domains, once) = cycle;
        let fleet = Fleet::producer(
            node.shell,
            node.ledger,
            policy,
            node.home.to_owned(),
            vec![crate::hosts::Host::local()],
        );
        let started = Instant::now();
        self.exchange.peers.retry(dirty.take_peers());
        self.exchange
            .timings
            .phase("peers.retry", started.elapsed());
        let started = Instant::now();
        let discovery = self.exchange.peers.discover(&fleet, dirty, once);
        self.exchange.timings.phase("discover", started.elapsed());
        if let Err(error) = discovery {
            eprintln!("dogsled peer discovery: {error}");
        }
        publish(
            node,
            &mut self.collector,
            &mut self.publisher,
            &mut self.herdr,
            (domains, once),
            &mut self.exchange,
            &fleet,
        )?;
        let published = self.publisher.current()?;
        if let Ok(view) = crate::observation::read::view::<crate::autonomy::PublishedAutonomy>(
            &published,
            crate::autonomy::VIEW,
        ) {
            match crate::autonomy::apply_changes(
                node.ledger,
                node.shell,
                self.server.questions(),
                self.autonomy.as_ref(),
                &view.panes,
                now_ms(),
            ) {
                Ok(()) => self.autonomy = Some(view.panes),
                Err(error) => eprintln!("dogsled autonomy requests: {error}"),
            }
        }
        Ok(())
    }
}

/// Lead launches drain independently of publication and the routine action lanes.
struct LeadWorker {
    wake: mpsc::SyncSender<()>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl LeadWorker {
    fn start(node: &Node<'_>, once: bool, send: &mpsc::Sender<Event>) -> Self {
        use crate::leads::{LaunchContext, requests};
        use std::sync::atomic::Ordering;

        let (wake, pending) = mpsc::sync_channel(1);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let send = send.clone();
        let mut ledger = node.ledger.clone();
        ledger.budget = crate::budget::Budget::default();
        let home = node.home.to_owned();
        let thread = std::thread::spawn(move || {
            let result = (|| {
                requests::recover(&ledger, crate::hosts::LOCAL)?;
                let shell = System::default();
                let context = LaunchContext {
                    shell: &shell,
                    ledger: &ledger,
                    home: &home,
                    herdr: None,
                };
                loop {
                    // The stop check is the admission point for one work attempt.
                    // Once admitted, a launch runs through its durable result write.
                    while !stopping.load(Ordering::Acquire) {
                        match requests::work(&context) {
                            Ok(true) => (),
                            Ok(false) => break,
                            Err(error) if once => return Err(error),
                            Err(error) => {
                                eprintln!("dogsled service lead requests: {error}");
                                break;
                            }
                        }
                    }
                    if once || stopping.load(Ordering::Acquire) || pending.recv().is_err() {
                        return Ok(());
                    }
                }
            })();
            let _ = send.send(Event::LeadsFinished(result));
        });
        Self {
            wake,
            stop,
            thread: Some(thread),
        }
    }

    fn wake(&self) {
        let _ = self.wake.try_send(());
    }

    fn drain(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        self.wake();
    }

    fn finished(&mut self, result: Result<()>) -> Result<()> {
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| Error::Invalid("service lead worker failed".into()))?;
        }
        result
    }
}

impl Drop for LeadWorker {
    fn drop(&mut self) {
        self.drain();
        let _ = self.finished(Ok(()));
    }
}

const BASELINE_SAMPLE_DELAY: Duration = Duration::from_secs(1);

fn start_sweep(
    node: &Node<'_>,
    policy: &Policy,
    send: &mpsc::Sender<Event>,
) -> std::thread::JoinHandle<()> {
    let mut ledger = node.ledger.clone();
    ledger.budget = crate::budget::Budget::default();
    let policy = policy.clone();
    let home = node.home.to_owned();
    let send = send.clone();
    std::thread::spawn(move || {
        let shell = System::default();
        let node = Node::new(&shell, &ledger, &policy, &home);
        let _ = send.send(Event::Swept(crate::sweep::requested(&node)));
    })
}

fn finish_sweep(
    sweep: &mut Option<std::thread::JoinHandle<()>>,
    dirty: &wake::Dirty,
    result: Result<()>,
) -> Result<()> {
    dirty.mark(wake::LOCAL);
    if let Some(handle) = sweep.take() {
        handle
            .join()
            .map_err(|_| Error::Invalid("service sweep worker failed".into()))?;
    }
    if let Err(error) = result {
        eprintln!("dogsled service sweep: {error}");
    }
    Ok(())
}

fn run(
    node: &Node<'_>,
    policy: &Policy,
    interval: Duration,
    once: bool,
    budget: FdBudget,
) -> Result<()> {
    let (send, recv) = mpsc::channel();
    let dirty = wake::Dirty::new(send.clone());
    let mut observation = Observation::new(node, interval, &dirty, budget, send.clone())?;
    let _listener = Listener::start(node.ledger, send.clone())
        .inspect_err(|error| {
            eprintln!("dogsled service: warning: cleanup wake socket unavailable: {error}");
        })
        .ok();
    let mut sweep: Option<std::thread::JoinHandle<()>> = None;
    let mut requested = false;
    let mut workers = Workers::new(Arc::new(crate::launch::ReleaseRetries::default()));
    let mut leads = LeadWorker::start(node, once, &send);
    let mut diagnostics = LaneDiagnostics::default();
    let mut next = Instant::now();
    let mut baseline = (!once).then(|| next + BASELINE_SAMPLE_DELAY);
    updates(node, policy, once, &send);
    loop {
        let scheduled = Instant::now() >= next;
        let baseline_due = baseline.take_if(|at| Instant::now() >= *at).is_some();
        let domains = dirty.take();
        diagnostics.sockets(node.ledger, observation.server.meters());
        let refreshed = observation.timed_refresh(
            node,
            policy,
            &dirty,
            (domains, once),
            scheduled || baseline_due,
        );
        let published = refreshed.is_ok();
        observation.settle(refreshed, once)?;
        if baseline_due && published {
            eprintln!("dogsled service: baseline sample published");
        }
        if scheduled {
            workers.start(node, policy, once, &send, &observation.publisher)?;
            next += interval;
        }
        // The socket only reduces latency. Recover pending requests on every publication
        // iteration, including when the socket cannot bind or a notification was lost.
        requested |= workers.requests(node, policy, once, &send, &observation.publisher)?;
        leads.wake();
        loop {
            if workers.drained() && leads.thread.is_none() && sweep.is_none() {
                observation.server.finish()?;
                eprintln!("dogsled service: exiting to start the new release");
                return Ok(());
            }
            if requested && sweep.is_none() && !workers.draining {
                requested = false;
                sweep = Some(start_sweep(node, policy, &send));
            }
            if once
                && workers.completed.iter().all(|done| *done)
                && leads.thread.is_none()
                && sweep.is_none()
            {
                return observation.server.finish();
            }
            let observation_due = Observation::due(next, baseline);
            match recv.recv_timeout(observation_due.saturating_duration_since(Instant::now())) {
                Ok(Event::Wake) => {
                    leads.wake();
                    requested |=
                        workers.requests(node, policy, once, &send, &observation.publisher)?;
                }
                Ok(Event::Restart) => {
                    workers.draining = true;
                    leads.drain();
                }
                Ok(Event::Observe) => {
                    leads.wake();
                    if dirty.pending() && !once {
                        break;
                    }
                }
                Ok(Event::LeadsFinished(result)) => leads.finished(result)?,
                Ok(Event::ServerStopped) => return observation.server.finish(),
                Ok(Event::Swept(result)) => finish_sweep(&mut sweep, &dirty, result)?,
                Ok(Event::Finished(lane, result)) => {
                    workers.finished(lane)?;
                    diagnostics.action(node.ledger, LANES[lane], result);
                    dirty.mark(wake::LEDGER);
                    if once {
                        if LANES[lane] == Lane::Handoff {
                            observation.timed_refresh(
                                node,
                                policy,
                                &dirty,
                                (wake::LEDGER, once),
                                false,
                            )?;
                        }
                        workers.start(node, policy, once, &send, &observation.publisher)?;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Error::Invalid("service worker disconnected".into()));
                }
            }
        }
    }
}
