//! A collector-owned cache. Only bounded background jobs call GitHub.

use super::project::repository_decisions::{self, Candidate, HostDecisions};
use crate::backoff::Backoff;
use crate::error::{Error, Result};
use crate::ledger::Ledger;
use crate::shell::{Shell, System};
use dogsled_contract::ObservationAvailability as Availability;
use dogsled_contract::lead_work::{
    PullRequestChecks as Checks, PullRequestIndex, PullRequestRow, PullRequestState as State,
    RepositoryPulls,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub(super) const DOMAIN: &str = "pull_requests";
const ACTIVE_MS: u64 = 120_000;
const IDLE_MS: u64 = 15 * 60_000;
const FETCH_LIMIT: Duration = Duration::from_secs(30);

type Branches = BTreeSet<String>;

#[derive(Debug)]
struct Member {
    lead_id: Option<String>,
    id: Option<String>,
    head: Option<String>,
    created_ms: Option<u64>,
    live: bool,
}

type Team = BTreeMap<String, Vec<Member>>;

fn teams(ledger: &Ledger) -> Result<BTreeMap<String, Team>> {
    let mut teams = BTreeMap::<String, Team>::new();
    for lead in crate::lead_store::list(ledger)? {
        for member in crate::lead_history::team(ledger, &lead.id)? {
            // History stores checkout::identity(origin), not a path to a checkout that
            // might have been removed or might never have been on this host.
            let Some(repository) = member.repository.as_deref().and_then(github_slug) else {
                continue;
            };
            let Some(branch) = member.branch else {
                continue;
            };
            teams
                .entry(repository.to_ascii_lowercase())
                .or_default()
                .entry(branch)
                .or_default()
                .push(Member {
                    lead_id: Some(lead.id.clone()),
                    id: Some(member.item_id),
                    head: member.head,
                    created_ms: Some(member.created_ms),
                    live: member.closed_ms.is_none()
                        && member.job_ended_ms.is_none()
                        && member.dropped_ms.is_none(),
                });
        }
    }
    Ok(teams)
}

fn github_slug(identity: &str) -> Option<&str> {
    let slug = identity.strip_prefix("github.com/")?;
    let (owner, name) = slug.split_once('/')?;
    (!owner.is_empty() && !name.is_empty() && !name.contains('/')).then_some(slug)
}

fn resolve_origin(shell: &dyn Shell, path: &str, timeout: Duration) -> Option<String> {
    let args = [
        "-C".into(),
        path.into(),
        "remote".into(),
        "get-url".into(),
        "origin".into(),
    ];
    let result = shell.run_bounded("git", &args, timeout).ok()?;
    let identity = crate::checkout::identity(result.ok().then(|| result.stdout.trim())?)?;
    github_slug(&identity)?;
    Some(identity.to_ascii_lowercase())
}

type OriginResults = Vec<(String, Option<String>)>;

#[derive(Default, Debug)]
struct Origins {
    values: BTreeMap<String, (u64, Option<String>)>,
    flight: Option<JoinHandle<OriginResults>>,
}

impl Origins {
    fn refresh(&mut self, shell: &Arc<dyn Shell>, branches: &[Candidate], now: u64) -> Result<()> {
        if self.flight.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(done) = self.flight.take()
        {
            for (path, identity) in done
                .join()
                .map_err(|_| Error::Invalid("checkout identity refresh stopped".into()))?
            {
                self.values.insert(path, (now, identity));
            }
        }
        let paths: BTreeSet<_> = branches
            .iter()
            .filter(|branch| branch.repository.is_none())
            .map(|branch| branch.branch.repo.as_str())
            .collect();
        self.values.retain(|path, _| paths.contains(path.as_str()));
        if self.flight.is_some() {
            return Ok(());
        }
        let due: Vec<_> = paths
            .into_iter()
            .filter(|path| {
                self.values
                    .get(*path)
                    .is_none_or(|(at, _)| now.saturating_sub(*at) >= ACTIVE_MS)
            })
            .map(str::to_owned)
            .collect();
        if !due.is_empty() {
            let shell = Arc::clone(shell);
            let flight = thread::Builder::new()
                .name("dogsled-pull-origins".into())
                .spawn(move || {
                    let started = Instant::now();
                    due.into_iter()
                        .map_while(|path| {
                            let remaining = FETCH_LIMIT.saturating_sub(started.elapsed());
                            (!remaining.is_zero()).then(|| {
                                let identity = resolve_origin(shell.as_ref(), &path, remaining);
                                (path, identity)
                            })
                        })
                        .collect()
                })?;
            self.flight = Some(flight);
        }
        Ok(())
    }

    fn repository<'a>(&'a self, branch: &'a Candidate) -> Option<&'a str> {
        match branch.repository.as_deref() {
            Some(repository) => github_slug(repository).map(|_| repository),
            None => self.values.get(&branch.branch.repo)?.1.as_deref(),
        }
    }
}

/// One merged pull request of one recorded branch: checkout path, branch, number, merged head.
type ContainmentKey = (String, String, u64, String);
type ContainmentResults = Vec<(ContainmentKey, bool)>;

/// Whether each branch tip is inside the head of its merged pull request, from Git alone.
/// The tip can move, so a proof is checked again after `IDLE_MS`.
#[derive(Default, Debug)]
struct Containments {
    values: BTreeMap<ContainmentKey, (u64, bool)>,
    flight: Option<JoinHandle<ContainmentResults>>,
}

impl Containments {
    fn refresh(
        &mut self,
        shell: &Arc<dyn Shell>,
        wanted: BTreeSet<ContainmentKey>,
        now: u64,
    ) -> Result<()> {
        if self.flight.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(done) = self.flight.take()
        {
            for (key, contained) in done
                .join()
                .map_err(|_| Error::Invalid("pull request containment check stopped".into()))?
            {
                self.values.insert(key, (now, contained));
            }
        }
        self.values.retain(|key, _| wanted.contains(key));
        if self.flight.is_some() {
            return Ok(());
        }
        let due: Vec<_> = wanted
            .into_iter()
            .filter(|key| {
                self.values
                    .get(key)
                    .is_none_or(|(at, _)| now.saturating_sub(*at) >= IDLE_MS)
            })
            .collect();
        if !due.is_empty() {
            let shell = Arc::clone(shell);
            let flight = thread::Builder::new()
                .name("dogsled-pull-containment".into())
                .spawn(move || {
                    let started = Instant::now();
                    due.into_iter()
                        .map_while(|key| {
                            let remaining = FETCH_LIMIT.saturating_sub(started.elapsed());
                            (!remaining.is_zero()).then(|| {
                                let contained = contained(shell.as_ref(), &key, remaining);
                                (key, contained)
                            })
                        })
                        .collect()
                })?;
            self.flight = Some(flight);
        }
        Ok(())
    }

    fn contained(&self, key: &ContainmentKey) -> bool {
        self.values
            .get(key)
            .is_some_and(|(_, contained)| *contained)
    }
}

/// The branch tip, local or remote-tracking, is an ancestor of the merged head. A merged
/// head that this checkout lacks is fetched from the pull request's own ref. A proved head is
/// kept at the branch's merged pull request ref, so every landing check of this checkout
/// finds it. Any failure is "not proved", so the branch stays a decision.
fn contained(shell: &dyn Shell, key: &ContainmentKey, timeout: Duration) -> bool {
    let (path, branch, number, head) = key;
    let git = |args: &[String]| {
        let mut argv = vec!["-C".to_owned(), path.clone()];
        argv.extend_from_slice(args);
        shell.run_bounded("git", &argv, timeout).ok()
    };
    let tip = [
        format!("refs/heads/{branch}^{{commit}}"),
        format!("refs/remotes/origin/{branch}^{{commit}}"),
    ]
    .into_iter()
    .find_map(|reference| {
        let out = git(&[
            "rev-parse".into(),
            "--verify".into(),
            "--quiet".into(),
            reference,
        ])?;
        out.ok().then(|| out.stdout.trim().to_owned())
    });
    let Some(tip) = tip.filter(|tip| !tip.is_empty()) else {
        return false;
    };
    let present = |head: &str| {
        git(&["cat-file".into(), "-e".into(), format!("{head}^{{commit}}")])
            .is_some_and(|out| out.ok())
    };
    if !present(head) {
        let fetched = git(&[
            "fetch".into(),
            "--quiet".into(),
            "--no-tags".into(),
            "--no-write-fetch-head".into(),
            "origin".into(),
            format!("refs/pull/{number}/head"),
        ]);
        if !fetched.is_some_and(|out| out.ok()) || !present(head) {
            return false;
        }
    }
    git(&[
        "merge-base".into(),
        "--is-ancestor".into(),
        tip,
        head.clone(),
    ])
    .is_some_and(|out| out.ok())
        && git(&[
            "update-ref".into(),
            crate::integration::merged_ref(branch),
            head.clone(),
        ])
        .is_some_and(|out| out.ok())
}

#[derive(Debug)]
pub(super) struct Cache {
    shell: Arc<dyn Shell>,
    repositories: BTreeMap<String, Repository>,
    origins: Origins,
    containments: Containments,
    rate_limited_until_ms: u64,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            shell: Arc::new(System::default()),
            repositories: BTreeMap::new(),
            origins: Origins::default(),
            containments: Containments::default(),
            rate_limited_until_ms: 0,
        }
    }
}

#[derive(Debug)]
struct Repository {
    view: RepositoryPulls,
    attempted: Option<(u64, Branches)>,
    flight: Option<JoinHandle<Fetch>>,
    backoff: Backoff,
    // Open PRs affect the cadence even when there was not enough evidence to attribute them.
    open: bool,
}

impl Repository {
    fn new(repository: &str) -> Self {
        Self {
            view: RepositoryPulls {
                repository: repository.into(),
                revision: 0,
                fetched_ms: None,
                availability: Availability::Unavailable,
                error: None,
                pulls: Vec::new(),
            },
            attempted: None,
            flight: None,
            backoff: Backoff::default(),
            open: false,
        }
    }

    fn due(&self, now: u64, branches: &Branches, team: &Team) -> bool {
        self.flight.is_none()
            && self.backoff.ready(now)
            && (self.backoff.attempts > 0
                || self.attempted.as_ref().is_none_or(|(at, old)| {
                    let active = self.open || team.values().flatten().any(|member| member.live);
                    old != branches
                        || now.saturating_sub(*at) >= if active { ACTIVE_MS } else { IDLE_MS }
                }))
    }

    fn failed(&mut self, now: u64, error: &Error) {
        self.backoff.fail(now, &self.view.repository);
        self.view.error = Some(error.to_string());
        self.view.availability = if self.view.fetched_ms.is_some() {
            Availability::Stale
        } else {
            Availability::Failed
        };
    }

    fn finish(&mut self, fetch: Fetch, current: Option<&Team>, now: u64) {
        let Some((started, branches)) = &self.attempted else {
            return;
        };
        let completed = started
            .saturating_add(u64::try_from(fetch.elapsed.as_millis()).unwrap_or(u64::MAX))
            .min(now);
        match fetch.result {
            Err(error) => self.failed(completed, &error),
            Ok(pulls) => {
                self.backoff.reset();
                let Some(team) = current.filter(|team| branches.iter().eq(team.keys())) else {
                    // A result for a superseded set is not a complete read for today's set.
                    return;
                };
                self.open = pulls.iter().any(|pull| pull.state == GithubState::Open);
                let rows = attribute(pulls, &self.view, team);
                if rows != self.view.pulls {
                    self.view.revision += 1;
                    self.view.pulls = rows;
                }
                self.view.fetched_ms = Some(completed);
                self.view.error = None;
                self.view.availability = Availability::Available;
            }
        }
    }
}

impl Cache {
    #[cfg(test)]
    pub(super) fn with_shell(shell: Arc<dyn Shell>) -> Self {
        Self {
            shell,
            ..Self::default()
        }
    }

    pub(super) fn refresh(
        &mut self,
        ledger: &Ledger,
        now: u64,
    ) -> Result<(PullRequestIndex, HostDecisions)> {
        let branches = repository_decisions::candidates(ledger, now)?;
        self.origins.refresh(&self.shell, &branches, now)?;
        let mut teams = teams(ledger)?;
        for branch in &branches {
            let Some(slug) = self.origins.repository(branch).and_then(github_slug) else {
                continue;
            };
            teams
                .entry(slug.to_ascii_lowercase())
                .or_default()
                .entry(branch.branch.name.clone())
                .or_insert_with(|| {
                    vec![Member {
                        lead_id: None,
                        id: branch.item_id.clone(),
                        head: branch.head.clone(),
                        created_ms: branch.created_ms,
                        live: true,
                    }]
                });
        }
        let index = self.refresh_repositories(&teams, now);
        let key = |branch: &Candidate, row: &PullRequestRow| -> ContainmentKey {
            (
                branch.branch.repo.clone(),
                branch.branch.name.clone(),
                row.number,
                row.head_oid.clone(),
            )
        };
        let wanted = branches
            .iter()
            .filter_map(|branch| {
                let repository = self.origins.repository(branch).map(str::to_ascii_lowercase);
                let row = branch.needs_containment(repository.as_deref(), &index)?;
                Some(key(branch, row))
            })
            .collect();
        self.containments.refresh(&self.shell, wanted, now)?;
        let decisions = HostDecisions {
            branches: branches
                .iter()
                .filter_map(|branch| {
                    let repository = self.origins.repository(branch).map(str::to_ascii_lowercase);
                    let contained = branch
                        .needs_containment(repository.as_deref(), &index)
                        .is_some_and(|row| self.containments.contained(&key(branch, row)));
                    branch.decision(repository.as_deref(), &index, contained)
                })
                .collect(),
        };
        Ok((index, decisions))
    }

    fn refresh_repositories(
        &mut self,
        teams: &BTreeMap<String, Team>,
        now: u64,
    ) -> PullRequestIndex {
        for (slug, repo) in &mut self.repositories {
            if repo.flight.as_ref().is_some_and(JoinHandle::is_finished)
                && let Some(handle) = repo.flight.take()
            {
                match handle.join() {
                    Ok(fetch) => {
                        self.rate_limited_until_ms =
                            self.rate_limited_until_ms.max(fetch.retry_at_ms);
                        repo.finish(fetch, teams.get(slug), now);
                    }
                    Err(_) => {
                        repo.failed(now, &Error::Invalid("pull request refresh stopped".into()));
                    }
                }
            }
        }
        // Hold an in-flight slot even if a branch set temporarily disappears.
        self.repositories
            .retain(|slug, repo| teams.contains_key(slug) || repo.flight.is_some());
        for (slug, team) in teams {
            let repo = self
                .repositories
                .entry(slug.clone())
                .or_insert_with(|| Repository::new(slug));
            let branches = team.keys().cloned().collect();
            if now < self.rate_limited_until_ms || !repo.due(now, &branches, team) {
                continue;
            }
            let shell = Arc::clone(&self.shell);
            let Some((owner, name)) = slug.split_once('/') else {
                continue;
            };
            let args = args(owner, name, &branches);
            let count = branches.len();
            repo.attempted = Some((now, branches));
            match thread::Builder::new()
                .name("dogsled-pulls".into())
                .spawn(move || fetch(shell.as_ref(), &args, count, now))
            {
                Ok(handle) => repo.flight = Some(handle),
                Err(error) => repo.failed(now, &Error::Io(error)),
            }
        }
        PullRequestIndex {
            repositories: self
                .repositories
                .iter()
                .filter(|(slug, _)| teams.contains_key(*slug))
                .map(|(_, repo)| repo.view.clone())
                .collect(),
        }
    }
}

fn args(owner: &str, name: &str, branches: &Branches) -> Vec<String> {
    const FIELDS: &str = "{nodes{number title url isDraft state author{login} headRefName headRefOid headRepository{nameWithOwner} baseRefName mergedAt mergeCommit{oid} createdAt updatedAt commits(last:1){nodes{commit{statusCheckRollup{state}}}}}}";
    let mut query = String::from("query($owner:String!,$name:String!");
    for i in 0..branches.len() {
        let _ = write!(query, ",$b{i}:String!");
    }
    query.push_str("){repository(owner:$owner,name:$name){");
    for i in 0..branches.len() {
        let _ = write!(
            query,
            "b{i}:pullRequests(headRefName:$b{i},first:20,states:[OPEN,CLOSED,MERGED]){FIELDS}"
        );
    }
    query.push_str("} rateLimit{cost remaining resetAt}}");
    let mut args = vec![
        "api".into(),
        "graphql".into(),
        "--hostname".into(),
        "github.com".into(),
        "--include".into(),
    ];
    for value in [
        format!("query={query}"),
        format!("owner={owner}"),
        format!("name={name}"),
    ]
    .into_iter()
    .chain(
        branches
            .iter()
            .enumerate()
            .map(|(i, branch)| format!("b{i}={branch}")),
    ) {
        args.extend(["-f".into(), value]);
    }
    args
}

#[derive(Deserialize)]
struct Response {
    data: Option<Data>,
    #[serde(default)]
    errors: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    repository: Option<BTreeMap<String, Nodes<Pull>>>,
    rate_limit: Option<RateLimit>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimit {
    remaining: u64,
    reset_at: String,
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    number: u64,
    title: String,
    url: String,
    is_draft: bool,
    state: GithubState,
    author: Option<Author>,
    head_ref_name: String,
    head_ref_oid: String,
    head_repository: Option<HeadRepository>,
    base_ref_name: String,
    merged_at: Option<String>,
    merge_commit: Option<MergeCommit>,
    created_at: String,
    commits: Nodes<PullCommit>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum GithubState {
    Open,
    Merged,
    Closed,
}

#[derive(Deserialize)]
struct Author {
    login: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeadRepository {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct MergeCommit {
    oid: String,
}

#[derive(Deserialize)]
struct PullCommit {
    commit: Commit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Rollup {
    state: String,
}

fn parse_time(date: &str) -> Option<u64> {
    u64::try_from(
        chrono::DateTime::parse_from_rfc3339(date)
            .ok()?
            .timestamp_millis(),
    )
    .ok()
}

struct Fetch {
    elapsed: Duration,
    retry_at_ms: u64,
    result: Result<Vec<Pull>>,
}

fn fetch(shell: &dyn Shell, args: &[String], count: usize, now: u64) -> Fetch {
    let started = Instant::now();
    let mut retry_at_ms = 0;
    let result = (|| {
        let output = shell
            .run_bounded("gh", args, FETCH_LIMIT)
            .map_err(|error| match error {
                Error::Deadline(_) => {
                    Error::Invalid("GitHub pull request refresh timed out".into())
                }
                Error::OutputLimit { .. } => {
                    Error::Invalid("GitHub pull request response too large".into())
                }
                _ => Error::Invalid("could not read GitHub pull requests with gh".into()),
            })?;
        let (headers, body) = output
            .stdout
            .split_once("\r\n\r\n")
            .or_else(|| output.stdout.split_once("\n\n"))
            .filter(|(headers, _)| headers.starts_with("HTTP/"))
            .unwrap_or(("", output.stdout.as_str()));
        retry_at_ms = retry_deadline(
            headers,
            now.saturating_add(started.elapsed().as_millis().try_into().unwrap_or(u64::MAX)),
        );
        let response = serde_json::from_str::<Response>(body);
        if let Ok(Response {
            data:
                Some(Data {
                    rate_limit: Some(limit),
                    ..
                }),
            ..
        }) = &response
            && limit.remaining == 0
        {
            retry_at_ms = retry_at_ms.max(parse_time(&limit.reset_at).unwrap_or(0));
        }
        if !output.ok() {
            return Err(Error::Invalid(format!(
                "GitHub pull requests: gh exited {}",
                output.status
            )));
        }
        let response = response.map_err(|error| {
            Error::Invalid(format!(
                "invalid GitHub pull request response at line {}, column {}",
                error.line(),
                error.column()
            ))
        })?;
        if !response.errors.is_empty() {
            return Err(Error::Invalid(
                "GitHub returned pull request query errors".into(),
            ));
        }
        let mut repo = response
            .data
            .and_then(|data| data.repository)
            .ok_or_else(|| Error::Invalid("GitHub pull request repository unavailable".into()))?;
        let mut pulls = Vec::new();
        for i in 0..count {
            let nodes = repo
                .remove(&format!("b{i}"))
                .ok_or_else(|| Error::Invalid("incomplete GitHub pull request response".into()))?;
            pulls.extend(nodes.nodes);
        }
        Ok(pulls)
    })();
    Fetch {
        elapsed: started.elapsed(),
        retry_at_ms,
        result,
    }
}

fn retry_deadline(headers: &str, now: u64) -> u64 {
    let get = |name: &str| {
        headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim())
    };
    let retry_after = get("retry-after")
        .and_then(|value| {
            value
                .parse::<u64>()
                .ok()
                .map(|seconds| now.saturating_add(seconds.saturating_mul(1000)))
                .or_else(|| {
                    u64::try_from(
                        chrono::DateTime::parse_from_rfc2822(value)
                            .ok()?
                            .timestamp_millis(),
                    )
                    .ok()
                })
        })
        .unwrap_or(0);
    let reset = if get("x-ratelimit-remaining") == Some("0") {
        get("x-ratelimit-reset")
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
            .saturating_mul(1000)
    } else {
        0
    };
    retry_after.max(reset)
}

fn attribute(pulls: Vec<Pull>, previous: &RepositoryPulls, team: &Team) -> Vec<PullRequestRow> {
    let mut rows = Vec::new();
    let prior: BTreeMap<_, _> = previous.pulls.iter().map(|row| (row.number, row)).collect();
    for pull in pulls {
        let Some(head) = pull.head_repository else {
            continue;
        };
        if !head
            .name_with_owner
            .eq_ignore_ascii_case(&previous.repository)
        {
            continue;
        }
        let Some(members) = team.get(&pull.head_ref_name) else {
            continue;
        };
        let mut exact = members
            .iter()
            .filter(|member| member.head.as_deref() == Some(&pull.head_ref_oid));
        let member = match exact.next() {
            Some(member) if exact.next().is_none() => member,
            None if let [member] = members.as_slice()
                && member.head.is_none()
                // Without a saved tip, an older PR might be from a previous use of the ref.
                && member.created_ms.is_none_or(|created| {
                    parse_time(&pull.created_at).is_some_and(|at| at >= created)
                })
                && prior.get(&pull.number).is_none_or(|row| {
                    row.lead_id == member.lead_id && row.member_id == member.id
                }) =>
            {
                member
            }
            _ => continue,
        };
        let state = match pull.state {
            GithubState::Open if pull.is_draft => State::Draft,
            GithubState::Open => State::Open,
            GithubState::Closed => State::Closed,
            GithubState::Merged => State::Merged,
        };
        let checks = match pull
            .commits
            .nodes
            .first()
            .and_then(|node| node.commit.status_check_rollup.as_ref())
            .map(|rollup| rollup.state.as_str())
        {
            Some("EXPECTED") => Checks::Expected,
            Some("PENDING") => Checks::Pending,
            Some("SUCCESS") => Checks::Success,
            Some("ERROR") => Checks::Error,
            Some("FAILURE") => Checks::Failure,
            _ => Checks::Unknown,
        };
        rows.push(PullRequestRow {
            lead_id: member.lead_id.clone(),
            member_id: member.id.clone(),
            number: pull.number,
            title: pull.title,
            url: pull.url,
            state,
            checks,
            author: pull.author.map(|author| author.login),
            head_repository: head.name_with_owner,
            head_ref: pull.head_ref_name,
            head_oid: pull.head_ref_oid,
            base_ref: pull.base_ref_name,
            merged_ms: pull.merged_at.as_deref().and_then(parse_time),
            merge_oid: pull.merge_commit.map(|commit| commit.oid),
        });
    }
    rows.sort_by_key(|row| row.number);
    rows
}

#[cfg(test)]
#[path = "tests/pull_requests.rs"]
mod tests;
