use crate::{
    components::{
        avatar::{Avatar, AvatarFallback, AvatarImage, AvatarShape},
        badge::{Badge, BadgeVariant},
        button::{Button, ButtonVariant},
        scroll_area::ScrollArea,
    },
    home::{EndGlyph, ReplyDot, Status, pip_name},
    routes::{LeadTab, Route},
};
use dioxus::prelude::*;
use dioxus_icons::lucide::{Dog, Terminal};
use dioxus_primitives::scroll_area::ScrollDirection;
use dogsled_core::app::{
    AgentKey,
    team::{MemberRole, MemberRow, Members},
};

#[component]
pub(super) fn MembersPanel(view: Members, target: AgentKey) -> Element {
    let count: usize = view.groups.iter().map(|group| group.rows.len()).sum();
    rsx! { section { class: "workers-panel", aria_label: "Lead team",
        header { class: "todo-panel-heading", h2 { "Team" } Badge { variant: BadgeVariant::Secondary, "{count}" } }
        ScrollArea { class: "console-scroll workers-list", direction: ScrollDirection::Vertical,
            if let Some(text) = view.notice { Status { "{text}" } }
            for group in view.groups {
                section { key: "{group.label}", class: "worker-group", aria_label: "{group.label}",
                    h3 { class: "worker-group-heading", "{group.label}" span { "{group.rows.len()}" } }
                    for row in group.rows {
                        Member { key: "{row.id}", current: row.address.as_ref() == Some(&target), state: group.label.clone(), row }
                    }
                }
            }
        }
    } }
}

#[component]
fn Member(row: MemberRow, current: bool, state: String) -> Element {
    let nav = use_navigator();
    let artwork = match row.role {
        MemberRole::Writer => Some(asset!("/assets/brand/momo-avatar-builder.webp")),
        MemberRole::Reviewer => Some(asset!("/assets/brand/kaya-avatar-reviewer.webp")),
        MemberRole::Worker | MemberRole::Scout | MemberRole::Architect | MemberRole::Job => None,
    };
    let body = rsx! {
        Avatar { class: "worker-avatar", shape: AvatarShape::Rounded, aria_hidden: "true",
            if let Some(artwork) = artwork { AvatarImage { src: artwork.to_string(), alt: "" } }
            AvatarFallback {
                if row.role == MemberRole::Job { Terminal { size: 16, "aria-hidden": "true" } }
                else { Dog { size: 16, "aria-hidden": "true" } }
            }
        }
        span { class: "worker-name", "{row.name}" }
        span { class: "worker-title",
            if let Some(kind) = row.ending { EndGlyph { kind } }
            else { span { class: "team-pip", "data-pip": pip_name(row.pip), aria_hidden: "true" } }
            Badge { class: "worker-state", variant: BadgeVariant::Secondary, "{state}" }
            ReplyDot { unread: row.unread }
        }
        span { class: "worker-phase", "{row.kind}"
            if let Some(s) = row.seconds {
                if s < 60 { " · {s}s" } else { " · {s / 60}m {s % 60}s" }
            }
        }
        if let Some(branch) = row.branch { code { class: "worker-activity", "{branch}" } }
        if let Some(activity) = row.activity { span { class: "worker-activity", "{activity}" } }
    };
    rsx! {
        if let Some(key) = row.address {
            Button { class: "worker-row", variant: ButtonVariant::Ghost, r#type: "button", "data-state": state,
                aria_current: current.then_some("true"), onclick: move |_| { nav.push(Route::LeadPanel { host: key.host.clone(), pane: key.pane.clone(), tab: LeadTab::Chat }); }, {body} }
        } else { div { class: "worker-row", "data-state": state, {body} } }
    }
}
