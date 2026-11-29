//! Owner-only inbox summaries. The peer wire has timestamps, not ticking ages or host labels.

use super::super::{Availability, PeerSource};
use crate::hosts::{HostReport, LOCAL};
use portal_types::agents::AgentView;
use portal_types::inbox::{HostGap, InboxItem, InboxKind, InboxView};
use portal_types::questions::Pending;
use portal_types::reviews::{Review, plan_title};
use portal_types::{BoardView, RowView};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

pub(crate) const DOMAIN: &str = "owner_inbox";
pub(in crate::observation) type PeerInboxes = BTreeMap<String, Arc<OwnerInbox>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "items", rename_all = "snake_case")]
pub(crate) enum OwnerInbox {
    Ready(Vec<Summary>),
    Unavailable,
    TooLarge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Summary {
    kind: InboxKind,
    id: String,
    revision: u64,
    pane: String,
    title: String,
    agent_title: Option<String>,
    repository: Option<String>,
    created_ms: Option<u64>,
}

fn extend(view: &mut InboxView, items: &[Summary], host: &str, now: u64) {
    view.items.extend(items.iter().map(|item| InboxItem {
        host: host.into(),
        kind: item.kind,
        id: item.id.clone(),
        revision: item.revision,
        pane: item.pane.clone(),
        title: item.title.clone(),
        agent_title: item.agent_title.clone(),
        repository: item.repository.clone(),
        age_ms: item.created_ms.map_or(0, |at| now.saturating_sub(at)),
    }));
    view.count = view.items.len();
}

pub(super) fn merge(
    local: &OwnerInbox,
    reports: &[HostReport],
    sources: &BTreeMap<String, PeerSource>,
    peers: &PeerInboxes,
    now: u64,
) -> Option<InboxView> {
    let mut view = InboxView::default();
    if let OwnerInbox::Ready(items) = local {
        extend(&mut view, items, LOCAL, now);
    } else if reports.iter().all(|report| report.host.is_local()) {
        return None;
    } else {
        view.gaps.push(HostGap {
            host: LOCAL.into(),
            error: "inbox unavailable".into(),
        });
    }
    for report in reports.iter().filter(|report| !report.host.is_local()) {
        let host = &report.host;
        let error = if !report.reachable {
            report
                .error
                .clone()
                .unwrap_or_else(|| "host unreachable".into())
        } else if sources
            .get(&host.id)
            .is_none_or(|source| source.availability != Availability::Available)
        {
            "inbox unavailable".into()
        } else {
            match peers.get(&host.id).map(Arc::as_ref) {
                Some(OwnerInbox::Ready(items)) => {
                    extend(&mut view, items, &host.label, now);
                    continue;
                }
                Some(OwnerInbox::Unavailable) => "inbox unavailable".into(),
                Some(OwnerInbox::TooLarge) => "inbox too large to export".into(),
                None => format!(
                    "{} runs an older dogsled; upgrade it to show its inbox",
                    host.label
                ),
            }
        };
        view.gaps.push(HostGap {
            host: host.label.clone(),
            error,
        });
    }
    Some(view)
}

#[cfg(test)]
pub(crate) fn view(
    board: &BoardView,
    reviews: &[Review],
    questions: &[Pending],
    agents: &[AgentView],
    now: u64,
) -> InboxView {
    let inbox = summaries(board, reviews, questions, agents, |row| {
        Some(now.saturating_sub(row.age_ms))
    });
    merge(&inbox, &[], &BTreeMap::new(), &BTreeMap::new(), now).unwrap()
}

pub(super) fn summaries(
    board: &BoardView,
    reviews: &[Review],
    questions: &[Pending],
    agents: &[AgentView],
    timestamp: impl Fn(&RowView) -> Option<u64>,
) -> OwnerInbox {
    let rows: Vec<&RowView> = board
        .repos
        .iter()
        .flat_map(|repo| &repo.rows)
        .filter(|row| row.host == LOCAL)
        .collect();
    let row_for = |pane: &str| {
        rows.iter()
            .copied()
            .find(|row| row.pane.as_deref() == Some(pane))
    };
    let metadata = |pane: &str| {
        let row = row_for(pane);
        let agent = agents
            .iter()
            .find(|agent| agent.host == LOCAL && agent.pane == pane);
        (
            row.map(|row| row.title.clone().unwrap_or_else(|| row.name.clone()))
                .or_else(|| agent.and_then(|agent| agent.name.clone())),
            row.and_then(|row| row.repository.clone())
                .or_else(|| agent.and_then(|agent| agent.repository.clone())),
        )
    };
    let present = |pane: &str| {
        agents
            .iter()
            .any(|agent| agent.host == LOCAL && agent.pane == pane)
    };
    let mut items = Vec::new();
    for review in reviews
        .iter()
        .filter(|review| review.decision.is_none() && present(&review.pane))
    {
        let (agent_title, repository) = metadata(&review.pane);
        items.push(Summary {
            kind: InboxKind::Review,
            id: review.id.clone(),
            revision: review.revisions.len() as u64,
            pane: review.pane.clone(),
            title: review_title(review),
            agent_title,
            repository,
            created_ms: review
                .revisions
                .last()
                .map(|revision| revision.submitted_ms),
        });
    }
    for question in questions.iter().filter(|question| present(&question.pane)) {
        let (agent_title, repository) = metadata(&question.pane);
        items.push(Summary {
            kind: InboxKind::Question,
            id: question.id.clone(),
            revision: 0,
            pane: question.pane.clone(),
            title: question_title(question),
            agent_title,
            repository,
            created_ms: Some(question.created_ms),
        });
    }
    for agent in agents.iter().filter(|agent| agent.host == LOCAL) {
        let Some(prompt) = &agent.blocked else {
            continue;
        };
        let (agent_title, repository) = metadata(&agent.pane);
        items.push(Summary {
            kind: InboxKind::Prompt,
            id: agent.pane.clone(),
            revision: 0,
            pane: agent.pane.clone(),
            title: prompt.question.clone(),
            agent_title,
            repository,
            created_ms: row_for(&agent.pane).and_then(&timestamp),
        });
    }
    for row in rows.into_iter().filter(|row| row.unseen) {
        items.push(Summary {
            kind: InboxKind::UnseenWorker,
            id: row.id.clone(),
            revision: 0,
            pane: row.pane.clone().unwrap_or_default(),
            title: row.title.clone().unwrap_or_else(|| row.name.clone()),
            agent_title: Some(row.name.clone()),
            repository: row.repository.clone(),
            created_ms: timestamp(row),
        });
    }
    OwnerInbox::Ready(items)
}

fn question_title(pending: &Pending) -> String {
    pending
        .questions
        .title
        .clone()
        .or_else(|| {
            pending
                .questions
                .questions
                .first()
                .map(|question| question.question.clone())
        })
        .unwrap_or_else(|| "Question".into())
}

fn review_title(review: &Review) -> String {
    let latest = review.revisions.last();
    let title = latest
        .and_then(|revision| plan_title(&revision.content))
        .unwrap_or_else(|| {
            review
                .path
                .rsplit('/')
                .next()
                .unwrap_or(&review.path)
                .to_owned()
        });
    let revision = latest.map_or(0, |revision| revision.n);
    format!("{title}, revision {revision}")
}
