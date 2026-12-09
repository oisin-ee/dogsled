//! A click identifies one displayed card, including the origin items the shell never sees.
//! Keep the issued prefix even when its card disappears. No sync path issues a POST.
use super::{
    AppEvent, Cmd, Event, Model, Region, home::navigation::commits, lead_start::StartPhase, render,
};
use crate::{api_request, app::session, live::Freshness, request_failure::RequestFailure};
use dogsled_contract::{
    agents::CreateLeadBody,
    endpoints::{DropRecordedBranch, RecordedDropError},
    lead_work::{DropBranchBody, DropBranchReply, RepositoryDecision, UnledBranch},
};
use facet::Facet;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt::Write as _};

#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CardActions {
    pub instance: u64,
    pub can_start: bool,
    pub can_drop: bool,
    pub drop_label: Option<String>,
    pub status: Option<String>,
    /// The status says that a drop or a start is in progress.
    pub busy: bool,
    pub start: Option<u64>,
    pub drop_progress: Option<DropProgress>,
}
#[derive(Facet, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum DropStatus {
    Dropping,
    Confirmed,
    Refused,
    Unconfirmed,
    Stopped,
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
#[derive(Facet, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DropProgress {
    pub repository: String,
    pub status: DropStatus,
    pub confirmed: Vec<String>,
    pub branch: Option<String>,
    pub unattempted: Vec<String>,
    pub notice: String,
    pub failure: Option<DropFailure>,
}
struct Card {
    instance: u64,
    facts: RepositoryDecision,
    eligible: bool,
    error: Option<String>,
}
#[derive(Clone, PartialEq, Eq)]
pub struct Write {
    id: u64,
    identity: u64,
    repo: String,
    index: usize,
}
struct Drop {
    id: u64,
    facts: RepositoryDecision,
    confirmed: usize,
    status: DropStatus,
    pending: Option<Write>,
    stop: bool,
    failure: Option<DropFailure>,
}
#[derive(Default)]
pub(super) struct State {
    cards: BTreeMap<String, Card>,
    drops: BTreeMap<String, Drop>,
    starts: BTreeMap<String, (u64, RepositoryDecision)>,
}
pub(super) fn home(model: &Model) -> bool {
    model.team.region == Region::Home
        && model.home.list_visible
        && model.live.selection().is_none()
        && model.session.entrance == crate::app::Entrance::Portal
}
fn authority(model: &Model) -> bool {
    let lanes = &model.live.publications.lanes;
    home(model) && lanes.portal == Freshness::Current && lanes.board == Freshness::Current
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
fn record<'a>(model: &'a Model, repo: &str) -> Option<&'a RepositoryDecision> {
    let mut matches = records(model).iter().filter(|d| d.repository == repo);
    let d = matches.next()?;
    matches.next().is_none().then_some(d)
}
fn eligible(model: &Model, branches: &[UnledBranch]) -> bool {
    authority(model)
        && !branches.is_empty()
        && branches
            .iter()
            .all(|b| crate::app::reachable(model, &b.host))
}
fn slug(repo: &str) -> Option<&str> {
    let slug = repo.strip_prefix("github.com/")?;
    let (owner, name) = slug.split_once('/')?;
    (!owner.is_empty() && !name.is_empty() && !name.contains('/')).then_some(slug)
}
fn droppable(d: &RepositoryDecision) -> bool {
    !d.branches.is_empty()
        && d.branches
            .iter()
            .all(|b| b.item.as_ref().is_some_and(|id| !id.is_empty()))
}
/// Acknowledged targets may already be gone. All still-observed facts must be an ordered
/// subsequence of the prefix followed by the exact unattempted suffix.
fn remaining(model: &Model, op: &Drop, issued: usize) -> bool {
    if !eligible(model, &op.facts.branches[issued..]) {
        return false;
    }
    let Some(now) = record(model, &op.facts.repository) else {
        return false;
    };
    let (prefix, required) = op.facts.branches.split_at(issued);
    let Some(before) = now.branches.strip_suffix(required) else {
        return false;
    };
    let mut prior = prefix.iter();
    before.iter().all(|b| prior.any(|p| p == b))
}
fn retain_cards(model: &mut Model) {
    let mut cards = std::mem::take(&mut model.team.repository.cards);
    if home(model) {
        cards.retain(|repo, _| record(model, repo).is_some());
        let mut sequence = model.team.sequence;
        for d in records(model) {
            let eligible = eligible(model, &d.branches);
            if cards
                .get(&d.repository)
                .is_none_or(|old| old.eligible != eligible || old.facts != *d)
            {
                sequence = sequence.wrapping_add(1);
                cards.insert(
                    d.repository.clone(),
                    Card {
                        instance: sequence,
                        facts: d.clone(),
                        eligible,
                        error: None,
                    },
                );
            }
        }
        model.team.sequence = sequence;
        model.team.repository.cards = cards;
    }
}
pub(super) fn sync(model: &mut Model) {
    retain_cards(model);
    let mut drops = std::mem::take(&mut model.team.repository.drops);
    for op in drops
        .values_mut()
        .filter(|op| op.pending.is_some() && !op.stop)
    {
        let next = op.confirmed + 1;
        if next < op.facts.branches.len() {
            op.stop = !remaining(model, op, next)
                || !crate::app::reachable(model, &op.facts.branches[op.confirmed].host)
                || op
                    .pending
                    .as_ref()
                    .is_some_and(|w| w.identity != model.session.identity());
        }
    }
    model.team.repository.drops = drops;
}
fn actions_for(model: &Model, card: &Card) -> CardActions {
    let repo = &card.facts.repository;
    let n = card.facts.branches.len();
    let drop = model.team.repository.drops.get(repo);
    let start = model.team.repository.starts.get(repo);
    let phase = start.and_then(|s| model.starts.phase(s.0));
    let same_card = start.is_some_and(|(_, facts)| facts == &card.facts);
    let blocked_start = matches!(
        phase,
        Some(StartPhase::Saving | StartPhase::Accepted | StartPhase::Dispatching)
    ) || start.is_some_and(|(_, facts)| {
        facts == &card.facts
            && matches!(
                phase,
                Some(StartPhase::NotConfirmed | StartPhase::Ready | StartPhase::Uncertain(_))
            )
    });
    let blocked_drop = drop.is_some_and(|d| {
        // A new activation must not retry an uncertain target or the confirmed prefix
        // still visible in a publication that has not caught up.
        let attempted = d.confirmed + usize::from(d.status == DropStatus::Unconfirmed);
        d.pending.is_some()
            || d.facts.branches[..attempted].iter().any(|sent| {
                card.facts
                    .branches
                    .iter()
                    .any(|b| b.host == sent.host && b.name == sent.name && b.item == sent.item)
            })
    });
    let enabled = card.eligible && !blocked_start && !blocked_drop;
    let dropping = drop.is_some_and(|d| d.pending.is_some());
    let busy = card.error.is_none()
        && card.eligible
        && if blocked_drop {
            dropping
        } else {
            // A ready start shows no status here: its transcript opens instead.
            same_card && phase.is_some_and(|p| p.in_progress() && *p != StartPhase::Ready)
        };
    let status = card.error.clone().or_else(|| {
         if !card.eligible { Some("Repository actions are unavailable until the recording hosts are current.".into()) }
        else if blocked_drop { Some(if dropping {"Dropping"} else {"Inspect the recorded branches before taking another action."}.into()) }
        else if slug(repo).is_none() { Some("The GitHub repository is unavailable. Dogsled cannot start a lead for these branches.".into()) }
        else { None }
    });
    CardActions {
        instance: card.instance,
        can_start: enabled && slug(repo).is_some(),
        can_drop: enabled && droppable(&card.facts),
        drop_label: droppable(&card.facts).then(|| match n {
            1 => "Drop it".into(),
            2 => "Drop both".into(),
            _ => format!("Drop all {n}"),
        }),
        status,
        busy,
        start: start.filter(|_| same_card).map(|s| s.0),
        drop_progress: drop.map(progress),
    }
}
pub(in crate::app) fn actions(model: &Model, repo: &str) -> Option<CardActions> {
    if !home(model) {
        return None;
    }
    model
        .team
        .repository
        .cards
        .get(repo)
        .map(|c| actions_for(model, c))
}
fn displayed(model: &Model, instance: u64, start: bool) -> Option<RepositoryDecision> {
    let c = model
        .team
        .repository
        .cards
        .values()
        .find(|c| c.instance == instance)?;
    let d = record(model, &c.facts.repository)?;
    let a = actions_for(model, c);
    (d == &c.facts && eligible(model, &d.branches) && if start { a.can_start } else { a.can_drop })
        .then(|| d.clone())
}
fn retire(model: &mut Model, repo: &str, error: Option<String>) {
    let next = model.team.next();
    if let Some(c) = model.team.repository.cards.get_mut(repo) {
        c.instance = next;
        c.error = error;
    }
}
pub(super) fn start(model: &mut Model, instance: u64, nonce: &[u8]) -> Cmd {
    let Some(d) = displayed(model, instance, true) else {
        return Cmd::done();
    };
    let Some(repo) = slug(&d.repository) else {
        return Cmd::done();
    };
    let mut prompt = format!(
        "Review these unled branches in {}. Land them if their changes are still needed, or drop them if they are not.\n\n",
        d.repository
    );
    for b in &d.branches {
        let _ = writeln!(prompt, "- {} on {}: {}", b.name, b.host, commits(b.ahead));
    }
    let body = CreateLeadBody {
        repo: repo.into(),
        prompt,
        attachments: Vec::new(),
        host: None,
        model: None,
        thinking: None,
    };
    let Some((handle, command)) = crate::app::lead::submit(model, nonce, body) else {
        retire(
            model,
            &d.repository,
            Some("Could not generate a unique lead request key.".into()),
        );
        return render();
    };
    retire(model, &d.repository, None);
    model
        .team
        .repository
        .starts
        .insert(d.repository.clone(), (handle, d));
    command
}
pub(super) fn drop_recorded(model: &mut Model, instance: u64) -> Cmd {
    let Some(facts) = displayed(model, instance, false) else {
        return Cmd::done();
    };
    retire(model, &facts.repository, None);
    let repo = facts.repository.clone();
    let id = model.team.next();
    model.team.repository.drops.insert(
        repo.clone(),
        Drop {
            id,
            facts,
            confirmed: 0,
            status: DropStatus::Dropping,
            pending: None,
            stop: false,
            failure: None,
        },
    );
    issue(model, &repo)
}
fn issue(model: &mut Model, repo: &str) -> Cmd {
    let Some(op) = model.team.repository.drops.get_mut(repo) else {
        return Cmd::done();
    };
    let b = &op.facts.branches[op.confirmed];
    let Some(item) = &b.item else {
        op.status = DropStatus::Stopped;
        return render();
    };
    let body = DropBranchBody {
        host: b.host.clone(),
        branch: b.name.clone(),
        item: item.clone(),
    };
    let stamp = Write {
        id: op.id,
        index: op.confirmed,
        repo: repo.into(),
        identity: model.session.identity(),
    };
    op.status = DropStatus::Dropping;
    op.pending = Some(stamp.clone());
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
    let repo = stamp.repo.as_str();
    let Some(op) = model
        .team
        .repository
        .drops
        .get_mut(repo)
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
        Ok(r) if r.branch == op.facts.branches[stamp.index].name => {
            op.confirmed += 1;
            if op.confirmed == op.facts.branches.len() {
                DropStatus::Confirmed
            } else {
                DropStatus::Stopped
            }
        }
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
            DropStatus::Unconfirmed
        }
        Err(f) => {
            let status = match &f {
                RequestFailure::Transport { .. }
                | RequestFailure::Malformed { .. }
                | RequestFailure::Unavailable { .. } => DropStatus::Unconfirmed,
                _ => DropStatus::Refused,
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
    if op.status != DropStatus::Stopped || op.stop || stamp.identity != model.session.identity() {
        return render();
    }
    if model
        .team
        .repository
        .drops
        .get(repo)
        .is_some_and(|op| remaining(model, op, op.confirmed))
    {
        return issue(model, repo);
    }
    render()
}
pub(super) fn detached(model: &Model) -> Vec<DropProgress> {
    let state = &model.team.repository;
    state
        .drops
        .iter()
        .filter(|(repo, _)| !state.cards.contains_key(*repo))
        .map(|(_, d)| progress(d))
        .collect()
}
fn progress(d: &Drop) -> DropProgress {
    let name = |b: &UnledBranch| format!("{} on {}", b.name, b.host);
    let branches = &d.facts.branches;
    let tried = matches!(
        d.status,
        DropStatus::Dropping | DropStatus::Unconfirmed | DropStatus::Refused
    );
    let branch = tried.then(|| name(&branches[d.confirmed]));
    let notice = match d.status {
        DropStatus::Dropping => "Dropping",
        DropStatus::Confirmed => "Recorded branches dropped.",
        DropStatus::Refused => "The service refused the drop. No further branches were attempted.",
        DropStatus::Unconfirmed => {
            "Drop not confirmed. Inspect the branch before taking another action."
        }
        DropStatus::Stopped => "Stopped before the next branch. The card or its authority changed.",
    };
    DropProgress {
        repository: d.facts.repository.clone(),
        status: d.status,
        confirmed: branches[..d.confirmed].iter().map(name).collect(),
        branch,
        unattempted: branches[d.confirmed + usize::from(tried)..]
            .iter()
            .map(name)
            .collect(),
        notice: notice.into(),
        failure: d.failure.clone(),
    }
}
