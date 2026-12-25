//! Observer-owned peer exchange. Only host-owned domains cross the host boundary;
//! fleet projections and their revisions never become peer inputs.

use super::project::inbox::{DOMAIN as OWNER_INBOX, OwnerInbox, PeerInboxes};
use super::project::lead_teams::{DOMAIN as LEAD_TEAMS, HostLeadTeams};
use super::project::pull_requests::{HostPullRequests, PeerPullRequests};
use super::project::repository_decisions::{DOMAIN as REPOSITORY_DECISIONS, HostDecisions};
use super::pull_requests::DOMAIN as PULL_REQUESTS;
use super::{Availability, Domains, Gap, PeerSource, Published, VERSION};
use crate::drop::Checked;
use crate::error::{Error, Result};
use crate::hosts::{Cached, Fleet, Host};
use crate::ledger::Ledger;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub(crate) fn retry_command(
    fleet: &Fleet<'_>,
    host: &str,
    json: bool,
) -> Result<std::process::ExitCode> {
    let client = super::ipc::Client::at(&fleet.ledger.dir);
    let report = if let Ok(subscription) = client.subscribe(&retry_select()) {
        retry_published(&client, subscription, host)?
    } else {
        // host_peer uses fixed SQL columns, not serialized topology. This cold-only
        // observer control is the single CLI discovery exception outside serve.
        let observed = crate::hosts::ObserverFleet::discover(
            fleet.shell,
            fleet.ledger,
            fleet.policy,
            fleet.home.clone(),
        )?;
        fleet.retry_now(observed.find(host)?)?
    };
    crate::print(json, &report, || {
        format!(
            "{}: {}\n",
            report.host.label,
            if report.reachable {
                "reachable".into()
            } else {
                report.error.clone().unwrap_or_else(|| "unreachable".into())
            }
        )
    })?;
    Ok(std::process::ExitCode::SUCCESS)
}

/// What `retry_published` reads.
pub(crate) fn retry_select() -> super::ipc::Select {
    super::ipc::Select::views(super::read::HOSTS)
}

pub(crate) fn retry_published(
    client: &super::ipc::Client,
    mut subscription: super::ipc::Subscription,
    host: &str,
) -> Result<crate::hosts::HostReport> {
    let reports = super::read::hosts(&subscription.current().publication)?;
    if let Some(local) = reports.into_iter().find(|report| {
        report.host.is_local() && (report.host.id == host || report.host.label == host)
    }) {
        return Ok(local);
    }
    let retry_token = client.retry(host)?;
    let deadline =
        std::time::Instant::now() + crate::budget::CALL_LIMIT + std::time::Duration::from_secs(10);
    loop {
        let connection = subscription.current();
        if let Some((id, _)) = connection
            .publication
            .sources
            .peers
            .iter()
            .find(|(_, source)| source.retry_tokens.contains(&retry_token))
        {
            let reports = super::read::hosts(&connection.publication)?;
            return reports
                .into_iter()
                .find(|report| report.host.id == *id)
                .ok_or_else(|| {
                    Error::Invalid("observation unavailable: peer host was not published".into())
                });
        }
        if matches!(connection.status, super::ipc::Status::Disconnected(_)) {
            return Err(Error::Invalid(
                "backoff reset; observation unavailable because serve stopped".into(),
            ));
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Err(Error::Invalid(
                "backoff reset; peer observation pending".into(),
            ));
        }
        let _ = subscription.changed(remaining);
    }
}

const CHECK_INTERVAL_MS: u64 = 3_600_000;
const CACHE_MS: u64 = 10_000;

pub(crate) fn exportable(local: &Domains) -> Domains {
    let mut export: Domains = local
        .iter()
        .filter(|(key, _)| matches!(key.as_str(), "host" | "headroom" | "todos" | "branches"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    // Older receivers validate the exact domain allowlist but ignore host extensions.
    if let Some(host) = export
        .get_mut("host")
        .and_then(serde_json::Value::as_object_mut)
    {
        for domain in [OWNER_INBOX, PULL_REQUESTS, LEAD_TEAMS, REPOSITORY_DECISIONS] {
            if let Some(extension) = local.get(domain) {
                host.insert(domain.into(), extension.clone());
            }
        }
    }
    export
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub epoch: Option<String>,
    pub local_revision: Option<u64>,
    #[serde(default)]
    pub interests: Vec<Checked>,
    #[serde(default)]
    pub wait: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Export {
    pub version: u32,
    pub epoch: String,
    pub local_revision: u64,
    pub measured: BTreeMap<String, u64>,
    pub local: Domains,
    pub gaps: Vec<Gap>,
}

impl Export {
    pub fn of(value: &Published) -> Self {
        let local = exportable(&value.local);
        Self {
            version: value.version,
            epoch: value.epoch.clone(),
            local_revision: value.local_revision,
            measured: value
                .sources
                .local
                .iter()
                .filter(|(key, _)| local.contains_key(*key))
                .map(|(key, value)| (key.clone(), *value))
                .collect(),
            gaps: value
                .gaps
                .iter()
                .filter(|gap| {
                    !gap.domain.starts_with("peer:")
                        && matches!(
                            gap.domain.as_str(),
                            "host" | "headroom" | "todos" | "branches"
                        )
                })
                .cloned()
                .collect(),
            local,
        }
    }

    /// The SSH helper prints the assembled export as compact JSON and a newline. IPC
    /// framing does not lift that transport's stdout limit. Drop only optional metadata.
    pub(super) fn into_wire_value(self, limit: usize) -> Result<serde_json::Value> {
        let mut value = serde_json::to_value(self)?;
        if serde_json::to_vec(&value)?.len() < limit {
            return Ok(value);
        }
        if let Some(pulls) = value.pointer_mut("/local/host/pull_requests")
            && pulls.get("index").is_some()
        {
            *pulls = serde_json::to_value(HostPullRequests::TooLarge)?;
            if serde_json::to_vec(&value)?.len() < limit {
                return Ok(value);
            }
        }
        if let Some(teams) = value.pointer_mut("/local/host/lead_teams")
            && teams.get("data").is_some()
        {
            *teams = serde_json::to_value(HostLeadTeams::TooLarge)?;
            if serde_json::to_vec(&value)?.len() < limit {
                return Ok(value);
            }
        }
        if let Some(host) = value
            .pointer_mut("/local/host")
            .and_then(serde_json::Value::as_object_mut)
            && host.remove(REPOSITORY_DECISIONS).is_some()
            && serde_json::to_vec(&value)?.len() < limit
        {
            return Ok(value);
        }
        if let Some(inbox) = value.pointer_mut("/local/host/owner_inbox")
            && inbox.get("items").is_some()
        {
            *inbox = serde_json::to_value(OwnerInbox::TooLarge)?;
            if serde_json::to_vec(&value)?.len() < limit {
                return Ok(value);
            }
        }
        if value.pointer("/local/host/owned_work").is_some()
            && let Some(host) = value
                .pointer_mut("/local/host")
                .and_then(serde_json::Value::as_object_mut)
        {
            host.insert(
                "owned_work".into(),
                serde_json::json!({"version":1,"status":"unavailable","reason":"reply_budget"}),
            );
            // Even the marker may not fit beside a base report right at the limit.
            if serde_json::to_vec(&value)?.len() >= limit
                && let Some(host) = value
                    .pointer_mut("/local/host")
                    .and_then(serde_json::Value::as_object_mut)
            {
                host.remove("owned_work");
            }
        }
        if serde_json::to_vec(&value)?.len() >= limit {
            return Err(Error::Invalid(
                "host observation exceeds export budget".into(),
            ));
        }
        Ok(value)
    }

    fn validate(&self) -> Result<()> {
        if self.version != VERSION {
            return Err(Error::Invalid("unsupported observation version".into()));
        }
        if self.epoch.is_empty()
            || self.local_revision == 0
            || exportable(&self.local) != self.local
        {
            return Err(Error::Invalid("invalid host observation export".into()));
        }
        Ok(())
    }
}

/// Service-lifetime, bounded interests. Registration is an explicit input mutation,
/// never branch observation in the SSH helper. Paths remain byte-for-byte strings.
#[derive(Debug, Clone, Default)]
pub(crate) struct Interests(Arc<Mutex<BTreeMap<String, Checked>>>);

impl Interests {
    pub fn register(&self, checks: &[Checked]) -> Result<bool> {
        let mut interests = self
            .0
            .lock()
            .map_err(|_| Error::Invalid("branch interests unavailable".into()))?;
        if checks.len() > 4096
            || interests.len()
                + checks
                    .iter()
                    .filter(|check| !interests.contains_key(&check.item))
                    .count()
                > 4096
        {
            return Err(Error::Invalid("too many branch interests".into()));
        }
        let mut changed = false;
        for check in checks {
            if check.item.is_empty() || check.branch.repo.is_empty() || check.branch.name.is_empty()
            {
                return Err(Error::Invalid("invalid branch interest".into()));
            }
        }
        for check in checks {
            if interests.get(&check.item) != Some(check) {
                interests.insert(check.item.clone(), check.clone());
                changed = true;
            }
        }
        Ok(changed)
    }

    pub fn current(&self) -> Result<Vec<Checked>> {
        Ok(self
            .0
            .lock()
            .map_err(|_| Error::Invalid("branch interests unavailable".into()))?
            .values()
            .cloned()
            .collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BranchObservation {
    pub checked: Checked,
    pub measured_ms: u64,
}

/// A pass starts no new branch check after this long. Each check runs Git, and the
/// collection that follows in the same pass must keep the host's snapshot inside
/// `node::STALE_MS`. The hourly re-check of every unlanded branch spreads over passes.
const PASS_BUDGET: std::time::Duration = std::time::Duration::from_secs(5);

pub(crate) struct Branches {
    results: BTreeMap<String, BranchObservation>,
    attempted: BTreeMap<String, (crate::done::Branch, u64)>,
    failures: BTreeMap<String, String>,
    stale: bool,
    /// The last pass stopped at its budget with checks still due.
    due: bool,
    budget: std::time::Duration,
}

impl Default for Branches {
    fn default() -> Self {
        Self {
            results: BTreeMap::new(),
            attempted: BTreeMap::new(),
            failures: BTreeMap::new(),
            stale: false,
            due: false,
            budget: PASS_BUDGET,
        }
    }
}

pub(crate) fn cached_fresh(cached: &Cached, now: u64) -> bool {
    cached.available
        && cached.reachable
        && cached.running.unwrap_or(true)
        && cached
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.fresh(now))
}

/// This host's closed agent items whose unlanded branch has no local mark.
pub(crate) fn local_interests(ledger: &Ledger, now: u64) -> Result<Vec<Checked>> {
    missing(
        ledger,
        crate::hosts::LOCAL,
        &crate::done::list(ledger)?,
        now,
    )
}

/// The interests of a peer whose stored cache is `stored`. Only fresh peer facts can
/// show that a mark is missing.
fn peer_interests(
    ledger: &Ledger,
    host: &str,
    stored: Option<&Cached>,
    now: u64,
) -> Result<Vec<Checked>> {
    match stored {
        Some(cached) if cached_fresh(cached, now) => missing(ledger, host, &cached.handoffs, now),
        _ => Ok(Vec::new()),
    }
}

fn stale_branches() -> Gap {
    Gap {
        domain: "branches".into(),
        availability: Availability::Stale,
        detail: "branch observation requires fresh execution-host facts".into(),
    }
}

pub(crate) fn mark_matches(item: &crate::items::Item, mark: &crate::done::Mark) -> bool {
    mark.item
        .as_deref()
        .map_or(mark.pane == item.pane, |id| id == item.id)
}

/// The execution host probes only a closed, undropped mark with a branch. Any other mark
/// keeps the branch as its done turn saw it, so the item needs its own check.
fn has_probed_mark(item: &crate::items::Item, marks: &[crate::done::Mark]) -> bool {
    marks.iter().any(|mark| {
        mark_matches(item, mark)
            && mark.closed_ms.is_some()
            && mark.dropped_ms.is_none()
            && mark.branch.is_some()
    })
}

fn missing(
    ledger: &Ledger,
    host: &str,
    marks: &[crate::done::Mark],
    now: u64,
) -> Result<Vec<Checked>> {
    Ok(crate::items::list(ledger)?
        .into_iter()
        .filter(|item| {
            item.host == host
                && !has_probed_mark(item, marks)
                && item.kind == "agent"
                && item.closed_ms.is_some()
                && item.dropped_ms.is_none()
                && item
                    .branch_checked_ms
                    .is_none_or(|time| now.saturating_sub(time) >= CHECK_INTERVAL_MS)
        })
        .filter_map(|item| {
            item.branch
                .filter(|branch| !branch.landed)
                .map(|branch| Checked {
                    item: item.id,
                    branch,
                })
        })
        .collect())
}

impl Branches {
    /// Marks and missing-mark interests share one observation per repository/branch.
    /// Failed checks retain both the successful value and its measurement time.
    pub fn observe(
        &mut self,
        node: &crate::node::Node<'_>,
        interests: &[Checked],
        now: u64,
    ) -> Result<Vec<Gap>> {
        let started = std::time::Instant::now();
        self.due = false;
        let mut requested = interests.to_vec();
        requested.extend(local_interests(node.ledger, now)?);
        self.stale = (!requested.is_empty() || !self.results.is_empty())
            && !crate::host_store::snapshot(node.ledger)?
                .is_some_and(|snapshot| snapshot.fresh(now));
        if self.stale {
            requested.clear();
        }
        let marks = crate::done::list(node.ledger)?;
        requested.extend(
            marks
                .iter()
                .filter(|mark| mark.closed_ms.is_some() && mark.dropped_ms.is_none())
                .filter_map(|mark| mark.item.as_ref().zip(mark.branch.as_ref()))
                .filter(|(_, branch)| !branch.landed)
                .map(|(item, branch)| Checked {
                    item: item.clone(),
                    branch: branch.clone(),
                }),
        );
        let mut sampled = BTreeMap::new();
        for mut check in requested {
            if self
                .attempted
                .get(&check.item)
                .is_some_and(|(branch, time)| {
                    branch.repo == check.branch.repo
                        && branch.name == check.branch.name
                        && now.saturating_sub(*time) < CHECK_INTERVAL_MS
                })
            {
                continue;
            }
            // Every pass checks at least one branch; the rest stay due for the next pass.
            if !sampled.is_empty() && started.elapsed() >= self.budget {
                self.due = true;
                break;
            }
            self.attempted
                .insert(check.item.clone(), (check.branch.clone(), now));
            // A deleted checkout has no local refs to inspect. Its absence is
            // not evidence that the branch landed or disappeared from origin.
            if matches!(
                std::path::Path::new(&check.branch.repo).try_exists(),
                Ok(false)
            ) {
                self.failures.remove(&check.item);
                self.results.remove(&check.item);
                continue;
            }
            let key = (check.branch.repo.clone(), check.branch.name.clone());
            let result = sampled.entry(key).or_insert_with(|| {
                crate::done::observe_branch(node.ledger, node.shell, check.branch.clone(), now)
                    .map_err(|error| error.to_string())
            });
            match result {
                Ok(None) => (),
                Ok(Some(branch)) => {
                    self.failures.remove(&check.item);
                    check.branch.clone_from(branch);
                    let observation = BranchObservation {
                        checked: check,
                        measured_ms: now,
                    };
                    import(
                        node.ledger,
                        crate::hosts::LOCAL,
                        std::slice::from_ref(&observation),
                    )?;
                    crate::done::observed_branch(node.ledger, &observation.checked, now)?;
                    self.results
                        .insert(observation.checked.item.clone(), observation);
                }
                Err(error) => {
                    self.failures.insert(check.item.clone(), error.clone());
                }
            }
        }
        Ok(self.gaps())
    }

    pub fn gaps(&self) -> Vec<Gap> {
        self.failures
            .values()
            .map(|detail| Gap {
                domain: "branches".into(),
                availability: Availability::Failed,
                detail: detail.clone(),
            })
            .chain(self.stale.then(stale_branches))
            .collect()
    }

    pub fn results(&self) -> Vec<BranchObservation> {
        self.results.values().cloned().collect()
    }

    /// Checks are still due after the last pass stopped at its budget.
    pub fn due(&self) -> bool {
        self.due
    }

    #[cfg(test)]
    pub(crate) fn with_budget(budget: std::time::Duration) -> Self {
        Self {
            budget,
            ..Self::default()
        }
    }
}

pub(crate) fn import(ledger: &Ledger, host: &str, results: &[BranchObservation]) -> Result<bool> {
    let mut changed = false;
    for result in results {
        changed |= crate::items::checked(
            ledger,
            host,
            std::slice::from_ref(&result.checked),
            result.measured_ms,
        )?;
    }
    Ok(changed)
}

/// The latest usable ownership set for one observation source. Losing the source
/// disables routing, but is not proof that its last-known children went away.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Ownership {
    pub(crate) evidence: Option<Arc<super::owned_work::Evidence>>,
    pub(crate) current: bool,
    pub(crate) autonomy: Option<Arc<crate::autonomy::Extension>>,
    pub(crate) autonomy_state: Option<Availability>,
    /// The host's open restarts, and its failed ones that can be retried.
    pub(crate) restarts: Option<Arc<Vec<crate::restart::marks::Mark>>>,
}

impl Ownership {
    pub(super) fn replace(&mut self, host: Option<&serde_json::Value>, fresh: bool) {
        let decoded = host.and_then(super::owned_work::decode);
        self.current = fresh && decoded.is_some();
        if let Some(decoded) = decoded
            && (fresh || self.evidence.is_none())
        {
            self.evidence = Some(Arc::new(decoded));
        }
        if let Some(host) = host
            && (fresh || self.autonomy_state.is_none())
        {
            self.replace_autonomy(crate::autonomy::HostExtension::decode(host));
        }
        if let Some(host) = host
            && (fresh || self.restarts.is_none())
        {
            self.restarts = crate::restart::marks::decode(host).map(Arc::new);
        }
    }

    fn replace_autonomy(&mut self, extension: crate::autonomy::HostExtension) {
        use crate::autonomy::HostExtension;
        self.autonomy_state = Some(match extension {
            HostExtension::Ready(extension) => {
                self.autonomy = Some(Arc::new(extension));
                Availability::Available
            }
            HostExtension::Unavailable => Availability::Unavailable,
            HostExtension::Unsupported => {
                self.autonomy = None;
                Availability::Unsupported
            }
        });
    }
}

type Received = Result<(Option<crate::node::SnapshotReport>, Vec<BranchObservation>)>;
type Previous = (Vec<String>, Option<Cached>);

#[derive(Default)]
pub(super) struct PeerExtensions {
    pub(super) inboxes: PeerInboxes,
    pub(super) pull_requests: PeerPullRequests,
    pub(super) lead_teams: BTreeMap<String, Arc<HostLeadTeams>>,
    pub(super) repository_decisions: BTreeMap<String, Arc<HostDecisions>>,
}

/// The peer cache in the store, as one observer last read or wrote it. Serve's observer is
/// the only writer of its peer's cache except for an explicit retry, so it reads the store
/// again only after a retry.
#[derive(Default)]
enum Stored {
    #[default]
    Unread,
    Read(Option<Box<Cached>>),
}

impl Stored {
    fn read(cached: Option<Cached>) -> Self {
        Self::Read(cached.map(Box::new))
    }
}

#[derive(Default)]
pub(crate) struct Ingestion {
    pub(super) ownership: Ownership,
    pub(super) inbox: Option<Arc<OwnerInbox>>,
    pub(super) pull_requests: Option<Arc<HostPullRequests>>,
    pub(super) lead_teams: Option<Arc<HostLeadTeams>>,
    pub(super) repository_decisions: Option<Arc<HostDecisions>>,
    export: Option<Export>,
    pub source: Option<PeerSource>,
    pub cached: Option<Cached>,
    stored: Stored,
    local_changed: bool,
    forced: bool,
}

impl Ingestion {
    /// Imported items are local inputs, unlike ordinary peer cache replacements.
    pub fn take_local_changes(&mut self) -> u8 {
        if std::mem::take(&mut self.local_changed) {
            crate::service::wake::LEDGER
        } else {
            0
        }
    }

    pub fn reset(&mut self) {
        self.export = None;
        self.inbox = None;
        self.pull_requests = None;
        self.lead_teams = None;
        self.repository_decisions = None;
        self.forced = true;
        self.retried();
    }

    /// An explicit retry reset the stored backoff, so read the stored cache again.
    pub fn retried(&mut self) {
        self.stored = Stored::Unread;
    }

    /// The missing-mark interests of this observer's peer, from the stored cache it holds.
    pub fn interests(&mut self, ledger: &Ledger, host: &str, now: u64) -> Result<Vec<Checked>> {
        let stored = self.stored(ledger, host)?;
        let interests = peer_interests(ledger, host, stored.as_ref(), now);
        self.stored = Stored::read(stored);
        interests
    }

    /// Take the stored cache, and read it when this observer has not read it yet.
    fn stored(&mut self, ledger: &Ledger, host: &str) -> Result<Option<Cached>> {
        match std::mem::take(&mut self.stored) {
            Stored::Read(stored) => Ok(stored.map(|stored| *stored)),
            Stored::Unread => crate::host_store::peer(ledger, host),
        }
    }

    pub fn gaps(&self) -> Vec<Gap> {
        let mut gaps = self
            .export
            .as_ref()
            .map_or_else(Vec::new, |export| export.gaps.clone());
        if self
            .source
            .as_ref()
            .is_some_and(|source| source.availability == Availability::Stale)
        {
            gaps.push(stale_branches());
        }
        gaps
    }

    fn accept(
        &mut self,
        export: Export,
        now: u64,
    ) -> Result<(Option<crate::node::SnapshotReport>, Vec<BranchObservation>)> {
        if export.version != VERSION {
            self.failure(Availability::Unsupported, now);
            return Err(Error::Invalid("unsupported observation version".into()));
        }
        export.validate()?;
        if let Some(previous) = &self.export
            && previous.epoch == export.epoch
            && export.local_revision < previous.local_revision
        {
            return Err(Error::Invalid("out of order host observation".into()));
        }
        let branches = export
            .local
            .get("branches")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        let report = export
            .local
            .get("host")
            .ok_or_else(|| Error::Invalid("host observation unavailable".into()))?;
        let wire_host = report;
        let report: crate::node::SnapshotReport = serde_json::from_value(wire_host.clone())?;
        let availability = if export.gaps.iter().any(|gap| gap.domain == "host") {
            Availability::Failed
        } else if report
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.fresh(now))
        {
            Availability::Available
        } else {
            Availability::Stale
        };
        self.ownership
            .replace(Some(wire_host), availability == Availability::Available);
        self.inbox = wire_host.get(OWNER_INBOX).map(|value| {
            Arc::new(serde_json::from_value(value.clone()).unwrap_or(OwnerInbox::Unavailable))
        });
        self.pull_requests = wire_host
            .get(PULL_REQUESTS)
            .map(|value| Arc::new(serde_json::from_value(value.clone()).unwrap_or_default()));
        self.lead_teams = wire_host
            .get(LEAD_TEAMS)
            .map(|value| Arc::new(serde_json::from_value(value.clone()).unwrap_or_default()));
        self.repository_decisions = wire_host
            .get(REPOSITORY_DECISIONS)
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .map(Arc::new);
        let changed = self.export.as_ref().is_none_or(|old| {
            old.epoch != export.epoch || old.local_revision != export.local_revision
        });
        let received_ms = if changed {
            now
        } else {
            self.source
                .as_ref()
                .map_or(now, |source| source.received_ms)
        };
        self.source = Some(PeerSource {
            epoch: export.epoch.clone(),
            local_revision: export.local_revision,
            received_ms,
            retry_tokens: Vec::new(),
            availability,
        });
        self.export = Some(export);
        Ok((Some(report), branches))
    }

    fn failure(&mut self, availability: Availability, now: u64) {
        self.ownership.current = false;
        let source = self.source.get_or_insert(PeerSource {
            epoch: String::new(),
            local_revision: 0,
            received_ms: now,
            retry_tokens: Vec::new(),
            availability: availability.clone(),
        });
        source.availability = availability;
        source.received_ms = now;
    }

    fn legacy(
        &mut self,
        fleet: &Fleet<'_>,
        host: &Host,
        now: u64,
    ) -> Result<(Option<crate::node::SnapshotReport>, Vec<BranchObservation>)> {
        let report =
            fleet.remote::<Option<crate::node::SnapshotReport>>(host, &["snapshot".into()])?;
        let snapshot = report.as_ref().and_then(|report| report.snapshot.as_ref());
        self.inbox = None;
        self.pull_requests = None;
        self.lead_teams = None;
        self.repository_decisions = None;
        self.ownership.current = false;
        if snapshot.is_some_and(|snapshot| snapshot.fresh(now)) {
            self.ownership
                .replace_autonomy(crate::autonomy::HostExtension::Unsupported);
        }
        self.source = Some(PeerSource {
            epoch: "legacy".into(),
            local_revision: snapshot.map_or(0, |snapshot| snapshot.sampled_ms),
            received_ms: now,
            retry_tokens: Vec::new(),
            availability: if snapshot.is_some_and(|snapshot| snapshot.fresh(now)) {
                Availability::Available
            } else {
                Availability::Stale
            },
        });
        Ok((report, Vec::new()))
    }

    fn receive(&mut self, fleet: &Fleet<'_>, host: &Host, request: &Request, now: u64) -> Received {
        let reply = fleet.remote::<serde_json::Value>(
            host,
            &[
                "observation".into(),
                "--request".into(),
                serde_json::to_string(request)?,
            ],
        );
        match reply {
            Ok(value) => {
                if let Some(version) = value.get("version")
                    && version.as_u64() != Some(u64::from(VERSION))
                {
                    self.failure(Availability::Unsupported, now);
                    return Err(Error::Invalid("unsupported observation version".into()));
                }
                if value.get("version").is_none() {
                    return self.legacy(fleet, host, now);
                }
                self.accept(serde_json::from_value(value)?, now)
            }
            Err(error)
                if matches!(
                    crate::hosts::Failure::of(&error),
                    crate::hosts::Failure::RemoteCommandFailed
                        | crate::hosts::Failure::UnexpectedOutput
                ) || matches!(error.root(), Error::Command { .. }) =>
            {
                self.legacy(fleet, host, now)
            }
            Err(error) => Err(error),
        }
    }

    /// One bounded call per peer. Only serve calls this; readers never refresh a cache.
    pub fn refresh(
        &mut self,
        fleet: &Fleet<'_>,
        host: &Host,
        now: u64,
        checks: Vec<Checked>,
        wait: bool,
    ) -> Result<bool> {
        self.poll(fleet, host, now, checks, wait)
    }

    fn poll(
        &mut self,
        fleet: &Fleet<'_>,
        host: &Host,
        now: u64,
        checks: Vec<Checked>,
        wait: bool,
    ) -> Result<bool> {
        let (source, previous) = self.previous(fleet, host)?;
        let forced = std::mem::take(&mut self.forced);
        if !forced
            && let Some(cached) = &previous
            && (!cached.retry.ready(now)
                || (!wait && now.saturating_sub(cached.fetched_ms) < CACHE_MS))
        {
            self.cached.clone_from(&previous);
            self.stored = Stored::read(previous);
            return Ok(false);
        }
        let request = Request {
            epoch: self.export.as_ref().map(|value| value.epoch.clone()),
            local_revision: self.export.as_ref().map(|value| value.local_revision),
            interests: if previous
                .as_ref()
                .is_some_and(|cached| cached_fresh(cached, now))
            {
                checks
            } else {
                Vec::new()
            },
            wait,
        };
        let received = self.receive(fleet, host, &request, now);
        self.record(fleet.ledger, host, now, (source, previous), received)
    }

    /// The stored cache, unless it was read with another command. Recording stores it again.
    fn previous(&mut self, fleet: &Fleet<'_>, host: &Host) -> Result<Previous> {
        let source = fleet.remote_argv(host, &["snapshot".into()]);
        let previous = self
            .stored(fleet.ledger, &host.id)?
            .filter(|cached| cached.source == source);
        Ok((source, previous))
    }

    pub fn cursor(&self) -> Option<(String, u64)> {
        self.export
            .as_ref()
            .map(|value| (value.epoch.clone(), value.local_revision))
    }

    pub fn may_request_interests(&self, now: u64) -> bool {
        self.cached
            .as_ref()
            .is_some_and(|cached| cached_fresh(cached, now))
    }

    pub fn pushed(
        &mut self,
        fleet: &Fleet<'_>,
        host: &Host,
        now: u64,
        export: Export,
    ) -> Result<bool> {
        let previous = self.previous(fleet, host)?;
        let received = self.accept(export, now);
        if received.is_err() {
            // A cache read with another command was not held; read it again next time.
            self.stored = previous
                .1
                .map_or(Stored::Unread, |cached| Stored::read(Some(cached)));
            return received.map(|_| false);
        }
        self.record(fleet.ledger, host, now, previous, received)
    }

    /// Record a channel that failed with `error`, whose category the host then shows.
    pub fn disconnected(
        &mut self,
        fleet: &Fleet<'_>,
        host: &Host,
        now: u64,
        error: Error,
    ) -> Result<bool> {
        let previous = self.previous(fleet, host)?;
        self.failure(Availability::Unavailable, now);
        self.record(fleet.ledger, host, now, previous, Err(error))
    }

    fn record(
        &mut self,
        ledger: &Ledger,
        host: &Host,
        now: u64,
        (source, previous): Previous,
        received: Received,
    ) -> Result<bool> {
        if received.is_err()
            && !self
                .source
                .as_ref()
                .is_some_and(|source| source.availability == Availability::Unsupported)
        {
            self.failure(Availability::Unavailable, now);
        }
        let mut cached = cache(
            previous.as_ref(),
            received
                .as_ref()
                .map(|(report, _)| report)
                .map_err(crate::hosts::Failure::of),
        );
        if self
            .source
            .as_ref()
            .is_some_and(|source| source.availability == Availability::Failed)
        {
            cached.available = false;
        }
        let mut retry = previous
            .as_ref()
            .map(|cached| cached.retry)
            .unwrap_or_default();
        if cached.reachable {
            retry.reset();
        } else {
            retry.fail(now, &host.id);
        }
        cached.source = source;
        cached.retry = retry;
        // A new fetch time alone is not a change: it is held for the poll interval, but not
        // written, because writing it rewrites the whole peer row.
        cached.fetched_ms = previous
            .as_ref()
            .map_or(now, |previous| previous.fetched_ms);
        let changed = previous.as_ref() != Some(&cached);
        cached.fetched_ms = now;
        if changed {
            crate::host_store::update_peer(ledger, &host.id, previous.as_ref(), &cached)?;
        }
        self.stored = Stored::read(Some(cached.clone()));
        self.cached = Some(cached.clone());
        if cached_fresh(&cached, now)
            && let Ok((report, branches)) = received
            && !branches.is_empty()
        {
            let marks = report.map_or_else(Vec::new, |report| report.handoffs);
            let items = crate::items::list(ledger)?;
            for branch in branches.into_iter().filter(|branch| {
                !items
                    .iter()
                    .any(|item| item.id == branch.checked.item && has_probed_mark(item, &marks))
            }) {
                self.local_changed |= import(ledger, &host.id, std::slice::from_ref(&branch))?;
            }
        }
        Ok(changed)
    }
}

fn cache(
    previous: Option<&Cached>,
    report: std::result::Result<&Option<crate::node::SnapshotReport>, crate::hosts::Failure>,
) -> Cached {
    let previous_snapshot = || previous.and_then(|cached| cached.snapshot.clone());
    match report {
        Ok(Some(report)) => Cached {
            available: report.snapshot.is_some(),
            snapshot: report.snapshot.clone().or_else(previous_snapshot),
            reachable: true,
            running: report.running,
            // The cache keeps what the store keeps. Only the owning host reads the
            // `end_turn` message, so a peer's handoff carries its state without it.
            handoffs: report
                .handoffs
                .iter()
                .map(|mark| crate::done::Mark {
                    end_turn_message: None,
                    ..mark.clone()
                })
                .collect(),
            holds: report.holds.clone(),
            service_lanes: report.service_lanes.clone(),
            job_validity: report.job_validity,
            ..Cached::default()
        },
        Ok(None) => Cached {
            snapshot: previous_snapshot(),
            job_validity: previous.and_then(|cached| cached.job_validity),
            reachable: true,
            error: Some("host snapshot is missing; service: down".into()),
            ..Cached::default()
        },
        Err(failure) => Cached {
            snapshot: previous_snapshot(),
            // Retain the last advertisement with its original snapshot/source identity.
            // It permits queueing only; unavailable facts cannot authorize placement.
            job_validity: previous.and_then(|cached| cached.job_validity),
            holds: previous.map_or_else(Vec::new, |cached| {
                cached
                    .holds
                    .clone()
                    .into_iter()
                    .map(crate::holds::Hold::unavailable)
                    .collect()
            }),
            failure: Some(failure),
            ..Cached::default()
        },
    }
}
