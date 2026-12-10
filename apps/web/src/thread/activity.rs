use super::events::Body;
use crate::components::badge::{Badge, BadgeVariant};
use crate::home::{EndGlyph, TeamPips, use_screen};
use crate::sled::{SledTrack, SledWords};
use dioxus::prelude::*;
use dogsled_core::app::{AgentKey, home::Ending, thread::Delivery};

pub(super) fn elapsed(seconds: u64) -> String {
    if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}
pub(super) fn count(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
pub(super) fn ending(s: &str) -> Option<Ending> {
    match s {
        "ask" | "Question" => Some(Ending::Ask),
        "blocked" | "Blocked" => Some(Ending::Blocked),
        "waiting" | "Waiting" => Some(Ending::Waiting),
        "done" | "Done" => Some(Ending::Done),
        _ => None,
    }
}
#[component]
pub(crate) fn Activity(target: AgentKey, #[props(default)] card: bool) -> Element {
    let t = use_screen().thread;
    let Some(now) = t.generation(&target).and_then(|_| (t.now)()) else {
        return rsx! {};
    };
    let totals = t
        .header
        .read()
        .as_ref()
        .and_then(|h| h.completed.zip(h.todos));
    let phase = now.phase.as_deref().unwrap_or("—");
    let ended = now.ending.as_deref().and_then(ending);
    let waiting = now.detail == "Needs you" || matches!(ended, Some(Ending::Ask | Ending::Blocked));
    let working = !waiting && (now.detail == "Live" && phase != "Idle" || phase == "Working");
    let label = if waiting {
        "Needs you"
    } else {
        now.ending.as_deref().unwrap_or(phase)
    };
    rsx! {
        section { class: "conversation-activity", "data-now-card": card, aria_label: "Now",
            div { class: "activity-summary",
                if card { h2 { class: "detail-heading", "Now" } }
                if let Some(kind) = ended { EndGlyph { kind } }
                else if working { SledTrack {} }
                Badge { class: "lead-state activity-phase", variant: BadgeVariant::Secondary, "data-waiting": waiting, role: "status",
                    "{label}"
                }
            }
            div { class: "activity-what",
                if phase != label && phase != now.detail { p { class: "activity-detail", "{phase}" } }
                if now.detail != label {
                    p { class: "activity-detail", "{now.detail}" }
                }
                if let Some(step) = &now.step {
                    p { class: "activity-step", "{step}" }
                }
                if let Some((thoughts, calls)) = now.thoughts.zip(now.calls) {
                    p { class: "activity-counts",
                        "{count(thoughts, \"thought\", \"thoughts\")} · {count(calls, \"tool call\", \"tool calls\")}"
                    }
                }
            }
            TeamPips { pips: now.pips }
            if totals.is_some() || now.seconds.is_some() {
                div { class: "activity-clock",
                    if let Some((done, all)) = totals { span { "{done} of {all} todos" } }
                    if let Some(s) = now.seconds {
                        span { class: "activity-elapsed", "{elapsed(s)}"
                            if let Some(running) = now.running {
                                if running { " this turn" } else { " last turn" }
                            }
                        }
                    }
                }
            }
        }
    }
}
#[component]
pub(super) fn Edge() -> Element {
    let t = use_screen().thread;
    let edge = t.edge.read();
    let outbox = t.outbox.read();
    rsx! {
        if let Some(edge) = edge.as_ref() {
            div { class: "conversation-live-edge", aria_live: "off",
                if let Some(text) = &edge.reasoning {
                    article {
                        class: "conversation-thought conversation-live-thought",
                        aria_label: "Live thought",
                        Body { text: text.clone() }
                    }
                }
                for call in &edge.calls {
                    div { key: "{call.id}", class: "conversation-live-tool",
                        p { class: "conversation-meta", "Running · {call.name}" }
                        pre { class: "conversation-call",
                            "{call.call.as_deref().unwrap_or(&call.name)}"
                        }
                    }
                }
            }
        }
        for row in outbox.iter() {
            article {
                key: "outbox:{row.id}",
                class: "conversation-event conversation-owner conversation-pending",
                aria_label: "You",
                span { class: "conversation-time", aria_hidden: true }
                div { class: "conversation-body",
                    div { class: "conversation-meta",
                        strong { "You" }
                        span { class: "conversation-delivery", role: "status",
                            match row.delivery {
                                Delivery::Sending => rsx! { SledWords { "Sending" } },
                                Delivery::Queued => rsx! { "Queued" },
                                Delivery::Sent => rsx! { "Sent" },
                                Delivery::NotConfirmed => rsx! { "Not confirmed" },
                                Delivery::NotSent => rsx! { "Not sent" },
                            }
                        }
                    }
                    p { class: "conversation-pending-text", "{row.message}" }
                }
            }
        }
    }
}
