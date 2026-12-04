//! The browser supplies entropy only for an explicit start. The core owns admission,
//! the request body, the start handle, and every branch in a drop receipt.
use crate::{
    components::{
        button::{Button, ButtonVariant},
        scroll_area::ScrollArea,
    },
    frame::BackLink,
    home::{Alert, Screen, Status, error_view, use_screen},
    routes::Route,
};
use dioxus::prelude::*;
use dioxus_primitives::scroll_area::ScrollDirection;
use dogsled_core::{
    app::{
        Event,
        team::{self, CardActions, DropFailure, DropProgress, StartFailure, StartPhase},
    },
    region::ViewError,
};

pub(super) fn submit_start(
    instance: u64,
    crypto: Option<web_sys::Crypto>,
    send: impl FnOnce(Event),
) -> Result<(), &'static str> {
    let unavailable = "Could not generate a lead request key.";
    let crypto = crypto.ok_or(unavailable)?;
    let mut bytes = [0; 16];
    crypto
        .get_random_values_with_u8_array(&mut bytes)
        .map_err(|_| unavailable)?;
    send(Event::Team(team::Event::HaveLeadLand {
        card_instance: instance,
        request_nonce: bytes.into(),
    }));
    Ok(())
}

/// A stale card cannot open an earlier handle. Dispatch projects the admitted
/// opening synchronously, before the shell executes the HTTP request.
fn start_card(screen: Screen, repo: &str, instance: u64) -> Result<Option<Route>, &'static str> {
    let current = || {
        let list = screen.regions.list.peek();
        let a = list
            .as_ref()?
            .decisions
            .iter()
            .find(|c| c.repository == repo)?
            .actions
            .as_ref()?;
        Some((a.instance, a.can_start, a.start))
    };
    let Some((id, true, before)) = current() else {
        return Ok(None);
    };
    if id != instance {
        return Ok(None);
    }
    let crypto = web_sys::window().and_then(|w| w.crypto().ok());
    submit_start(instance, crypto, |event| screen.send(event))?;
    Ok(current()
        .and_then(|(_, _, start)| start)
        .filter(|handle| Some(*handle) != before)
        .map(|handle| Route::Start {
            id: handle.to_string(),
        }))
}

#[component]
pub(crate) fn Actions(repository: String, actions: CardActions) -> Element {
    let screen = use_screen();
    let router = router();
    let mut error = use_signal(|| None);
    let card_instance = actions.instance;
    rsx! {
        Button { variant: ButtonVariant::Outline, r#type: "button", disabled: !actions.can_start,
            onclick: move |_| {
                if !matches!(router.current::<Route>(), Route::Home { .. }) { return; }
                match start_card(screen, &repository, card_instance) {
                    Ok(Some(route)) => { error.set(None); router.push(route); }
                    Ok(None) => error.set(None),
                    Err(text) => error.set(Some(text)),
                }
            }, "Have a lead land them"
        }
        if let Some(label) = actions.drop_label {
            Button { variant: ButtonVariant::Ghost, r#type: "button", disabled: !actions.can_drop,
                onclick: move |_| {
                    if matches!(router.current::<Route>(), Route::Home { .. }) {
                        error.set(None);
                        screen.send(Event::Team(team::Event::DropRecorded { card_instance }));
                    }
                }, "{label}" }
        }
        if let Some(text) = error() { Alert { "{text}" } }
        if let Some(text) = actions.status.filter(|s| actions.drop_progress.as_ref().is_none_or(|d| d.notice != *s)) { Status { "{text}" } }
        if let Some(progress) = actions.drop_progress { DropReceipt { progress } }
    }
}

#[component]
fn DropReceipt(progress: DropProgress) -> Element {
    let failure = progress.failure.as_ref().map(|f| match f {
        DropFailure::Common(e) => error_view(e),
        DropFailure::Conflict(v) => v,
    });
    rsx! { section { class: "drop-receipt", aria_label: "Branch drop: {progress.repository}",
        Status { "{progress.notice}" }
        if !progress.confirmed.is_empty() { p { "Dropped:" } ul { for name in progress.confirmed { li { "{name}" } } } }
        if let Some(name) = progress.branch { p { "Branch: {name}" } }
        if let Some(e) = failure { Failure { view: e.clone() } }
        if !progress.unattempted.is_empty() { p { "Not attempted:" } ul { for name in progress.unattempted { li { "{name}" } } } }
    } }
}

#[component]
fn Failure(view: ViewError) -> Element {
    rsx! { Alert { "{view.title}" if let Some(text) = view.description { " {text}" } } }
}

fn phase_label(phase: &StartPhase) -> &'static str {
    match phase {
        StartPhase::Saving => "Saving",
        StartPhase::NotConfirmed => "Start not confirmed",
        StartPhase::Refused => "Start refused",
        StartPhase::Accepted => "Accepted",
        StartPhase::Dispatching => "Starting",
        StartPhase::Ready => "Ready",
        StartPhase::Failed(_) => "Start failed",
        StartPhase::Uncertain(_) => "Start uncertain",
    }
}

#[component]
pub(crate) fn HomeProgress() -> Element {
    let team = use_screen().team;
    rsx! {
        for p in team.drops.read().iter() {
            article { key: "{p.repository}", class: "repository-decision", h3 { "Branch drop · {p.repository}" } DropReceipt { progress: p.clone() } }
        }
        for start in team.starts.read().iter() {
            Link { key: "{start.handle}", to: Route::Start { id: start.handle.to_string() }, "{start.title} · {phase_label(&start.phase)}" }
        }
    }
}

#[component]
pub(crate) fn StartView(id: String) -> Element {
    let start = use_screen().team.start;
    let handle = id.parse::<u64>().ok();
    let router = router();
    use_effect(use_reactive!(|id| {
        if router.current::<Route>() != (Route::Start { id: id.clone() }) {
            return;
        }
        if let Some(target) = start
            .read()
            .as_ref()
            .filter(|s| Some(s.handle) == id.parse().ok())
            .and_then(|s| s.bound.clone())
        {
            router.replace(Route::Lead {
                host: target.host,
                pane: target.pane,
            });
        }
    }));
    let read = start.read();
    let view = read.as_ref().filter(|s| Some(s.handle) == handle);
    let title = view.map_or("New lead", |s| s.title.as_str());
    rsx! { section { class: "lead-panel", aria_label: "Lead conversation", "data-start": id,
        header { class: "lead-header",
            BackLink { to: Route::home(), label: "Back to Home" }
            div { class: "lead-heading", h1 { "{title}" } }
        }
        div { class: "lead-chat",
            ScrollArea { class: "conversation-scroll", direction: ScrollDirection::Vertical,
                div { class: "conversation-turns", div { class: "conversation-column",
                    if let Some(s) = view {
                        article { class: "conversation-event conversation-owner conversation-pending", aria_label: "You",
                            span { class: "conversation-time", aria_hidden: "true" }
                            div { class: "conversation-body",
                                div { class: "conversation-meta", strong { "You" } span { class: "conversation-delivery", "{phase_label(&s.phase)}" } }
                                p { class: "conversation-pending-text", "{s.prompt}" }
                            }
                        }
                        Status { "{s.status}" }
                        if let Some(phase) = &s.launch_phase { p { "Launch phase: {phase}" } }
                        if let Some(pane) = &s.pane { p { "Pane: {pane}" } }
                        if let StartPhase::Failed(e) | StartPhase::Uncertain(Some(e)) = &s.phase {
                            Failure { view: error_view(e).clone() }
                        }
                        if let Some(failure) = &s.failure {
                            Failure { view: match failure { StartFailure::Common(e) => error_view(e), StartFailure::KeyConflict(v) => v }.clone() }
                        }
                    } else { Status { "Lead request unavailable." } }
                } }
            }
        }
    } }
}
