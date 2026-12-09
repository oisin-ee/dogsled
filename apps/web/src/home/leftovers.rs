//! The bar's error dropdown: branches with commits and no lead. It shows only when the
//! core sends a list or its gap. The core decides each row, its Drop and its status.
use dioxus::prelude::*;
use dioxus_icons::lucide::TriangleAlert;
use dioxus_primitives::ContentAlign;
use dogsled_core::app::{
    Event,
    team::{self, DropFailure, Leftover},
};

use super::{RequestAlert, Status, error_view, use_screen};
use crate::components::button::{Button, ButtonVariant};
use crate::components::popover::{PopoverContent, PopoverRoot, PopoverTrigger};
use crate::sled::Sledding;

#[component]
pub fn Leftovers() -> Element {
    let screen = use_screen();
    let mut open = use_signal(|| false);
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
        PopoverRoot { class: "frame-leftovers", open: Some(open()),
            on_open_change: move |next| open.set(next),
            PopoverTrigger { class: "frame-leftovers-button", aria_label: "{leftovers.label}",
                title: "{leftovers.label}", aria_expanded: open(),
                TriangleAlert { size: 16, "aria-hidden": "true" }
                if count > 0 { b { "{count}" } }
            }
            PopoverContent { class: "frame-leftovers-menu", align: ContentAlign::End,
                aria_label: "Leftover branches",
                p { class: "frame-leftovers-title", "{leftovers.label}" }
                if count > 0 { p { "These branches have commits and no lead." } }
                ul {
                    for row in leftovers.rows {
                        Row { key: "{row.instance}", row }
                    }
                }
                if let Some(text) = leftovers.unavailable { Status { "{text}" } }
            }
        }
    }
}

#[component]
fn Row(row: Leftover) -> Element {
    let screen = use_screen();
    let instance = row.instance;
    let failure = row.failure.as_ref().map(|f| match f {
        DropFailure::Common(e) => error_view(e).clone(),
        DropFailure::Conflict(v) => v.clone(),
    });
    rsx! {
        li { title: "{row.repository}",
            div { class: "frame-leftover-facts",
                code { "{row.branch}" }
                span { "{row.label} · {row.detail}" }
            }
            if row.can_drop {
                Button { variant: ButtonVariant::Outline, r#type: "button",
                    onclick: move |_| screen.send(Event::Team(team::Event::DropLeftover { instance })),
                    "Drop"
                }
            }
            if row.dropping {
                Sledding { "Dropping" }
            } else if let Some(text) = row.status {
                Status { "{text}" }
            }
            if let Some(view) = failure { RequestAlert { view } }
        }
    }
}
