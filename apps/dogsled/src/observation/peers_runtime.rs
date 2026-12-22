//! Service-lifetime peer workers. Each discovered peer owns one held observation session.

use super::peer_channel::{Connection, Registry, Session, Start};
use super::peers::{self, Ingestion, PeerExtensions};
use super::project::{self, LocalInputs, pull_requests::HostPullRequests};
use super::{Availability, Gap, PeerSource, Publication, Views};
use crate::config::Thresholds;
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

/// Inputs read by compose and its status, sidebar, scoped and portal projections:
/// - The local capture (including ownership, gaps, and frozen `local.now` used by
///   watchdog, boards, sidebar ages and inbox ages). Its identity covers `input.local`
///   (lead starts) and the incoming `sources.local`. Compose overwrites `owner_inbox`.
/// - Ordered host reports and thresholds. Peer reports include the reservations left
///   after expiry and the exact stale-age text calculated by `cached_report`.
/// - Incoming `input.gaps` plus the `peer_gaps` output, raw and effective peer sources
///   (epoch, revision, receipt time, availability, retry tokens), freshness-adjusted
///   ownership, and peer inboxes, pull requests, lead teams and repository decisions.
/// - Report freshness at `now` (ownership and peer gaps) and at `input.published_ms`
///   (agent state, reply and model). Only `portal.data.published_ms` copies the raw
///   publication time; `Composed::restore` updates it without recomposing.
struct ComposeInputs {
    local: Arc<LocalInputs>,
    reports: Vec<HostReport>,
    freshness: Vec<(bool, bool)>,
    limits: Thresholds,
    gaps: Vec<Gap>,
    sources: BTreeMap<String, PeerSource>,
    peer_sources: BTreeMap<String, PeerSource>,
    ownership: BTreeMap<String, peers::Ownership>,
    extensions: PeerExtensions,
}

impl ComposeInputs {
    fn same_as(&self, other: &Self) -> bool {
        let PeerExtensions {
            inboxes,
            pull_requests,
            lead_teams,
            repository_decisions,
        } = &self.extensions;
        Arc::ptr_eq(&self.local, &other.local)
            && same_thresholds(&self.limits, &other.limits)
            && self.gaps == other.gaps
            && self.sources == other.sources
            && self.peer_sources == other.peer_sources
            && self.ownership == other.ownership
            && *inboxes == other.extensions.inboxes
            && *pull_requests == other.extensions.pull_requests
            && *lead_teams == other.extensions.lead_teams
            && *repository_decisions == other.extensions.repository_decisions
            && self.freshness == other.freshness
            && self.reports.len() == other.reports.len()
            && self
                .reports
                .iter()
                .zip(&other.reports)
                .all(|(a, b)| same_report(a, b))
    }
}

fn same_thresholds(a: &Thresholds, b: &Thresholds) -> bool {
    a == b
        && a.free_core_fraction_min.to_bits() == b.free_core_fraction_min.to_bits()
        && a.disk_free_min_percent.to_bits() == b.disk_free_min_percent.to_bits()
        && a.reservation_load.to_bits() == b.reservation_load.to_bits()
}

fn same_report(a: &HostReport, b: &HostReport) -> bool {
    let HostReport {
        service_lanes,
        host,
        service,
        reachable,
        sampled_ms,
        probe,
        headroom,
        error,
        failure,
        jobs,
        handoffs,
        holds,
        retry_ms,
        job_validity,
    } = a;
    *host == b.host
        && *reachable == b.reachable
        && *service == b.service
        && *sampled_ms == b.sampled_ms
        && *service_lanes == b.service_lanes
        && *error == b.error
        && *failure == b.failure
        && *retry_ms == b.retry_ms
        && *job_validity == b.job_validity
        && *probe == b.probe
        && *headroom == b.headroom
        // Signed zero compares equal as f64 but has different serialized bytes.
        && probe.as_ref().zip(b.probe.as_ref()).is_none_or(|(a, b)| {
            a.load1.to_bits() == b.load1.to_bits()
                && a.disk_free_percent.to_bits() == b.disk_free_percent.to_bits()
                && a.busy.map(f64::to_bits) == b.busy.map(f64::to_bits)
        })
        && headroom.as_ref().zip(b.headroom.as_ref()).is_none_or(|(a, b)| {
            a.headroom.to_bits() == b.headroom.to_bits()
        })
        && *jobs == b.jobs
        && *handoffs == b.handoffs
        && *holds == b.holds
}

struct Composed {
    inputs: ComposeInputs,
    views: Views,
    gaps: Vec<Gap>,
    local_sources: BTreeMap<String, u64>,
    inbox: serde_json::Value,
}

impl Composed {
    fn restore(&self, input: &mut Publication) {
        input.views.clone_from(&self.views);
        input.gaps.clone_from(&self.gaps);
        input.sources.local.clone_from(&self.local_sources);
        input
            .local
            .insert(project::inbox::DOMAIN.into(), self.inbox.clone());
        input.local.remove(project::STATUS_INPUT);
        // The only view field that just copies the current publication timestamp is
        // portal.data.published_ms. Other ages use captured time or affect the key above.
        let now = serde_json::Value::from(input.published_ms);
        if input.views["portal"]["data"]["published_ms"] != now
            && let Some(portal) = input.views.get_mut("portal")
        {
            portal["data"]["published_ms"] = now;
        }
    }
}

#[derive(Default)]
pub(crate) struct Observers {
    hosts: Vec<Host>,
    channels: Registry,
    workers: BTreeMap<String, Worker>,
    discovered_ms: Option<u64>,
    projector: project::Projector,
    composed: Option<Composed>,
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
        let mut peer_sources = BTreeMap::new();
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
            peer_sources.insert(host.id.clone(), source.clone());
            peer_gaps(host, &report, source, &state.gaps, input, now);
            reports.push(report);
        }
        let key = ComposeInputs {
            local,
            freshness: reports
                .iter()
                .map(|report| (report.fresh(now), report.fresh(input.published_ms)))
                .collect(),
            reports,
            limits: fleet.thresholds(),
            gaps: input.gaps.clone(),
            sources: input.sources.peers.clone(),
            peer_sources,
            ownership,
            extensions,
        };
        if let Some(previous) = &self.composed
            && previous.inputs.same_as(&key)
        {
            previous.restore(input);
            return Ok(());
        }
        project::compose(
            &key.local,
            key.reports.clone(),
            &key.limits,
            input,
            key.ownership.clone(),
            &key.extensions,
        )?;
        self.composed = Some(Composed {
            inputs: key,
            views: input.views.clone(),
            gaps: input.gaps.clone(),
            local_sources: input.sources.local.clone(),
            inbox: input.local[project::inbox::DOMAIN].clone(),
        });
        Ok(())
    }
}

#[cfg(test)]
impl Observers {
    pub(super) fn set_peer(
        &mut self,
        host: &Host,
        cached: crate::hosts::Cached,
        source: PeerSource,
        inbox: Option<super::project::inbox::OwnerInbox>,
    ) {
        if self.hosts.is_empty() {
            self.hosts.push(host.clone());
        }
        self.workers.insert(
            host.id.clone(),
            Worker {
                host: host.clone(),
                state: Arc::new(Mutex::new(State {
                    cached: Some(cached),
                    sources: BTreeMap::from([(host.id.clone(), source)]),
                    ownership: peers::Ownership {
                        current: true,
                        ..Default::default()
                    },
                    inbox: inbox.map(Arc::new),
                    ..Default::default()
                })),
                thread: None,
            },
        );
    }

    pub(super) fn clear_composed(&mut self) {
        self.composed = None;
    }
}

pub(super) fn peer_gaps(
    host: &Host,
    report: &HostReport,
    mut source: PeerSource,
    exported: &[Gap],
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
    // The peer's own host gap is why its source failed; the peer gap carries it.
    let host_gap = exported.iter().find(|gap| gap.domain == "host");
    if source.availability != Availability::Available {
        let detail = match (&source.availability, host_gap) {
            (Availability::Failed, Some(gap)) => format!("host observation failed: {}", gap.detail),
            _ => report.not_current_at(now),
        };
        input.gaps.push(Gap {
            domain: format!("peer:{}", host.id),
            availability: source.availability.clone(),
            detail,
        });
    }
    input.gaps.extend(
        exported
            .iter()
            .filter(|gap| {
                gap.domain != "host"
                    && (gap.availability != Availability::Stale
                        || source.availability != Availability::Stale)
            })
            .map(|gap| match gap.domain.as_str() {
                "branches" => Gap {
                    domain: format!("peer:{}:branches", host.id),
                    availability: gap.availability.clone(),
                    detail: if gap.availability == Availability::Stale {
                        "branch observation requires fresh execution-host facts".into()
                    } else {
                        format!("peer branch observation failed: {}", gap.detail)
                    },
                },
                domain => Gap {
                    domain: format!("peer:{}:{domain}", host.id),
                    ..gap.clone()
                },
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

    fn refresh(&self, ingestion: &mut Ingestion, now: u64) -> Result<bool> {
        crate::store::observing(|| {
            let interests = ingestion.interests(self.fleet.ledger, &self.host.id, now)?;
            ingestion.refresh(self.fleet, self.host, now, interests, false)
        })
    }

    fn once(&self) {
        let mut ingestion = Ingestion::default();
        let retry = self.dirty.take_peer(&self.host.id);
        let result = self.refresh(&mut ingestion, now_ms());
        self.publish(&mut ingestion, result, retry);
    }

    pub(super) fn run(&self, mut start: impl FnMut() -> Result<Start>) {
        let mut ingestion = Ingestion::default();
        let mut backoff = crate::backoff::Backoff::default();
        let mut retry = None;
        while !self.stopped() {
            if let Some(token) = self.dirty.take_peer(&self.host.id) {
                ingestion.retried();
                retry = Some(token);
            }
            let now = now_ms();
            if retry.is_none() && !backoff.ready(now) {
                thread::park_timeout(Duration::from_millis(backoff.next_ms.saturating_sub(now)));
                continue;
            }
            self.channels.set(self.host, Connection::Unavailable);
            let failure = match start() {
                Ok(Start::Ready(mut session)) => {
                    self.channels
                        .set(self.host, Connection::Ready(session.link.clone()));
                    self.held(&mut session, &mut ingestion, &mut retry, &mut backoff)
                }
                Ok(Start::Older) => {
                    self.compatibility(&mut ingestion, &mut retry);
                    backoff.reset();
                    None
                }
                Err(error) => Some(error),
            };
            if let Some(error) = failure
                && !self.stopped()
            {
                self.channels.set(self.host, Connection::Unavailable);
                let now = now_ms();
                backoff.fail(now, &self.host.id);
                let result = crate::store::observing(|| {
                    ingestion.disconnected(self.fleet, self.host, now, error)
                });
                self.publish(&mut ingestion, result, retry.take());
            }
        }
        if let Some(token) = retry {
            self.dirty.finish_peer(&self.host.id, &token);
        }
        self.channels.remove(self.host);
    }

    fn held(
        &self,
        session: &mut Session,
        ingestion: &mut Ingestion,
        retry: &mut Option<String>,
        backoff: &mut crate::backoff::Backoff,
    ) -> Option<Error> {
        use std::time::Instant;
        let mut due = Instant::now();
        let mut received = Instant::now();
        let mut awaiting_reply = true;
        let mut requested = false;
        while !self.stopped() && !session.is_closed() {
            if let Some(token) = self.dirty.take_peer(&self.host.id) {
                ingestion.retried();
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
                    return Some(Error::Invalid("peer channel unavailable".into()));
                }
                backoff.reset();
                self.publish(
                    ingestion,
                    result,
                    if requested { retry.take() } else { None },
                );
                received = Instant::now();
                if awaiting_reply {
                    due = received;
                }
                awaiting_reply = false;
            }
            if Instant::now() >= due || (retry.is_some() && !requested) {
                if (awaiting_reply || retry.is_some()) && requested {
                    // A whole export can take longer than one cadence to arrive.
                    if !session.streaming(CADENCE) {
                        return Some(Error::Deadline("peer channel reply timed out".into()));
                    }
                    due = Instant::now() + CADENCE;
                    continue;
                }
                let now = now_ms();
                let interests = if ingestion.may_request_interests(now) {
                    match crate::store::observing(|| {
                        ingestion.interests(self.fleet.ledger, &self.host.id, now)
                    }) {
                        Ok(interests) => interests,
                        Err(error) => {
                            self.publish(ingestion, Err(error), None);
                            return Some(Error::Invalid("peer channel unavailable".into()));
                        }
                    }
                } else {
                    Vec::new()
                };
                // A healthy TCP connection is not proof that the export stream
                // still advances. Ask for the current export without a cursor
                // after silence; only a missing reply warrants reconnecting.
                let silent = received.elapsed() >= Duration::from_millis(crate::node::STALE_MS);
                let cursor = if silent || !requested {
                    None
                } else {
                    ingestion.cursor()
                };
                if !session.export(interests, cursor, !requested || silent) {
                    return Some(session.ended());
                }
                awaiting_reply |= silent;
                requested = true;
                due = Instant::now() + CADENCE;
            }
            thread::park_timeout(due.saturating_duration_since(Instant::now()));
        }
        (!self.stopped()).then(|| session.ended())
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
                // A release with no channel serves base exports, never routed reads or follows.
                let result = self.refresh(ingestion, now_ms());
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
            receipt(source, previous.as_ref(), retry.clone());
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
        if let Some(token) = retry {
            self.dirty.finish_peer(&self.host.id, &token);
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
