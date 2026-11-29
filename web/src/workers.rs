//! The lead's team, including workers and jobs retained in its history.

use dioxus::prelude::*;
use dioxus_icons::lucide::ChevronLeft;
use dioxus_primitives::scroll_area::ScrollDirection;
use portal_types::agents::AgentAddress;
use portal_types::lead_work::{LeadTeam, TeamMemberKind as Kind, TeamMemberState as State};

use crate::app::{InboxItem, InboxSelection, LeadPanel};
use crate::board::NavigationRow;
use crate::components::button::{Button, ButtonVariant};
use crate::components::scroll_area::ScrollArea;
use crate::notice::Status;

fn state_label(state: State) -> &'static str {
    match state {
        State::Working => "Working",
        State::Blocked => "Blocked",
        State::Done => "Done",
        State::Closed => "Closed",
        State::Dropped => "Dropped",
        State::Ended => "Ended",
    }
}

#[component]
pub(crate) fn Team(
    team: Option<LeadTeam>,
    inbox: Vec<InboxItem>,
    gap: Option<String>,
    #[props(default)] rows: Vec<portal_types::RowView>,
) -> Element {
    let mut selected = use_context::<Signal<Option<AgentAddress>>>();
    let mut selection = use_context::<Signal<Option<InboxSelection>>>();
    let mut panel = use_context::<Signal<LeadPanel>>();
    let mut now = use_signal(crate::agent_view::now_ms);
    dioxus_sdk_time::use_interval(std::time::Duration::from_secs(1), move |()| {
        now.set(crate::agent_view::now_ms())
    });
    rsx! {
        section { class: "workers-panel", aria_label: "Lead team",
            ScrollArea { class: "console-scroll workers-list", direction: ScrollDirection::Vertical,
                if let Some(team) = team {
                    if team.members.is_empty() { Status { "No team members are recorded for this lead." } }
                    for member in team.members {
                        {
                            let row = member.address.as_ref().and_then(|address| rows.iter().find(|row| {
                                row.id == member.item_id && row.host == address.host && row.pane.as_deref() == Some(&address.pane)
                            }));
                            let waiting = row.is_some_and(|row| row.unseen) || member.address.as_ref().is_some_and(|address| inbox.iter().any(|item| item.selection.host == address.host && item.selection.pane == address.pane));
                            let state = if waiting { "Needs you" } else { state_label(member.state) };
                            let status = if waiting { "waiting" } else { match member.state {
                                State::Working => "working",
                                State::Blocked => "blocked",
                                State::Done | State::Closed | State::Dropped | State::Ended => "finished",
                            } };
                            let address = member.address.filter(|_| member.kind == Kind::Agent && !matches!(member.state, State::Closed | State::Dropped | State::Ended));
                            let kind = if member.kind == Kind::Agent { "Worker" } else { "Job" };
                            let current = address.is_some() && selected() == address;
                            let elapsed = row.and_then(|row| row.turn_clock?.seconds(now())).map(crate::agent_view::elapsed_label);
                            let body = rsx! {
                                span { class: "worker-title", "{member.name}"
                                    if let Some(address) = &address { crate::unread::UnreadDot { host: address.host.clone(), pane: address.pane.clone() } }
                                }
                                span { class: "worker-phase", "{kind} · {state}" if let Some(elapsed) = elapsed { " · {elapsed}" } }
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
                } else if let Some(gap) = gap { Status { "Team unavailable: {gap}" } }
                else { Status { "Team unavailable." } }
            }
        }
    }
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
