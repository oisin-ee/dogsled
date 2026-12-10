use crate::sled::SledTrack;
use crate::{
    components::button::{Button, ButtonVariant},
    home::{Alert, RequestAlert, error_view, use_screen},
    routes::Route,
};
use dioxus::prelude::*;
use dioxus_icons::lucide::{CircleCheck, TriangleAlert};
use dioxus_primitives::toast::{ToastOptions, use_toast};
use dogsled_core::app::{
    Event,
    lead::{self, StartPhase, StartView},
    team::StartFailure,
};
use dogsled_core::region::ViewError;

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
pub(crate) fn StartIcon(phase: StartPhase) -> Element {
    match phase {
        StartPhase::Saving | StartPhase::Accepted | StartPhase::Dispatching => {
            rsx! { SledTrack {} }
        }
        StartPhase::Ready => {
            rsx! { CircleCheck { class: "start-ready", size: 14, "aria-hidden": "true" } }
        }
        StartPhase::NotConfirmed
        | StartPhase::Refused
        | StartPhase::Failed(_)
        | StartPhase::Uncertain(_) => {
            rsx! { TriangleAlert { class: "start-warning", size: 14, "aria-hidden": "true" } }
        }
    }
}

#[component]
pub(crate) fn ReadyToasts() -> Element {
    let screen = use_screen();
    let toast = use_toast();
    use_effect(move || {
        let ready = (screen.lead.ready)();
        if ready.is_empty() {
            return;
        }
        let Some(identity) = *screen.lead.identity.peek() else {
            return;
        };
        let handles = ready
            .into_iter()
            .map(|lead| {
                toast.success(
                    "Lead ready".to_owned(),
                    ToastOptions::new().description(lead.title),
                );
                lead.handle
            })
            .collect();
        screen.send(Event::Lead(lead::Event::ReadyNotified {
            identity,
            handles,
        }));
    });
    rsx! {}
}

pub(crate) fn failure_view(start: &StartView) -> Option<&ViewError> {
    match &start.phase {
        StartPhase::Failed(e) | StartPhase::Uncertain(Some(e)) => Some(error_view(e)),
        _ => start.failure.as_ref().map(|f| match f {
            StartFailure::Common(e) => error_view(e),
            StartFailure::KeyConflict(v) | StartFailure::NotAccepted(v) => v,
        }),
    }
}

#[component]
pub(crate) fn Record(start: StartView) -> Element {
    let screen = use_screen();
    let navigator = use_navigator();
    let identity = (screen.lead.identity)();
    let failure = failure_view(&start);
    rsx! {
        article { class: "conversation-event conversation-owner conversation-pending", aria_label: "You",
            div { class: "conversation-body",
                div { class: "conversation-meta", strong { "You" } span { class: "conversation-delivery", role: "img", aria_label: phase_label(&start.phase), StartIcon { phase: start.phase.clone() } } }
                if !start.prompt.trim().is_empty() { p { class: "conversation-pending-text", "{start.prompt}" } }
            }
        }
        if matches!(start.phase, StartPhase::Uncertain(_)) { Alert { "{start.status}" } }
        if let Some(view) = failure { RequestAlert { view: view.clone() } }
        if matches!(start.phase, StartPhase::Failed(_) | StartPhase::Uncertain(_)) && let Some(pane) = &start.pane { p { "Pane: {pane}" } }
        if start.can_restore && let Some(identity) = identity {
            Button { variant: ButtonVariant::Outline, r#type: "button", onclick: move |_| {
                screen.send(Event::Lead(lead::Event::RestoreDraft { identity, handle: start.handle }));
                if *screen.lead.identity.peek() == Some(identity) && screen.lead.opening.peek().as_ref().is_some_and(|s| s.handle == start.handle && !s.can_restore) {
                    navigator.push(Route::New {});
                }
            }, "Edit in new draft" }
        }
    }
}
