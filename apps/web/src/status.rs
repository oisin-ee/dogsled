//! The shared rendering of request states and failures. Every title, description and
//! action comes from the core; an action dispatches its typed recovery.
use dioxus::prelude::*;

use dogsled_core::{
    app::{BoardRegion, Event},
    region::{RequestError, Submission, ViewError},
};

use dogsled_web::components::button::{Button, ButtonVariant};

use crate::shell::Shell;
use crate::sign_in::EntranceCard;

#[component]
pub fn ViewErrorDisplay(error: ViewError) -> Element {
    let shell = use_context::<Shell>();
    rsx! {
        div { class: "grid gap-2", role: "alert",
            p { class: "text-error",
                strong { "{error.title}" }
            }
            if let Some(description) = &error.description {
                p { "{description}" }
            }
            if !error.actions.is_empty() {
                div { class: "flex flex-wrap gap-2",
                    for action in error.actions.iter() {
                        Button {
                            key: "{action.label}",
                            variant: ButtonVariant::Secondary,
                            r#type: "button",
                            onclick: {
                                let shell = shell.clone();
                                let recovery = action.recovery.clone();
                                move |_| shell.dispatch(Event::Recover(recovery.clone()))
                            },
                            "{action.label}"
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn RegionError(error: RequestError) -> Element {
    match error {
        RequestError::NotFound { view } => rsx! {
            section { aria_label: "Not found",
                ViewErrorDisplay { error: view }
            }
        },
        RequestError::Offline { view } => rsx! {
            aside { aria_label: "Connection failed",
                ViewErrorDisplay { error: view }
            }
        },
        RequestError::SignedOut { view, .. }
        | RequestError::Denied { view, .. }
        | RequestError::BadInput { view, .. }
        | RequestError::RateLimited { view, .. }
        | RequestError::Unavailable { view, .. }
        | RequestError::InvalidReply { view } => rsx! {
            ViewErrorDisplay { error: view }
        },
    }
}

#[component]
pub fn SubmissionStatus(submission: Submission) -> Element {
    match submission {
        Submission::Idle | Submission::Pending => rsx! {},
        Submission::Failed(error) => rsx! {
            RegionError { error }
        },
    }
}

/// The entrance while the core restores the session or reads the board the first time.
#[component]
pub fn Checking() -> Element {
    rsx! {
        EntranceCard {
            p { class: "text-text-muted", role: "status", "Loading…" }
        }
    }
}

/// The first board read failed without an answer about access: the core's error and
/// its retry.
#[component]
pub fn Unavailable() -> Element {
    let board = use_context::<Shell>().regions().board;
    rsx! {
        EntranceCard {
            if let BoardRegion::Failed(error) = board() {
                RegionError { error }
            }
        }
    }
}
