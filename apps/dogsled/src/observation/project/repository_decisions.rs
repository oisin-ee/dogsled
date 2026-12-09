//! Branch inputs come from service records. Only the PR cache may resolve a checkout origin.

use super::super::{Availability, Gap};
use crate::{done::Branch, error::Result, hosts::LOCAL, ledger::Ledger};
use dogsled_contract::lead_work::{PullRequestIndex, RepositoryDecision, UnledBranch};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(in crate::observation) const DOMAIN: &str = "repository_decisions";

#[derive(Debug)]
pub(in crate::observation) struct Candidate {
    pub item_id: Option<String>,
    /// The item is still recorded in this ledger as an agent, so the drop route can find it.
    pub droppable: bool,
    pub branch: Branch,
    pub repository: Option<String>,
    pub head: Option<String>,
    pub created_ms: Option<u64>,
}

pub(in crate::observation) fn candidates(ledger: &Ledger, now: u64) -> Result<Vec<Candidate>> {
    let items = crate::items::list(ledger)?;
    let marks = crate::done::list(ledger)?;
    let leads = crate::lead_store::list(ledger)?;
    let snapshot = crate::host_store::snapshot(ledger)?.filter(|snapshot| snapshot.fresh(now));
    let agents = snapshot
        .as_ref()
        .map_or(&[][..], |snap| snap.probe.agent_panes.as_slice());
    let live_roots = crate::lead_history::item_leads(ledger, &items)?;
    let led: BTreeSet<_> = leads
        .iter()
        .map(|lead| crate::lead_history::team(ledger, &lead.id))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .map(|row| row.item_id)
        .chain(live_roots.into_keys().map(|(id, _)| id))
        .collect();
    let by_id: BTreeMap<_, _> = crate::lead_history::unattributed(ledger)?
        .into_iter()
        .map(|row| (row.item_id.clone(), row))
        .collect();
    let dropped: BTreeSet<_> = items
        .iter()
        .filter(|item| item.dropped_ms.is_some())
        .map(|item| item.id.as_str())
        .collect();
    let mut accepted = BTreeMap::new();
    let mut attributed = BTreeSet::new();
    let mut add = |id: Option<&str>, branch: &Branch, created_ms, owned, observed: Option<&str>| {
        let key = (branch.repo.clone(), branch.name.clone());
        if owned || id.is_some_and(|id| led.contains(id)) {
            attributed.insert(key);
            return;
        }
        if branch.ahead == 0 || !branch.open() || id.is_some_and(|id| dropped.contains(id)) {
            return;
        }
        let row = id.and_then(|id| by_id.get(id));
        if row.is_some_and(|row| row.dropped_ms.is_some()) {
            return;
        }
        let repository = row
            .and_then(|row| row.repository.clone())
            .or_else(|| observed.map(str::to_owned))
            .or_else(|| {
                leads
                    .iter()
                    .find(|lead| lead.repository.path == branch.repo)
                    .and_then(|lead| crate::checkout::identity(&lead.repository.origin))
            });
        let head = row
            .filter(|row| row.branch.as_deref() == Some(&branch.name))
            .and_then(|row| row.head.clone());
        accepted.insert(
            key,
            Candidate {
                item_id: id.map(str::to_owned),
                droppable: id.is_some_and(|id| {
                    items
                        .iter()
                        .any(|item| item.id == id && item.kind == "agent")
                }),
                branch: branch.clone(),
                repository,
                head,
                created_ms: row.map(|row| row.created_ms).or(created_ms),
            },
        );
    };
    for mark in &marks {
        if let Some(branch) = &mark.branch {
            let agent = mark_agent(mark, agents);
            let owned = agent.is_some_and(|agent| {
                leads
                    .iter()
                    .any(|lead| crate::leads::matches_agent(lead, agent))
            });
            add(
                mark.item.as_deref(),
                branch,
                None,
                owned,
                agent.and_then(|agent| agent.repository.as_deref()),
            );
        }
    }
    for item in items.iter().filter(|item| item.host == LOCAL) {
        if let Some(branch) = &item.branch {
            add(Some(&item.id), branch, Some(item.created_ms), false, None);
        }
    }
    accepted.retain(|key, _| !attributed.contains(key));
    Ok(accepted.into_values().collect())
}

fn mark_agent<'a>(
    mark: &crate::done::Mark,
    agents: &'a [crate::probe::Agent],
) -> Option<&'a crate::probe::Agent> {
    let session = mark.session.as_deref()?;
    agents
        .iter()
        .find(|agent| agent.pane == mark.pane && agent.agent_session.as_deref() == Some(session))
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::observation) struct HostDecisions {
    pub branches: Vec<DecisionBranch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::observation) struct DecisionBranch {
    pub repository: String,
    pub item_id: Option<String>,
    pub identity_unavailable: bool,
    pub branch: UnledBranch,
}

impl Candidate {
    /// The pull request of this exact branch and member, an open one first.
    pub(in crate::observation) fn pull_request<'a>(
        &self,
        repository: Option<&str>,
        index: &'a PullRequestIndex,
    ) -> Option<&'a dogsled_contract::lead_work::PullRequestRow> {
        let slug = repository?.strip_prefix("github.com/")?;
        index
            .repositories
            .iter()
            .find(|repo| repo.repository.eq_ignore_ascii_case(slug))?
            .pulls
            .iter()
            .filter(|row| {
                row.lead_id.is_none()
                    && row.head_ref == self.branch.name
                    && row.member_id == self.item_id
                    && self.head.as_ref().is_none_or(|head| head == &row.head_oid)
            })
            .max_by_key(|row| {
                (
                    matches!(
                        row.state,
                        dogsled_contract::lead_work::PullRequestState::Draft
                            | dogsled_contract::lead_work::PullRequestState::Open
                    ),
                    row.number,
                )
            })
    }

    /// A worker recorded before lead teams has no saved head. Its merged pull request
    /// proves nothing until Git shows that the branch tip is inside the merged head.
    pub(in crate::observation) fn needs_containment<'a>(
        &self,
        repository: Option<&str>,
        index: &'a PullRequestIndex,
    ) -> Option<&'a dogsled_contract::lead_work::PullRequestRow> {
        self.pull_request(repository, index).filter(|row| {
            self.head.is_none()
                && row.state == dogsled_contract::lead_work::PullRequestState::Merged
        })
    }

    /// `contained`: Git proved that the branch tip is inside the merged pull request's head.
    pub(in crate::observation) fn decision(
        &self,
        repository: Option<&str>,
        index: &PullRequestIndex,
        contained: bool,
    ) -> Option<DecisionBranch> {
        let matched = self.pull_request(repository, index);
        // A merged pull request that holds every commit of the branch means the work
        // landed: no decision is left.
        if matched.is_some_and(|row| {
            row.state == dogsled_contract::lead_work::PullRequestState::Merged
                && (self.head.as_ref() == Some(&row.head_oid) || (self.head.is_none() && contained))
        }) {
            return None;
        }
        let pull_request = matched.map(|row| (row.number, row.state));
        Some(DecisionBranch {
            repository: repository.unwrap_or(&self.branch.repo).into(),
            item_id: self.item_id.clone(),
            identity_unavailable: repository.is_none(),
            branch: UnledBranch {
                host: LOCAL.into(),
                name: self.branch.name.clone(),
                item: self.item_id.clone().filter(|_| self.droppable),
                ahead: self.branch.ahead,
                pull_request,
            },
        })
    }
}

pub(in crate::observation) fn merge<'a>(
    local: Option<&'a HostDecisions>,
    peers: impl Iterator<Item = (&'a str, &'a HostDecisions)>,
    teams: Option<&[dogsled_contract::lead_work::LeadTeam]>,
    gaps: &mut Vec<Gap>,
) -> Option<Vec<RepositoryDecision>> {
    let led: BTreeSet<_> = teams
        .into_iter()
        .flatten()
        .flat_map(|team| &team.members)
        .map(|member| member.item_id.as_str())
        .collect();
    let mut repos = None;
    let origins = local
        .into_iter()
        .map(|decisions| (LOCAL, decisions))
        .chain(peers);
    for (host, decisions) in origins {
        let repos: &mut BTreeMap<_, BTreeMap<_, _>> = repos.get_or_insert_default();
        for row in &decisions.branches {
            if row.item_id.as_deref().is_some_and(|id| led.contains(id)) {
                continue;
            }
            let mut branch = row.branch.clone();
            // The portal forwards the item ID to the recording host, which applies its own rule.
            branch.host = host.into();
            if row.identity_unavailable {
                gaps.push(Gap {
                    domain: format!("{DOMAIN}:{host}/{}/{}", row.repository, branch.name),
                    availability: Availability::Unavailable,
                    detail: "repository identity unavailable".into(),
                });
            }
            repos
                .entry(&row.repository)
                .or_default()
                .insert((branch.host.clone(), branch.name.clone()), branch);
        }
    }
    repos.map(|repos| {
        repos
            .into_iter()
            .map(|(repository, branches)| RepositoryDecision {
                repository: repository.clone(),
                branches: branches.into_values().collect(),
            })
            .collect()
    })
}
