//! The browser supplies entropy only for an explicit start. The core owns admission,
//! the request body, the start handle, and every branch in a drop receipt.
use crate::{
    components::button::{Button, ButtonVariant},
    home::{Alert, RequestAlert, Status, error_view, use_screen},
    routes::Route,
    sled::{SledWords, Sledding},
};
use crate::{components::scroll_area::ScrollArea, frame::BackLink};
use dioxus::prelude::*;
use dioxus_primitives::scroll_area::ScrollDirection;
use dogsled_core::app::{
    Event,
    team::{self, CardActions, DropFailure, DropProgress, DropStatus},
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

#[component]
pub(crate) fn Actions(actions: CardActions) -> Element {
    let screen = use_screen();
    let router = router();
    let mut error = use_signal(|| None);
    let card_instance = actions.instance;
    rsx! {
        Button { variant: ButtonVariant::Outline, r#type: "button", disabled: !actions.can_start,
            onclick: move |_| {
                if !matches!(router.current::<Route>(), Route::Home { .. }) { return; }
                let crypto = web_sys::window().and_then(|w| w.crypto().ok());
                error.set(submit_start(card_instance, crypto, |event| screen.send(event)).err());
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
        if let Some(text) = actions.status.filter(|s| actions.drop_progress.as_ref().is_none_or(|d| d.notice != *s)) {
            if actions.busy { Sledding { "{text}" } } else { Status { "{text}" } }
        }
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
        if progress.status == DropStatus::Dropping { Sledding { "{progress.notice}" } } else { Status { "{progress.notice}" } }
        if !progress.confirmed.is_empty() { p { "Dropped:" } ul { for name in progress.confirmed { li { "{name}" } } } }
        if let Some(name) = progress.branch { p { "Branch: {name}" } }
        if let Some(e) = failure { RequestAlert { view: e.clone() } }
        if !progress.unattempted.is_empty() { p { "Not attempted:" } ul { for name in progress.unattempted { li { "{name}" } } } }
    } }
}

#[component]
pub(crate) fn HomeProgress() -> Element {
    let team = use_screen().team;
    rsx! {
        for p in team.drops.read().iter() {
            article { key: "{p.repository}", class: "repository-decision", h3 { "Branch drop · {p.repository}" } DropReceipt { progress: p.clone() } }
        }
    }
}

#[component]
pub(crate) fn StartView(id: String) -> Element {
    let start = use_screen().lead.opening;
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
                        crate::lead::opening::Record { start: s.clone() }
                    } else { Status { "Lead request unavailable." } }
                } }
            }
        }
    } }
}
