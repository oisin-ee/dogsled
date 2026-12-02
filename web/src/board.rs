//! Repository navigation, joined by the server's explicit owner relationships.

use dioxus::prelude::*;
use dogsled_contract::agents::{AgentAddress, AgentView, EndTurnKind};
use dogsled_contract::lead_work::{LeadTeam, TeamMemberKind};
use dogsled_contract::{BoardView, HostView, TodoView};

use crate::app::{InboxItem, InboxSelection};
use crate::components::badge::{Badge, BadgeVariant};
use crate::components::sidebar::{
    SidebarGroup, SidebarGroupContent, SidebarGroupLabel, SidebarMenu, SidebarMenuButton,
    SidebarMenuButtonSize, SidebarMenuItem,
};

#[derive(Clone, Default, PartialEq)]
pub struct Navigation {
    pub repos: Vec<NavigationRepo>,
}

#[derive(Clone, PartialEq)]
pub struct NavigationRepo {
    pub(crate) starting: Vec<crate::new_lead::LeadThread>,
    pub repository: Option<String>,
    pub rows: Vec<NavigationRow>,
}

impl NavigationRepo {
    pub fn agent_count(&self) -> usize {
        self.rows.len() + self.starting.len()
    }
}

#[derive(Clone, PartialEq)]
pub struct NavigationRow {
    pub pane: Option<String>,
    pub title: String,
    pub host: String,
    pub state: String,
    pub secondary: String,
    pub autonomous: bool,
    pub unseen: bool,
    pub lead_id: Option<String>,
    pub progress: Option<(usize, usize)>,
    /// How the lead's last turn ended. Absent while it works.
    pub ending: Option<EndTurnKind>,
    /// One pip per member of a waiting lead's team.
    pub pips: Vec<crate::end_state::Pip>,
}

impl NavigationRow {
    pub(crate) fn represents(&self, view: &dogsled_contract::agents::LeadStartView) -> bool {
        if let Some(id) = &self.lead_id {
            return id == &view.id;
        }
        view.address.as_ref().is_some_and(|address| {
            self.host == address.host && self.pane.as_ref() == Some(&address.pane)
        })
    }

    pub fn address(&self) -> Option<AgentAddress> {
        Some(AgentAddress {
            host: self.host.clone(),
            pane: self.pane.clone()?,
        })
    }
}

/// The pending items of one lead, including items addressed to its workers.
#[derive(Clone, PartialEq)]
pub struct WaitingAgent {
    pub row: NavigationRow,
    pub items: Vec<InboxItem>,
}

pub fn owner_id<'a>(
    board: &BoardView,
    teams: &'a [LeadTeam],
    address: &AgentAddress,
) -> Option<&'a str> {
    let row = board.repos.iter().flat_map(|repo| &repo.rows).find(|row| {
        !row.ownership_stale
            && row.kind == "agent"
            && row.host == address.host
            && row.pane.as_deref() == Some(&address.pane)
    });
    teams
        .iter()
        .find(|team| {
            team.members.iter().any(|member| {
                member.kind == TeamMemberKind::Agent && member.address.as_ref() == Some(address)
            }) || row.is_some_and(|row| row.lead_id.as_deref() == Some(team.lead_id.as_str()))
        })
        .map(|team| team.lead_id.as_str())
}

/// Group requests under their lead in Needs you without changing repository navigation.
pub fn waiting_agents(
    navigation: &Navigation,
    inbox: &[InboxItem],
    board: &BoardView,
    teams: &[LeadTeam],
) -> Vec<WaitingAgent> {
    let mut waiting: Vec<WaitingAgent> = Vec::new();
    for item in inbox {
        let address = AgentAddress {
            host: item.selection.host.clone(),
            pane: item.selection.pane.clone(),
        };
        let owner = owner_id(board, teams, &address);
        let matches = |row: &NavigationRow| {
            row.address().as_ref() == Some(&address)
                || owner.is_some_and(|id| row.lead_id.as_deref() == Some(id))
        };
        if let Some(lead) = waiting.iter_mut().find(|lead| matches(&lead.row)) {
            lead.items.push(item.clone());
        } else if let Some(row) = navigation
            .repos
            .iter()
            .flat_map(|repo| &repo.rows)
            .find(|row| matches(row))
        {
            waiting.push(WaitingAgent {
                row: row.clone(),
                items: vec![item.clone()],
            });
        }
    }
    waiting
}

pub fn navigation_groups(
    board: &BoardView,
    agents: &[AgentView],
    teams: &[LeadTeam],
) -> Navigation {
    let mut navigation = Navigation::default();
    let rows: Vec<_> = board.repos.iter().flat_map(|repo| &repo.rows).collect();
    for agent in agents.iter().filter(|agent| agent.state != "closed") {
        let address = AgentAddress {
            host: agent.host.clone(),
            pane: agent.pane.clone(),
        };
        let team = teams
            .iter()
            .find(|team| team.address.as_ref() == Some(&address));
        if team.is_none()
            && (agent.launch.is_some()
                || agent.agent.as_deref() == Some("dogsled-job")
                || rows.iter().any(|row| {
                    matches!(row.kind.as_str(), "agent" | "job")
                        && row.state != "closed"
                        && row.host == agent.host
                        && row.pane.as_deref() == Some(agent.pane.as_str())
                })
                || owner_id(board, teams, &address).is_some())
        {
            continue;
        }
        let todo = board
            .repos
            .iter()
            .flat_map(|repo| &repo.todos)
            .find(|todo| agent.host == "local" && todo.pane == agent.pane);
        repository_group(&mut navigation.repos, agent.repository.clone())
            .rows
            .push(NavigationRow {
                pane: Some(agent.pane.clone()),
                title: agent_title(todo.map(|todo| todo.current.as_str()), agent),
                host: agent.host.clone(),
                state: agent.state.clone(),
                secondary: agent
                    .said
                    .clone()
                    .unwrap_or_else(|| state_phrase(&agent.state)),
                autonomous: agent.autonomous.is_some(),
                unseen: false,
                lead_id: team.map(|team| team.lead_id.clone()),
                progress: todo_progress(todo),
                ending: agent.ending,
                pips: Vec::new(),
            });
    }
    sort_repos(&mut navigation.repos);
    navigation
}

fn sort_repos(repos: &mut [NavigationRepo]) {
    repos.sort_by_cached_key(|repo| {
        repo.repository
            .as_deref()
            .map_or((true, String::new(), String::new()), |repository| {
                (
                    false,
                    repository_name(repository).to_lowercase(),
                    repository.to_owned(),
                )
            })
    });
}

impl Navigation {
    /// A locally submitted conversation belongs in its repository before inventory knows its pane.
    pub(crate) fn add_starting(&mut self, threads: Vec<crate::new_lead::LeadThread>) {
        if threads.is_empty() {
            return;
        }
        for thread in threads.into_iter().rev() {
            if let Some(view) = thread.view()
                && !matches!(
                    view.state,
                    dogsled_contract::agents::LeadStartState::Failed
                        | dogsled_contract::agents::LeadStartState::Uncertain
                )
            {
                for repo in &mut self.repos {
                    repo.rows.retain(|row| !row.represents(view));
                }
            }
            let group = repository_group(&mut self.repos, Some(thread.repository.clone()));
            group.starting.push(thread);
        }
        self.repos.retain(|repo| repo.agent_count() > 0);
        sort_repos(&mut self.repos);
    }
}

/// Give each waiting lead one pip per member of its team.
pub fn add_pips(
    navigation: &mut Navigation,
    teams: &[LeadTeam],
    inbox: &[InboxItem],
    agents: &[AgentView],
) {
    let rows = navigation.repos.iter_mut().flat_map(|repo| &mut repo.rows);
    for row in rows.filter(|row| row.ending == Some(EndTurnKind::Waiting)) {
        if let Some(team) = teams
            .iter()
            .find(|team| row.lead_id.as_deref() == Some(team.lead_id.as_str()))
        {
            row.pips = crate::end_state::pips(team, inbox, agents);
        }
    }
}

pub(crate) fn herdr_machine<'a>(hosts: &'a [HostView], label: &'a str) -> &'a str {
    hosts
        .iter()
        .find(|host| host.label == label)
        .map_or(label, |host| {
            if label == "local" && host.os.as_deref() == Some("macos") {
                "this Mac"
            } else {
                host.hostname
                    .as_deref()
                    .filter(|name| !name.is_empty())
                    .unwrap_or(label)
            }
        })
}

pub(crate) fn status_only(
    board: &BoardView,
    agents: &[AgentView],
    address: &AgentAddress,
) -> Option<&'static str> {
    let rows = || {
        board
            .repos
            .iter()
            .flat_map(|repo| &repo.rows)
            .filter(|r| r.host == address.host && r.pane.as_ref() == Some(&address.pane))
    };
    if rows().any(|r| r.kind == "job")
        || agents.iter().any(|a| {
            a.host == address.host
                && a.pane == address.pane
                && a.agent.as_deref() == Some("dogsled-job")
        })
    {
        Some("Command job · status only")
    } else if rows().any(|r| r.ownership_stale) {
        Some("Ownership unavailable · last known status only")
    } else {
        None
    }
}

fn todo_progress(todo: Option<&TodoView>) -> Option<(usize, usize)> {
    let todo = todo?;
    let total = todo.sections.iter().map(|section| section.count).sum();
    let completed = todo
        .sections
        .iter()
        .filter(|section| section.status == dogsled_contract::TodoStatusView::Completed)
        .map(|section| section.count)
        .sum();
    Some((completed, total))
}

fn repository_group(
    groups: &mut Vec<NavigationRepo>,
    repository: Option<String>,
) -> &mut NavigationRepo {
    let index = groups
        .iter()
        .position(|group| group.repository == repository)
        .unwrap_or_else(|| {
            groups.push(NavigationRepo {
                starting: Vec::new(),
                repository,
                rows: Vec::new(),
            });
            groups.len() - 1
        });
    &mut groups[index]
}

fn readable(text: Option<&str>) -> Option<&str> {
    text.map(str::trim)
        .filter(|s| !s.is_empty() && !generated(s))
}

pub fn repository_name(repository: &str) -> &str {
    repository.rsplit('/').next().unwrap_or(repository)
}

/// A named lead keeps its session name even when its current todo changes.
pub fn agent_title(todo: Option<&str>, agent: &AgentView) -> String {
    if agent.launch.is_none()
        && let Some(name) = readable(agent.name.as_deref())
    {
        return name.to_owned();
    }
    readable(todo)
        .or_else(|| readable(agent.title.as_deref()))
        .or_else(|| readable(agent.name.as_deref()))
        .or_else(|| worktree(agent.cwd.as_deref()?))
        .or_else(|| folder(agent.cwd.as_deref()?))
        .map(str::to_owned)
        .unwrap_or_else(|| {
            format!(
                "{} · {}",
                if agent.launch.is_some() {
                    "Worker"
                } else {
                    "Agent"
                },
                agent.pane
            )
        })
}

/// A name Dogsled made from an id: a unit's `u-…`, or an older lead's `lead-r-…`.
fn generated(name: &str) -> bool {
    name.starts_with("u-") || name.starts_with("lead-r-")
}

/// The folder of a linked worktree, which names its branch.
fn worktree(cwd: &str) -> Option<&str> {
    let (_, folder) = cwd.trim_end_matches('/').rsplit_once("/.worktrees/")?;
    (!folder.is_empty() && !folder.contains('/')).then_some(folder)
}

/// The last folder of a path, which names the checkout an agent runs in.
fn folder(cwd: &str) -> Option<&str> {
    cwd.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|folder| !folder.is_empty())
}

#[component]
pub fn RepoGroup(
    group: NavigationRepo,
    #[props(default)] active_lead: Option<String>,
    #[props(default)] active_start: Option<String>,
    #[props(default)] on_start: EventHandler<String>,
) -> Element {
    let repository = group.repository.as_deref();
    let group_name = repository.map(repository_name).unwrap_or("Other");
    let count = group.agent_count();
    rsx! {
        SidebarGroup {
            SidebarGroupLabel { title: repository.unwrap_or("Leads without a repository"), span { "{group_name}" } span { "{count}" } }
            SidebarGroupContent { SidebarMenu {
                for thread in group.starting {
                    { let active = active_start.as_ref() == Some(&thread.key);
                      let title = thread.title();
                      let (label, _) = thread.status();
                      let key = thread.key;
                      rsx! { SidebarMenuItem { key: "{key}",
                        SidebarMenuButton { is_active: active, title: "{title}", "data-lead-row": true,
                            r#as: move |attributes: Vec<Attribute>| {
                                let key = key.clone();
                                rsx! { button { r#type: "button", aria_current: active.then_some("true"),
                                    onclick: move |_| on_start.call(key.clone()), ..attributes,
                                    span { class: "agent-dot", "data-status": "muted", aria_hidden: "true" }
                                    span { class: "agent-label", span { class: "agent-title", "{title}" } }
                                    span { class: "agent-now", "{label}" }
                                } }
                            }
                        }
                      } }
                    }
                }
                for row in group.rows { SidebarMenuItem { key: "{row.host}:{row.pane:?}", NavigationAgent { row, active_lead: active_lead.clone() } } }
            } }
        }
    }
}

#[component]
fn NavigationAgent(row: NavigationRow, active_lead: Option<String>) -> Element {
    let mut selected = use_context::<Signal<Option<AgentAddress>>>();
    let mut selection = use_context::<Signal<Option<InboxSelection>>>();
    let mut panel = use_context::<Signal<crate::app::LeadPanel>>();
    let address = row.address();
    let is_selected = address.is_some() && address == selected()
        || active_lead.is_some() && active_lead == row.lead_id;
    let status = if matches!(row.state.as_str(), "working" | "running") {
        "running"
    } else {
        "muted"
    };
    let ending = row
        .ending
        .filter(|kind| crate::end_state::label(*kind).is_some());
    let body = rsx! {
        if let Some(kind) = ending { crate::end_state::EndStateGlyph { kind } }
        else { span { class: "agent-dot", "data-status": status, aria_hidden: "true" } }
        span { class: "agent-label", span { class: "agent-title", "{row.title}" } if row.autonomous { AutoBadge {} }
            crate::end_state::TeamPips { pips: row.pips.clone() }
        }
        span { class: "agent-now", "data-status": status, "{row.secondary}" }
        if let Some((done, total)) = row.progress { small { "{done}/{total}" } }
        if let Some(pane) = &row.pane { crate::unread::UnreadDot { host: row.host.clone(), pane: pane.clone() } }
    };
    rsx! {
        SidebarMenuButton { is_active: is_selected, size: SidebarMenuButtonSize::Default, title: "{row.title}", "data-lead-row": true,
            r#as: move |attributes: Vec<Attribute>| {
                let body = body.clone();
                let address = address.clone();
                rsx! { button { r#type: "button", aria_current: is_selected.then_some("true"),
                    onclick: move |_| { selected.set(address.clone()); selection.set(None); panel.set(crate::app::LeadPanel::Chat); },
                    ..attributes, {body}
                } }
            },
        }
    }
}

#[component]
pub(crate) fn AutoBadge() -> Element {
    rsx! { Badge { class: "auto-badge", variant: BadgeVariant::Outline, title: "Autonomous", "Auto" } }
}

/// A lead's coarse state as the sidebar says it: "working" reads "Working".
fn state_phrase(state: &str) -> String {
    let mut letters = state.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

#[cfg(test)]
mod shell_tests {
    use super::*;
    use dogsled_contract::RowView;
    use serde_json::json;

    fn board(rows: Vec<RowView>) -> BoardView {
        BoardView {
            hosts: vec![],
            generated_ms: 0,
            repos: vec![dogsled_contract::RepoGroup {
                repository: Some("github.com/owner/repo".to_owned()),
                rows,
                todos: vec![],
            }],
        }
    }

    #[test]
    fn equal_panes_on_different_hosts_remain_distinct_navigation_targets()
    -> Result<(), serde_json::Error> {
        let mut agents: Vec<AgentView> = serde_json::from_value(json!([{
            "host":"netcup", "pane":"lead-a", "name":"First lead", "state":"working",
            "repository":"github.com/owner/repo"
        }]))?;
        let mut local = agents[0].clone();
        local.host = "local".into();
        agents.push(local);
        let navigation = navigation_groups(&board(vec![]), &agents, &[]);
        let rows = &navigation.repos[0].rows;
        let targets: Vec<_> = rows
            .iter()
            .filter(|row| row.pane.as_deref() == Some("lead-a"))
            .map(|row| row.host.as_str())
            .collect();
        assert!(targets.contains(&"local"));
        assert!(targets.contains(&"netcup"));
        Ok(())
    }

    #[test]
    fn repository_groups_keep_name_order_whatever_order_agents_arrive_in()
    -> Result<(), serde_json::Error> {
        let mut agents: Vec<AgentView> = serde_json::from_value(json!([
            { "host": "local", "pane": "r", "state": "working", "repository": "github.com/owner/rondo" },
            { "host": "local", "pane": "n", "state": "idle" },
            { "host": "local", "pane": "d", "state": "idle", "repository": "github.com/owner/Dogsled" },
            { "host": "local", "pane": "z", "state": "working", "repository": "github.com/other/zoomies" }
        ]))?;
        let empty = BoardView {
            hosts: vec![],
            generated_ms: 0,
            repos: vec![],
        };
        let order = |agents: &[AgentView]| {
            navigation_groups(&empty, agents, &[])
                .repos
                .into_iter()
                .map(|repo| repo.repository)
                .collect::<Vec<_>>()
        };
        let expected = vec![
            Some("github.com/owner/Dogsled".to_owned()),
            Some("github.com/owner/rondo".to_owned()),
            Some("github.com/other/zoomies".to_owned()),
            None,
        ];
        assert_eq!(order(&agents), expected);
        agents.reverse();
        assert_eq!(order(&agents), expected);
        Ok(())
    }

    #[test]
    fn lead_rows_show_the_reply_or_fall_back_to_the_state() -> Result<(), serde_json::Error> {
        let agents: Vec<AgentView> = serde_json::from_value(json!([
            {"host":"local", "pane":"a", "state":"working", "said":"Tests passed."},
            {"host":"peer", "pane":"b", "state":"idle"}
        ]))?;
        let navigation = navigation_groups(&board(vec![]), &agents, &[]);
        let rows: Vec<_> = navigation
            .repos
            .iter()
            .flat_map(|repo| &repo.rows)
            .map(|row| {
                (
                    row.pane.as_deref(),
                    row.secondary.as_str(),
                    row.state.as_str(),
                )
            })
            .collect();
        assert_eq!(rows.len(), 2);
        assert!(rows.contains(&(Some("a"), "Tests passed.", "working")));
        assert!(rows.contains(&(Some("b"), "Idle", "idle")));
        Ok(())
    }

    #[test]
    fn a_lead_keeps_its_session_name_and_an_unnamed_lead_uses_task_context() {
        let mut agent = AgentView {
            host: "local".into(),
            pane: "p".to_owned(),
            name: Some("u-0cc2".to_owned()),
            model: None,
            said: None,
            title: None,
            agent: None,
            state: "idle".to_owned(),
            cwd: Some("/r/.worktrees/fix-portal-titles".to_owned()),
            repository: None,
            blocked: None,
            reply: None,
            launch: None,
            autonomous: None,
            decisions: None,
            ending: None,
        };
        assert_eq!(agent_title(None, &agent), "fix-portal-titles");
        agent.name = Some("reviewer".to_owned());
        assert_eq!(agent_title(None, &agent), "reviewer");
        agent.title = Some("Ship the redesign".to_owned());
        assert_eq!(agent_title(Some("Verify it"), &agent), "reviewer");
        agent.name = None;
        assert_eq!(agent_title(Some(" "), &agent), "Ship the redesign");
        assert_eq!(agent_title(Some("Verify it"), &agent), "Verify it");
        agent.title = None;
        agent.name = Some("lead-r-mwai1wqf-1lln-0".to_owned());
        agent.cwd = Some("/home/dev/rondo".to_owned());
        assert_eq!(agent_title(None, &agent), "rondo");
        agent.cwd = None;
        assert_eq!(agent_title(None, &agent), "Agent · p");
    }

    /// A worker whose start its owner gave up on has no ledger row, but its host still
    /// publishes the launch. It is a worker, never a lead of its own.

    #[test]
    fn waiting_items_roll_up_by_root_and_keep_their_worker_targets() -> Result<(), serde_json::Error>
    {
        use crate::app::InboxKind;
        let root = AgentAddress::local("lead");
        let worker = AgentAddress {
            host: "peer".into(),
            pane: "worker".into(),
        };
        let agents: Vec<AgentView> = serde_json::from_value(json!([
            {"host":"local","pane":"lead","name":"First lead","state":"idle","repository":"owner/repo"},
            {"host":"peer","pane":"worker","name":"Worker","state":"asking","launch":"confirmed"}
        ]))?;
        let teams = [LeadTeam {
            lead_id: "id".into(),
            host: root.host.clone(),
            pane: Some(root.pane.clone()),
            address: Some(root.clone()),
            members: vec![],
            receipts: vec![],
        }];
        let board = board(vec![serde_json::from_value(json!({
          "group":"attention","kind":"agent","id":"member","lead_id":"id","name":"Worker","what":"worker","host":"peer","pane":"worker","state":"asking","activity":"","age_ms":0
        }))?]);
        let item = |address: AgentAddress, kind, id: &str| InboxItem {
            selection: InboxSelection {
                host: address.host,
                pane: address.pane,
                kind,
                id: id.into(),
            },
            title: id.into(),
            revision: 1,
            agent_title: None,
            repository: None,
            age_ms: 0,
        };
        let inbox = [
            item(worker, InboxKind::Question, "first"),
            item(root.clone(), InboxKind::Review, "second"),
            item(AgentAddress::local("orphan"), InboxKind::Question, "third"),
        ];
        let navigation = navigation_groups(&board, &agents, &teams);
        let waiting = waiting_agents(&navigation, &inbox, &board, &teams);
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].row.address().as_ref(), Some(&root));
        assert_eq!(waiting[0].items, inbox[..2]);
        assert_eq!(navigation.repos.len(), 1);
        let repo = &navigation.repos[0];
        assert_eq!(repo.repository.as_deref(), Some("owner/repo"));
        assert_eq!(repo.rows.len(), 1);
        assert_eq!(repo.rows[0].address().as_ref(), Some(&root));
        Ok(())
    }
}
