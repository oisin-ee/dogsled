//! Home: what needs the owner, what each lead said last, and how much room each host has.
//!
//! # Inputs
//!
//! Home keeps no board and no inbox of its own. It borrows F1's accepted publications: the
//! board, the agent inventory, the inbox, the release, the fleet switch, the lead teams and
//! gaps of the last snapshot, and the lanes. The live module calls [`project`] after it
//! accepts a board, an inventory or an inbox, and after a loss or a status changes the lanes.
//! A detail frame (a conversation or an activity) does not reproject Home. The projection is
//! kept here, so `view` clones it and does no join.
//!
//! # Not received is not empty
//!
//! A count is `None` until its input arrives. `Some(0)` is an observed empty input. A stale or
//! unavailable lane keeps its last rows, tagged `stale`, and never confirms an empty list. An
//! unknown CPU reading is `None`, never 0.
//!
//! # The shell's duties
//!
//! 1. Send `Clock { now_ms }` in the serialized event pump right before each live delivery,
//!    and again when a shown age or countdown changes or a suspended page resumes. The core
//!    anchors item ages at the accepted inbox frame; it never re-sorts on a clock.
//! 2. Send `Observe` when the list is shown or hidden, or a host's details open or close.
//!    Off Home the view keeps the bar and the meters only.
//! 3. Send `VisibleReply` for the focused, visible read edge; the core writes the
//!    exact reply to the owner’s host. A Home visit or preview marks nothing.
//! 4. Echo `HomeView::identity` in `VisibleReply` to fence old shell events.
//! 5. A question card opens its item's typed destination. Repository buttons send a team
//!    intent with the displayed card instance. The shell never constructs a branch request.

pub use HomeEvent as Event;

use std::collections::{BTreeMap, BTreeSet};

use crux_core::Command;
use dogsled_contract::{NoError, endpoints::RetryToken};
use facet::Facet;
use serde::{Deserialize, Serialize};

use super::{AgentKey, Effect, Entrance, Event as AppEvent, Model, render};
use crate::{live::Freshness, region::RequestError, request_failure::RequestFailure};

mod hosts;
pub(super) mod navigation;
mod owner;

/// Home's events. Every public variant stays before the skipped one.
#[derive(Facet, Clone, Serialize, Deserialize)]
#[repr(C)]
pub enum HomeEvent {
    Refresh,
    SetGrouping(LeadGrouping),
    /// What the shell shows: the list, and the details of one host by its meter `id`.
    Observe {
        list_visible: bool,
        detail_host: Option<String>,
    },
    /// The shell's clock, in Unix milliseconds.
    Clock {
        now_ms: u64,
    },
    /// The read edge of the selected conversation is visible: the reply `session`/`id` of
    /// `target` was read. The core accepts it only for the exact current reply of a reachable
    /// agent in a current transcript, and only for the current `identity`.
    VisibleReply {
        identity: u64,
        target: AgentKey,
        session: String,
        id: String,
    },
    /// "Check now" on a Fleet card or its details, by the meter `id`.
    CheckHost {
        id: String,
    },
    /// Observe one ID-only bookmark while its URL is open. `None` cancels the lookup.
    LookupLegacy(Option<LegacyLink>),
    #[serde(skip)]
    #[facet(skip)]
    OwnerFinished {
        #[facet(opaque)]
        completion: Box<owner::Completion>,
    },
    #[serde(skip)]
    #[facet(skip)]
    CheckFinished {
        #[facet(opaque)]
        identity: u64,
        #[facet(opaque)]
        request: u64,
        #[facet(opaque)]
        id: String,
        #[facet(opaque)]
        outcome: Box<Result<RetryToken, RequestFailure<NoError>>>,
    },
}

pub use dogsled_contract::portal_owner::ReceiptKey;
pub(in crate::app) use owner::sync;
pub use owner::{DeviceEntrance, OwnerIdentity, ThisDevice};
/// A pending item named by a bookmark without a host. A question or a plan review that the
/// store migrated is an ask with the same ID.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum LegacyLink {
    Question(String),
    Review(String),
    Ask(String),
}

/// The result belongs only to the bookmark that requested it.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyLookup {
    pub link: LegacyLink,
    pub resolution: LegacyResolution,
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum LegacyResolution {
    Wait,
    Open(AgentKey),
    Missing,
    Ambiguous,
}

/// Home, as the shells render it. Only the demanded regions are present.
#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HomeView {
    /// The admitted identity. The shell echoes it in `VisibleReply`.
    pub identity: u64,
    pub bar: Bar,
    pub refresh: crate::region::Refresh,
    pub owner: Option<OwnerIdentity>,
    pub device: Option<ThisDevice>,
    /// One meter per board host, in server order. Empty until a board arrives.
    pub hosts: Vec<HostMeter>,
    /// The list, while `Observe { list_visible: true }`.
    pub list: Option<HomeList>,
    /// The open host's details, while `Observe { detail_host }` names a current host.
    pub host_details: Option<HostDetails>,
    /// The last reply that the host confirmed as read.
    pub accepted_reply: Option<ReceiptKey>,
    /// The published inbox's answer to the active ID-only bookmark, independent of the list.
    pub legacy_lookup: Option<LegacyLookup>,
}

#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    /// The serving release, once known.
    pub version: Option<String>,
    /// Items that need the owner: only for a complete, current, positive inbox count.
    pub need_count: Option<u32>,
    /// Inventory agents that are working or running; `None` until the inventory arrives.
    pub working: Option<u32>,
    /// Inventory agents that are idle; `None` until the inventory arrives.
    pub idle: Option<u32>,
    /// The fleet switch; `None` while it is unknown.
    pub fleet: Option<Fleet>,
    pub capacity: Option<FleetCapacity>,
    pub live: LiveStatus,
    /// Branches with commits and no lead, as an error dropdown. `None` hides it.
    pub leftovers: Option<super::team::Leftovers>,
}

#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Fleet {
    pub on: bool,
    /// Reachable hosts whose release has no autonomy: "not on …".
    pub unsupported: Vec<String>,
}

#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum LiveStatus {
    /// No portal publication yet.
    #[default]
    Connecting,
    Live,
    /// Live, but these hosts cannot be reached: a polite announcement.
    Delayed(Vec<String>),
    /// "Live updates paused": the portal published a status or the connection was lost.
    Paused,
}

#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HomeList {
    pub state: ListState,
    pub notices: Vec<Notice>,
    pub needs_badge: NeedsBadge,
    /// Cards in increasing item age.
    pub needs: Vec<NeedCard>,
    /// Lead rows; `None` until the board and the inventory arrive.
    pub lead_count: Option<u32>,
    pub repos: Vec<RepoSection>,
    /// Latest unread reply per lead, only for the visible Home composer and known receipts.
    pub since_you_left: Option<Vec<UnreadLead>>,
    pub leads: LeadsGrouping,
}

#[derive(Facet, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum LeadGrouping {
    #[default]
    Repository,
    State,
    Unread,
}

#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LeadsGrouping {
    pub selected: LeadGrouping,
    pub repository_label: String,
    pub state_label: String,
    pub unread_label: String,
    pub unread_count: Option<u32>,
    /// None means render the existing repository sections; otherwise render these sections.
    pub sections: Option<Vec<RepoSection>>,
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnreadLead {
    pub target: AgentKey,
    pub title: String,
    pub said: String,
    pub receipt: ReceiptKey,
}

#[derive(Facet, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum ListState {
    /// "Loading agents".
    #[default]
    Loading,
    Populated,
    /// A current board and inventory with no lead: "No agents are running".
    Empty,
    /// No usable data and its lane failed.
    Unavailable,
}

/// One line above the list. `alert` notices are problems; the others are neutral status. A
/// pause has no notice: the bar's `LiveStatus::Paused` says it once.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub kind: NoticeKind,
    pub alert: bool,
    pub text: String,
}

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum NoticeKind {
    Board,
    Agents,
    Inbox,
    InboxHosts,
}

/// The Needs you badge.
#[derive(Facet, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum NeedsBadge {
    /// No card, no visible error and nothing partial: hide the group.
    #[default]
    Hidden,
    /// "—".
    Unknown,
    Exact(u32),
    /// "n known · partial" with a retained positive count, otherwise "Partial".
    Partial(Option<u32>),
}

/// The pending items of one lead, its workers' included.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NeedCard {
    /// The lead row that owns the items.
    pub owner: AgentKey,
    pub title: String,
    /// The first item targets a worker of the lead: "Worker ·".
    pub worker: bool,
    pub auto: bool,
    /// The first item supplies the card; each later one is its own link. `+n` is the length
    /// minus one.
    pub items: Vec<NeedItem>,
    /// The first item's target reply, for its unread dot.
    pub reply: Option<Reply>,
    /// Keys of a terminal prompt, for a `Prompt` first item.
    pub keys: Vec<PromptKey>,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NeedItem {
    pub host: String,
    pub pane: String,
    pub kind: NeedKind,
    pub id: String,
    pub revision: u64,
    pub title: String,
    /// "now", "4 m", "2 h", "3 d".
    pub age: String,
    pub preview: Option<NeedPreview>,
    pub dismiss: Option<super::inbox::DismissControl>,
}

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum NeedPreviewKind {
    PlanReview,
    Questions,
    Permission,
    FinishedOrIdle,
    Blocked,
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeedPreview {
    pub kind: NeedPreviewKind,
    pub questions: u64,
    pub lead: String,
    pub repository: Option<String>,
    pub primary_action: String,
    pub inline_on_phone: bool,
}

/// What an item is and where its one action goes.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum NeedKind {
    /// "Blocked": opens the agent's work.
    Blocked,
    /// A pending terminal prompt.
    Prompt,
    /// "Idle": opens the worker.
    Idle,
    /// The agent ended its turn with `end_turn` ask: opens its plan, its open questions,
    /// or both.
    Ask,
}

#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptKey {
    pub key: String,
    pub label: String,
    /// An allowed key of a current, reachable agent.
    pub allowed: bool,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepoSection {
    /// The canonical repository; `None` is "Other", last.
    pub repository: Option<String>,
    pub label: String,
    /// Display before rows. A local opening has no agent address until bound.
    pub starts: Vec<super::lead::StartProxy>,
    pub rows: Vec<LeadRow>,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeadRow {
    pub key: AgentKey,
    pub lead_id: Option<String>,
    pub branch: Option<String>,
    pub title: String,
    /// What the lead said last, or its state.
    pub secondary: String,
    pub running: bool,
    pub auto: bool,
    /// From a lane or a host that is not current: show it, act on nothing.
    pub stale: bool,
    pub ending: Option<Ending>,
    /// One pip per team member, in member order, while the lead waits on its workers.
    pub pips: Vec<Pip>,
    /// Completed and all items of the lead's local todo.
    pub progress: Option<Progress>,
    pub reply: Option<Reply>,
}

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Ending {
    Ask,
    Blocked,
    Waiting,
    Done,
}

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(C)]
pub enum Pip {
    NeedsYou,
    Running,
    Idle,
    Done,
}

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub done: u32,
    pub total: u32,
}

/// An agent's published reply stamp and whether the owner read it.
#[derive(Facet, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub session: String,
    pub id: String,
    pub unread: Unread,
}

#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum Unread {
    /// The stored receipts have not arrived: draw no dot yet.
    Unknown,
    Unread,
    Read,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostMeter {
    /// The stable host ID, or the label when the host has none.
    pub id: String,
    pub label: String,
    /// `None` is unknown ("—"), never a zero reading.
    pub reading: Option<Reading>,
    pub status: HostStatus,
    pub facts: Option<HostFacts>,
    pub check: Option<HostCheck>,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostFacts {
    pub leads: Option<u32>,
    pub workers: Option<u32>,
    pub sampled: Option<String>,
    pub counts_label: Option<String>,
    pub memory_used_percent: Option<f64>,
    pub disk_free_percent: Option<f64>,
    pub resources_label: Option<String>,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FleetCapacity {
    pub busy: f64,
    pub cores: u32,
    pub label: String,
}

/// A known CPU reading, as the legacy meter showed it.
#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    /// The busy cores, with their fraction.
    pub busy: f64,
    pub cores: u32,
    /// "2/8": the busy cores rounded to a whole number, over the cores.
    pub value: String,
    /// The fill, unrounded: 0 to 100.
    pub percent: f64,
}

/// `Delayed` and `Paused` draw the striped, last-known meter.
#[derive(Facet, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub enum HostStatus {
    Live,
    Delayed,
    Paused,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostDetails {
    pub id: String,
    /// "Live", "Updates delayed" or "Live updates paused".
    pub state: String,
    /// "Just now", "12s ago", "3m ago", "2h ago".
    pub sampled: Option<String>,
    /// "Due now" or "In 4s", only for an unpaused, unreachable peer.
    pub next_check: Option<String>,
    pub stale_warning: Option<String>,
    /// The host's reason and its diagnostics, for "Details".
    pub details: Vec<String>,
    /// "Check now" for this host.
    pub check: Option<HostCheck>,
}

#[derive(Facet, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostCheck {
    pub enabled: bool,
    pub state: CheckState,
}

#[derive(Facet, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub enum CheckState {
    #[default]
    Idle,
    /// "Requesting", beside the sled track.
    Requesting,
    /// "Check requested." The host's health still comes from the live feed.
    Requested,
    /// "Could not check {label}", with the reason and no recovery: "Check now" retries.
    Failed(RequestError),
}

/// Private Home state.
#[derive(Default)]
pub(crate) struct Home {
    /// Moves on each identity teardown: it fences check results.
    identity: u64,
    pub(super) list_visible: bool,
    grouping: LeadGrouping,
    owner: owner::State,
    legacy_link: Option<LegacyLink>,
    detail_host: Option<String>,
    pub(super) now_ms: Option<u64>,
    /// The clock when the core accepted the shown inbox.
    inbox_received_ms: Option<u64>,
    /// `None` until the host receipts arrive. Once the inventory is known, only the current
    /// reply of each inventory agent is kept, so the set stays bounded.
    pub(super) seen: Option<BTreeSet<ReceiptKey>>,
    accepted: Option<ReceiptKey>,
    reply_order: BTreeMap<ReceiptKey, u64>,
    publication: u64,
    checks: BTreeMap<String, Check>,
    /// Counts check requests. It survives teardown, as a fence.
    requests: u64,
    projection: HomeView,
    /// The published age of each shown item, in card and item order.
    ages: Vec<Vec<u64>>,
}

struct Check {
    request: u64,
    state: CheckState,
}

impl Home {
    pub(crate) fn view(&self) -> HomeView {
        self.projection.clone()
    }

    pub(in crate::app) fn listed_lead(&self, key: &AgentKey) -> Option<&LeadRow> {
        self.projection
            .list
            .as_ref()?
            .repos
            .iter()
            .flat_map(|repo| &repo.rows)
            .find(|r| &r.key == key)
    }
    pub(in crate::app) fn lead_rows(&self, repository: &str) -> impl Iterator<Item = &LeadRow> {
        self.projection
            .list
            .iter()
            .flat_map(|l| &l.repos)
            .filter(move |r| {
                r.repository
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(repository))
            })
            .flat_map(|r| &r.rows)
    }

    /// The shown cards: empty while the list is not observed.
    pub(crate) fn needs(&self) -> &[NeedCard] {
        self.projection
            .list
            .as_ref()
            .map_or(&[], |list| list.needs.as_slice())
    }

    /// The clock now, at an accepted inbox: its items' ages count from here.
    pub(crate) const fn inbox_received(&mut self) {
        self.inbox_received_ms = self.now_ms;
    }

    pub(super) fn elapsed(&self) -> u64 {
        match (self.now_ms, self.inbox_received_ms) {
            (Some(now), Some(received)) => now.saturating_sub(received),
            _ => 0,
        }
    }
}

/// Forget the identity's Home: its projection, its requests and its receipts. The shell's
/// demand and clock stay; the fences move.
pub(crate) fn clear(home: &mut Home) {
    *home = Home {
        identity: home.identity.wrapping_add(1),
        list_visible: home.list_visible,
        detail_host: home.detail_host.take(),
        now_ms: home.now_ms,
        requests: home.requests,
        ..Home::default()
    };
}

/// The view, only at the portal.
pub(crate) fn view(model: &Model) -> Option<HomeView> {
    (model.session.entrance == Entrance::Portal).then(|| {
        let mut home = model.home.view();
        if let Some(list) = &mut home.list {
            navigation::add_starts(model, list);
            for item in list.needs.iter_mut().flat_map(|card| &mut card.items) {
                item.dismiss = item
                    .dismiss
                    .take()
                    .and_then(|control| super::inbox::dismiss::refresh_control(model, control.key));
            }
            if model.lead.home_visible()
                && model.home.seen.is_some()
                && model.live.publications.agents.is_some()
                && model.live.publications.board().is_some()
            {
                list.since_you_left = Some(navigation::catch_up(model, &list.repos));
            }
            list.leads = navigation::grouped(model, &list.repos);
        }
        home.bar.leftovers = super::team::leftovers(model);
        home
    })
}

pub(crate) fn update(event: Event, model: &mut Model) -> Command<Effect, AppEvent> {
    match event {
        Event::Observe {
            list_visible,
            detail_host,
        } => {
            let home = &mut model.home;
            if home.list_visible == list_visible && home.detail_host == detail_host {
                return Command::done();
            }
            home.list_visible = list_visible;
            home.detail_host = detail_host;
            project(model);
            render()
        }
        Event::LookupLegacy(link) => {
            if model.home.legacy_link == link || model.session.entrance != Entrance::Portal {
                return Command::done();
            }
            model.home.legacy_link = link;
            model.home.projection.legacy_lookup = legacy_lookup(model);
            render()
        }
        Event::Clock { now_ms } => clock(model, now_ms),
        Event::Refresh => owner::refresh(model),
        Event::SetGrouping(grouping) => {
            model.home.grouping = grouping;
            render()
        }
        Event::OwnerFinished { completion } => owner::finished(model, *completion),
        Event::VisibleReply {
            identity,
            target,
            session,
            id,
        } => {
            if identity != model.home.identity {
                return Command::done();
            }
            visible_reply(model, target, session, id)
        }
        Event::CheckHost { id } => hosts::check(model, id),
        Event::CheckFinished {
            identity,
            request,
            id,
            outcome,
        } => hosts::finished(model, identity, request, &id, *outcome),
    }
}

/// A clock sample relabels the shown ages and the open countdown. It re-sorts nothing.
fn clock(model: &mut Model, now_ms: u64) -> Command<Effect, AppEvent> {
    let home = &mut model.home;
    if home.now_ms.is_some_and(|now| now >= now_ms) {
        return Command::done();
    }
    home.now_ms = Some(now_ms);
    let elapsed = home.elapsed();
    let mut changed = false;
    let cards = home
        .projection
        .list
        .iter_mut()
        .flat_map(|list| &mut list.needs);
    for (card, ages) in cards.zip(&home.ages) {
        for (item, age) in card.items.iter_mut().zip(ages) {
            let label = age_label(age.saturating_add(elapsed));
            if item.age != label {
                item.age = label;
                changed = true;
            }
        }
    }
    let meters = hosts::meters(model);
    if model.home.projection.hosts != meters {
        model.home.projection.hosts = meters;
        changed = true;
    }
    let details = hosts::details(model);
    if model.home.projection.host_details != details {
        model.home.projection.host_details = details;
        changed = true;
    }
    if changed { render() } else { Command::done() }
}

/// Accept a read only for the exact reply that the selected, confirmed and current
/// conversation shows, of an agent on a reachable host while the portal is live.
fn visible_reply(
    model: &mut Model,
    target: AgentKey,
    session: String,
    id: String,
) -> Command<Effect, AppEvent> {
    let live = &model.live;
    let lanes = &live.publications.lanes;
    let address = dogsled_contract::agents::AgentAddress::from(target);
    let reachable = live.publications.board().is_some_and(|board| {
        board
            .hosts
            .iter()
            .any(|host| host.label == address.host && host.reachable)
    });
    let current = live.selection() == Some(&address)
        && reachable
        && lanes.portal == Freshness::Current
        && lanes.agents == Freshness::Current
        && live.selection.transcript_current
        && !live.selection.transcript_unavailable
        && live.selected_history().is_some_and(|history| {
            history.session == session
                && dogsled_contract::agents::reply_edge(&history.turns)
                    .is_some_and(|edge| edge.id == id)
        })
        && live.publications.agents.iter().flatten().any(|agent| {
            agent.host == address.host
                && agent.pane == address.pane
                && agent
                    .reply
                    .as_ref()
                    .is_some_and(|reply| reply.session == session && reply.id == id)
        });
    if !current {
        return Command::done();
    }
    let key = ReceiptKey {
        host: address.host,
        pane: address.pane,
        session,
        id,
    };
    owner::write(model, key)
}

fn legacy_lookup(model: &Model) -> Option<LegacyLookup> {
    let link = model.home.legacy_link.as_ref()?;
    Some(LegacyLookup {
        resolution: navigation::legacy_link(model, link),
        link: link.clone(),
    })
}

/// Reproject Home from the accepted publications.
pub(crate) fn project(model: &mut Model) {
    prune(model);
    navigation::observe_replies(model);
    let publications = &model.live.publications;
    let lanes = &publications.lanes;
    let status = live_status(&lanes.portal, publications.board());
    let paused = status == LiveStatus::Paused;
    let bar = Bar {
        version: publications.version.clone(),
        need_count: navigation::need_count(model, paused),
        working: publications.agents.as_deref().map(|agents| {
            count(
                agents
                    .iter()
                    .filter(|agent| matches!(agent.state.as_str(), "working" | "running")),
            )
        }),
        idle: publications
            .agents
            .as_deref()
            .map(|agents| count(agents.iter().filter(|agent| agent.state == "idle"))),
        fleet: publications.autonomy.as_ref().map(|autonomy| Fleet {
            on: !autonomy.fleet.is_empty(),
            unsupported: autonomy.unsupported.clone(),
        }),
        capacity: hosts::capacity(model),
        live: status,
        // The view adds the toolbar's rows and their drop state.
        leftovers: None,
    };
    let hosts = hosts::meters(model);
    let (list, ages) = if model.home.list_visible {
        let (list, ages) = navigation::list(model, paused);
        (Some(list), ages)
    } else {
        (None, Vec::new())
    };
    let host_details = hosts::details(model);
    let legacy_lookup = legacy_lookup(model);
    let home = &mut model.home;
    home.ages = ages;
    home.projection = HomeView {
        identity: home.identity,
        bar,
        refresh: home.owner.refresh.clone(),
        owner: home.owner.identity.clone(),
        device: home.owner.device.clone(),
        hosts,
        list,
        host_details,
        accepted_reply: home.accepted.clone(),
        legacy_lookup,
    };
}

/// Forget what no accepted publication can show: the receipts of replies that no inventory
/// agent has now, and the checks of peers that the board no longer lists.
fn prune(model: &mut Model) {
    let publications = &model.live.publications;
    let home = &mut model.home;
    if let (Some(seen), Some(agents)) = (home.seen.as_mut(), publications.agents.as_deref()) {
        seen.retain(|key| {
            agents.iter().any(|agent| {
                agent.host == key.host
                    && agent.pane == key.pane
                    && agent
                        .reply
                        .as_ref()
                        .is_some_and(|reply| reply.session == key.session && reply.id == key.id)
            })
        });
    }
    if let Some(board) = publications.board() {
        home.checks.retain(|wanted, _| hosts::listed(board, wanted));
    }
}

/// The portal lane decides: a status or a loss pauses everything; a current portal is live,
/// delayed for the unreachable hosts of its board.
fn live_status(portal: &Freshness, board: Option<&dogsled_contract::BoardView>) -> LiveStatus {
    match portal {
        Freshness::Waiting => LiveStatus::Connecting,
        Freshness::Stale(_) | Freshness::Unavailable(_) => LiveStatus::Paused,
        Freshness::Current => {
            let delayed: Vec<String> = board
                .iter()
                .flat_map(|board| &board.hosts)
                .filter(|host| !host.reachable)
                .map(|host| host.label.clone())
                .collect();
            if delayed.is_empty() {
                LiveStatus::Live
            } else {
                LiveStatus::Delayed(delayed)
            }
        }
    }
}

fn count<T>(items: impl Iterator<Item = T>) -> u32 {
    u32::try_from(items.count()).unwrap_or(u32::MAX)
}

/// An item's age: under a minute is "now", then whole minutes, hours and days.
fn age_label(ms: u64) -> String {
    match ms / 1000 {
        0..=59 => "now".to_owned(),
        seconds @ 60..=3599 => format!("{} m", seconds / 60),
        seconds @ 3600..=86399 => format!("{} h", seconds / 3600),
        seconds => format!("{} d", seconds / 86400),
    }
}

#[cfg(test)]
mod tests;
