use crate::home::{RequestAlert, Status, error_view};
use dioxus::prelude::*;
use dogsled_core::app::{
    lead::{StartPhase, StartView},
    team::StartFailure,
};

pub(crate) fn phase_label(phase: &StartPhase) -> &'static str {
    match phase {
        StartPhase::Saving => "Saving",
        StartPhase::NotConfirmed => "Start not confirmed",
        StartPhase::Refused => "Start refused",
        StartPhase::Accepted | StartPhase::Dispatching => "Starting",
        StartPhase::Ready => "Ready",
        StartPhase::Failed(_) => "Start failed",
        StartPhase::Uncertain(_) => "Start uncertain",
    }
}

#[component]
pub(crate) fn Record(start: StartView) -> Element {
    let failure = match &start.phase {
        StartPhase::Failed(e) | StartPhase::Uncertain(Some(e)) => Some(error_view(e)),
        _ => start.failure.as_ref().map(|f| match f {
            StartFailure::Common(e) => error_view(e),
            StartFailure::KeyConflict(v) | StartFailure::NotAccepted(v) => v,
        }),
    };
    rsx! {
        article { class: "conversation-event conversation-owner conversation-pending", aria_label: "You", title: start.status.clone(),
            div { class: "conversation-body",
                div { class: "conversation-meta", strong { "You" } span { class: "conversation-delivery", "{phase_label(&start.phase)}" } }
                if !start.prompt.trim().is_empty() { p { class: "conversation-pending-text", "{start.prompt}" } }
            }
        }
        Status { "{start.status}" }
        if let Some(phase) = start.launch_phase.as_deref().filter(|_| start.phase != StartPhase::Ready) { p { "Launch phase: {phase}" } }
        if let Some(pane) = &start.pane { p { "Pane: {pane}" } }
        if let Some(view) = failure { RequestAlert { view: view.clone() } }
    }
}
