//! Owner-only inbox summaries. The peer wire has timestamps, not ticking ages or host labels.

use super::super::{Availability, PeerSource};
use crate::hosts::{HostReport, LOCAL};
use dogsled_contract::agents::AgentView;
use dogsled_contract::inbox::{HostGap, InboxItem, InboxKind, InboxView};
use dogsled_contract::questions::Pending;
use dogsled_contract::reviews::{Review, plan_title};
use dogsled_contract::{BoardView, RowView};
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
        occurrence: None,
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
    } else if sources.is_empty() {
        return None;
    } else {
        view.gaps.push(HostGap {
            host: LOCAL.into(),
            error: "inbox unavailable".into(),
        });
    }
    for report in reports.iter().filter(|report| !report.host.is_local()) {
        let host = &report.host;
        let Some(source) = sources.get(&host.id) else {
            continue;
        };
        let error = if !report.reachable {
            report
                .error
                .clone()
                .unwrap_or_else(|| "host unreachable".into())
        } else if source.availability != Availability::Available {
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

/// One item for each agent of the fleet whose turn ended with `end_turn` blocked. The fleet
/// agents carry the ending of every host, so the owner adds these items once, here.
/// `recorded` gives the time of the blocked signal, when the owner knows it.
pub(super) fn add_blocked(
    view: &mut InboxView,
    agents: &[AgentView],
    recorded: impl Fn(&AgentView) -> Option<u64>,
    now: u64,
) {
    let blocked = agents
        .iter()
        .filter(|agent| agent.ending == Some(dogsled_contract::agents::EndTurnKind::Blocked));
    view.items.extend(blocked.map(|agent| InboxItem {
        host: agent.host.clone(),
        kind: InboxKind::Blocked,
        id: agent.pane.clone(),
        revision: 0,
        pane: agent.pane.clone(),
        title: agent.said.clone().unwrap_or_else(|| "Blocked".into()),
        agent_title: agent.name.clone().or_else(|| agent.title.clone()),
        repository: agent.repository.clone(),
        age_ms: recorded(agent).map_or(0, |at| now.saturating_sub(at)),
        occurrence: None,
    }));
    view.count = view.items.len();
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

#[cfg(test)]
mod tests {
    use super::*;
    use dogsled_contract::agents::EndTurnKind;

    #[test]
    fn a_blocked_ending_is_one_inbox_item_with_its_message() {
        let agent = |pane: &str, ending: Option<EndTurnKind>| AgentView {
            host: "mac".into(),
            pane: pane.into(),
            name: Some("writer".into()),
            title: None,
            model: None,
            said: Some("The CI token expired.".into()),
            agent: None,
            state: "idle".into(),
            cwd: None,
            repository: Some("o/r".into()),
            blocked: None,
            reply: None,
            launch: None,
            autonomous: None,
            decisions: None,
            ending,
        };
        let agents = [
            agent("w1:p1", Some(EndTurnKind::Blocked)),
            agent("w1:p2", Some(EndTurnKind::Ask)),
            agent("w1:p3", None),
        ];
        let mut view = InboxView::default();
        add_blocked(&mut view, &agents, |_| Some(400), 1_000);
        assert_eq!(view.count, 1);
        let item = &view.items[0];
        assert_eq!(
            (item.kind, item.host.as_str(), item.pane.as_str()),
            (InboxKind::Blocked, "mac", "w1:p1")
        );
        assert_eq!(item.title, "The CI token expired.");
        assert_eq!(item.agent_title.as_deref(), Some("writer"));
        assert_eq!(item.age_ms, 600);
    }
}
