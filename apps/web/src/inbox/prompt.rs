//! A blocked agent's terminal prompt, in Chat's place: its screen, keys and reply dock.
//! The core orders the keys and decides which ones the owner can send. Each key
//! reaches only the prompt's own host and pane.
use dioxus::prelude::*;

use dogsled_core::{
    app::{
        Event,
        inbox::{Event as InboxEvent, PromptView},
    },
    region::{Refresh, Submission},
};

use crate::components::{
    button::{Button, ButtonVariant},
    input::Input,
};
use crate::home::failure_text;
use crate::home::{Alert, Status, use_screen};
use crate::sled::Sledding;

/// The screen's keys that send a terminal key, as the console maps them.
fn screen_key(key: &Key) -> Option<&'static str> {
    match key {
        Key::Named(NamedKey::Escape) => Some("esc"),
        Key::Named(NamedKey::Enter) => Some("enter"),
        Key::Named(NamedKey::ArrowUp) => Some("up"),
        Key::Named(NamedKey::ArrowDown) => Some("down"),
        _ => None,
    }
}

#[component]
pub fn PromptPanel(prompt: PromptView, generation: u64) -> Element {
    let screen = use_screen();
    let target = prompt.target.clone();
    let key_busy = prompt.key_write == Submission::Pending;
    let reply_busy = prompt.reply_write == Submission::Pending;
    let disabled = !prompt.writable || key_busy || reply_busy;
    let send_key = {
        let target = target.clone();
        move |key: String| {
            screen.send(Event::Inbox(InboxEvent::SendKey {
                target: target.clone(),
                key,
                generation,
            }));
        }
    };
    let on_screen_key = send_key.clone();
    let edit_target = target.clone();
    let send_target = target.clone();
    let blank = prompt.reply.trim().is_empty();
    let error = failure_text(&prompt.key_write).or_else(|| failure_text(&prompt.reply_write));
    rsx! {
        section { class: "prompt-panel", aria_label: "Blocked agent",
            header { class: "ask-header prompt-header",
                div { class: "ask-heading",
                    h2 { "{prompt.title}" }
                    div { class: "ask-kinds",
                        span { class: "ask-kind", "Terminal prompt" }
                        span { class: "ask-waiting", "Needs you" }
                    }
                }
            }
            div { class: "prompt-body console-scroll", tabindex: "0", aria_label: "Terminal prompt",
                div { class: "prompt-measure",
                    match prompt.screen_refresh {
                        Refresh::Failed(error) => rsx! { super::ReadFailure { error, generation } },
                        Refresh::Refreshing => rsx! { Sledding { "Loading agent screen" } },
                        Refresh::Idle => rsx! {},
                    }
                    if let Some(note) = prompt.screen_note { Status { "{note}" } }
                    if let Some(text) = prompt.screen {
                        pre { tabindex: "0", aria_label: "Agent screen",
                            onkeydown: move |event: KeyboardEvent| {
                                if disabled || event.is_composing() { return; }
                                let Some(key) = screen_key(&event.key()) else { return };
                                event.prevent_default();
                                on_screen_key(key.to_owned());
                            },
                            "{text}"
                        }
                    }
                    div { class: "prompt-keys", role: "group", aria_label: "Prompt options and terminal keys",
                        for (index, key) in prompt.keys.iter().cloned().enumerate() {
                            Button { key: "{index}-{key.key}", variant: ButtonVariant::Outline, r#type: "button",
                                disabled: disabled || !key.allowed, aria_label: key.label.clone(),
                                onclick: {
                                    let send_key = send_key.clone();
                                    let value = key.key.clone();
                                    move |_| send_key(value.clone())
                                },
                                "{key.text}"
                            }
                        }
                    }
                }
            }
            form { class: "decision-bar prompt-composer", "data-frame-footer": "true",
                onsubmit: move |event: FormEvent| {
                    event.prevent_default();
                    if disabled || blank { return; }
                    screen.send(Event::Inbox(InboxEvent::SendReply { target: send_target.clone(), generation }));
                },
                if let Some(message) = error { Alert { "{message}" } }
                div { class: "decision-bar-row",
                    Input { class: "decision-field", r#type: "text", name: "reply", aria_label: "Reply to the prompt",
                        value: "{prompt.reply}", disabled,
                        oninput: move |event: FormEvent| {
                            screen.send(Event::Inbox(InboxEvent::EditReply { target: edit_target.clone(), text: event.value(), generation }));
                        },
                    }
                    Button { class: "send-button", r#type: "submit", disabled: disabled || blank, "Send reply" }
                }
            }
        }
    }
}
