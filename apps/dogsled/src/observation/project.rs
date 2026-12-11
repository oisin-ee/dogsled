//! Shared reader projections. Capture replaces one immutable local input value; peer-only
//! composition borrows that value and a single frozen peer set, without observation or I/O.

use super::peers::PeerExtensions;
use super::{Availability, Domains, Gap, Publication, Views};
use crate::board::{self, Board, TodoSections};
use crate::commands::Status;
use crate::config::Thresholds;
use crate::error::{Error, Result};
use crate::hosts::{Fleet, HostReport};
use crate::web_store::dismissals::{self, Dismissals};
use dogsled_contract::agents::AgentView;
use dogsled_contract::asks::AskSummary;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

mod autonomy;
pub(crate) mod inbox;
pub(super) mod lead_starts;
pub(super) mod lead_teams;
pub(super) mod pull_requests;
pub(super) mod repository_decisions;
pub(crate) mod restarts;

/// Every domain carries its gaps with its data. `None` means no usable input, not empty
/// success. Retained source values remain useful, but their failures travel with them.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct View<T> {
    pub data: Option<T>,
    pub gaps: Vec<Gap>,
}

#[derive(Debug)]
pub(crate) struct LocalInputs {
    pub now: u64,
    captured_ms: u64,
    hostname: String,
    ownership: super::peers::Ownership,
    inventory: Option<Status>,
    todos: Option<Vec<TodoSections>>,
    sidebar_preferences: Option<BTreeMap<String, crate::sidebar::model::Saved>>,
    enrichment: Option<board::Enrichment>,
    watchdog: Option<crate::watchdog::State>,
    findings: Option<BTreeMap<String, crate::gate::Findings>>,
    agents: Option<Vec<AgentView>>,
    asks: Option<Vec<AskSummary>>,
    inbox: inbox::OwnerInbox,
    dismissals: Option<Dismissals>,
    pull_requests: pull_requests::HostPullRequests,
    lead_teams: lead_teams::HostLeadTeams,
    repository_decisions: Option<repository_decisions::HostDecisions>,
    repos: Option<dogsled_contract::agents::RepoList>,
    models: Option<dogsled_contract::models::ModelCatalogue>,
    gaps: Vec<Gap>,
}

fn capture<T>(domain: &str, result: Result<T>, gaps: &mut Vec<Gap>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            gaps.push(Gap {
                domain: domain.into(),
                availability: Availability::Failed,
                detail: error.to_string(),
            });
            None
        }
    }
}

fn domain<T: serde::de::DeserializeOwned>(local: &Domains, name: &str) -> Result<T> {
    let value = local
        .get(name)
        .ok_or_else(|| Error::Invalid(format!("{name} observation unavailable")))?;
    Ok(serde_json::from_value(value.clone())?)
}

fn capture_repos(
    local: &Domains,
    gaps: &mut Vec<Gap>,
) -> Option<dogsled_contract::agents::RepoList> {
    local.get("repos").and_then(|value| {
        capture(
            "repos",
            serde_json::from_value(value.clone()).map_err(Into::into),
            gaps,
        )
    })
}

fn capture_models(
    local: &Domains,
    gaps: &mut Vec<Gap>,
) -> Option<dogsled_contract::models::ModelCatalogue> {
    local.get("models").and_then(|value| {
        capture(
            "models",
            serde_json::from_value(value.clone()).map_err(Into::into),
            gaps,
        )
    })
}

/// The local domain that carries the collected status. Only projection reads it.
pub(super) const STATUS_INPUT: &str = "status";

fn capture_status(fleet: &Fleet<'_>, input: &Publication, gaps: &mut Vec<Gap>) -> Option<Status> {
    let host_failed = input.gaps.iter().any(|gap| gap.domain == "host");
    capture(
        "status",
        if host_failed {
            super::collect::status(fleet.ledger, Vec::new(), input.published_ms)
        } else {
            domain::<Status>(&input.local, STATUS_INPUT)
        },
        gaps,
    )
}

fn capture_enrichment(
    fleet: &Fleet<'_>,
    status: &Status,
    now: u64,
    gaps: &mut Vec<Gap>,
) -> Option<board::Enrichment> {
    let messages = capture(
        "board",
        crate::store::read(fleet.ledger, crate::web_store::inbox::all_records),
        gaps,
    )?;
    Some(board::capture_enrichment(
        &board::build(status, None, now),
        status,
        messages,
        fleet.shell,
    ))
}

fn capture_agents(
    terminals: Option<&crate::probe::Terminals>,
    titles: &mut crate::web::agents::Titles,
    gaps: &mut Vec<Gap>,
) -> Option<Vec<AgentView>> {
    capture(
        "agents",
        terminals
            .ok_or_else(|| Error::Invalid("agent observation unavailable".into()))
            .and_then(|terminals| crate::web::agents::capture(&terminals.agents, titles)),
        gaps,
    )
}

impl LocalInputs {
    fn capture(
        fleet: &Fleet<'_>,
        input: &Publication,
        titles: &mut crate::web::agents::Titles,
    ) -> Self {
        let mut gaps = Vec::new();
        let status = capture_status(fleet, input, &mut gaps);
        // Ages use the collection time. A peer-only wake must not alter local-derived views.
        let now = input
            .sources
            .local
            .get("status")
            .copied()
            .unwrap_or(input.published_ms);
        let todos = capture("todos", domain(&input.local, "todos"), &mut gaps);
        let sidebar_preferences = capture(
            "sidebar_preferences",
            domain(&input.local, "sidebar_preferences"),
            &mut gaps,
        );
        let enrichment = status
            .as_ref()
            .and_then(|status| capture_enrichment(fleet, status, now, &mut gaps));
        let watchdog = capture(
            "stopped_activity",
            crate::host_store::watchdog(fleet.ledger).map(Option::unwrap_or_default),
            &mut gaps,
        );
        let launches = capture("findings", crate::launch::requests(fleet.ledger), &mut gaps);
        let custody = capture("findings", crate::custody::list(fleet.ledger), &mut gaps);
        let terminals = capture::<crate::probe::Terminals>(
            "agents",
            domain(&input.local, "terminals"),
            &mut gaps,
        );
        let agents = capture_agents(terminals.as_ref(), titles, &mut gaps);
        let asks = capture(
            "asks",
            crate::web_store::asks::pending(fleet.ledger),
            &mut gaps,
        );
        let dismissals = capture("inbox", dismissals::load(fleet.ledger), &mut gaps);
        let repos = capture_repos(&input.local, &mut gaps);
        let models = capture_models(&input.local, &mut gaps);
        let findings = status.as_ref().and_then(|status| {
            capture(
                "findings",
                captured_findings(
                    status,
                    todos.as_deref().unwrap_or_default(),
                    launches.as_deref()?,
                    custody.as_deref()?,
                    terminals.as_ref(),
                ),
                &mut gaps,
            )
        });
        let mut local = Self {
            now,
            captured_ms: input.published_ms,
            hostname: crate::inbox::hostname(),
            ownership: super::peers::Ownership::default(),
            inventory: status,
            todos,
            sidebar_preferences,
            enrichment,
            watchdog,
            findings,
            agents,
            asks,
            inbox: inbox::OwnerInbox::Unavailable,
            dismissals,
            pull_requests: domain(&input.local, super::pull_requests::DOMAIN).unwrap_or_default(),
            lead_teams: domain(&input.local, lead_teams::DOMAIN).unwrap_or_default(),
            repository_decisions: domain(&input.local, repository_decisions::DOMAIN).ok(),
            repos,
            models,
            gaps,
        };
        if let Some(status) = local.inventory.as_ref()
            && !input
                .gaps
                .iter()
                .any(|gap| matches!(gap.domain.as_str(), "terminals" | "status" | "todos"))
            && let Some(inbox) = local.capture_inbox(status)
        {
            local.inbox = inbox;
        }
        local
    }

    fn capture_inbox(&self, status: &Status) -> Option<inbox::OwnerInbox> {
        let board = enriched(status, None, self)?;
        let board =
            crate::web::board::view(&board, &status.items, self.todos.as_deref()?, self.now);
        let enrichment = self.enrichment.as_ref()?;
        let timestamps: BTreeMap<_, _> = status
            .items
            .iter()
            .map(|item| (item.id.as_str(), item.created_ms))
            .collect();
        Some(inbox::summaries(
            &board,
            self.asks.as_deref()?,
            self.agents.as_deref()?,
            |row| timestamps.get(row.id.as_str()).copied(),
            |row| {
                let pane = row.pane.as_deref().or_else(|| {
                    status
                        .items
                        .iter()
                        .find(|item| item.id == row.id)
                        .map(|item| item.pane.as_str())
                })?;
                enrichment
                    .unseen_message(row.owner_pane.as_deref()?, pane)
                    .map(str::to_owned)
            },
        ))
    }
}

/// Gate ownership can compare local checkout paths. Resolve it during capture only.
fn captured_findings(
    status: &Status,
    todos: &[TodoSections],
    launches: &[crate::work::Launch],
    custody: &[crate::custody::Custody],
    terminals: Option<&crate::probe::Terminals>,
) -> Result<BTreeMap<String, crate::gate::Findings>> {
    let terminals = terminals
        .ok_or_else(|| Error::Invalid("owner findings: local panes unavailable".into()))?;
    let mut sessions = BTreeMap::new();
    for agent in &terminals.agents {
        sessions
            .entry(agent.pane.as_str())
            .or_insert(agent.agent_session.as_deref());
    }
    let owners = owners(status, todos)
        .into_iter()
        .map(|owner| (owner, sessions.get(owner).copied().flatten()));
    Ok(crate::gate::findings_by_owner(
        owners,
        status.sweep.as_ref(),
        &status.items,
        &terminals.panes,
        launches,
        custody,
    ))
}

struct Capture {
    domains: Domains,
    sources: BTreeMap<String, u64>,
    gaps: Vec<Gap>,
    inputs: Arc<LocalInputs>,
}

#[derive(Default)]
pub(crate) struct Projector {
    cached: Option<Capture>,
    titles: crate::web::agents::Titles,
}

impl Projector {
    pub fn inputs(&mut self, fleet: &Fleet<'_>, input: &Publication) -> Arc<LocalInputs> {
        let gaps = input
            .gaps
            .iter()
            .filter(|gap| !gap.domain.starts_with("peer:"));
        if let Some(previous) = &self.cached
            && previous.domains == input.local
            && previous.sources == input.sources.local
            && previous.gaps.iter().eq(gaps.clone())
        {
            return Arc::clone(&previous.inputs);
        }
        let mut inputs = LocalInputs::capture(fleet, input, &mut self.titles);
        if let Some(previous) = &self.cached {
            inputs.ownership.clone_from(&previous.inputs.ownership);
        }
        inputs.ownership.replace(
            input.local.get("host"),
            !input.gaps.iter().any(|gap| gap.domain == "host"),
        );
        let inputs = Arc::new(inputs);
        self.cached = Some(Capture {
            domains: input.local.clone(),
            sources: input.sources.local.clone(),
            gaps: gaps.cloned().collect(),
            inputs: Arc::clone(&inputs),
        });
        inputs
    }
}

fn insert<T: Serialize>(views: &mut Views, key: &str, data: Option<T>, gaps: &[Gap]) -> Result<()> {
    insert_value(views, key, serde_json::to_value(data)?, gaps)
}

fn insert_value(views: &mut Views, key: &str, data: Value, gaps: &[Gap]) -> Result<()> {
    views.insert(
        key.into(),
        Value::from_iter([("data", data), ("gaps", serde_json::to_value(gaps)?)]),
    );
    Ok(())
}

fn other_owners<'a>(
    status: &'a Status,
    todos: &'a [TodoSections],
) -> impl Iterator<Item = &'a str> {
    todos
        .iter()
        .map(|todo| todo.pane.as_str())
        .chain(
            status
                .hosts
                .iter()
                .filter(|report| report.host.is_local())
                .filter_map(|report| report.probe.as_ref())
                .flat_map(|probe| probe.agent_panes.iter().map(|agent| agent.pane.as_str())),
        )
        .chain(
            status
                .holds
                .iter()
                .filter_map(|hold| hold.owner_pane.as_deref()),
        )
}

fn owners<'a>(status: &'a Status, todos: &'a [TodoSections]) -> BTreeSet<&'a str> {
    status
        .items
        .iter()
        .map(|item| item.owner_pane.as_str())
        .chain(
            status
                .queue
                .iter()
                .map(|ticket| ticket.request.owner.as_str()),
        )
        .chain(other_owners(status, todos))
        .collect()
}

fn inventory_data(items: Value, queue: Value) -> Value {
    Value::from_iter([("items", items), ("queue", queue)])
}

fn enriched(status: &Status, owner: Option<&str>, local: &LocalInputs) -> Option<Board> {
    let mut board = board::build(status, owner, local.now);
    board::resolve_leads(&mut board, local.lead_teams.teams());
    board::enrich_captured(
        &mut board,
        status,
        local.todos.as_ref()?,
        local.enrichment.as_ref()?,
    );
    Some(board)
}

/// All derivation below is pure: no ledger, shell, socket, transcript or filesystem handle.
/// The local owner namespace is this publication's host; foreign jobs retain execution IDs.
pub(crate) fn derive(
    local: &LocalInputs,
    reports: Vec<HostReport>,
    limits: &Thresholds,
    input: &mut Publication,
) -> Result<()> {
    derive_with_ownership(local, reports, limits, input, BTreeMap::new())
}

pub(crate) fn derive_with_ownership(
    local: &LocalInputs,
    reports: Vec<HostReport>,
    limits: &Thresholds,
    input: &mut Publication,
    ownership: BTreeMap<String, super::peers::Ownership>,
) -> Result<()> {
    compose(
        local,
        reports,
        limits,
        input,
        ownership,
        &PeerExtensions::default(),
    )
}

pub(super) fn compose(
    local: &LocalInputs,
    mut reports: Vec<HostReport>,
    limits: &Thresholds,
    input: &mut Publication,
    mut ownership: BTreeMap<String, super::peers::Ownership>,
    peer_extensions: &PeerExtensions,
) -> Result<()> {
    #[cfg(test)]
    COMPOSE_CALLS.with(|calls| calls.set(calls.get() + 1));
    input
        .local
        .insert(inbox::DOMAIN.into(), serde_json::to_value(&local.inbox)?);
    // The local status is an input of the status view, which publishes it once.
    input.local.remove(STATUS_INPUT);
    ownership.insert(crate::hosts::LOCAL.into(), local.ownership.clone());
    for report in &mut reports {
        for job in &mut report.jobs {
            job.host.clone_from(&report.host.id);
        }
    }
    let mut gaps = input.gaps.clone();
    gaps.extend(local.gaps.iter().cloned());
    let status = local
        .inventory
        .as_ref()
        .zip(local.watchdog.as_ref())
        .map(|(inventory, state)| {
            let mut status = inventory.clone();
            status.hosts.clone_from(&reports);
            let mut status = super::collect::assemble(status);
            status.stopped_activity =
                crate::watchdog::stopped_activity_from(state, &status, local.now);
            status
        });
    for (domain, available) in [
        ("board", local.enrichment.is_some()),
        ("agents", local.agents.is_some()),
        ("asks", local.asks.is_some()),
        ("findings", local.findings.is_some()),
        ("stopped_activity", local.watchdog.is_some()),
    ] {
        if available {
            input.sources.local.insert(domain.into(), local.captured_ms);
        }
    }
    input.views = Views::default();
    let views = &mut input.views;
    repos_view(views, local.repos.as_ref(), &gaps)?;
    models_view(views, local.models.as_ref(), &gaps)?;
    let mut status_data = serde_json::to_value(status.as_ref())?;
    // Host reports are published once, in the hosts view; `read::status` joins them again.
    let mut hosts = match status_data
        .as_object_mut()
        .and_then(|status| status.remove("hosts"))
    {
        Some(hosts) => hosts,
        None => serde_json::to_value(&reports)?,
    };
    let history = HostHistory::split(&mut hosts);
    insert_value(views, "hosts", hosts, &gaps)?;
    insert_value(views, "handoffs", Value::Object(history.handoffs), &gaps)?;
    insert_value(views, "holds", Value::Object(history.holds), &gaps)?;
    let inventory = if status.is_some() {
        inventory_data(status_data["items"].clone(), status_data["queue"].clone())
    } else {
        Value::Null
    };
    insert_value(views, "status", status_data, &gaps)?;
    insert(
        views,
        "status_display",
        status.as_ref().map(super::display::Display::capture),
        &gaps,
    )?;
    insert(views, "todos", local.todos.as_ref(), &gaps)?;
    let board = status
        .as_ref()
        .and_then(|status| enriched(status, None, local));
    insert(views, "board", board.as_ref(), &gaps)?;
    let empty_board = board.as_ref().map(|board| Board {
        hosts: board.hosts.clone(),
        rows: Vec::new(),
    });
    insert(views, "empty_board", empty_board, &gaps)?;
    insert_value(views, "inventory", inventory, &gaps)?;
    insert(
        views,
        "empty_inventory",
        status.as_ref().map(|_| json!({"items":[],"queue":[]})),
        &gaps,
    )?;
    sidebar_views(views, local, &reports, status.as_ref(), limits, &gaps)?;
    let jobs = job_views(views, &reports, history.jobs, &gaps)?;
    scoped_views(views, status.as_ref(), local, &reports, &jobs, &gaps)?;
    insert(views, "findings", local.findings.as_ref(), &gaps)?;
    portal_views(
        input,
        local,
        &reports,
        &ownership,
        board.as_ref().zip(status.as_ref()),
        &gaps,
        peer_extensions,
    )?;
    input.gaps = gaps;
    Ok(())
}

fn portal_views(
    input: &mut Publication,
    local: &LocalInputs,
    reports: &[HostReport],
    ownership: &BTreeMap<String, super::peers::Ownership>,
    board: Option<(&Board, &Status)>,
    gaps: &[Gap],
    peer_extensions: &PeerExtensions,
) -> Result<()> {
    let status = board.map(|(_, status)| status);
    let views = &mut input.views;
    let mut agents = fleet_agents(local, reports, input.published_ms);
    if let Some(agents) = agents.as_mut() {
        restarts::attach(agents, reports, ownership, input.published_ms);
    }
    let autonomy = autonomy::project(
        &local.hostname,
        reports,
        ownership,
        &input.sources.peers,
        agents.as_deref_mut().unwrap_or_default(),
        !gaps.iter().any(|gap| gap.domain == "host"),
    );
    // Owner causes use the ownership evidence, which needs the status capture. So the view
    // carries the collection gaps beside the gaps of its own hosts.
    let autonomy_gaps: Vec<Gap> = gaps.iter().chain(&autonomy.gaps).cloned().collect();
    insert(
        views,
        crate::autonomy::VIEW,
        Some(autonomy.published),
        &autonomy_gaps,
    )?;
    agents_view(views, agents.as_ref(), gaps)?;
    let starts = lead_starts::project(&input.local, views, gaps)?;
    let mut portal = portal(
        local,
        agents,
        autonomy.snapshot,
        board,
        gaps,
        input.published_ms,
    );
    portal.lead_starts = starts;
    portal.lead_teams = lead_teams::merge(
        &local.lead_teams,
        reports,
        &input.sources.peers,
        &peer_extensions.lead_teams,
        &mut portal.gaps,
    );
    portal.repository_decisions = repository_decisions::merge(
        local.repository_decisions.as_ref(),
        reports
            .iter()
            .filter(|report| !report.host.is_local() && report.reachable)
            .filter_map(|report| {
                let source = input.sources.peers.get(&report.host.id)?;
                if source.availability != Availability::Available {
                    return None;
                }
                Some((
                    report.host.label.as_str(),
                    peer_extensions
                        .repository_decisions
                        .get(&report.host.id)?
                        .as_ref(),
                ))
            }),
        portal.lead_teams.as_deref(),
        &mut portal.gaps,
    );
    portal.inbox = inbox::merge(
        &local.inbox,
        reports,
        &input.sources.peers,
        &peer_extensions.inboxes,
        local.now,
    );
    if let Some(view) = portal.inbox.as_mut() {
        if let Some(agents) = portal.agents.as_deref() {
            inbox::add_blocked(
                view,
                agents,
                |agent| inbox::blocked_signal(reports, agent),
                local.now,
            );
        }
        if let Some(dismissals) = &local.dismissals {
            inbox::hide_dismissed(view, dismissals);
        }
    }
    portal.pull_requests = pull_requests::merge(
        &local.pull_requests,
        reports,
        &input.sources.peers,
        &peer_extensions.pull_requests,
        &mut portal.gaps,
    );
    project_ownership(&mut portal, reports, ownership, status);
    // Ownership gaps describe the portal hierarchy, not failure of the local board.
    insert(views, "portal_board", portal.board.as_ref(), gaps)?;
    insert(views, "inbox", portal.inbox.as_ref(), gaps)?;
    insert(views, "portal", Some(portal), gaps)
}

fn project_ownership(
    portal: &mut dogsled_contract::PortalSnapshot,
    reports: &[HostReport],
    ownership: &BTreeMap<String, super::peers::Ownership>,
    status: Option<&Status>,
) {
    if let (Some(board), Some(status)) = (&mut portal.board, status) {
        crate::web::board::ownership::merge(board, reports, ownership, &status.queue);
    }
    for report in reports {
        let source = ownership.get(&report.host.id);
        if !source.is_some_and(|source| source.current) {
            portal.gaps.push(Gap {
                domain: format!("ownership:{}", report.host.id),
                availability: if source.is_some_and(|source| source.evidence.is_some()) {
                    Availability::Stale
                } else {
                    Availability::Unavailable
                },
                detail: format!("Ownership unavailable: {}", report.host.label),
            });
        }
    }
}

fn repos_view(
    views: &mut Views,
    repos: Option<&dogsled_contract::agents::RepoList>,
    gaps: &[Gap],
) -> Result<()> {
    let repo_gaps: Vec<_> = gaps
        .iter()
        .filter(|gap| gap.domain == "repos")
        .cloned()
        .collect();
    insert(views, "repos", repos, &repo_gaps)
}

fn models_view(
    views: &mut Views,
    models: Option<&dogsled_contract::models::ModelCatalogue>,
    gaps: &[Gap],
) -> Result<()> {
    let model_gaps: Vec<_> = gaps
        .iter()
        .filter(|gap| gap.domain == "models")
        .cloned()
        .collect();
    insert(views, "models", models, &model_gaps)
}

fn sidebar_views(
    views: &mut Views,
    local: &LocalInputs,
    reports: &[HostReport],
    status: Option<&Status>,
    limits: &Thresholds,
    gaps: &[Gap],
) -> Result<()> {
    let mut sidebar: Vec<_> = reports
        .iter()
        .map(|report| super::sidebar::host(report, limits, local.now))
        .collect();
    if let Some(index) = reports.iter().position(|report| report.host.is_local()) {
        let row = sidebar.remove(index);
        sidebar.insert(0, row);
    }
    insert(views, "sidebar_hosts", Some(&sidebar), gaps)?;
    insert(
        views,
        "sidebar_preferences",
        local.sidebar_preferences.as_ref(),
        gaps,
    )?;
    let sidebars = status.map(|status| {
        owners(status, local.todos.as_deref().unwrap_or_default())
            .into_iter()
            .map(|owner| {
                let data = local.enrichment.as_ref().map(|enrichment| {
                    let mut board = board::build(status, Some(owner), local.now);
                    board::resolve_leads(&mut board, local.lead_teams.teams());
                    board::enrich_captured(
                        &mut board,
                        status,
                        local.todos.as_deref().unwrap_or_default(),
                        enrichment,
                    );
                    crate::sidebar::model::Data::from_board(
                        &board,
                        local
                            .todos
                            .as_ref()
                            .and_then(|todos| todos.iter().find(|todo| todo.pane == owner))
                            .cloned(),
                        sidebar.clone(),
                    )
                });
                (owner, data)
            })
            .collect::<BTreeMap<_, _>>()
    });
    insert(views, "sidebars", sidebars, gaps)?;
    insert(
        views,
        "empty_sidebar",
        status.map(|_| crate::sidebar::model::Data {
            hosts: sidebar,
            ..Default::default()
        }),
        gaps,
    )?;
    Ok(())
}

fn reply_stamp(agent: &crate::probe::Agent) -> Option<dogsled_contract::agents::ReplyStamp> {
    if !matches!(agent.state.as_str(), "idle" | "done") {
        return None;
    }
    Some(dogsled_contract::agents::ReplyStamp {
        id: agent.session.reply_id.clone()?,
        session: serde_json::to_string(&super::details::Session::of(agent)?).ok()?,
    })
}

fn current_branch(agent: &crate::probe::Agent) -> Option<String> {
    agent
        .branch
        .clone()
        .or_else(|| agent.worktree.as_ref().map(|tree| tree.branch.clone()))
}

fn fleet_agents(local: &LocalInputs, reports: &[HostReport], now: u64) -> Option<Vec<AgentView>> {
    let mut agents = local.agents.clone()?;
    // Each host publishes how far its launch for a pane got, so a reader can tell a launched
    // worker from a lead even when no ledger row names the pane.
    let local_report = reports.iter().find(|report| report.host.is_local());
    let launches = local_report
        .and_then(|report| report.probe.as_ref())
        .map(|probe| probe.agent_panes.as_slice())
        .unwrap_or_default();
    let local_fresh = local_report.is_some_and(|r| r.fresh(now));
    for agent in &mut agents {
        let source = launches.iter().find(|launched| launched.pane == agent.pane);
        let fresh_source = source.filter(|_| local_fresh);
        agent.model = fresh_source.and_then(|a| a.session.label());
        agent.effort = fresh_source.and_then(|a| a.session.thinking.clone());
        agent.branch = fresh_source.and_then(current_branch);
        agent.said = fresh_source.and_then(|a| a.session.said.clone());
        agent.launch = source.and_then(|launched| launched.launch_progress.clone());
        agent.reply = source
            .filter(|source| source.state == agent.state)
            .and_then(reply_stamp);
        agent.ending = fresh_source.and_then(crate::lifecycle::ending);
    }
    for report in reports.iter().filter(|report| !report.host.is_local()) {
        if let Some(probe) = &report.probe {
            let fresh = report.fresh(now);
            agents.extend(probe.agent_panes.iter().map(|agent| AgentView {
                host: report.host.label.clone(),
                pane: agent.pane.clone(),
                name: agent.name.clone(),
                title: None,
                model: fresh.then(|| agent.session.label()).flatten(),
                effort: fresh.then(|| agent.session.thinking.clone()).flatten(),
                branch: current_branch(agent),
                said: fresh.then(|| agent.session.said.clone()).flatten(),
                agent: agent.agent.clone(),
                state: if fresh {
                    agent.state.clone()
                } else {
                    "unknown".into()
                },
                cwd: agent.cwd.clone(),
                repository: agent.repository.clone(),
                blocked: None,
                reply: fresh.then(|| reply_stamp(agent)).flatten(),
                launch: agent.launch_progress.clone(),
                autonomous: None,
                decisions: None,
                ending: fresh.then(|| crate::lifecycle::ending(agent)).flatten(),
                restart: None,
            }));
        }
    }
    Some(agents)
}

fn agents_view(views: &mut Views, agents: Option<&Vec<AgentView>>, gaps: &[Gap]) -> Result<()> {
    let gaps: Vec<_> = gaps
        .iter()
        .filter(|gap| matches!(gap.domain.as_str(), "agents" | "terminals"))
        .cloned()
        .collect();
    insert(views, "agents", agents, &gaps)
}

/// The history of each host, taken out of its report. A report's facts change with every
/// sample. Its jobs, handoffs and holds change only when one of them does, so in their own
/// views they keep their bytes across revisions. `read::hosts` joins them again.
struct HostHistory {
    /// Every host's jobs in report order, as the jobs view publishes them.
    jobs: Vec<Value>,
    handoffs: serde_json::Map<String, Value>,
    holds: serde_json::Map<String, Value>,
}

impl HostHistory {
    fn split(hosts: &mut Value) -> Self {
        let mut history = Self {
            jobs: Vec::new(),
            handoffs: serde_json::Map::new(),
            holds: serde_json::Map::new(),
        };
        for host in hosts.as_array_mut().into_iter().flatten() {
            let Some(host) = host.as_object_mut() else {
                continue;
            };
            let id = host
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if let Some(Value::Array(jobs)) = host.remove("jobs") {
                history.jobs.extend(jobs);
            }
            let mut take = |field: &str| host.remove(field).unwrap_or_else(|| json!([]));
            history.handoffs.insert(id.clone(), take("handoffs"));
            history.holds.insert(id, take("holds"));
        }
        history
    }
}

/// `jobs_data` holds the JSON of every report's jobs, in the same order.
fn job_views<'a>(
    views: &mut Views,
    reports: &'a [HostReport],
    jobs_data: Vec<Value>,
    gaps: &[Gap],
) -> Result<Vec<&'a crate::jobs::Job>> {
    let jobs: Vec<_> = reports.iter().flat_map(|report| &report.jobs).collect();
    let active: Vec<_> = jobs
        .iter()
        .zip(&jobs_data)
        .filter(|(job, _)| job.ended_ms.is_none())
        .map(|(_, data)| data.clone())
        .collect();
    insert_value(views, "jobs", Value::Array(jobs_data), gaps)?;
    insert_value(views, "active_jobs", Value::Array(active), gaps)?;
    Ok(jobs)
}

#[derive(Default)]
struct OwnerRecords {
    items: Vec<Value>,
    queue: Vec<Value>,
    jobs: Vec<Value>,
}

fn scoped_views(
    views: &mut Views,
    status: Option<&Status>,
    local: &LocalInputs,
    reports: &[HostReport],
    jobs: &[&crate::jobs::Job],
    gaps: &[Gap],
) -> Result<()> {
    let Some(status) = status else {
        for key in ["boards", "inventories", "job_history", "empty_job_history"] {
            insert_value(views, key, Value::Null, gaps)?;
        }
        return Ok(());
    };
    let status_data = &views["status"]["data"];
    let jobs_data = &views["jobs"]["data"];
    let mut owners: BTreeMap<_, OwnerRecords> =
        other_owners(status, local.todos.as_deref().unwrap_or_default())
            .map(|owner| (owner, OwnerRecords::default()))
            .collect();
    let mut job_owners: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    // Group by typed keys and reuse the JSON records at the same positions.
    for (index, item) in status.items.iter().enumerate() {
        let owner = item.owner_pane.as_str();
        owners
            .entry(owner)
            .or_default()
            .items
            .push(status_data["items"][index].clone());
        if item.kind == "job" {
            job_owners
                .entry((item.host.as_str(), item.id.as_str()))
                .or_default()
                .insert(owner);
        }
    }
    for (index, ticket) in status.queue.iter().enumerate() {
        owners
            .entry(ticket.request.owner.as_str())
            .or_default()
            .queue
            .push(status_data["queue"][index].clone());
    }
    for (index, job) in jobs.iter().enumerate() {
        if let Some(owners_of_job) = job_owners.get(&(job.host.as_str(), job.id.as_str())) {
            for &owner in owners_of_job {
                owners
                    .entry(owner)
                    .or_default()
                    .jobs
                    .push(jobs_data[index].clone());
            }
        }
    }

    let hosts = serde_json::to_value(
        reports
            .iter()
            .map(|report| &report.host)
            .collect::<Vec<_>>(),
    )?;
    let history_data =
        |jobs| Value::from_iter([("jobs", Value::Array(jobs)), ("hosts", hosts.clone())]);
    let mut boards = BTreeMap::new();
    let mut histories = serde_json::Map::new();
    let mut inventories = serde_json::Map::new();
    for (owner, records) in owners {
        boards.insert(owner, enriched(status, Some(owner), local));
        histories.insert(owner.into(), history_data(records.jobs));
        inventories.insert(
            owner.into(),
            inventory_data(Value::Array(records.items), Value::Array(records.queue)),
        );
    }
    insert(views, "boards", Some(boards), gaps)?;
    insert_value(views, "inventories", Value::Object(inventories), gaps)?;
    insert_value(views, "job_history", Value::Object(histories), gaps)?;
    insert_value(views, "empty_job_history", history_data(Vec::new()), gaps)
}

fn portal_board(
    board: &Board,
    status: &Status,
    todos: &[TodoSections],
    generated_ms: u64,
) -> dogsled_contract::BoardView {
    let mut view = crate::web::board::view(board, &status.items, todos, generated_ms);
    // Board hosts come from this same status in report order. Labels are display names,
    // and ownership evidence is not needed to identify a report or retain its sample time.
    for (host, report) in view.hosts.iter_mut().zip(&status.hosts) {
        host.host_id = Some(report.host.id.clone());
        host.sampled_ms = report.sampled_ms;
        if let Some(probe) = &report.probe {
            let memory = &probe.memory;
            host.memory_used_percent = (memory.total_bytes != 0).then(|| {
                (100.0 * memory.used_bytes as f64 / memory.total_bytes as f64).clamp(0.0, 100.0)
            });
            host.disk_free_percent = probe
                .disk_free_percent
                .is_finite()
                .then_some(probe.disk_free_percent);
        }
    }
    view
}

fn portal(
    local: &LocalInputs,
    agents: Option<Vec<AgentView>>,
    autonomy: Option<dogsled_contract::autonomy::AutonomyView>,
    board: Option<(&Board, &Status)>,
    gaps: &[Gap],
    published_ms: u64,
) -> dogsled_contract::PortalSnapshot {
    let portal_board = board
        .zip(local.todos.as_ref())
        .map(|((board, status), todos)| portal_board(board, status, todos, local.now));
    dogsled_contract::PortalSnapshot {
        version: dogsled_contract::PORTAL_VERSION,
        dogsled: String::new(),
        epoch: String::new(),
        revision: 0,
        published_ms,
        board: portal_board,
        agents,
        inbox: None,
        repos: local.repos.clone(),
        pull_requests: None,
        lead_teams: None,
        repository_decisions: None,
        autonomy,
        lead_starts: None,
        gaps: gaps.to_vec(),
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static COMPOSE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod portal_tests {
    use super::*;

    #[test]
    fn offline_portal_hosts_keep_report_identity_and_last_sample_without_ownership() {
        let status: Status = serde_json::from_value(json!({
            "hosts": [
                {"id": "peer-id", "label": "same label", "target": "peer-ssh",
                 "service": "down", "reachable": false, "sampled_ms": 123, "jobs": []},
                {"id": "other-id", "label": "same label", "target": "other-ssh",
                 "service": "down", "reachable": false, "jobs": []}
            ],
            "items": [], "queue": [], "orphans": []
        }))
        .unwrap();
        let board = board::build(&status, None, 456);
        let view = portal_board(&board, &status, &[], 456);
        let [peer, unsampled] = view.hosts.as_slice() else {
            panic!("expected two portal hosts");
        };
        assert_eq!(peer.label, "same label");
        assert_eq!(peer.host_id.as_deref(), Some("peer-id"));
        assert_eq!(peer.sampled_ms, Some(123));
        assert!(!peer.reachable);
        assert_eq!(peer.hostname, None);
        assert_eq!(unsampled.host_id.as_deref(), Some("other-id"));
        assert_eq!(unsampled.sampled_ms, None);
    }
}

#[cfg(test)]
mod model_tests {
    use super::*;

    #[test]
    fn model_capture_and_view_preserve_retained_choices_and_refresh_error() {
        let catalogue = dogsled_contract::models::ModelCatalogue {
            models: vec![dogsled_contract::models::ModelChoice {
                model: dogsled_contract::models::ModelRef {
                    provider: "openai".into(),
                    id: "gpt-5".into(),
                },
                scoped: false,
                name: Some("GPT-5".into()),
                thinking: vec![dogsled_contract::models::ThinkingLevel::High],
            }],
            error: Some("refresh failed".into()),
        };
        let local = Domains::from([("models".into(), json!(catalogue))]);
        let mut gaps = Vec::new();
        let captured = capture_models(&local, &mut gaps).unwrap();
        assert_eq!(captured, catalogue);
        let mut views = Views::default();
        models_view(&mut views, Some(&captured), &gaps).unwrap();
        let view: View<dogsled_contract::models::ModelCatalogue> =
            serde_json::from_value(views["models"].clone()).unwrap();
        assert_eq!(view.data, Some(catalogue));
        assert_eq!(view.gaps, []);
        assert!(capture_models(&Domains::new(), &mut gaps).is_none());
        assert_eq!(gaps, []);
        let malformed = Domains::from([("models".into(), json!({"models": false}))]);
        assert!(capture_models(&malformed, &mut gaps).is_none());
        assert_eq!(gaps[0].domain, "models");
        models_view(&mut views, None, &gaps).unwrap();
        assert!(views["models"]["data"].is_null());
        assert_eq!(views["models"]["gaps"][0]["domain"], "models");
    }
}
