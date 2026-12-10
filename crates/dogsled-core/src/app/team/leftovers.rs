//! Leftover branches: branches with commits that no lead owns. The toolbar lists them.
//! A click identifies one displayed row, including the origin item the shell never sees.
//! No sync path issues a POST.
use super::{AppEvent, Cmd, Event, Model, render};
use crate::{
    api_request,
    app::{
        Entrance,
        home::navigation::{commits, pull_state, repository_name},
        session,
    },
    live::Freshness,
    request_failure::RequestFailure,
};
use dogsled_contract::{
    endpoints::{DropRecordedBranch, RecordedDropError},
    lead_work::{DropBranchBody, DropBranchReply, RepositoryDecision, UnledBranch},
};
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The portal's gap domain for the list.
const DOMAIN: &str = "repository_decisions";

/// The toolbar's error dropdown. The core sends none when it has nothing to show.
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Leftovers {
    /// "1 leftover branch", "n leftover branches", or "Leftover branches unavailable".
    pub label: String,
    pub rows: Vec<Leftover>,
    /// "Leftover branches unavailable: …", when the portal published a gap and no list.
    pub unavailable: Option<String>,
}

/// One branch with commits and no lead, and its exact observed drop control.
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Leftover {
    pub instance: u64,
    /// The full repository name, for a tooltip.
    pub repository: String,
    /// The short repository name.
    pub label: String,
    pub branch: String,
    /// "local · 3 commits · PR #12 Closed".
    pub detail: String,
    /// A recorded item names the branch and its host is current. The host still decides.
    pub can_drop: bool,
    pub land: LeftoverLand,
    pub dropping: bool,
    pub status: Option<String>,
    pub failure: Option<DropFailure>,
}

#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeftoverLand {
    pub label: String,
    pub enabled: bool,
    pub start: Option<super::StartView>,
}

#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum DropFailure {
    Common(crate::region::RequestError),
    Conflict(crate::region::ViewError),
}
impl From<crate::region::RequestError> for DropFailure {
    fn from(error: crate::region::RequestError) -> Self {
        Self::Common(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Dropping,
    Confirmed,
    Refused,
    Unconfirmed,
}

/// One branch on one host of one repository.
type Key = (String, String, String);

fn key(repository: &str, branch: &UnledBranch) -> Key {
    (
        repository.to_owned(),
        branch.host.clone(),
        branch.name.clone(),
    )
}

struct Row {
    instance: u64,
    facts: UnledBranch,
    eligible: bool,
}

/// A row has at most one pending write, so its key and identity name the write.
#[derive(Clone, PartialEq, Eq)]
pub struct Write {
    identity: u64,
    key: Key,
}

struct Drop {
    facts: UnledBranch,
    status: Status,
    pending: Option<Write>,
    failure: Option<DropFailure>,
}

#[derive(Default)]
pub(super) struct State {
    rows: BTreeMap<Key, Row>,
    drops: BTreeMap<Key, Drop>,
    lands: BTreeMap<Key, u64>,
}

fn records(model: &Model) -> &[RepositoryDecision] {
    model
        .live
        .publications
        .snapshot
        .as_ref()
        .and_then(|s| s.repository_decisions.as_deref())
        .unwrap_or_default()
}

fn eligible(model: &Model, branch: &UnledBranch) -> bool {
    let lanes = &model.live.publications.lanes;
    model.session.entrance == Entrance::Portal
        && lanes.portal == Freshness::Current
        && lanes.board == Freshness::Current
        && crate::app::reachable(model, &branch.host)
}

fn droppable(branch: &UnledBranch) -> bool {
    branch.item.as_ref().is_some_and(|id| !id.is_empty())
}

/// The same branch, recorded by the same item.
fn same(a: &UnledBranch, b: &UnledBranch) -> bool {
    a.host == b.host && a.name == b.name && a.item == b.item
}

/// A row keeps its instance while its facts and its authority stay the same.
pub(super) fn sync(model: &mut Model) {
    let mut old = std::mem::take(&mut model.team.leftovers.rows);
    let mut sequence = model.team.sequence;
    let mut rows = BTreeMap::new();
    for decision in records(model) {
        for branch in &decision.branches {
            let key = key(&decision.repository, branch);
            let eligible = eligible(model, branch);
            let row = match old.remove(&key) {
                Some(row) if row.eligible == eligible && row.facts == *branch => row,
                _ => {
                    sequence = sequence.wrapping_add(1);
                    Row {
                        instance: sequence,
                        facts: branch.clone(),
                        eligible,
                    }
                }
            };
            rows.insert(key, row);
        }
    }
    model.team.sequence = sequence;
    let state = &mut model.team.leftovers;
    state.rows = rows;
    state.lands.retain(|key, _| state.rows.contains_key(key));
    // A finished drop whose branch left the list has nothing more to show.
    let rows = &state.rows;
    state
        .drops
        .retain(|key, drop| drop.pending.is_some() || rows.contains_key(key));
}

fn row_view(model: &Model, key: &Key, row: &Row) -> Leftover {
    let (repository, host, name) = key;
    let facts = &row.facts;
    let drop = model
        .team
        .leftovers
        .drops
        .get(key)
        .filter(|d| same(&d.facts, facts));
    // Retry only a refusal: a confirmed or uncertain drop may already have removed it.
    let start = model
        .team
        .leftovers
        .lands
        .get(key)
        .and_then(|h| model.starts.view(*h, false));
    let landing = start.as_ref().is_some_and(|s| {
        !matches!(
            s.phase,
            super::StartPhase::Failed(_) | super::StartPhase::Refused
        )
    });
    let dropping = drop.is_some_and(|d| d.status != Status::Refused);
    let blocked = dropping || landing;
    let status = match drop.map(|d| d.status) {
        Some(Status::Dropping) => Some("Dropping".into()),
        Some(Status::Confirmed) => Some("Dropped.".into()),
        Some(Status::Refused) => Some("The service refused the drop.".into()),
        Some(Status::Unconfirmed) => {
            Some("Drop not confirmed. Inspect the branch before taking another action.".into())
        }
        None if droppable(facts) && !row.eligible => {
            Some(format!("Drop is unavailable until {host} is current."))
        }
        None => None,
    };
    let pull_request = facts.pull_request.map_or_else(
        || "PR not observed".to_owned(),
        |(number, state)| format!("PR #{number} {}", pull_state(state)),
    );
    Leftover {
        instance: row.instance,
        repository: repository.clone(),
        label: repository_name(repository).to_owned(),
        branch: name.clone(),
        detail: format!("{host} · {} · {pull_request}", commits(facts.ahead)),
        can_drop: row.eligible && droppable(facts) && !blocked,
        land: LeftoverLand {
            label: "Have a lead land it".into(),
            enabled: row.eligible && !blocked && repo_slug(repository).is_some(),
            start,
        },
        dropping: drop.is_some_and(|d| d.status == Status::Dropping),
        status,
        failure: drop.and_then(|d| d.failure.clone()),
    }
}

/// The toolbar's list, in published order, or the gap of a list the portal could not read.
pub(in crate::app) fn view(model: &Model) -> Option<Leftovers> {
    if model.session.entrance != Entrance::Portal {
        return None;
    }
    let snapshot = model.live.publications.snapshot.as_ref()?;
    let unavailable = snapshot
        .repository_decisions
        .is_none()
        .then(|| super::gap(model, DOMAIN))
        .flatten()
        .map(|detail| format!("Leftover branches unavailable: {detail}"));
    let rows: Vec<Leftover> = records(model)
        .iter()
        .flat_map(|d| d.branches.iter().map(move |b| key(&d.repository, b)))
        .filter_map(|key| {
            let row = model.team.leftovers.rows.get(&key)?;
            Some(row_view(model, &key, row))
        })
        .collect();
    let label = match rows.len() {
        0 if unavailable.is_some() => "Leftover branches unavailable".to_owned(),
        0 => return None,
        1 => "1 leftover branch".to_owned(),
        n => format!("{n} leftover branches"),
    };
    Some(Leftovers {
        label,
        rows,
        unavailable,
    })
}

fn repo_slug(repository: &str) -> Option<&str> {
    let slug = repository.strip_prefix("github.com/")?;
    let (owner, name) = slug.split_once('/')?;
    (!owner.is_empty() && !name.is_empty() && !name.contains('/')).then_some(slug)
}

pub(super) fn land(model: &mut Model, instance: u64, nonce: &[u8]) -> Cmd {
    let Some((key, view)) = model
        .team
        .leftovers
        .rows
        .iter()
        .find(|(_, r)| r.instance == instance)
        .map(|(key, row)| (key.clone(), row_view(model, key, row)))
    else {
        return Cmd::done();
    };
    let facts = &model.team.leftovers.rows[&key].facts;
    if !view.land.enabled
        || !records(model)
            .iter()
            .filter(|d| d.repository == key.0)
            .flat_map(|d| &d.branches)
            .any(|b| b == facts)
    {
        return Cmd::done();
    }
    let Some(repo) = repo_slug(&key.0) else {
        return Cmd::done();
    };
    let body = dogsled_contract::agents::CreateLeadBody {
        repo: repo.into(),
        prompt: format!(
            "Review and land the leftover branch {:?} in this repository. Verify the branch and its pull request before making changes.",
            key.2
        ),
        attachments: Vec::new(),
        host: Some(key.1.clone()),
        model: None,
        thinking: None,
    };
    let Some((handle, command)) = super::lead_start::submit(model, nonce, body) else {
        return Cmd::done();
    };
    model.team.leftovers.lands.insert(key, handle);
    command
}

/// Drop exactly the displayed row, while the portal still publishes the same facts.
pub(super) fn drop(model: &mut Model, instance: u64) -> Cmd {
    let Some((key, view)) = model
        .team
        .leftovers
        .rows
        .iter()
        .find(|(_, row)| row.instance == instance)
        .map(|(key, row)| (key.clone(), row_view(model, key, row)))
    else {
        return Cmd::done();
    };
    let facts = model.team.leftovers.rows[&key].facts.clone();
    let published = records(model)
        .iter()
        .filter(|d| d.repository == key.0)
        .flat_map(|d| &d.branches)
        .any(|b| *b == facts);
    let Some(item) = facts.item.clone().filter(|_| view.can_drop && published) else {
        return Cmd::done();
    };
    let body = DropBranchBody {
        host: facts.host.clone(),
        branch: facts.name.clone(),
        item,
    };
    let stamp = Write {
        identity: model.session.identity(),
        key: key.clone(),
    };
    model.team.leftovers.drops.insert(
        key,
        Drop {
            facts,
            status: Status::Dropping,
            pending: Some(stamp.clone()),
            failure: None,
        },
    );
    api_request::portal_write::<DropRecordedBranch, _, _>(
        model.session.api_url(),
        model.session.token(),
        &(),
        &body,
        move |result| {
            AppEvent::Team(Event::DropFinished {
                stamp,
                result: Box::new(result),
            })
        },
    )
    .and(render())
}

pub(super) fn finished(
    model: &mut Model,
    stamp: Write,
    result: Result<DropBranchReply, RequestFailure<RecordedDropError>>,
) -> Cmd {
    let Some(op) = model
        .team
        .leftovers
        .drops
        .get_mut(&stamp.key)
        .filter(|op| op.pending.as_ref() == Some(&stamp))
    else {
        return Cmd::done();
    };
    if let Err(f) = &result
        && let Some(auth) = session::auth_refusal(&model.session, stamp.identity, f)
    {
        return session::refused(model, auth);
    }
    op.pending = None;
    op.status = match result {
        Ok(r) if r.branch == op.facts.name => Status::Confirmed,
        Ok(_) => {
            op.failure = Some(DropFailure::Common(
                crate::region::RequestError::InvalidReply {
                    view: crate::messages::error(
                        "Drop not confirmed",
                        "The receipt did not name the requested branch.",
                        None,
                    ),
                },
            ));
            Status::Unconfirmed
        }
        Err(f) => {
            let status = match &f {
                RequestFailure::Transport { .. }
                | RequestFailure::Malformed { .. }
                | RequestFailure::Unavailable { .. } => Status::Unconfirmed,
                _ => Status::Refused,
            };
            op.failure = Some(crate::app::owner_error(
                f,
                "Branch drop",
                "The service refused the drop.",
                "Inspect the branch before taking another action.",
                |RecordedDropError::BranchDropRefused(_)| {
                    DropFailure::Conflict(crate::messages::error(
                        "Drop refused",
                        "The recording host refused this drop. A running owner may still hold the branch, or the branch changed since it was recorded.",
                        None,
                    ))
                },
            ));
            status
        }
    };
    render()
}
