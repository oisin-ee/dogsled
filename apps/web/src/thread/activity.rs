use super::events::Body;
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
pub(crate) fn Activity(target: AgentKey) -> Element {
    let t = use_screen().thread;
    let Some(now) = t.generation(&target).and_then(|_| (t.now)()) else {
        return rsx! {};
    };
    let phase = now
        .ending
        .as_deref()
        .or(now.phase.as_deref())
        .unwrap_or("—");
    let state = match (phase, now.detail.as_str()) {
        (_, "Needs you") => "blocked",
        ("Disconnected", _) => "disconnected",
        ("Idle", _) => "idle",
        (_, "Live") | ("Working", _) => "working",
        _ => "",
    };
    rsx! {
        div { class: "conversation-activity", "data-state": state,
            if let Some(kind) = now.ending.as_deref().and_then(ending) {
                EndGlyph { kind }
            } else if state == "working" {
                SledTrack {}
            } else {
                span { class: "activity-dot", aria_hidden: true }
            }
            div { class: "activity-what",
                p {
                    class: "activity-phase",
                    role: "status",
                    aria_live: "polite",
                    "{phase}"
                }
                TeamPips { pips: now.pips }
                if let Some(step) = &now.step {
                    p { class: "activity-step", "{step}" }
                }
                if let Some((thoughts, calls)) = now.thoughts.zip(now.calls) {
                    p { class: "activity-counts",
                        "{count(thoughts, \"thought\", \"thoughts\")} · {count(calls, \"tool call\", \"tool calls\")}"
                    }
                }
            }
            div { class: "activity-clock",
                if let Some((s, running)) = now.seconds.zip(now.running) {
                    p { class: "activity-elapsed", "data-running": running, "{elapsed(s)}" }
                    p { class: "activity-detail",
                        if running {
                            "this turn"
                        } else {
                            "last turn"
                        }
                    }
                } else {
                    p { class: "activity-detail", "{now.detail}" }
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
