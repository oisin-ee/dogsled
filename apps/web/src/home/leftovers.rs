//! Leftover branches and their core-owned land and drop controls.
use dioxus::prelude::*;
use dioxus_icons::lucide::{ChevronRight, GitBranch};
use dogsled_core::app::{
    Event,
    team::{self, DropFailure, Leftover},
};

use super::{RequestAlert, Status, error_view, use_screen};
use crate::components::{
    alert_dialog::{
        AlertDialog, AlertDialogAction, AlertDialogActions, AlertDialogCancel,
        AlertDialogDescription, AlertDialogTitle,
    },
    badge::{Badge, BadgeVariant},
    button::{Button, ButtonVariant},
    card::Card,
};
use crate::{
    lead::{
        composer::request_nonce,
        opening::{StartIcon, failure_view},
    },
    sled::Sledding,
};

#[component]
pub fn Leftovers(phone: bool) -> Element {
    let screen = use_screen();
    let leftovers = screen
        .regions
        .bar
        .read()
        .as_ref()
        .and_then(|bar| bar.leftovers.clone());
    let Some(leftovers) = leftovers else {
        return rsx! {};
    };
    let count = leftovers.rows.len();
    rsx! {
        Card { class: "frame-fleet-card-body frame-leftovers",
            header { class: "frame-leftovers-title",
                h2 { "Leftover branches" }
                if count > 0 { Badge { variant: BadgeVariant::Outline, aria_label: "{leftovers.label}", "{count}" } }
            }
            if count > 0 {
                p { class: "frame-leftovers-description", "A branch with commits and no lead. Have a lead land it, or drop it." }
                ul {
                    for row in leftovers.rows { Row { key: "{row.instance}", row, phone } }
                }
            }
            if let Some(text) = leftovers.unavailable { Status { "{text}" } }
        }
    }
}

#[component]
fn Row(row: Leftover, phone: bool) -> Element {
    let screen = use_screen();
    let mut confirm = use_signal(|| false);
    let instance = row.instance;
    let can_drop = row.can_drop && !row.dropping;
    let can_land = row.land.enabled;
    let mut nonce_error = use_signal(|| None);
    let land = use_callback(move |()| {
        if !can_land {
            return;
        }
        match request_nonce(web_sys::window().and_then(|w| w.crypto().ok())) {
            Ok(request_nonce) => {
                nonce_error.set(None);
                confirm.set(false);
                screen.send(Event::Team(team::Event::LandLeftover {
                    instance,
                    request_nonce,
                }));
            }
            Err(error) => nonce_error.set(Some(error)),
        }
    });
    let failure = row.failure.as_ref().map(|f| match f {
        DropFailure::Common(e) => error_view(e).clone(),
        DropFailure::Conflict(v) => v.clone(),
    });
    let facts = rsx! {
        GitBranch { size: 16, "aria-hidden": "true" }
        span { class: "frame-leftover-facts",
            code { "{row.branch}" }
            span { title: "{row.repository}", "{row.label} · {row.detail}" }
        }
    };
    rsx! {
        li {
            div { class: "frame-leftover-row",
                if phone && (can_land || can_drop) {
                    Button { class: "frame-leftover-link", variant: ButtonVariant::Ghost, r#type: "button",
                        aria_haspopup: "dialog", onclick: move |_| confirm.set(true),
                        {facts}
                        ChevronRight { size: 16, "aria-hidden": "true" }
                    }
                } else {
                    div { class: "frame-leftover-summary", {facts} }
                    if !phone {
                        div { class: "frame-leftover-actions",
                            Button { variant: ButtonVariant::Outline, r#type: "button", disabled: !can_land,
                                onclick: move |_| land.call(()), "{row.land.label}" }
                            if can_drop {
                                Button { variant: ButtonVariant::Outline, r#type: "button", aria_haspopup: "dialog",
                                    aria_label: "Drop {row.branch}", onclick: move |_| confirm.set(true), "Drop" }
                            }
                        }
                    }
                }
            }
            if row.dropping {
                Sledding { "Dropping" }
            } else if let Some(text) = row.status {
                Status { "{text}" }
            }
            if let Some(view) = failure { RequestAlert { view } }
            if let Some(start) = &row.land.start {
                Status { StartIcon { phase: start.phase.clone() } " {start.status}" }
                if let Some(view) = failure_view(start) { RequestAlert { view: view.clone() } }
            }
            if !phone && let Some(error) = nonce_error() { super::Alert { "{error}" } }
            AlertDialog { "data-part": "leftover-confirm", open: Some(confirm()), on_open_change: move |open| confirm.set(open),
                AlertDialogTitle { if phone { "{row.branch}" } else { "Drop {row.branch}?" } }
                AlertDialogDescription { "{row.label} · {row.repository}."
                    if can_drop { " Dropping deletes this branch and the commits on it. You cannot undo this." }
                }
                if phone && let Some(error) = nonce_error() { super::Alert { "{error}" } }
                AlertDialogActions {
                    AlertDialogCancel { "Cancel" }
                    if phone && can_land {
                        Button { variant: ButtonVariant::Outline, r#type: "button", onclick: move |_| land.call(()), "{row.land.label}" }
                    }
                    if can_drop {
                        AlertDialogAction { "data-part": "leftover-drop",
                            on_click: move |_| screen.send(Event::Team(team::Event::DropLeftover { instance })),
                            "Drop"
                        }
                    }
                }
            }
        }
    }
}
