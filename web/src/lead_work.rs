//! Portal projections of service-owned lead teams, PRs, receipts and repository decisions.

#[cfg(test)]
mod tests;

use dioxus::prelude::*;
use dioxus_primitives::scroll_area::ScrollDirection;
use portal_types::agents::{AgentAddress, CreateLeadBody};
use portal_types::lead_work::{
    DropBranchBody, LeadReceipt, LeadTeam, PullRequestChecks, PullRequestIndex, PullRequestRow,
    PullRequestState, RepositoryDecision,
};
use portal_types::{ObservationAvailability as Availability, ObservationGap, PortalSnapshot};

use crate::components::button::{Button, ButtonVariant};
use crate::components::scroll_area::ScrollArea;
use crate::notice::{Alert, Status};

pub(crate) type LeadRequest = (String, CreateLeadBody);

#[derive(Clone, Copy)]
pub(crate) struct LeadWorkPortal(pub Memo<LeadWork>);

#[derive(Clone, Default, PartialEq)]
pub(crate) struct LeadWork {
    pub teams: Option<Vec<LeadTeam>>,
    pulls: Option<PullRequestIndex>,
    decisions: Option<Vec<RepositoryDecision>>,
    gaps: Vec<ObservationGap>,
    published_ms: u64,
}

impl From<&PortalSnapshot> for LeadWork {
    fn from(snapshot: &PortalSnapshot) -> Self {
        Self {
            teams: snapshot.lead_teams.clone(),
            pulls: snapshot.pull_requests.clone(),
            decisions: snapshot.repository_decisions.clone(),
            gaps: snapshot
                .gaps
                .iter()
                .filter(|gap| {
                    ["lead_teams", "pull_requests", "repository_decisions"]
                        .iter()
                        .any(|domain| gap.domain.starts_with(domain))
                })
                .cloned()
                .collect(),
            published_ms: snapshot.published_ms,
        }
    }
}

impl LeadWork {
    pub fn root(&self, address: &AgentAddress, pane_occupied: bool) -> Option<&LeadTeam> {
        let mut recorded = self.teams.as_deref()?.iter().filter(|team| {
            team.host == address.host && team.pane.as_deref() == Some(&address.pane)
        });
        let live = recorded
            .clone()
            .find(|team| team.address.as_ref() == Some(address));
        live.or_else(|| {
            // A missing pane can still have a receipt. A reused or ambiguous pane cannot.
            let team = recorded.next()?;
            (!pane_occupied && recorded.next().is_none()).then_some(team)
        })
    }

    pub fn team(&self, id: &str) -> Option<&LeadTeam> {
        self.teams
            .as_deref()?
            .iter()
            .find(|team| team.lead_id == id)
    }

    pub fn gap(&self, domain: &str) -> Option<String> {
        let details = self
            .gaps
            .iter()
            .filter(|gap| gap.domain == domain)
            .map(|gap| gap.detail.as_str())
            .collect::<Vec<_>>();
        (!details.is_empty()).then(|| details.join("; "))
    }

    pub fn prs(&self, lead: Option<&LeadTeam>, repository: Option<&str>, now_ms: u64) -> Pulls {
        let Some(index) = &self.pulls else {
            return if self.published_ms == 0 {
                Pulls::loading()
            } else {
                Pulls::unavailable(self.gap("pull_requests"))
            };
        };
        let Some(lead) = lead else {
            return Pulls::unavailable(None);
        };
        let slug = repository.and_then(|name| name.strip_prefix("github.com/"));
        let mut rows = Vec::new();
        let mut first_read = false;
        let mut incomplete = false;
        let mut fetched = false;
        let mut stale_ms = None;
        for repo in &index.repositories {
            let matched = repo
                .pulls
                .iter()
                .filter(|row| row.lead_id.as_deref() == Some(&lead.lead_id));
            if matched.clone().next().is_none()
                && !slug.is_some_and(|slug| repo.repository.eq_ignore_ascii_case(slug))
            {
                continue;
            }
            rows.extend(matched.map(|row| (row, repo.fetched_ms)));
            fetched |= repo.fetched_ms.is_some();
            match (&repo.availability, repo.fetched_ms) {
                (Availability::Available, _) => {}
                (_, Some(last)) => {
                    stale_ms = Some(stale_ms.map_or(last, |previous: u64| previous.min(last)))
                }
                (Availability::Unavailable, None) if repo.error.is_none() => first_read = true,
                _ => incomplete = true,
            }
        }
        let gap = self.gap("pull_requests").or_else(|| {
            // Host-level gaps have no repository suffix. The index itself does not
            // identify its host, so they matter when it cannot account for this lead.
            if fetched || first_read {
                return None;
            }
            self.gaps
                .iter()
                .find(|gap| {
                    gap.domain
                        .strip_prefix("pull_requests:")
                        .is_some_and(|host| !host.contains('/'))
                })
                .map(|gap| gap.detail.clone())
        });
        incomplete |= gap.is_some();
        if let Some(stale) = stale_ms {
            let age = read_age(now_ms.max(self.published_ms).saturating_sub(stale));
            return Pulls::new(
                rows,
                Some(format!(
                    "Last read {age} ago. GitHub did not answer; retrying."
                )),
                false,
            );
        }
        if incomplete {
            return Pulls::new(rows, Some(unavailable(gap)), false);
        }
        if first_read && !fetched && rows.is_empty() {
            return Pulls::loading();
        }
        let notice = first_read
            .then(|| "Pull requests are not yet available for all of this lead’s work.".into());
        Pulls::new(rows, notice, !first_read)
    }
}

fn unavailable(detail: Option<String>) -> String {
    detail.map_or_else(
        || "Pull requests unavailable.".into(),
        |detail| format!("Pull requests unavailable: {detail}"),
    )
}

fn read_age(ms: u64) -> String {
    match ms / 1_000 {
        seconds @ 0..=59 => format!("{seconds}s"),
        seconds @ 60..=3_599 => format!("{}m", seconds / 60),
        seconds @ 3_600..=86_399 => format!("{}h", seconds / 3_600),
        seconds => format!("{}d", seconds / 86_400),
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct Pulls {
    pub rows: Vec<PullRequestRow>,
    notice: Option<String>,
    known_empty: bool,
}

impl Pulls {
    fn new(
        mut rows: Vec<(&PullRequestRow, Option<u64>)>,
        notice: Option<String>,
        known_empty: bool,
    ) -> Self {
        // A repository's PR numbers order creation. Cache samples can repeat a PR
        // across hosts; use the newest sample for the same attributed row.
        rows.sort_by(|(a, a_ms), (b, b_ms)| {
            a.member_id
                .is_some()
                .cmp(&b.member_id.is_some())
                .then(b.number.cmp(&a.number))
                .then(b_ms.cmp(a_ms))
        });
        let mut seen = std::collections::BTreeSet::new();
        let rows = rows
            .into_iter()
            .filter_map(|(row, _)| {
                seen.insert((row.url.as_str(), row.member_id.as_deref()))
                    .then_some(row.clone())
            })
            .collect();
        Self {
            rows,
            notice,
            known_empty,
        }
    }

    fn loading() -> Self {
        Self::new(
            Vec::new(),
            Some("Reading pull requests from GitHub…".into()),
            false,
        )
    }
    fn unavailable(detail: Option<String>) -> Self {
        Self::new(Vec::new(), Some(unavailable(detail)), false)
    }
}

fn state_label(state: PullRequestState) -> &'static str {
    match state {
        PullRequestState::Draft => "Draft",
        PullRequestState::Open => "Open",
        PullRequestState::Merged => "Merged",
        PullRequestState::Closed => "Closed",
    }
}

fn check_label(checks: PullRequestChecks) -> &'static str {
    match checks {
        PullRequestChecks::Expected => "Checks expected",
        PullRequestChecks::Pending => "Checks running",
        PullRequestChecks::Success => "Checks pass",
        PullRequestChecks::Error => "Checks errored",
        PullRequestChecks::Failure => "Checks failed",
        PullRequestChecks::Unknown => "Checks unknown",
    }
}

#[component]
pub(crate) fn PullRequests(pulls: Pulls, team: Option<LeadTeam>) -> Element {
    let empty = pulls.known_empty && pulls.rows.is_empty();
    rsx! {
        ScrollArea { class: "console-scroll", direction: ScrollDirection::Vertical,
            section { class: "lead-pulls", aria_label: "Pull requests",
                for row in pulls.rows {
                    {
                        let member = row.member_id.as_deref().map_or("The lead", |id| {
                            team.as_ref().and_then(|team| team.members.iter().find(|member| member.item_id == id)).map_or("Team member", |member| member.name.as_str())
                        });
                        let body = rsx! {
                            strong { "#{row.number}" }
                            span { "{row.title}" }
                            span { class: "pull-state", "{state_label(row.state)}" }
                            small { "{member} · {check_label(row.checks)}" if let Some(author) = &row.author { " · {author}" } }
                        };
                        rsx! { div { class: "lead-pull", key: "{row.url}:{row.member_id:?}",
                            if row.url.starts_with("https://github.com/") {
                                a { href: "{row.url}", target: "_blank", rel: "noopener noreferrer", {body} }
                            } else { div { {body} } }
                        } }
                    }
                }
                if let Some(notice) = pulls.notice { Status { "{notice}" } }
                else if empty { Status { "No pull requests yet. The lead opens one when its work is ready." } }
            }
        }
    }
}

#[component]
pub(crate) fn LandingReceipt(receipt: LeadReceipt) -> Element {
    let branch = match receipt.branch_removed {
        Some(true) => "branch removed",
        Some(false) => "branch still present",
        None => "branch not yet confirmed removed",
    };
    let workers = if receipt.workers_closed == 1 {
        "worker"
    } else {
        "workers"
    };
    let jobs = if receipt.jobs_closed == 1 {
        "job"
    } else {
        "jobs"
    };
    rsx! {
        article { class: "landed-receipt",
            h3 { "✓ Landed in main" }
            p { "Pull request #{receipt.number} merged · {branch} · {receipt.workers_closed} {workers} and {receipt.jobs_closed} {jobs} closed" }
            if let Some(oid) = &receipt.merge_oid { p { "Merge " code { "{oid}" } } }
        }
    }
}

pub(crate) fn decision_body(decision: &RepositoryDecision) -> Option<CreateLeadBody> {
    use std::fmt::Write;
    let slug = decision.repository.strip_prefix("github.com/")?;
    let (owner, name) = slug.split_once('/')?;
    if owner.is_empty() || name.is_empty() || name.contains('/') {
        return None;
    }
    let mut prompt = format!(
        "Review these unled branches in {}. Land them if their changes are still needed, or drop them if they are not.\n\n",
        decision.repository
    );
    for branch in &decision.branches {
        let count = commit_count(branch.ahead);
        let _ = writeln!(prompt, "- {} on {}: {count}", branch.name, branch.host);
    }
    Some(crate::api::create_lead_body(slug, &prompt, None, None))
}

/// Every branch of the card must be recorded in this origin's ledger, or none is offered.
pub(crate) fn drop_bodies(decision: &RepositoryDecision) -> Option<Vec<DropBranchBody>> {
    if decision.branches.is_empty() {
        return None;
    }
    decision
        .branches
        .iter()
        .map(|branch| {
            Some(DropBranchBody {
                host: branch.host.clone(),
                item: branch.item.clone()?,
                branch: branch.name.clone(),
            })
        })
        .collect()
}

fn drop_label(count: usize) -> String {
    match count {
        1 => "Drop it".into(),
        2 => "Drop both".into(),
        count => format!("Drop all {count}"),
    }
}

fn commit_count(ahead: u64) -> String {
    format!("{ahead} {}", if ahead == 1 { "commit" } else { "commits" })
}

#[component]
pub(crate) fn RepositoryCard(
    decision: RepositoryDecision,
    on_start: EventHandler<LeadRequest>,
) -> Element {
    let mut error = use_signal(|| None::<String>);
    let mut dropping = use_signal(|| false);
    let body = decision_body(&decision);
    let drops = drop_bodies(&decision);
    let repository = crate::board::repository_name(&decision.repository);
    let branches = decision.branches.len();
    let caption = if branches == 1 {
        "1 branch has commits and no lead".into()
    } else {
        format!("{branches} branches have commits and no lead")
    };
    rsx! {
        article { class: "repository-decision", title: "{decision.repository}",
            h3 { "Decision · {repository}" }
            p { "{caption}" }
            ul {
                for branch in decision.branches {
                    li { key: "{branch.host}:{branch.name}",
                        code { "{branch.name}" } " · {commit_count(branch.ahead)} · "
                        if let Some((number, state)) = branch.pull_request {
                            "PR #{number} {state_label(state)}"
                        } else { "PR not observed" }
                    }
                }
            }
            if let Some(body) = body {
                Button { variant: ButtonVariant::Outline, r#type: "button", onclick: move |_| {
                    match crate::api::lead_key() {
                        Ok(key) => on_start.call((key, body.clone())),
                        Err(message) => error.set(Some(message)),
                    }
                }, "Have a lead land them" }
            } else {
                Status { "The GitHub repository is unavailable. Dogsled cannot start a lead for these branches." }
            }
            if let Some(drops) = drops {
                Button { variant: ButtonVariant::Ghost, r#type: "button", disabled: dropping(), onclick: move |_| {
                    let drops = drops.clone();
                    dropping.set(true);
                    error.set(None);
                    spawn(async move {
                        for body in &drops {
                            if let Err(message) = crate::api::drop_branch(body).await {
                                error.set(Some(format!("{}: {message}", body.branch)));
                                break;
                            }
                        }
                        dropping.set(false);
                    });
                }, if dropping() { "Dropping…" } else { "{drop_label(branches)}" } }
            }
            if let Some(message) = error() { Alert { "{message}" } }
        }
    }
}

#[component]
pub(crate) fn RepositoryCards(
    repository: Option<String>,
    work: LeadWork,
    on_start: EventHandler<LeadRequest>,
) -> Element {
    rsx! {
        if let Some(decisions) = work.decisions {
            for decision in decisions.into_iter().filter(|decision| repository.as_ref().is_none_or(|repo| decision.repository.eq_ignore_ascii_case(repo))) {
                RepositoryCard { key: "{decision.repository}", decision, on_start }
            }
        } else if let Some(gap) = work.gap("repository_decisions") {
            Status { "Repository decisions unavailable: {gap}" }
        }
    }
}
