//! Owner-only inbox summaries. The peer wire has timestamps, not ticking ages or host labels.

use super::super::{Availability, PeerSource};
use crate::hosts::{HostReport, LOCAL};
use dogsled_contract::agents::AgentView;
use dogsled_contract::asks::AskSummary;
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
    #[serde(default)]
    questions: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    plan: bool,
    pane: String,
    title: String,
    agent_title: Option<String>,
    repository: Option<String>,
    created_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    occurrence: Option<String>,
}

fn extend(view: &mut InboxView, items: &[Summary], host: &str, now: u64) {
    view.items.extend(items.iter().map(|item| InboxItem {
        host: host.into(),
        kind: item.kind,
        id: item.id.clone(),
        revision: item.revision,
        questions: item.questions,
        plan: item.plan,
        pane: item.pane.clone(),
        title: item.title.clone(),
        agent_title: item.agent_title.clone(),
        repository: item.repository.clone(),
        age_ms: item.created_ms.map_or(0, |at| now.saturating_sub(at)),
        occurrence: item.occurrence.clone(),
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

/// Only the active signal of the observed session can identify a blocked occurrence.
pub(super) fn blocked_signal(reports: &[HostReport], agent: &AgentView) -> Option<(String, u64)> {
    let report = reports
        .iter()
        .find(|report| report.host.label == agent.host)?;
    let source = report.agent(&agent.pane)?;
    let signal = report
        .handoffs
        .iter()
        .filter(|mark| mark.pane == source.pane && mark.session == source.agent_session)
        .filter_map(|mark| mark.signal.as_ref())
        .max_by_key(|signal| signal.recorded_ms)?;
    (signal.kind == crate::lifecycle::Signal::Blocked
        && signal.cleared_ms.is_none()
        && !signal.event_id.is_empty())
    .then(|| (signal.event_id.clone(), signal.recorded_ms))
}

/// One item for each agent of the fleet whose turn ended with `end_turn` blocked. The fleet
/// agents carry the ending of every host, so the owner adds these items once, here.
/// `recorded` gives the ID and time of the blocked signal, when the owner knows them.
pub(super) fn add_blocked(
    view: &mut InboxView,
    agents: &[AgentView],
    recorded: impl Fn(&AgentView) -> Option<(String, u64)>,
    now: u64,
) {
    let blocked = agents
        .iter()
        .filter(|agent| agent.ending == Some(dogsled_contract::agents::EndTurnKind::Blocked));
    view.items.extend(blocked.map(|agent| {
        let recorded = recorded(agent);
        InboxItem {
            host: agent.host.clone(),
            kind: InboxKind::Blocked,
            id: agent.pane.clone(),
            revision: 0,
            questions: 0,
            plan: false,
            pane: agent.pane.clone(),
            title: agent.said.clone().unwrap_or_else(|| "Blocked".into()),
            agent_title: agent.name.clone().or_else(|| agent.title.clone()),
            repository: agent.repository.clone(),
            age_ms: recorded
                .as_ref()
                .map_or(0, |(_, at)| now.saturating_sub(*at)),
            occurrence: recorded.map(|(id, _)| id),
        }
    }));
    view.count = view.items.len();
}

pub(super) fn hide_dismissed(
    view: &mut InboxView,
    dismissals: &crate::web_store::dismissals::Dismissals,
) {
    view.items.retain(|item| !dismissals.contains(item));
    view.count = view.items.len();
}

#[cfg(test)]
pub(crate) fn view(
    board: &BoardView,
    reviews: &[Review],
    questions: &[Pending],
    asks: &[AskSummary],
    agents: &[AgentView],
    now: u64,
) -> InboxView {
    let inbox = summaries(
        board,
        reviews,
        questions,
        asks,
        agents,
        |row| Some(now.saturating_sub(row.age_ms)),
        |_| None,
    );
    merge(&inbox, &[], &BTreeMap::new(), &BTreeMap::new(), now).unwrap()
}

pub(super) fn summaries(
    board: &BoardView,
    reviews: &[Review],
    questions: &[Pending],
    asks: &[AskSummary],
    agents: &[AgentView],
    timestamp: impl Fn(&RowView) -> Option<u64>,
    unseen_message: impl Fn(&RowView) -> Option<String>,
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
    items.extend(asks.iter().filter(|ask| present(&ask.pane)).map(|ask| {
        let (agent_title, repository) = metadata(&ask.pane);
        ask_summary(ask, agent_title, repository)
    }));
    for review in reviews.iter().filter(|review| {
        review.decision.is_none() && review.dismissed_ms.is_none() && present(&review.pane)
    }) {
        let (agent_title, repository) = metadata(&review.pane);
        items.push(review_summary(review, agent_title, repository));
    }
    for question in questions.iter().filter(|question| present(&question.pane)) {
        let (agent_title, repository) = metadata(&question.pane);
        items.push(Summary {
            kind: InboxKind::Question,
            id: question.id.clone(),
            revision: 0,
            questions: 0,
            plan: false,
            pane: question.pane.clone(),
            title: question_title(question),
            agent_title,
            repository,
            created_ms: Some(question.created_ms),
            occurrence: None,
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
            questions: 0,
            plan: false,
            pane: agent.pane.clone(),
            title: prompt.question.clone(),
            agent_title,
            repository,
            created_ms: row_for(&agent.pane).and_then(&timestamp),
            occurrence: None,
        });
    }
    for row in rows.into_iter().filter(|row| row.unseen) {
        items.push(Summary {
            kind: InboxKind::UnseenWorker,
            id: row.id.clone(),
            revision: 0,
            questions: 0,
            plan: false,
            pane: row.pane.clone().unwrap_or_default(),
            title: row.title.clone().unwrap_or_else(|| row.name.clone()),
            agent_title: Some(row.name.clone()),
            repository: row.repository.clone(),
            created_ms: timestamp(row),
            occurrence: unseen_message(row),
        });
    }
    OwnerInbox::Ready(items)
}

fn ask_summary(
    ask: &AskSummary,
    agent_title: Option<String>,
    repository: Option<String>,
) -> Summary {
    Summary {
        kind: InboxKind::Ask,
        id: ask.id.clone(),
        revision: u64::from(ask.revision),
        questions: ask.open as u64,
        plan: ask.path.is_some(),
        pane: ask.pane.clone(),
        title: ask.title.clone(),
        agent_title,
        repository,
        created_ms: Some(ask.updated_ms),
        occurrence: None,
    }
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

fn review_summary(
    review: &Review,
    agent_title: Option<String>,
    repository: Option<String>,
) -> Summary {
    Summary {
        kind: InboxKind::Review,
        id: review.id.clone(),
        revision: review.revisions.len() as u64,
        questions: 0,
        plan: false,
        pane: review.pane.clone(),
        title: review_title(review),
        agent_title,
        repository,
        created_ms: review
            .revisions
            .last()
            .map(|revision| revision.submitted_ms),
        occurrence: None,
    }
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
        add_blocked(&mut view, &agents, |_| Some(("event".into(), 400)), 1_000);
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

    #[test]
    fn dismissing_a_derived_item_hides_only_that_occurrence() -> crate::error::Result<()> {
        use crate::web_store::dismissals;
        use dogsled_contract::inbox::NeedDismissal;

        let ledger = crate::ledger::Ledger::temporary();
        let agent: AgentView = serde_json::from_value(serde_json::json!({
            "host": "peer", "pane": "worker-pane", "state": "blocked", "ending": "blocked"
        }))?;
        let board: BoardView = serde_json::from_value(serde_json::json!({
            "hosts": [], "generated_ms": 1,
            "repos": [{"repository":"github.com/owner/repo", "todos": [], "rows": [{
                "group":"running", "kind":"agent", "id":"worker-id", "name":"worker",
                "what":"pi", "host":"local", "pane":"idle-pane", "state":"idle",
                "activity":"", "age_ms":10, "unseen":true
            }]}]
        }))?;
        let project = |blocked: &str, message: &str| {
            let inbox = summaries(
                &board,
                &[],
                &[],
                &[],
                &[],
                |_| Some(1),
                |_| Some(message.into()),
            );
            let mut view = merge(&inbox, &[], &BTreeMap::new(), &BTreeMap::new(), 20).unwrap();
            add_blocked(
                &mut view,
                std::slice::from_ref(&agent),
                |_| Some((blocked.into(), 10)),
                20,
            );
            view
        };
        let mut first = project("blocked-1", "message-1");
        assert_eq!(first.count, 2);
        for item in &first.items {
            dismissals::acknowledge(
                &ledger,
                &NeedDismissal {
                    host: item.host.clone(),
                    kind: item.kind,
                    id: item.id.clone(),
                    occurrence: item
                        .occurrence
                        .clone()
                        .expect("an occurrence to acknowledge"),
                },
            )?;
        }
        let acknowledgements = dismissals::load(&ledger)?;
        hide_dismissed(&mut first, &acknowledgements);
        assert_eq!(first, InboxView::default());
        assert_eq!(agent.ending, Some(EndTurnKind::Blocked));
        let mut next = project("blocked-2", "message-2");
        hide_dismissed(&mut next, &acknowledgements);
        assert_eq!(next.count, 2);
        assert_eq!(next.items[0].occurrence.as_deref(), Some("message-2"));
        assert_eq!(next.items[1].occurrence.as_deref(), Some("blocked-2"));
        Ok(())
    }
}
