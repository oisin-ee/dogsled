//! The lead's team, including workers and jobs retained in its history.

use dioxus::prelude::*;
use dioxus_icons::lucide::ChevronLeft;
use dioxus_primitives::scroll_area::ScrollDirection;
use dogsled_contract::agents::AgentAddress;
use dogsled_contract::agents::EndTurnKind;
use dogsled_contract::lead_work::{
    LeadTeam, TeamMember, TeamMemberKind as Kind, TeamMemberState as State,
};

use crate::app::{InboxItem, InboxSelection, LeadPanel};
use crate::board::NavigationRow;
use crate::components::button::{Button, ButtonVariant};
use crate::components::scroll_area::ScrollArea;
use crate::notice::Status;

/// The groups of the Workers tab, in the order the tab shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    NeedsYou,
    Working,
    Done,
    Ended,
}

impl Group {
    const ALL: [Self; 4] = [Self::NeedsYou, Self::Working, Self::Done, Self::Ended];

    fn of(state: State, waiting: bool) -> Self {
        match state {
            State::Done | State::Closed => Self::Done,
            State::Dropped | State::Ended => Self::Ended,
            _ if waiting => Self::NeedsYou,
            State::Blocked => Self::NeedsYou,
            State::Working => Self::Working,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::NeedsYou => "Needs you",
            Self::Working => "Working",
            Self::Done => "Done",
            Self::Ended => "Ended",
        }
    }

    /// The `data-state` of a row, which colours its text.
    fn status(self) -> &'static str {
        match self {
            Self::NeedsYou => "waiting",
            Self::Working => "working",
            Self::Done | Self::Ended => "finished",
        }
    }
}

#[component]
pub(crate) fn Team(
    team: Option<LeadTeam>,
    inbox: Vec<InboxItem>,
    gap: Option<String>,
    #[props(default)] rows: Vec<dogsled_contract::RowView>,
) -> Element {
    let mut selected = use_context::<Signal<Option<AgentAddress>>>();
    let mut selection = use_context::<Signal<Option<InboxSelection>>>();
    let mut panel = use_context::<Signal<LeadPanel>>();
    let agents = try_consume_context::<crate::app::AgentPortal>()
        .and_then(|portal| portal.agents.read().clone())
        .unwrap_or_default();
    let mut now = use_signal(crate::agent_view::now_ms);
    dioxus_sdk_time::use_interval(std::time::Duration::from_secs(1), move |()| {
        now.set(crate::agent_view::now_ms())
    });
    rsx! {
        section { class: "workers-panel", aria_label: "Lead team",
            ScrollArea { class: "console-scroll workers-list", direction: ScrollDirection::Vertical,
                if let Some(team) = team {
                    if team.members.is_empty() { Status { "No team members are recorded for this lead." } }
                    for group in Group::ALL {
                        {
                            let members: Vec<_> = team.members.iter().filter(|member| {
                                let row = member_row(&rows, member);
                                Group::of(member.state, waiting(row, member, &inbox)) == group
                            }).cloned().collect();
                            rsx! {
                                if !members.is_empty() {
                                    section { key: "{group.label()}", class: "worker-group", aria_label: group.label(),
                                        h3 { class: "worker-group-heading", "{group.label()}" span { "{members.len()}" } }
                                        for member in members {
                                            {
                                                let row = member_row(&rows, &member);
                                                let agent = member.address.as_ref().and_then(|address| agents.iter().find(|agent| agent.host == address.host && agent.pane == address.pane)).cloned();
                                                let ending = agent.as_ref().and_then(|agent| agent.ending).filter(|kind| crate::end_state::label(*kind).is_some());
                                                let glyph = match group {
                                                    Group::Done => Some(EndTurnKind::Done),
                                                    Group::NeedsYou => ending.filter(|kind| matches!(kind, EndTurnKind::Ask | EndTurnKind::Blocked)),
                                                    Group::Working => ending.filter(|kind| *kind == EndTurnKind::Waiting),
                                                    Group::Ended => None,
                                                };
                                                let pip = crate::end_state::member_pip(&member, &inbox, &agents).unwrap_or(crate::end_state::Pip::Idle);
                                                let status = group.status();
                                                let address = member.address.clone().filter(|_| member.kind == Kind::Agent && !matches!(member.state, State::Closed | State::Dropped | State::Ended));
                                                let kind = if member.kind == Kind::Agent { "Worker" } else { "Job" };
                                                let current = address.is_some() && selected() == address;
                                                let elapsed = row.and_then(|row| row.turn_clock?.seconds(now())).map(crate::agent_view::elapsed_label);
                                                let body = rsx! {
                                                    span { class: "worker-title",
                                                        if let Some(kind) = glyph { crate::end_state::EndStateGlyph { kind } }
                                                        else { span { class: "team-pip", "data-pip": pip.name(), aria_hidden: "true" } }
                                                        span { class: "worker-name", "{member.name}" }
                                                        if let Some(address) = &address { crate::unread::UnreadDot { host: address.host.clone(), pane: address.pane.clone() } }
                                                    }
                                                    span { class: "worker-phase", "{kind}" if member.state == State::Closed { " · closed" } if let Some(elapsed) = elapsed { " · {elapsed}" } }
                                                    if let Some(branch) = &member.branch { code { class: "worker-activity", "{branch}" } }
                                                    if let Some(row) = row.filter(|row| !row.activity.is_empty() && !row.ownership_stale) { span { class: "worker-activity", "{row.activity}" } }
                                                };
                                                rsx! { div { key: "{kind}:{member.item_id}",
                                                    if let Some(address) = address {
                                                        Button { class: "worker-row", variant: ButtonVariant::Ghost, r#type: "button", "data-state": status,
                                                            aria_current: current.then_some("true"), onclick: move |_| {
                                                                selected.set(Some(address.clone()));
                                                                selection.set(None);
                                                                panel.set(LeadPanel::Chat);
                                                            }, {body}
                                                        }
                                                    } else { div { class: "worker-row", "data-state": status, {body} } }
                                                } }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else if let Some(gap) = gap { Status { "Team unavailable: {gap}" } }
                else { Status { "Team unavailable." } }
            }
        }
    }
}

/// The board row of a member, when the board has one.
fn member_row<'a>(
    rows: &'a [dogsled_contract::RowView],
    member: &TeamMember,
) -> Option<&'a dogsled_contract::RowView> {
    let address = member.address.as_ref()?;
    rows.iter().find(|row| {
        row.id == member.item_id
            && row.host == address.host
            && row.pane.as_deref() == Some(&address.pane)
    })
}

/// The member has an unread reply or an item in Needs you.
fn waiting(
    row: Option<&dogsled_contract::RowView>,
    member: &TeamMember,
    inbox: &[InboxItem],
) -> bool {
    row.is_some_and(|row| row.unseen)
        || member.address.as_ref().is_some_and(|address| {
            inbox.iter().any(|item| {
                item.selection.host == address.host && item.selection.pane == address.pane
            })
        })
}

#[component]
pub(crate) fn WorkerHeading(title: String, lead: NavigationRow, what: String) -> Element {
    let mut selected = use_context::<Signal<Option<AgentAddress>>>();
    let mut selection = use_context::<Signal<Option<InboxSelection>>>();
    let mut panel = use_context::<Signal<LeadPanel>>();
    let lead_title = lead.title.clone();
    let open_lead = use_callback(move |()| {
        selected.set(lead.address());
        selection.set(None);
        panel.set(LeadPanel::Chat);
    });
    rsx! {
        div { class: "worker-heading",
            Button { class: "icon-button", variant: ButtonVariant::Outline, r#type: "button",
                aria_label: "Back to lead", title: "Back to lead", onclick: move |_| open_lead.call(()),
                ChevronLeft { size: 16, attributes: dioxus_primitives::dioxus_attributes::attributes!(svg { "aria-hidden": "true" }) }
            }
            div { class: "lead-heading", h1 { "{title}" }
                p { class: "lead-meta", "Worker of "
                    Button { class: "worker-lead-link", variant: ButtonVariant::Ghost, r#type: "button",
                        onclick: move |_| open_lead.call(()), "{lead_title}" }
                    " · {what}"
                }
            }
        }
    }
}
