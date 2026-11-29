//! Service-lifetime peer workers. Each discovered peer owns one held observation session.

use super::peer_channel::{Connection, Registry, Session, Start};
use super::peers::{self, Ingestion, PeerExtensions};
use super::project::pull_requests::HostPullRequests;
use super::{Availability, Gap, PeerSource, Publication};
use crate::error::{Error, Result};
use crate::hosts::{Fleet, Host, HostReport};
use crate::ledger::now_ms;
use crate::service::wake::{Dirty, PEERS};
use crate::shell::System;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Clone, Default)]
pub(super) struct State {
    pub(super) stopped: bool,
    sources: BTreeMap<String, PeerSource>,
    gaps: Vec<Gap>,
    cached: Option<crate::hosts::Cached>,
    ownership: peers::Ownership,
    inbox: Option<Arc<super::project::inbox::OwnerInbox>>,
    pull_requests: Option<Arc<HostPullRequests>>,
    lead_teams: Option<Arc<super::project::lead_teams::HostLeadTeams>>,
    repository_decisions: Option<Arc<super::project::repository_decisions::HostDecisions>>,
}

pub(super) fn receipt(
    source: &mut PeerSource,
    previous: Option<&PeerSource>,
    token: Option<String>,
) {
    source.retry_tokens = previous.map_or_else(Vec::new, |source| source.retry_tokens.clone());
    if let Some(token) = token {
        source.retry_tokens.push(token);
        let excess = source.retry_tokens.len().saturating_sub(64);
        source.retry_tokens.drain(..excess);
    }
}

type Shared = Arc<Mutex<State>>;

struct Worker {
    host: Host,
    state: Shared,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stopped = true;
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

#[derive(Default)]
pub(crate) struct Observers {
    hosts: Vec<Host>,
    channels: Registry,
    workers: BTreeMap<String, Worker>,
    discovered_ms: Option<u64>,
    projector: super::project::Projector,
}

impl Observers {
    pub fn new(channels: Registry) -> Self {
        Self {
            channels,
            ..Self::default()
        }
    }

    /// Discovery belongs to the peer cadence, never to local evidence invalidation.
    pub fn discover(&mut self, fleet: &Fleet<'_>, dirty: &Dirty, once: bool) -> Result<()> {
        let now = now_ms();
        if self
            .discovered_ms
            .is_some_and(|at| now.checked_sub(at).is_some_and(|elapsed| elapsed < 10_000))
        {
            return Ok(());
        }
        self.discovered_ms = Some(now);
        let discovered = crate::hosts::ObserverFleet::discover(
            fleet.shell,
            fleet.ledger,
            fleet.policy,
            fleet.home.clone(),
        )?;
        self.hosts = discovered.0.hosts;
        self.workers.retain(|id, worker| {
            let keep = self
                .hosts
                .iter()
                .any(|host| &host.id == id && host == &worker.host);
            if !keep {
                self.channels.remove(&worker.host);
            }
            keep
        });
        for host in self.hosts.iter().filter(|host| !host.is_local()) {
            if self.workers.contains_key(&host.id) {
                continue;
            }
            let host = host.clone();
            let ledger = fleet.ledger.clone();
            let policy = fleet.policy.clone();
            let home = fleet.home.clone();
            let dirty = dirty.clone();
            let state = Arc::new(Mutex::new(State::default()));
            let shared = Arc::clone(&state);
            let target = host.clone();
            let channels = self.channels.clone();
            let thread = thread::spawn(move || {
                let mut ledger = ledger;
                ledger.budget = crate::budget::Budget::default();
                let shell = System::default();
                let fleet = Fleet::producer(&shell, &ledger, &policy, home, vec![target.clone()]);
                let worker = Driver {
                    host: &target,
                    fleet: &fleet,
                    shared: &shared,
                    dirty: &dirty,
                    channels: &channels,
                };
                if once {
                    worker.once();
                } else {
                    worker.run(|| Session::start(&target, fleet.channel_command(&target)));
                }
            });
            self.workers.insert(
                host.id.clone(),
                Worker {
                    host,
                    state,
                    thread: Some(thread),
                },
            );
        }
        if once {
            for worker in self.workers.values_mut() {
                if let Some(thread) = worker.thread.take() {
                    thread
                        .join()
                        .map_err(|_| Error::Invalid("peer observation worker failed".into()))?;
                }
            }
        }
        Ok(())
    }

    pub fn retry(&self, hosts: std::collections::BTreeSet<String>) {
        for host in hosts {
            if let Some(thread) = self
                .workers
                .get(&host)
                .and_then(|worker| worker.thread.as_ref())
            {
                thread.thread().unpark();
            }
        }
    }

    pub fn compose(
        &mut self,
        fleet: &Fleet<'_>,
        input: &mut Publication,
        now: u64,
        mut reports: Vec<HostReport>,
    ) -> Result<()> {
        let local = self.projector.inputs(fleet, input);
        let mut ownership = BTreeMap::new();
        let mut extensions = PeerExtensions::default();
        for host in self.hosts.iter().filter(|host| !host.is_local()) {
            let state = self
                .workers
                .get(&host.id)
                .map(|worker| {
                    worker
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clone()
                })
                .unwrap_or_default();
            let report = fleet.cached_report(host, state.cached.unwrap_or_default(), now);
            let source = state.sources.get(&host.id).cloned().unwrap_or(PeerSource {
                epoch: String::new(),
                local_revision: 0,
                received_ms: 0,
                retry_tokens: Vec::new(),
                availability: Availability::Unavailable,
            });
            let mut owned = state.ownership;
            owned.current &= source.availability == Availability::Available && report.fresh(now);
            ownership.insert(host.id.clone(), owned);
            if let Some(inbox) = state.inbox {
                extensions.inboxes.insert(host.id.clone(), inbox);
            }
            if let Some(pulls) = state.pull_requests {
                extensions.pull_requests.insert(host.id.clone(), pulls);
            }
            if let Some(teams) = state.lead_teams {
                extensions.lead_teams.insert(host.id.clone(), teams);
            }
            if let Some(decisions) = state.repository_decisions {
                extensions
                    .repository_decisions
                    .insert(host.id.clone(), decisions);
            }
            peer_gaps(host, &report, source, &state.gaps, input, now);
            reports.push(report);
        }
        super::project::compose(
            &local,
            reports,
            &fleet.policy.into(),
            input,
            ownership,
            &extensions,
        )
    }
}

pub(super) fn peer_gaps(
    host: &Host,
    report: &HostReport,
    mut source: PeerSource,
    branches: &[Gap],
    input: &mut Publication,
    now: u64,
) {
    if source.availability == Availability::Available && !report.fresh(now) {
        source.availability = Availability::Stale;
    }
    if source.availability == Availability::Stale {
        input.gaps.push(Gap {
            domain: format!("peer:{}:branches", host.id),
            availability: Availability::Stale,
            detail: "branch observation requires fresh execution-host facts".into(),
        });
    }
    if source.availability != Availability::Available {
        input.gaps.push(Gap {
            domain: format!("peer:{}", host.id),
            availability: source.availability.clone(),
            detail: report.condition(),
        });
    }
    input.gaps.extend(
        branches
            .iter()
            .filter(|gap| {
                gap.availability != Availability::Stale
                    || source.availability != Availability::Stale
            })
            .map(|gap| Gap {
                domain: format!("peer:{}:branches", host.id),
                availability: gap.availability.clone(),
                detail: if gap.availability == Availability::Stale {
                    "branch observation requires fresh execution-host facts"
                } else {
                    "peer branch observation failed"
                }
                .into(),
            }),
    );
    input.sources.peers.insert(host.id.clone(), source);
}

pub(super) struct Driver<'a> {
    pub(super) host: &'a Host,
    pub(super) fleet: &'a Fleet<'a>,
    pub(super) shared: &'a Shared,
    pub(super) dirty: &'a Dirty,
    pub(super) channels: &'a Registry,
}

const CADENCE: Duration = Duration::from_secs(10);
const COMPAT_PROBE: Duration = Duration::from_secs(60);

impl Driver<'_> {
    fn stopped(&self) -> bool {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stopped
    }

    fn interests(&self, now: u64) -> Result<Vec<crate::drop::Checked>> {
        peers::interests(self.fleet.ledger, &self.host.id, now)
    }

    fn once(&self) {
        let mut ingestion = Ingestion::default();
        let now = now_ms();
        let result = crate::store::observing(|| {
            ingestion.refresh(self.fleet, self.host, now, self.interests(now)?, false)
        });
        self.publish(&mut ingestion, result, self.dirty.take_peer(&self.host.id));
    }

    pub(super) fn run(&self, mut start: impl FnMut() -> Result<Start>) {
        let mut ingestion = Ingestion::default();
        let mut backoff = crate::backoff::Backoff::default();
        let mut retry = None;
        while !self.stopped() {
            retry = self.dirty.take_peer(&self.host.id).or(retry);
            let now = now_ms();
            if retry.is_none() && !backoff.ready(now) {
                thread::park_timeout(Duration::from_millis(backoff.next_ms.saturating_sub(now)));
                continue;
            }
            self.channels.set(self.host, Connection::Unavailable);
            let failed = match start() {
                Ok(Start::Ready(mut session)) => {
                    self.channels
                        .set(self.host, Connection::Ready(session.link.clone()));
                    self.held(&mut session, &mut ingestion, &mut retry, &mut backoff)
                }
                Ok(Start::Older) => {
                    self.compatibility(&mut ingestion, &mut retry);
                    backoff.reset();
                    false
                }
                Err(_) => true,
            };
            if failed && !self.stopped() {
                self.channels.set(self.host, Connection::Unavailable);
                let now = now_ms();
                backoff.fail(now, &self.host.id);
                let result =
                    crate::store::observing(|| ingestion.disconnected(self.fleet, self.host, now));
                self.publish(&mut ingestion, result, retry.take());
            }
        }
        self.channels.remove(self.host);
    }

    fn held(
        &self,
        session: &mut Session,
        ingestion: &mut Ingestion,
        retry: &mut Option<String>,
        backoff: &mut crate::backoff::Backoff,
    ) -> bool {
        use std::time::Instant;
        let mut due = Instant::now();
        let mut first = true;
        let mut requested = false;
        while !self.stopped() && !session.is_closed() {
            if let Some(token) = self.dirty.take_peer(&self.host.id) {
                *retry = Some(token);
                requested = false;
            }
            if let Some(export) = session.take_export() {
                let now = now_ms();
                let result = crate::store::observing(|| {
                    ingestion.pushed(self.fleet, self.host, now, export)
                });
                if result.is_err() {
                    self.publish(ingestion, result, None);
                    return true;
                }
                backoff.reset();
                self.publish(
                    ingestion,
                    result,
                    if requested { retry.take() } else { None },
                );
                if first {
                    due = Instant::now();
                }
                first = false;
            }
            if Instant::now() >= due || (retry.is_some() && !requested) {
                if (first || retry.is_some()) && requested {
                    return true;
                }
                let now = now_ms();
                let interests = if ingestion.may_request_interests(now) {
                    match crate::store::observing(|| self.interests(now)) {
                        Ok(interests) => interests,
                        Err(error) => {
                            self.publish(ingestion, Err(error), None);
                            return true;
                        }
                    }
                } else {
                    Vec::new()
                };
                if !session.export(interests, ingestion.cursor(), !requested) {
                    return true;
                }
                requested = true;
                due = Instant::now() + CADENCE;
            }
            thread::park_timeout(due.saturating_duration_since(Instant::now()));
        }
        !self.stopped()
    }

    fn compatibility(&self, ingestion: &mut Ingestion, retry: &mut Option<String>) {
        let deadline = std::time::Instant::now() + COMPAT_PROBE;
        let mut due = std::time::Instant::now();
        while !self.stopped() && std::time::Instant::now() < deadline {
            *retry = self.dirty.take_peer(&self.host.id).or(retry.take());
            if retry.is_some() || std::time::Instant::now() >= due {
                if retry.is_some() {
                    ingestion.reset();
                }
                let now = now_ms();
                // A release with no channel serves base exports, never routed reads or follows.
                let result = crate::store::observing(|| {
                    ingestion.refresh(self.fleet, self.host, now, self.interests(now)?, false)
                });
                let connection = if ingestion
                    .cached
                    .as_ref()
                    .is_some_and(|cache| cache.reachable)
                {
                    Connection::Older
                } else {
                    Connection::Unavailable
                };
                self.channels.set(self.host, connection);
                self.publish(ingestion, result, retry.take());
                due = std::time::Instant::now() + CADENCE;
            }
            thread::park_timeout(
                deadline
                    .min(due)
                    .saturating_duration_since(std::time::Instant::now()),
            );
        }
    }

    fn publish(&self, ingestion: &mut Ingestion, result: Result<bool>, retry: Option<String>) {
        let local_changes = ingestion.take_local_changes();
        let mut state = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = state.sources.get(&self.host.id).cloned();
        if let Some(source) = &mut ingestion.source {
            receipt(source, previous.as_ref(), retry);
        }
        state.cached.clone_from(&ingestion.cached);
        let ownership_changed = state.ownership != ingestion.ownership;
        state.ownership.clone_from(&ingestion.ownership);
        let inbox_changed = state.inbox != ingestion.inbox;
        state.inbox.clone_from(&ingestion.inbox);
        let pulls_changed = state.pull_requests != ingestion.pull_requests;
        state.pull_requests.clone_from(&ingestion.pull_requests);
        let lead_work_changed = state.lead_teams != ingestion.lead_teams
            || state.repository_decisions != ingestion.repository_decisions;
        state.lead_teams.clone_from(&ingestion.lead_teams);
        state
            .repository_decisions
            .clone_from(&ingestion.repository_decisions);
        let gaps = ingestion.gaps();
        let gaps_changed = state.gaps != gaps;
        state.gaps = gaps;
        if let Some(source) = &ingestion.source {
            state.sources.insert(self.host.id.clone(), source.clone());
        }
        if result.as_ref().is_ok_and(|changed| *changed)
            || previous.as_ref() != ingestion.source.as_ref()
            || gaps_changed
            || ownership_changed
            || inbox_changed
            || pulls_changed
            || lead_work_changed
            || local_changes != 0
        {
            self.dirty.mark(PEERS | local_changes);
        }
        if let Err(error) = result {
            eprintln!("dogsled peer {}: {error}", self.host.label);
        }
    }
}
