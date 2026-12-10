//! The owner join for Home: lead rows by repository, Needs you cards under their lead,
//! team pips, progress and counts.
//!
//! Ownership is by host and pane, or by an explicit lead ID, never by a pane alone or by
//! display text. An item whose owner has no row is left out, not made into a lead.

use std::collections::{BTreeMap, BTreeSet};

use dogsled_contract::{
    BoardView, RowView, TodoStatusView, TodoView,
    agents::{AgentView, EndTurnKind},
    inbox::{InboxItem, InboxKind, InboxView},
    lead_work::{LeadTeam, PullRequestState, TeamMember, TeamMemberKind, TeamMemberState},
};

use super::{
    Ending, HomeList, LeadRow, LegacyLink, LegacyResolution, ListState, Model, NeedCard, NeedItem,
    NeedKind, NeedPreview, NeedPreviewKind, NeedsBadge, Notice, NoticeKind, Pip, Progress,
    PromptKey, ReceiptKey, Reply, RepoSection, Unread, age_label,
};
use crate::{
    app::{
        AgentKey,
        inbox::{allowed_key, dismiss},
    },
    live::Freshness,
};

type Address<'a> = (&'a str, &'a str);

const fn failed(lane: &Freshness) -> bool {
    matches!(lane, Freshness::Stale(_) | Freshness::Unavailable(_))
}

/// The bar's count: a complete, current, positive inbox count, unless the portal paused.
pub(super) fn need_count(model: &Model, paused: bool) -> Option<u32> {
    let publications = &model.live.publications;
    publications
        .inbox
        .as_ref()
        .filter(|inbox| {
            !paused && publications.lanes.inbox == Freshness::Current && inbox.gaps.is_empty()
        })
        .map(|inbox| visible_count(model, inbox))
        .filter(|count| *count > 0)
}

fn visible_count(model: &Model, inbox: &InboxView) -> u32 {
    let dismissed = inbox
        .items
        .iter()
        .filter(|item| dismiss::hidden(model, item))
        .count();
    u32::try_from(inbox.count.saturating_sub(dismissed)).unwrap_or(u32::MAX)
}

/// Search the accepted publication, not just the items with a displayed owner.
/// A retained or partial inbox can name an item but cannot prove it is absent.
pub(super) fn legacy_link(model: &Model, link: &LegacyLink) -> LegacyResolution {
    let publications = &model.live.publications;
    let Some(inbox) = &publications.inbox else {
        return LegacyResolution::Wait;
    };
    let (LegacyLink::Question(id) | LegacyLink::Review(id) | LegacyLink::Ask(id)) = link;
    let kind = InboxKind::Ask;
    let mut matches = inbox
        .items
        .iter()
        .filter(|i| i.kind == kind && &i.id == id && !dismiss::hidden(model, i));
    match (matches.next(), matches.next()) {
        (Some(_), Some(_)) => LegacyResolution::Ambiguous,
        (Some(item), None) => LegacyResolution::Open(AgentKey {
            host: item.host.clone(),
            pane: item.pane.clone(),
        }),
        _ if !failed(&publications.lanes.portal)
            && publications.lanes.inbox == Freshness::Current
            && inbox.gaps.is_empty() =>
        {
            LegacyResolution::Missing
        }
        _ => LegacyResolution::Wait,
    }
}

/// Indexes over borrowed inputs, built once per projection.
struct Join<'a> {
    board: &'a BoardView,
    agents: BTreeMap<Address<'a>, &'a AgentView>,
    /// Current agent rows of the board.
    rows: BTreeMap<Address<'a>, &'a RowView>,
    /// Live agent and job rows: their panes are not leads.
    running: BTreeSet<Address<'a>>,
    /// Teams by their verified lead address.
    roots: BTreeMap<Address<'a>, &'a LeadTeam>,
    /// Every team, in the snapshot's order.
    teams: &'a [LeadTeam],
}

impl<'a> Join<'a> {
    fn new(board: &'a BoardView, agents: &'a [AgentView], teams: &'a [LeadTeam]) -> Self {
        let all_rows = board.repos.iter().flat_map(|repo| &repo.rows);
        let mut rows = BTreeMap::new();
        let mut running = BTreeSet::new();
        for row in all_rows {
            let Some(pane) = row.pane.as_deref() else {
                continue;
            };
            let address = (row.host.as_str(), pane);
            if row.kind == "agent" && !row.ownership_stale {
                rows.entry(address).or_insert(row);
            }
            if matches!(row.kind.as_str(), "agent" | "job") && row.state != "closed" {
                running.insert(address);
            }
        }
        let mut roots = BTreeMap::new();
        for team in teams {
            if let Some(address) = &team.address {
                roots
                    .entry((address.host.as_str(), address.pane.as_str()))
                    .or_insert(team);
            }
        }
        Self {
            board,
            agents: agents
                .iter()
                .map(|agent| ((agent.host.as_str(), agent.pane.as_str()), agent))
                .collect(),
            rows,
            running,
            roots,
            teams,
        }
    }

    /// The first team, in team order, that lists `address` as a member or that
    /// its current board row names.
    fn owner(&self, address: Address<'_>) -> Option<&'a str> {
        let row_lead = self
            .rows
            .get(&address)
            .and_then(|row| row.lead_id.as_deref());
        owner(self.teams, row_lead, address).map(|team| team.lead_id.as_str())
    }

    /// Whether an inventory agent is a lead row: a verified team root, or none of a worker,
    /// a job, a live board row or an owned member.
    fn is_lead(&self, agent: &AgentView) -> bool {
        let address = (agent.host.as_str(), agent.pane.as_str());
        self.roots.contains_key(&address)
            || !(agent.launch.is_some()
                || agent.agent.as_deref() == Some("dogsled-job")
                || self.running.contains(&address)
                || self.owner(address).is_some())
    }
}

pub(in crate::app) fn owner<'a>(
    teams: &'a [LeadTeam],
    row_lead: Option<&str>,
    address: Address<'_>,
) -> Option<&'a LeadTeam> {
    teams.iter().find(|team| {
        row_lead == Some(team.lead_id.as_str())
            || team.members.iter().any(|member| {
                member.kind == TeamMemberKind::Agent
                    && member.address.as_ref().is_some_and(|member| {
                        (member.host.as_str(), member.pane.as_str()) == address
                    })
            })
    })
}

pub(super) fn host_counts(model: &Model) -> Option<BTreeMap<&str, (u32, u32)>> {
    let p = &model.live.publications;
    let agents = p.agents.as_deref()?;
    let teams = p
        .snapshot
        .as_ref()?
        .lead_teams
        .as_deref()
        .unwrap_or_default();
    let join = Join::new(p.board()?, agents, teams);
    let mut counts = BTreeMap::<_, (u32, u32)>::new();
    for agent in agents
        .iter()
        .filter(|a| a.agent.as_deref() != Some("dogsled-job"))
    {
        let count = counts.entry(agent.host.as_str()).or_default();
        if join.is_lead(agent) {
            count.0 = count.0.saturating_add(1);
        } else {
            count.1 = count.1.saturating_add(1);
        }
    }
    Some(counts)
}

/// An inbox item and its target host. An idle worker's item takes its board row's host.
struct Item<'a> {
    item: &'a InboxItem,
    host: &'a str,
}

fn item_host<'a>(item: &'a InboxItem, board: &'a BoardView) -> &'a str {
    (item.kind == InboxKind::UnseenWorker)
        .then(|| {
            board
                .repos
                .iter()
                .flat_map(|repo| &repo.rows)
                .find(|row| row.id == item.id)
        })
        .flatten()
        .map_or(item.host.as_str(), |row| row.host.as_str())
}

pub(in crate::app) fn waiting(model: &Model, target: &AgentKey) -> bool {
    let Some(board) = model.live.publications.board() else {
        return false;
    };
    model
        .live
        .publications
        .inbox
        .iter()
        .flat_map(|i| &i.items)
        .any(|i| i.pane == target.pane && item_host(i, board) == target.host)
}

fn items<'a>(
    model: &'a Model,
    inbox: Option<&'a InboxView>,
    board: &'a BoardView,
) -> Vec<Item<'a>> {
    let mut items: Vec<Item<'a>> = inbox
        .iter()
        .flat_map(|inbox| &inbox.items)
        .filter(|item| !dismiss::hidden(model, item))
        .map(|item| {
            let host = item_host(item, board);
            Item { item, host }
        })
        .collect();
    items.sort_by_key(|item| item.item.age_ms);
    items
}

/// What the list shows, and each shown item's published age.
pub(super) fn list(model: &Model, paused: bool) -> (HomeList, Vec<Vec<u64>>) {
    let publications = &model.live.publications;
    let lanes = &publications.lanes;
    let inbox = publications.inbox.as_ref();
    let partial =
        paused || failed(&lanes.inbox) || inbox.is_some_and(|inbox| !inbox.gaps.is_empty());
    let notices = notices(model, paused);
    let (repos, cards) = match (publications.board(), publications.agents.as_deref()) {
        (Some(board), Some(agents)) => {
            let teams = publications
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.lead_teams.as_deref())
                .unwrap_or_default();
            let context = Context {
                join: Join::new(board, agents, teams),
                model,
                items: items(model, inbox, board),
                seen: model.home.seen.as_ref(),
                delayed: board
                    .hosts
                    .iter()
                    .filter(|host| !host.reachable)
                    .map(|host| host.label.as_str())
                    .collect(),
                current: !paused && lanes.agents == Freshness::Current,
                elapsed: model.home.elapsed(),
            };
            let repos = context.repos(agents);
            let cards = context.needs(&repos);
            (Some(repos), cards)
        }
        _ => (None, Vec::new()),
    };
    // Empty only when there is no board row in any repository and no
    // inventory agent. A fleet of workers alone is not empty.
    let observed_empty = publications.board().is_some_and(|board| {
        board.repos.iter().all(|repo| repo.rows.is_empty())
            && publications.agents.as_deref().is_some_and(<[_]>::is_empty)
    });
    let state = match &repos {
        Some(_) if !observed_empty => ListState::Populated,
        Some(_) if lanes.board == Freshness::Current && lanes.agents == Freshness::Current => {
            ListState::Empty
        }
        Some(_) => ListState::Unavailable,
        None if failed(&lanes.board) || failed(&lanes.agents) => ListState::Unavailable,
        None => ListState::Loading,
    };
    let inbox_error = notices
        .iter()
        .any(|notice| matches!(notice.kind, NoticeKind::Inbox | NoticeKind::InboxHosts));
    let needs_badge = match (cards.is_empty() && !inbox_error && !partial, partial, inbox) {
        (true, _, _) => NeedsBadge::Hidden,
        (false, true, _) => NeedsBadge::Partial(
            inbox
                .map(|inbox| visible_count(model, inbox))
                .filter(|count| *count > 0),
        ),
        (false, false, Some(inbox)) => NeedsBadge::Exact(visible_count(model, inbox)),
        (false, false, None) => NeedsBadge::Unknown,
    };
    let (needs, ages) = cards.into_iter().unzip();
    let lead_count = repos
        .as_ref()
        .map(|repos| super::count(repos.iter().flat_map(|repo| &repo.rows)));
    let repos = repos.unwrap_or_default();
    (
        HomeList {
            state,
            notices,
            needs_badge,
            needs,
            lead_count,
            since_you_left: None,
            leads: super::LeadsGrouping::default(),
            repos,
        },
        ages,
    )
}

pub(in crate::app) fn commits(ahead: u64) -> String {
    format!("{ahead} {}", if ahead == 1 { "commit" } else { "commits" })
}

pub(in crate::app) const fn pull_state(state: PullRequestState) -> &'static str {
    match state {
        PullRequestState::Draft => "Draft",
        PullRequestState::Open => "Open",
        PullRequestState::Merged => "Merged",
        PullRequestState::Closed => "Closed",
    }
}

/// Lane alerts and incomplete inbox hosts. A pause suppresses them all: the bar says it once.
/// A delayed host's inbox gap goes on its meter instead.
fn notices(model: &Model, paused: bool) -> Vec<Notice> {
    if paused {
        return Vec::new();
    }
    let publications = &model.live.publications;
    let lanes = &publications.lanes;
    let alert = |kind, text: &str| Notice {
        kind,
        alert: true,
        text: text.to_owned(),
    };
    let mut notices = Vec::new();
    if failed(&lanes.board) {
        notices.push(alert(NoticeKind::Board, "Board updates unavailable"));
    } else if failed(&lanes.agents) {
        notices.push(alert(NoticeKind::Agents, "Agents unavailable"));
    }
    if failed(&lanes.inbox) {
        notices.push(alert(NoticeKind::Inbox, "Inbox unavailable"));
    }
    let delayed: BTreeSet<&str> = publications
        .board()
        .iter()
        .flat_map(|board| &board.hosts)
        .filter(|host| !host.reachable)
        .map(|host| host.label.as_str())
        .collect();
    let hosts: Vec<&str> = publications
        .inbox
        .iter()
        .flat_map(|inbox| &inbox.gaps)
        .map(|gap| gap.host.as_str())
        .filter(|host| !delayed.contains(host))
        .collect();
    if !hosts.is_empty() {
        notices.push(alert(
            NoticeKind::InboxHosts,
            &format!("Could not read the inbox of {}", hosts.join(", ")),
        ));
    }
    notices
}

struct Context<'a> {
    model: &'a Model,
    join: Join<'a>,
    items: Vec<Item<'a>>,
    seen: Option<&'a BTreeSet<ReceiptKey>>,
    delayed: BTreeSet<&'a str>,
    /// The inventory is current and the portal live.
    current: bool,
    elapsed: u64,
}

/// A card under construction, with its lead's ID and its items' published ages.
type Card = (NeedCard, Vec<u64>);

impl<'a> Context<'a> {
    fn repos(&self, agents: &'a [AgentView]) -> Vec<RepoSection> {
        let todos: BTreeMap<&str, &TodoView> = self
            .join
            .board
            .repos
            .iter()
            .flat_map(|repo| &repo.todos)
            .rev()
            .map(|todo| (todo.pane.as_str(), todo))
            .collect();
        let mut repos: Vec<RepoSection> = Vec::new();
        for agent in agents
            .iter()
            .filter(|agent| agent.state != "closed" && self.join.is_lead(agent))
        {
            let todo = (agent.host == "local")
                .then(|| todos.get(agent.pane.as_str()).copied())
                .flatten();
            let row = self.row(agent, todo);
            let index = repos
                .iter()
                .position(|repo| repo.repository == agent.repository)
                .unwrap_or_else(|| {
                    let label = agent
                        .repository
                        .as_deref()
                        .map_or("Other", repository_name)
                        .to_owned();
                    repos.push(RepoSection {
                        repository: agent.repository.clone(),
                        label,
                        starts: Vec::new(),
                        rows: Vec::new(),
                    });
                    repos.len() - 1
                });
            if let Some(repo) = repos.get_mut(index) {
                repo.rows.push(row);
            }
        }
        sort_repos(&mut repos);
        repos
    }

    fn row(&self, agent: &AgentView, todo: Option<&TodoView>) -> LeadRow {
        let address = (agent.host.as_str(), agent.pane.as_str());
        let team = self.join.roots.get(&address).copied();
        let ending = agent.ending.and_then(|kind| match kind {
            EndTurnKind::Reply => None,
            EndTurnKind::Ask => Some(Ending::Ask),
            EndTurnKind::Blocked => Some(Ending::Blocked),
            EndTurnKind::Waiting => Some(Ending::Waiting),
            EndTurnKind::Done => Some(Ending::Done),
        });
        let pips = match (ending, team) {
            (Some(Ending::Waiting), Some(team)) => team
                .members
                .iter()
                .filter_map(|member| self.pip(member))
                .collect(),
            _ => Vec::new(),
        };
        LeadRow {
            key: AgentKey {
                host: agent.host.clone(),
                pane: agent.pane.clone(),
            },
            lead_id: team.map(|team| team.lead_id.clone()),
            branch: agent
                .branch
                .clone()
                .or_else(|| todo.and_then(|t| t.branch.clone())),
            title: agent_title(todo.map(|todo| todo.current.as_str()), agent),
            secondary: agent
                .said
                .clone()
                .unwrap_or_else(|| state_phrase(&agent.state)),
            running: matches!(agent.state.as_str(), "working" | "running"),
            auto: agent.autonomous.is_some(),
            stale: !self.current || self.delayed.contains(agent.host.as_str()),
            ending,
            pips,
            progress: todo.map(progress),
            reply: reply(self.seen, agent),
        }
    }

    /// A member's pip, or none for a member that was dropped or ended.
    fn pip(&self, member: &TeamMember) -> Option<Pip> {
        let address = member
            .address
            .as_ref()
            .map(|address| (address.host.as_str(), address.pane.as_str()));
        let asks = address.is_some_and(|address| {
            self.items
                .iter()
                .any(|item| (item.host, item.item.pane.as_str()) == address)
        });
        let agent = address.and_then(|address| self.join.agents.get(&address));
        member_pip(member, asks, agent.copied())
    }

    /// Roll each item up under the lead row that owns it, in increasing item age.
    fn needs(&self, repos: &[RepoSection]) -> Vec<Card> {
        let mut cards: Vec<(Option<&str>, Card)> = Vec::new();
        for item in &self.items {
            let address = (item.host, item.item.pane.as_str());
            let owner = self.join.owner(address);
            let matches = |key: &AgentKey, lead: Option<&str>| {
                (key.host.as_str(), key.pane.as_str()) == address
                    || owner.is_some_and(|owner| lead == Some(owner))
            };
            if let Some((_, (card, ages))) = cards
                .iter_mut()
                .find(|(lead, (card, _))| matches(&card.owner, *lead))
            {
                card.items.push(self.item(item, &card.title, &card.owner));
                ages.push(item.item.age_ms);
            } else if let Some(row) = repos
                .iter()
                .flat_map(|repo| &repo.rows)
                .find(|row| matches(&row.key, row.lead_id.as_deref()))
            {
                let lead = row.lead_id.as_deref();
                let need = self.item(item, &row.title, &row.key);
                cards.push((lead, (self.card(row, item, need), vec![item.item.age_ms])));
            }
        }
        cards.into_iter().map(|(_, card)| card).collect()
    }

    fn card(&self, row: &LeadRow, item: &Item<'_>, need: NeedItem) -> NeedCard {
        let address = (item.host, item.item.pane.as_str());
        let target = self.join.agents.get(&address).copied();
        let reachable = self.current && !self.delayed.contains(item.host);
        let keys = target
            .filter(|_| need.kind == NeedKind::Prompt)
            .and_then(|agent| agent.blocked.as_ref())
            .map(|prompt| {
                prompt
                    .options
                    .iter()
                    .map(|option| PromptKey {
                        key: option.key.clone(),
                        label: option.label.clone(),
                        allowed: reachable && allowed_key(&option.key),
                    })
                    .collect()
            })
            .unwrap_or_default();
        NeedCard {
            owner: row.key.clone(),
            title: row.title.clone(),
            worker: (row.key.host.as_str(), row.key.pane.as_str()) != address,
            auto: row.auto,
            items: vec![need],
            reply: target.and_then(|agent| reply(self.seen, agent)),
            keys,
        }
    }

    fn item(&self, item: &Item<'_>, lead: &str, owner: &AgentKey) -> NeedItem {
        let source = item.item;
        let (kind, action) = match source.kind {
            InboxKind::Ask if source.plan => (NeedPreviewKind::PlanReview, "Review plan"),
            InboxKind::Ask => (NeedPreviewKind::Questions, "Answer"),
            InboxKind::Prompt => (NeedPreviewKind::Permission, "Answer"),
            InboxKind::UnseenWorker => (NeedPreviewKind::FinishedOrIdle, "Open thread"),
            InboxKind::Blocked => (NeedPreviewKind::Blocked, "Open thread"),
        };
        NeedItem {
            host: item.host.to_owned(),
            pane: source.pane.clone(),
            kind: match source.kind {
                InboxKind::Ask => NeedKind::Ask,
                InboxKind::Blocked => NeedKind::Blocked,
                InboxKind::Prompt => NeedKind::Prompt,
                InboxKind::UnseenWorker => NeedKind::Idle,
            },
            id: source.id.clone(),
            revision: source.revision,
            title: if source.kind == InboxKind::Ask {
                ask_title(source)
            } else {
                source.title.clone()
            },
            age: age_label(source.age_ms.saturating_add(self.elapsed)),
            preview: Some(NeedPreview {
                kind,
                questions: source.questions,
                lead: lead.into(),
                repository: self
                    .join
                    .agents
                    .get(&(owner.host.as_str(), owner.pane.as_str()))
                    .and_then(|a| a.repository.as_deref())
                    .or(source.repository.as_deref())
                    .map(repository_name)
                    .map(str::to_owned),
                primary_action: action.into(),
                inline_on_phone: kind == NeedPreviewKind::PlanReview,
            }),
            dismiss: dismiss::control(self.model, source),
        }
    }
}

/// The ask's own title, as in the approved Inbox mocks. The count stays in the preview
/// line, so it names the ask only when the agent gave no title.
fn ask_title(item: &InboxItem) -> String {
    if !item.title.trim().is_empty() {
        return item.title.clone();
    }
    match (item.plan, item.questions) {
        (true, 0) => "Plan".to_owned(),
        (true, 1) => "Plan · 1 open question".to_owned(),
        (true, count) => format!("Plan · {count} open questions"),
        (false, 0) => "Questions".to_owned(),
        (false, 1) => "1 question".to_owned(),
        (false, count) => format!("{count} questions"),
    }
}

fn progress(todo: &TodoView) -> Progress {
    let sum = |completed: bool| {
        let count: usize = todo
            .sections
            .iter()
            .filter(|section| !completed || section.status == TodoStatusView::Completed)
            .map(|section| section.count)
            .sum();
        u32::try_from(count).unwrap_or(u32::MAX)
    };
    Progress {
        done: sum(true),
        total: sum(false),
    }
}

fn sort_repos(repos: &mut [RepoSection]) {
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
/// Order an undated reply by the first accepted inventory that included its exact edge.
/// Keep only the currently published edge per pane, including while Home is hidden.
pub(super) fn observe_replies(model: &mut Model) {
    let p = &model.live.publications;
    if p.lanes.agents != Freshness::Current {
        return;
    }
    let Some(agents) = &p.agents else { return };
    let home = &mut model.home;
    home.publication = home.publication.wrapping_add(1);
    let mut previous = std::mem::take(&mut home.reply_order);
    for a in agents {
        if let Some(r) = &a.reply {
            let key = ReceiptKey {
                host: a.host.clone(),
                pane: a.pane.clone(),
                session: r.session.clone(),
                id: r.id.clone(),
            };
            let order = previous.remove(&key).unwrap_or(home.publication);
            home.reply_order.insert(key, order);
        }
    }
}
pub(super) fn grouped(m: &Model, repos: &[RepoSection]) -> super::LeadsGrouping {
    use super::{LeadGrouping, LeadsGrouping};
    let rows = repos.iter().flat_map(|repo| &repo.rows);
    let is_unread = |row: &LeadRow| {
        row.reply
            .as_ref()
            .is_some_and(|r| r.unread == Unread::Unread)
    };
    let unread_count = m
        .home
        .seen
        .as_ref()
        .map(|_| super::count(rows.clone().filter(|row| is_unread(row))));
    let sections = match m.home.grouping {
        LeadGrouping::Repository => None,
        LeadGrouping::Unread => {
            let mut rows: Vec<_> = rows.filter(|r| is_unread(r)).cloned().collect();
            rows.sort_by_key(|row| {
                let stamp = row.reply.as_ref().map(|r| ReceiptKey {
                    host: row.key.host.clone(),
                    pane: row.key.pane.clone(),
                    session: r.session.clone(),
                    id: r.id.clone(),
                });
                std::cmp::Reverse(stamp.and_then(|key| m.home.reply_order.get(&key)))
            });
            Some(vec![RepoSection {
                repository: None,
                label: "Unread".into(),
                starts: Vec::new(),
                rows,
            }])
        }
        LeadGrouping::State => {
            let [mut needs, mut working, mut idle, mut done, mut unavailable] =
                ["Needs you", "Working", "Idle", "Done", "Unavailable"].map(|label| RepoSection {
                    repository: None,
                    label: label.into(),
                    starts: Vec::new(),
                    rows: Vec::new(),
                });
            for row in rows {
                let section = if row.stale {
                    &mut unavailable
                } else if matches!(row.ending, Some(Ending::Ask | Ending::Blocked))
                    || waiting(m, &row.key)
                {
                    &mut needs
                } else if row.running {
                    &mut working
                } else if row.ending == Some(Ending::Done) {
                    &mut done
                } else {
                    &mut idle
                };
                section.rows.push(row.clone());
            }
            working.starts = repos
                .iter()
                .flat_map(|repo| &repo.starts)
                .cloned()
                .collect();
            Some(
                [needs, working, idle, done, unavailable]
                    .into_iter()
                    .filter(|s| !s.rows.is_empty() || !s.starts.is_empty())
                    .collect(),
            )
        }
    };
    LeadsGrouping {
        selected: m.home.grouping,
        repository_label: "By repository".into(),
        state_label: "By state".into(),
        unread_label: unread_count.map_or_else(|| "Unread".into(), |n| format!("Unread {n}")),
        unread_count,
        sections,
    }
}

pub(super) fn catch_up(m: &Model, repos: &[RepoSection]) -> Vec<super::UnreadLead> {
    let mut rows: Vec<_> = repos
        .iter()
        .flat_map(|r| &r.rows)
        .filter_map(|row| {
            let reply = row.reply.as_ref().filter(|r| r.unread == Unread::Unread)?;
            let said = crate::app::inventory(m, &row.key)?
                .said
                .clone()
                .filter(|s| !s.trim().is_empty())?;
            let receipt = ReceiptKey {
                host: row.key.host.clone(),
                pane: row.key.pane.clone(),
                session: reply.session.clone(),
                id: reply.id.clone(),
            };
            Some(super::UnreadLead {
                target: row.key.clone(),
                title: row.title.clone(),
                said,
                receipt,
            })
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(m.home.reply_order.get(&r.receipt)));
    rows
}
pub(super) fn add_starts(m: &Model, list: &mut HomeList) {
    let starts = crate::app::lead_start::proxies(m);
    if starts.is_empty() {
        return;
    }
    list.state = ListState::Populated;
    for start in starts {
        for group in &mut list.repos {
            group
                .rows
                .retain(|row| !m.starts.represents(start.handle, row))
        }
        let repository = format!("github.com/{}", start.repo.to_lowercase());
        let index = list
            .repos
            .iter()
            .position(|r| {
                r.repository
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&repository))
            })
            .unwrap_or_else(|| {
                list.repos.push(RepoSection {
                    label: repository_name(&repository).into(),
                    repository: Some(repository),
                    starts: Vec::new(),
                    rows: Vec::new(),
                });
                list.repos.len() - 1
            });
        let group = &mut list.repos[index];
        group.starts.push(start);
    }
    list.repos
        .retain(|g| !g.rows.is_empty() || !g.starts.is_empty());
    sort_repos(&mut list.repos);
    if list.lead_count.is_some() {
        list.lead_count =
            Some(super::count(list.repos.iter().flat_map(|g| {
                g.rows.iter().map(|_| ()).chain(g.starts.iter().map(|_| ()))
            })))
    }
}
pub(in crate::app) fn repository_name(repository: &str) -> &str {
    repository.rsplit('/').next().unwrap_or(repository)
}

/// Text that names something to a reader: not empty, and not a name Dogsled made from an ID.
pub(in crate::app) fn readable(text: Option<&str>) -> Option<&str> {
    text.map(str::trim)
        .filter(|text| !text.is_empty() && !generated(text))
}

/// A name Dogsled made from an ID: a unit's `u-…`, or an older lead's `lead-r-…`.
fn generated(name: &str) -> bool {
    name.starts_with("u-") || name.starts_with("lead-r-")
}

/// A named lead keeps its session name; otherwise its current todo, its task, its name, its
/// worktree folder, its checkout folder, or "Agent · pane".
fn agent_title(todo: Option<&str>, agent: &AgentView) -> String {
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
        .map_or_else(
            || {
                let kind = if agent.launch.is_some() {
                    "Worker"
                } else {
                    "Agent"
                };
                format!("{kind} · {}", agent.pane)
            },
            str::to_owned,
        )
}

pub(in crate::app) fn reply(
    seen: Option<&BTreeSet<ReceiptKey>>,
    agent: &AgentView,
) -> Option<Reply> {
    let stamp = agent.reply.as_ref()?;
    let unread = seen.map_or(Unread::Unknown, |seen| {
        let key = ReceiptKey {
            host: agent.host.clone(),
            pane: agent.pane.clone(),
            session: stamp.session.clone(),
            id: stamp.id.clone(),
        };
        if seen.contains(&key) {
            Unread::Read
        } else {
            Unread::Unread
        }
    });
    Some(Reply {
        session: stamp.session.clone(),
        id: stamp.id.clone(),
        unread,
    })
}

pub(in crate::app) fn member_pip(
    member: &TeamMember,
    asks: bool,
    agent: Option<&AgentView>,
) -> Option<Pip> {
    match member.state {
        TeamMemberState::Dropped | TeamMemberState::Ended => None,
        TeamMemberState::Done | TeamMemberState::Closed => Some(Pip::Done),
        TeamMemberState::Blocked => Some(Pip::NeedsYou),
        _ if asks => Some(Pip::NeedsYou),
        TeamMemberState::Working
            if member.kind == TeamMemberKind::Job
                || agent
                    .is_none_or(|agent| matches!(agent.state.as_str(), "working" | "running")) =>
        {
            Some(Pip::Running)
        }
        TeamMemberState::Working => Some(Pip::Idle),
    }
}

impl Model {
    pub(in crate::app) fn waiting_pips(&self, team: &LeadTeam) -> Vec<Pip> {
        team.members
            .iter()
            .filter_map(|member| {
                let addr = member.address.as_ref();
                let asks = addr.is_some_and(|a| {
                    self.live
                        .publications
                        .inbox
                        .iter()
                        .flat_map(|i| &i.items)
                        .any(|i| i.host == a.host && i.pane == a.pane)
                });
                let agent = addr.and_then(|a| super::super::inventory(self, &AgentKey::from(a)));
                member_pip(member, asks, agent)
            })
            .collect()
    }
}
impl AgentKey {
    pub(in crate::app) fn title(&self, model: &Model, todo: Option<&str>) -> Option<String> {
        Some(agent_title(todo, super::super::inventory(model, self)?))
    }
}

fn worktree(cwd: &str) -> Option<&str> {
    let (_, folder) = cwd.trim_end_matches('/').rsplit_once("/.worktrees/")?;
    (!folder.is_empty() && !folder.contains('/')).then_some(folder)
}

fn folder(cwd: &str) -> Option<&str> {
    cwd.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|folder| !folder.is_empty())
}

/// "working" reads "Working".
fn state_phrase(state: &str) -> String {
    let mut letters = state.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}
