use super::{
    AgentKey, Model, gap,
    home::{self, Ending, Pip, Unread, navigation},
    thread,
};
use crate::app::inventory;
use dogsled_contract::{
    RowView, TodoView,
    agents::EndTurnKind,
    lead_work::{LeadTeam, TeamMemberKind as Kind, TeamMemberState as State, WorkerProfileRole},
};
use facet::Facet;
use serde::{Deserialize, Serialize};

fn at<'a>(model: &'a Model, target: &AgentKey) -> impl Iterator<Item = &'a RowView> {
    model
        .live
        .publications
        .board()
        .into_iter()
        .flat_map(|b| &b.repos)
        .flat_map(|r| &r.rows)
        .filter(move |r| r.host == target.host && r.pane.as_ref() == Some(&target.pane))
}
pub(in crate::app) fn status_only(model: &Model, target: &AgentKey) -> Option<&'static str> {
    if at(model, target).any(|r| r.kind == "job")
        || inventory(model, target).is_some_and(|a| a.agent.as_deref() == Some("dogsled-job"))
    {
        Some("Command job · status only")
    } else if at(model, target).any(|r| r.ownership_stale) {
        Some("Ownership unavailable · last known status only")
    } else {
        None
    }
}
pub(in crate::app) fn team<'a>(model: &'a Model, target: &AgentKey) -> Option<&'a LeadTeam> {
    let teams = model
        .live
        .publications
        .snapshot
        .as_ref()?
        .lead_teams
        .as_deref()?;
    let mut recorded = teams
        .iter()
        .filter(|t| t.host == target.host && t.pane.as_ref() == Some(&target.pane));
    if let Some(root) = recorded.clone().find(|t| {
        t.address
            .as_ref()
            .is_some_and(|a| a.host == target.host && a.pane == target.pane)
    }) {
        return Some(root);
    }
    if inventory(model, target).is_none()
        && thread::connected(model, target)
        && !at(model, target).any(|r| r.state != "closed")
        && let Some(root) = recorded.next()
        && recorded.next().is_none()
    {
        return Some(root);
    }
    let row = at(model, target).find(|r| r.kind == "agent" && !r.ownership_stale);
    navigation::owner(
        teams,
        row.and_then(|r| r.lead_id.as_deref()),
        (&target.host, &target.pane),
    )
}
pub(in crate::app) fn todos<'a>(
    model: &'a Model,
    target: &'a AgentKey,
) -> impl Iterator<Item = &'a TodoView> {
    let root = team(model, target);
    let row = at(model, target).find(|r| r.kind == "agent" && !r.ownership_stale);
    let (host, pane) = match root {
        Some(t) => (t.host.as_str(), t.pane.as_deref()),
        None => row
            .and_then(|r| Some((r.owner_host.as_deref()?, Some(r.owner_pane.as_deref()?))))
            .unwrap_or((&target.host, Some(&target.pane))),
    };
    model
        .live
        .publications
        .board()
        .into_iter()
        .flat_map(|b| &b.repos)
        .flat_map(|r| &r.todos)
        .filter(move |t| host == "local" && Some(t.pane.as_str()) == pane)
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    pub lead_id: String,
    pub title: Option<String>,
    pub address: Option<AgentKey>,
    pub is_root: bool,
}
pub(super) fn owner(model: &Model, t: &LeadTeam, target: &AgentKey) -> Owner {
    let address = t
        .address
        .as_ref()
        .filter(|a| a.host == t.host && Some(&a.pane) == t.pane.as_ref())
        .map(AgentKey::from);
    Owner {
        lead_id: t.lead_id.clone(),
        title: address.as_ref().and_then(|a| a.title(model, None)),
        address,
        is_root: t.host == target.host && t.pane.as_ref() == Some(&target.pane),
    }
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Members {
    pub groups: Vec<MemberGroup>,
    pub notice: Option<String>,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberGroup {
    pub label: String,
    pub rows: Vec<MemberRow>,
}
#[derive(Facet, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberRow {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub role: MemberRole,
    pub branch: Option<String>,
    pub address: Option<AgentKey>,
    pub ending: Option<Ending>,
    pub pip: Pip,
    pub unread: Option<Unread>,
    pub activity: Option<String>,
    pub seconds: Option<u64>,
}
#[derive(Facet, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum MemberRole {
    Worker,
    Writer,
    Reviewer,
    Scout,
    Architect,
    Job,
}

impl MemberRole {
    fn label(self) -> &'static str {
        match self {
            Self::Worker => "Worker",
            Self::Writer => "Writer",
            Self::Reviewer => "Reviewer",
            Self::Scout => "Scout",
            Self::Architect => "Architect",
            Self::Job => "Job",
        }
    }
}

pub(super) fn view(model: &Model, team: Option<&LeadTeam>) -> Members {
    let Some(team) = team else {
        return Members {
            groups: vec![],
            notice: Some(gap(model, "lead_teams").map_or_else(
                || "Team unavailable.".into(),
                |d| format!("Team unavailable: {d}"),
            )),
        };
    };
    let mut groups = ["Needs you", "Working", "Done", "Ended"].map(|s| MemberGroup {
        label: s.into(),
        rows: vec![],
    });
    for member in &team.members {
        let key = member.address.as_ref().map(AgentKey::from);
        let row = key.as_ref().and_then(|a| {
            at(model, a)
                .find(|r| r.id == member.item_id && r.lead_id.as_ref() == Some(&team.lead_id))
        });
        let agent = key.as_ref().and_then(|a| inventory(model, a));
        let asks = key
            .as_ref()
            .is_some_and(|a| home::navigation::waiting(model, a));
        let group = match member.state {
            State::Done | State::Closed => 2,
            State::Dropped | State::Ended => 3,
            State::Blocked => 0,
            State::Working if asks || row.is_some_and(|r| r.unseen) => 0,
            State::Working => 1,
        };
        let ending = match (group, agent.and_then(|a| a.ending)) {
            (2, _) => Some(Ending::Done),
            (0, Some(EndTurnKind::Ask)) => Some(Ending::Ask),
            (0, Some(EndTurnKind::Blocked)) => Some(Ending::Blocked),
            (1, Some(EndTurnKind::Waiting)) => Some(Ending::Waiting),
            _ => None,
        };
        let worker = member.kind == Kind::Agent;
        let fresh = row.filter(|r| {
            !r.ownership_stale && key.as_ref().is_some_and(|a| thread::connected(model, a))
        });
        let address = key.filter(|a| {
            worker
                && !matches!(member.state, State::Closed | State::Dropped | State::Ended)
                && status_only(model, a).is_none()
        });
        let role = match (worker, member.profile_role) {
            (false, _) => MemberRole::Job,
            (true, Some(WorkerProfileRole::Writer)) => MemberRole::Writer,
            (true, Some(WorkerProfileRole::Reviewer)) => MemberRole::Reviewer,
            (true, Some(WorkerProfileRole::Scout)) => MemberRole::Scout,
            (true, Some(WorkerProfileRole::Architect)) => MemberRole::Architect,
            (true, None) => MemberRole::Worker,
        };
        groups[group].rows.push(MemberRow {
            id: member.item_id.clone(),
            name: member.name.clone(),
            role,
            kind: format!(
                "{}{}",
                role.label(),
                if member.state == State::Closed {
                    " · closed"
                } else {
                    ""
                }
            ),
            branch: member.branch.clone(),
            unread: address
                .as_ref()
                .and(agent)
                .and_then(|a| navigation::reply(model.home.seen.as_ref(), a))
                .map(|r| r.unread),
            address,
            ending,
            pip: navigation::member_pip(member, asks, agent).unwrap_or(Pip::Idle),
            activity: fresh
                .filter(|r| !r.activity.trim().is_empty())
                .map(|r| r.activity.clone()),
            seconds: fresh
                .filter(|_| worker)
                .and_then(|r| r.turn_clock?.seconds(model.home.now_ms?)),
        });
    }
    Members {
        groups: groups.into_iter().filter(|g| !g.rows.is_empty()).collect(),
        notice: team
            .members
            .is_empty()
            .then(|| "No team members are recorded for this lead.".into()),
    }
}
