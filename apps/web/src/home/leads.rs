//! The leads, grouped by repository, each with what it said last (`web/src/board.rs`
//! `RepoGroup` and `NavigationAgent`). A row opens the lead's conversation.
use dioxus::prelude::*;

use dogsled_core::app::home::{LeadRow, ListState, Notice, RepoSection};

use super::{Alert, AutoBadge, EndGlyph, Status, TeamPips, UnreadDot};
use crate::components::sidebar::{
    SidebarGroup, SidebarGroupContent, SidebarGroupLabel, SidebarMenu, SidebarMenuButton,
    SidebarMenuButtonSize, SidebarMenuItem,
};
use crate::components::skeleton::Skeleton;
use crate::home::needs::route_agent;
use crate::routes::Route;

#[component]
pub fn Leads(
    count: Option<u32>,
    state: ListState,
    notices: Vec<Notice>,
    repos: Vec<RepoSection>,
    #[props(default)] current: Option<Route>,
    #[props(default)] on_open: EventHandler<Route>,
) -> Element {
    let count = count.map_or_else(|| "—".to_owned(), |count| count.to_string());
    rsx! {
        h2 { class: "sidebar-section", "Leads" span { "{count}" } }
        for notice in notices {
            Alert { key: "{notice.text}", "{notice.text}" }
        }
        match state {
            ListState::Loading => rsx! { Skeleton { role: "status", aria_label: "Loading agents" } },
            ListState::Empty => rsx! { Status { "No agents are running" } },
            ListState::Populated | ListState::Unavailable => rsx! {
                for repo in repos {
                    RepoGroup { key: "{repo.repository:?}", repo, current: current.clone(), on_open }
                }
            },
        }
    }
}

#[component]
fn RepoGroup(repo: RepoSection, current: Option<Route>, on_open: EventHandler<Route>) -> Element {
    let title = repo
        .repository
        .clone()
        .unwrap_or_else(|| "Leads without a repository".to_owned());
    let count = repo.starts.len() + repo.rows.len();
    let shown = current
        .as_ref()
        .and_then(route_agent)
        .map(|(host, pane)| (host.to_owned(), pane.to_owned()));
    rsx! {
        SidebarGroup {
            SidebarGroupLabel { title: "{title}", span { "{repo.label}" } span { "{count}" } }
            SidebarGroupContent {
                SidebarMenu {
                    for start in repo.starts {
                        { let route = Route::Start { id: start.handle.to_string() };
                          let active = current.as_ref() == Some(&route);
                          rsx! { SidebarMenuItem { key: "{start.handle}",
                            SidebarMenuButton { is_active: active, title: start.title.clone(), aria_current: active.then_some("page"),
                                onclick: move |_| on_open.call(route.clone()),
                                span { class: "agent-title", "{start.title}" }
                                span { class: "agent-now", "{crate::lead::opening::phase_label(&start.phase)}" }
                            }
                          } } }
                    }
                    for row in repo.rows {
                        SidebarMenuItem { key: "{row.key.host}:{row.key.pane}",
                            LeadRowButton {
                                is_selected: shown.as_ref().is_some_and(|(host, pane)| *host == row.key.host && *pane == row.key.pane),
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

#[component]
fn LeadRowButton(row: LeadRow, is_selected: bool, on_open: EventHandler<Route>) -> Element {
    let status = if row.running { "running" } else { "muted" };
    let route = Route::Lead {
        host: row.key.host.clone(),
        pane: row.key.pane.clone(),
    };
    let body = rsx! {
        if let Some(kind) = row.ending { EndGlyph { kind } }
        else { span { class: "agent-dot", "data-status": status, aria_hidden: "true" } }
        span { class: "agent-label",
            span { class: "agent-title", "{row.title}" }
            if row.auto { AutoBadge {} }
            TeamPips { pips: row.pips.clone() }
        }
        span { class: "agent-now", "data-status": status, "{row.secondary}" }
        if let Some(progress) = row.progress { small { "{progress.done}/{progress.total}" } }
        UnreadDot { reply: row.reply.clone() }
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
