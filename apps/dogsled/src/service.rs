//! Publication and routine lanes have independent clocks. Stop requests wake cleanup.
//! The continuous lane scheduler starts and records actions independently of publication.
//! Each action lane runs on its own thread, so a slow sweep never delays an admission.

use crate::config::Policy;
use crate::error::{Error, Result};
use crate::fd_budget::FdBudget;
use crate::hosts::Fleet;
use crate::ledger::{Ledger, now_ms};
use crate::node::Node;
use crate::shell::System;
use crate::{items, work};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

pub(crate) mod accept;
mod restarts;
mod scheduler;
#[cfg(test)]
mod tests;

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
    /// Finished lane passes that the next observation pass adds to its timing window.
    costs: Vec<(&'static str, crate::observation::timing::Cost)>,
}

impl LaneDiagnostics {
    fn record(&mut self, ledger: &Ledger, name: &'static str, error: Option<&str>) -> bool {
        // Every pass is recorded, but observation publishes only failing lanes. The pass of
        // a lane that was and stays healthy changes nothing that observation reads.
        match crate::store::observing(|| {
            crate::store::write(ledger, |tx| {
                crate::tables::record_lane(tx, name, error, now_ms())
            })
        }) {
            Ok(changed) => {
                if changed || error.is_some() {
                    wake::notify(ledger);
                }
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

    fn spent(&mut self, lane: Lane, cost: crate::observation::timing::Cost) {
        self.costs.push((lane.name(), cost));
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
    Finished(usize, Result<()>, crate::observation::timing::Cost),
    LanesReady,
    CheckQuota,
    StopLanes,
    LanesFinished(Result<()>),
    LeadsFinished(Result<()>),
    RestartsFinished(Result<()>),
    ServerStopped,
    /// A durable request (cleanup or quota refresh) may be pending.
    Wake,
    Swept(Result<()>),
    Observe,
    /// A newer release is installed. Finish the running lanes, then exit for the restart.
    Restart,
}

/// Check for releases on a thread of its own; a slow download never delays a lane. A new
/// file at this executable's path also restarts the service, as it does `dogsled web`,
/// whichever installer put it there.
fn updates(node: &Node<'_>, policy: &Policy, once: bool, send: &mpsc::Sender<Event>) {
    if once {
        return;
    }
    let restart = Restart(send.clone(), Arc::default());
    let executable = crate::update::Executable::started();
    let replaced = restart.clone();
    std::thread::spawn(move || {
        while !executable.replaced() {
            std::thread::sleep(crate::update::REPLACEMENT_CHECK);
        }
        replaced.send();
    });
    if policy.update.mode == crate::config::UpdateMode::Off {
        return;
    }
    let settings = policy.update.clone();
    let dir = node.ledger.dir.clone();
    std::thread::spawn(move || {
        crate::update::watch(&settings, &dir, &|| restart.send());
    });
}

/// The one restart event, from whichever check finds the new release first.
#[derive(Clone)]
struct Restart(mpsc::Sender<Event>, Arc<std::sync::atomic::AtomicBool>);

impl Restart {
    fn send(&self) {
        if !self.1.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let _ = self.0.send(Event::Restart);
        }
    }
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
        // A lost job comes first: it needs no other host, and it holds its checkout.
        crate::jobs::settle_lost(ledger, &shell)?;
        crate::prepare::disposition::settle_released_retirements(ledger)?;
        crate::launch::release_owned(&fleet, release_retries, now_ms())?;
        release_retries.release_strays(&fleet, now_ms(), |line| eprintln!("{line}"))?;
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
}

impl Workers {
    fn new(release_retries: Arc<crate::launch::ReleaseRetries>) -> Self {
        Self {
            release_retries,
            branch_probes: Arc::default(),
            handles: Default::default(),
            completed: [false; LANES.len()],
        }
    }

    fn idle(&self) -> bool {
        self.handles.iter().all(Option::is_none)
    }

    fn start_once(
        &mut self,
        node: &Node<'_>,
        policy: &Policy,
        send: &mpsc::Sender<Event>,
        source: &crate::observation::Publisher,
    ) -> Result<()> {
        let published = source.current()?;
        for (index, lane) in LANES.iter().enumerate() {
            if !self.completed[index] && ready(*lane, self.completed) {
                self.spawn(index, node, policy, send, &published);
            }
        }
        Ok(())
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
            let (result, cost) = crate::observation::timing::cost(|| {
                actions(
                    &ledger,
                    &policy,
                    home,
                    LANES[lane],
                    published,
                    &release_retries,
                    &branch_probes,
                )
            });
            let _ = send.send(Event::Finished(lane, result, cost));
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
            let gaps = branches.observe(node, &interests.current()?, now)?;
            // A pass that stopped at its budget leaves checks due: run the next pass now.
            if branches.due() {
                dirty.mark(wake::BRANCHES);
            }
            gaps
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
    first_frame: Option<mpsc::Sender<Event>>,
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
        let settings = crate::observation::settings::Authority::default();
        let details =
            crate::observation::details::Collector::with_activity(feed.clone(), settings.clone())?;
        let collector = crate::observation::collect::Collector::with_activity(feed.clone());
        server.activity(commands, feed);
        server.details(details.interests.clone());
        server.settings(settings);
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
            first_frame: None,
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
        } else {
            self.frame_ready();
        }
        Ok(())
    }

    /// Debug builds: with `DOGSLED_TEST_OBSERVATION_SETTLED`, record the opened Herdr
    /// subscriptions whenever no wake is pending and the baseline is not due. A CLI test
    /// then waits for the reconcile pass of a subscription, not for a quiet window.
    fn report_settled(&self, dirty: &wake::Dirty, baseline_due: bool) {
        let opened = self.herdr.opened();
        let settled = !baseline_due && !dirty.pending();
        #[cfg(debug_assertions)]
        if settled && let Some(path) = std::env::var_os("DOGSLED_TEST_OBSERVATION_SETTLED") {
            let path = std::path::PathBuf::from(path);
            let next = path.with_extension("next");
            if let Err(error) = std::fs::write(&next, opened.to_string())
                .and_then(|()| std::fs::rename(&next, &path))
            {
                eprintln!("dogsled service settled fixture: {error}");
            }
        }
        let _ = (opened, settled);
    }

    fn frame_ready(&mut self) {
        if let Some(send) = self.first_frame.take() {
            let _ = send.send(Event::LanesReady);
        }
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
        let cpu = crate::observation::timing::Cpu::now();
        let heap = crate::observation::timing::Heap::now;
        self.exchange
            .timings
            .flush(Instant::now(), cpu, heap, |line| {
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
        self.frame_ready();
        let published = self.publisher.current()?;
        if let Ok(view) = crate::observation::read::view::<crate::autonomy::PublishedAutonomy>(
            &published,
            crate::autonomy::VIEW,
        ) {
            match crate::autonomy::apply_changes(
                node.ledger,
                node.shell,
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

/// The first interval boundary after `now`. A pass that overran one or more intervals
/// skips them, so the missed passes do not run back to back.
fn following(mut next: Instant, interval: Duration, now: Instant) -> Instant {
    next += interval;
    while next <= now {
        next += interval;
    }
    next
}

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
    let (send, receive) = mpsc::channel();
    let dirty = wake::Dirty::new(send.clone());
    let mut observation = Observation::new(node, interval, &dirty, budget, send.clone())?;
    let diagnostics = Arc::new(Mutex::new(LaneDiagnostics::default()));
    let scheduler = (!once).then(|| {
        scheduler::Scheduler::start(
            node,
            policy,
            interval,
            observation.publisher.subscribe(),
            Arc::clone(&diagnostics),
            send.clone(),
        )
    });
    let requests = scheduler
        .as_ref()
        .map_or(&send, scheduler::Scheduler::sender);
    if scheduler.is_some() {
        observation.first_frame = Some(requests.clone());
    }
    let listener = Listener::start(node.ledger, requests.clone())
        .inspect_err(|error| {
            eprintln!("dogsled service: warning: cleanup wake socket unavailable: {error}");
        })
        .ok();
    let leads = LeadWorker::start(node, once, &send);
    let restarts = restarts::RestartWorker::start(node, policy, once, &send, dirty.clone());
    let next = Instant::now();
    updates(node, policy, once, requests);
    Service {
        leads,
        restarts,
        _listener: listener,
        scheduler,
        observation,
        diagnostics,
        workers: once.then(|| Workers::new(Arc::default())),
        sweep: None,
        requested: false,
        draining: false,
        send,
        receive,
        dirty,
    }
    .publish_and_wait(node, policy, interval, once, next)
}

/// The observation loop owns publication, cleanup, and the one-shot action pass.
struct Service {
    leads: LeadWorker,
    restarts: restarts::RestartWorker,
    _listener: Option<Listener>,
    scheduler: Option<scheduler::Scheduler>,
    observation: Observation,
    diagnostics: Arc<Mutex<LaneDiagnostics>>,
    workers: Option<Workers>,
    sweep: Option<std::thread::JoinHandle<()>>,
    requested: bool,
    draining: bool,
    send: mpsc::Sender<Event>,
    receive: mpsc::Receiver<Event>,
    dirty: wake::Dirty,
}

impl Service {
    fn publish_and_wait(
        &mut self,
        node: &Node<'_>,
        policy: &Policy,
        interval: Duration,
        once: bool,
        mut next: Instant,
    ) -> Result<()> {
        let mut baseline = (!once).then(|| next + BASELINE_SAMPLE_DELAY);
        loop {
            let interval_due = Instant::now() >= next;
            let baseline_due = baseline.take_if(|at| Instant::now() >= *at).is_some();
            let domains = self.dirty.take();
            let costs = {
                let mut diagnostics = self
                    .diagnostics
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                diagnostics.sockets(node.ledger, self.observation.server.meters());
                std::mem::take(&mut diagnostics.costs)
            };
            for (lane, cost) in costs {
                self.observation.exchange.timings.lane(lane, cost);
            }
            let refreshed = self.observation.timed_refresh(
                node,
                policy,
                &self.dirty,
                (domains, once),
                interval_due || baseline_due,
            );
            let published = refreshed.is_ok();
            self.observation.settle(refreshed, once)?;
            if baseline_due && published {
                eprintln!("dogsled service: baseline sample published");
            }
            if interval_due {
                if let Some(workers) = &mut self.workers
                    && !self.draining
                {
                    workers.start_once(node, policy, &self.send, &self.observation.publisher)?;
                }
                next = following(next, interval, Instant::now());
            }
            // Recover durable requests even when their wake was lost or the socket could not bind.
            if !self.draining {
                if let Some(scheduler) = &self.scheduler {
                    let _ = scheduler.sender().send(Event::CheckQuota);
                }
                self.requested |= crate::sweep::pending(node.ledger)?;
            }
            self.leads.wake();
            self.restarts.wake();
            if !self.wait(
                node,
                policy,
                once,
                (Observation::due(next, baseline), baseline.is_some()),
            )? {
                return Ok(());
            }
        }
    }

    /// Process events until a refresh is due or the service finishes. `due` is when the
    /// next refresh is due and whether the baseline sample is still due.
    fn wait(
        &mut self,
        node: &Node<'_>,
        policy: &Policy,
        once: bool,
        due: (Instant, bool),
    ) -> Result<bool> {
        let (observation_due, baseline_due) = due;
        loop {
            self.observation.report_settled(&self.dirty, baseline_due);
            if self.draining
                && self.scheduler.is_none()
                && self.workers.as_ref().is_none_or(Workers::idle)
                && self.leads.thread.is_none()
                && self.restarts.thread.is_none()
                && self.sweep.is_none()
            {
                self.observation.server.finish()?;
                eprintln!("dogsled service: exiting to start the new release");
                return Ok(false);
            }
            if self.requested && self.sweep.is_none() && !self.draining {
                self.requested = false;
                self.sweep = Some(start_sweep(node, policy, &self.send));
            }
            if self
                .workers
                .as_ref()
                .is_some_and(|workers| workers.completed.iter().all(|done| *done))
                && self.leads.thread.is_none()
                && self.restarts.thread.is_none()
                && self.sweep.is_none()
            {
                self.observation.server.finish()?;
                return Ok(false);
            }
            match self
                .receive
                .recv_timeout(observation_due.saturating_duration_since(Instant::now()))
            {
                Ok(Event::Wake) => {
                    self.leads.wake();
                    self.restarts.wake();
                    if !self.draining {
                        self.requested |= crate::sweep::pending(node.ledger)?;
                    }
                }
                Ok(Event::Restart) => {
                    self.draining = true;
                    self.leads.drain();
                    self.restarts.drain();
                }
                Ok(Event::LanesFinished(result)) => {
                    if let Some(scheduler) = self.scheduler.take() {
                        scheduler.finished()?;
                    }
                    result?;
                }
                Ok(Event::LanesReady | Event::CheckQuota | Event::StopLanes) => {
                    return Err(Error::Invalid("unexpected scheduler event".into()));
                }
                Ok(Event::Observe) => {
                    self.leads.wake();
                    if self.dirty.pending() && !once {
                        return Ok(true);
                    }
                }
                Ok(Event::LeadsFinished(result)) => self.leads.finished(result)?,
                Ok(Event::RestartsFinished(result)) => self.restarts.finished(result)?,
                Ok(Event::ServerStopped) => {
                    self.observation.server.finish()?;
                    return Ok(false);
                }
                Ok(Event::Swept(result)) => finish_sweep(&mut self.sweep, &self.dirty, result)?,
                Ok(Event::Finished(lane, result, cost)) => {
                    self.finish_once_lane(node, policy, lane, (result, cost))?;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => return Ok(true),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Error::Invalid("service worker disconnected".into()));
                }
            }
        }
    }

    fn finish_once_lane(
        &mut self,
        node: &Node<'_>,
        policy: &Policy,
        lane: usize,
        finished: (Result<()>, crate::observation::timing::Cost),
    ) -> Result<()> {
        let Some(workers) = &mut self.workers else {
            return Err(Error::Invalid("unexpected action completion".into()));
        };
        workers.finished(lane)?;
        let (result, cost) = finished;
        let mut diagnostics = self
            .diagnostics
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        diagnostics.action(node.ledger, LANES[lane], result);
        diagnostics.spent(LANES[lane], cost);
        drop(diagnostics);
        self.dirty.mark(wake::LEDGER);
        if LANES[lane] == Lane::Handoff {
            self.observation.timed_refresh(
                node,
                policy,
                &self.dirty,
                (wake::LEDGER, true),
                false,
            )?;
        }
        if !self.draining {
            workers.start_once(node, policy, &self.send, &self.observation.publisher)?;
        }
        Ok(())
    }
}
