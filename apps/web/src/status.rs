//! The shared rendering of request states and failures.
use dioxus::prelude::*;

use dogsled_core::{
    Event,
    region::{Refresh, RequestError, Submission, ViewError},
};

use crate::shell::Shell;

#[component]
pub fn ViewErrorDisplay(error: ViewError) -> Element {
    let shell = use_context::<Shell>();
    rsx! {
        div { class: "text-error", role: "alert",
            p {
                strong { "{error.title}" }
            }
            if let Some(description) = &error.description {
                p { "{description}" }
            }
            {
                error
                    .actions
                    .iter()
                    .map(|action| {
                        let shell = shell.clone();
                        let recovery = action.recovery.clone();
                        rsx! {
                            button {
                                key: "{action.label}",
                                class: "me-(--spacing-small) my-(--spacing-small)",
                                r#type: "button",
                                onclick: move |_| shell.dispatch(Event::Recover(recovery.clone())),
                                "{action.label}"
                            }
                        }
                    })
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
pub fn RefreshNotice(refresh: Refresh) -> Element {
    match refresh {
        Refresh::Idle => rsx! {},
        Refresh::Refreshing => rsx! {
            p { role: "status", "Refreshing…" }
        },
        Refresh::Failed(error) => rsx! {
            RegionError { error }
        },
    }
}

#[component]
pub fn SubmissionStatus(submission: Submission) -> Element {
    match submission {
        Submission::Idle => rsx! {},
        Submission::Pending => rsx! {
            p { role: "status", "Submitting…" }
        },
        Submission::Failed(error) => rsx! {
            RegionError { error }
        },
    }
}
