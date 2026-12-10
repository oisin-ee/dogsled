//! The leads, grouped by repository, each with what it said last.
//! A row opens the lead's conversation.
use crate::components::progress::Progress;
use dioxus::prelude::*;
use dioxus_icons::lucide::{
    BellRing, CircleCheck, CirclePause, Folder, LoaderCircle, TriangleAlert, Users,
};

use dogsled_core::app::{
    AgentKey,
    home::{Ending, LeadRow, ListState, Notice, RepoSection, Unread},
};

use super::{Alert, AutoBadge, Status, TeamPips, UnreadDot};
use crate::components::sidebar::{
    SidebarGroup, SidebarGroupContent, SidebarGroupLabel, SidebarMenu, SidebarMenuButton,
    SidebarMenuButtonSize, SidebarMenuItem,
};
use crate::components::skeleton::Skeleton;
use crate::home::{Screen, use_screen};
use crate::routes::Route;

pub(crate) fn row_has_unread(row: &LeadRow) -> bool {
    row.reply
        .as_ref()
        .is_some_and(|reply| reply.unread == Unread::Unread)
}

#[component]
pub fn Leads(
    count: Option<u32>,
    state: ListState,
    notices: Vec<Notice>,
    repos: Vec<RepoSection>,
    #[props(default)] current: Option<Route>,
    #[props(default)] on_open: EventHandler<Route>,
    #[props(default)] unread_only: bool,
    #[props(default = true)] show_heading: bool,
) -> Element {
    let selected = selected_row(use_screen(), current.as_ref(), &repos);
    let count = count.map_or_else(|| "—".to_owned(), |count| count.to_string());
    rsx! {
        if show_heading { h2 { class: "sidebar-section", "Leads" span { "{count}" } } }
        for notice in notices {
            Alert { key: "{notice.text}", "{notice.text}" }
        }
        match state {
            ListState::Loading => rsx! { Skeleton { role: "status", aria_label: "Loading agents" } },
            ListState::Empty | ListState::Populated if unread_only && repos.is_empty() => rsx! { Status { "No unread replies" } },
            ListState::Empty => rsx! { Status { "No agents are running" } },
            ListState::Populated | ListState::Unavailable => rsx! {
                for repo in repos {
                    RepoGroup { key: "{repo.repository:?}:{repo.label}", repo, current: current.clone(), selected: selected.clone(), on_open }
                }
            },
        }
    }
}

fn selected_row(
    screen: Screen,
    current: Option<&Route>,
    repos: &[RepoSection],
) -> Option<AgentKey> {
    let target = crate::inbox::selection(current?, None)?;
    let mut rows = repos.iter().flat_map(|repo| &repo.rows);
    if rows.clone().any(|row| row.key == target) {
        return Some(target);
    }
    if screen.inbox.selection.read().as_ref() != Some(&target)
        || screen.team.status_only.read().is_some()
    {
        return None;
    }
    let owner = screen.team.owner.read();
    let address = owner.as_ref().filter(|o| !o.is_root)?.address.as_ref()?;
    rows.find(|row| !row.stale && row.key == *address)
        .map(|row| row.key.clone())
}

#[component]
fn RepoGroup(
    repo: RepoSection,
    current: Option<Route>,
    selected: Option<AgentKey>,
    on_open: EventHandler<Route>,
) -> Element {
    let title = repo.repository.as_deref().unwrap_or(&repo.label);
    let count = repo.starts.len() + repo.rows.len();
    rsx! {
        SidebarGroup {
            SidebarGroupLabel { class: "lead-repo-group", title: "{title}",
                if repo.repository.is_some() { Folder { size: 14, "aria-hidden": "true" } }
                span { "{repo.label}" } span { "{count}" } }
            SidebarGroupContent {
                SidebarMenu {
                    for start in repo.starts {
                        { let route = Route::Start { id: start.handle.to_string() };
                          let active = current.as_ref() == Some(&route);
                          rsx! { SidebarMenuItem { key: "{start.handle}",
                            SidebarMenuButton { is_active: active, "data-lead-row": true, title: start.title.clone(), aria_current: active.then_some("page"),
                                aria_label: format!("{}: {}", start.title, crate::lead::opening::phase_label(&start.phase)),
                                onclick: move |_| on_open.call(route.clone()),
                                crate::lead::opening::StartIcon { phase: start.phase.clone() }
                                span { class: "agent-title", "{start.title}" }
                            }
                          } } }
                    }
                    for row in repo.rows {
                        SidebarMenuItem { key: "{row.key.host}:{row.key.pane}",
                            LeadRowButton {
                                is_selected: selected.as_ref() == Some(&row.key),
                                row,
                                on_open,
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The approved row tile: one icon per state, with the state as its label.
fn state_icon(ending: Option<Ending>, running: bool) -> Element {
    let (kind, label) = match ending {
        Some(Ending::Ask) => ("ask", "Needs you"),
        Some(Ending::Blocked) => ("blocked", "Blocked"),
        Some(Ending::Waiting) => ("waiting", "Waiting on its workers"),
        Some(Ending::Done) => ("done", "Done"),
        None if running => ("running", "Working"),
        None => ("idle", "Idle"),
    };
    rsx! {
        span { class: "lead-row-icon", "data-kind": kind, role: "img", aria_label: label, title: label,
            match ending {
                Some(Ending::Ask) => rsx! { BellRing { size: 16, "aria-hidden": "true" } },
                Some(Ending::Blocked) => rsx! { TriangleAlert { size: 16, "aria-hidden": "true" } },
                Some(Ending::Waiting) => rsx! { Users { size: 16, "aria-hidden": "true" } },
                Some(Ending::Done) => rsx! { CircleCheck { size: 16, "aria-hidden": "true" } },
                None if running => rsx! { LoaderCircle { size: 16, "aria-hidden": "true" } },
                None => rsx! { CirclePause { size: 16, "aria-hidden": "true" } },
            }
        }
    }
}

#[component]
fn LeadRowButton(row: LeadRow, is_selected: bool, on_open: EventHandler<Route>) -> Element {
    let status = if row.running { "running" } else { "muted" };
    let route = Route::Lead {
        host: row.key.host.clone(),
        pane: row.key.pane.clone(),
    };
    let body = rsx! {
        span { class: "lead-row-tile", "data-status": status, {state_icon(row.ending, row.running)} }
        span { class: "lead-row-copy",
            span { class: "agent-label",
                span { class: "agent-title", "{row.title}" }
                if row.auto { AutoBadge {} }
                TeamPips { pips: row.pips.clone() }
            }
            span { class: "agent-now", "data-status": status, "{row.secondary}" }
        }
        if row_has_unread(&row) { UnreadDot { reply: row.reply.clone() } }
        else if let Some(progress) = row.progress.filter(|progress| progress.total > 0) {
            span { class: "lead-row-progress", title: "{progress.done}/{progress.total} todos",
                Progress { value: Some(f64::from(progress.done)), max: f64::from(progress.total),
                    aria_label: "{progress.done} of {progress.total} todos", style: "--todo-fraction: {f64::from(progress.done.min(progress.total)) / f64::from(progress.total)}turn" }
            }
        }
    };
    rsx! {
        SidebarMenuButton { is_active: is_selected, size: SidebarMenuButtonSize::Default, title: "{row.title}",
            "data-lead-row": true, "data-stale": row.stale,
            r#as: move |attributes: Vec<Attribute>| {
                let body = body.clone();
                let route = route.clone();
                rsx! {
                    button { r#type: "button", aria_current: is_selected.then_some("true"),
                        onclick: move |_| on_open.call(route.clone()),
                        ..attributes,
                        {body}
                    }
                }
            },
        }
    }
}
