//! Fleet capacity and details for the one host the core is observing.
use dioxus::prelude::*;
use dioxus_icons::lucide::Server;
use dogsled_core::app::{
    Event as AppEvent,
    home::{CheckState, Event as HomeEvent, HostCheck, HostDetails, HostMeter, HostStatus},
};

use super::{error_view, use_screen};
use crate::components::{
    button::{Button, ButtonVariant},
    card::Card,
    progress::Progress,
    sheet::{Sheet, SheetContentClose, SheetHeader, SheetTitle},
};
use crate::sled::SledWords;

pub fn state_label(status: HostStatus) -> &'static str {
    match status {
        HostStatus::Live => "Live",
        HostStatus::Delayed => "Updates delayed",
        HostStatus::Paused => "Live updates paused",
    }
}

/// The compact reading in the frame's read-only Fleet synopsis.
pub fn value(meter: &HostMeter) -> String {
    meter
        .reading
        .as_ref()
        .map_or_else(|| "—".to_owned(), |reading| reading.value.clone())
}

#[component]
pub fn HostCards() -> Element {
    let screen = use_screen();
    let hosts = (screen.regions.hosts)();
    rsx! {
        section { class: "frame-fleet-hosts", aria_label: "Host load",
            for meter in hosts {
                HostCard { key: "{meter.id}", meter }
            }
        }
    }
}

#[component]
pub(super) fn HostCard(meter: HostMeter) -> Element {
    let screen = use_screen();
    let phone = try_use_context::<crate::frame::ConsoleWidth>()
        .is_some_and(|width| width.0() < crate::frame::PHONE);
    let mut open_host = screen.open_host;
    let expanded = open_host.read().as_deref() == Some(meter.id.as_str());
    let details = if expanded {
        (screen.regions.details)().filter(|d| d.id == meter.id)
    } else {
        None
    };
    let id = meter.id.clone();
    let facts = meter.facts.as_ref();
    let counts = facts.and_then(|f| f.counts_label.as_deref());
    let resources = facts.and_then(|f| f.resources_label.as_deref());
    let sampled = facts.and_then(|f| f.sampled.as_deref());
    let state = state_label(meter.status);
    let load = meter.reading.as_ref().map(|reading| reading.percent);
    let accessible = match (meter.status, load) {
        (_, None) => format!("{} CPU load unknown · {state}", meter.label),
        (HostStatus::Live, Some(_)) => format!("{} CPU load", meter.label),
        (_, Some(_)) => format!("{} last known CPU load · {state}", meter.label),
    };
    rsx! {
        Card { class: "frame-fleet-card-body frame-host", "data-stale": meter.status != HostStatus::Live, "data-host-tap": phone,
            header { class: "host-heading",
                div { class: "host-identity",
                    h2 { Server { size: 16, "aria-hidden": "true" } "{meter.label}" }
                    if !phone && let Some(counts) = counts { p { class: "host-facts", "{counts}" } }
                }
                p { class: "host-value",
                    if let Some(reading) = &meter.reading { "{reading.busy:.0} of {reading.cores} cores" }
                    else { "—" }
                }
            }
            Progress { value: load, max: 100.0, aria_label: accessible }
            if !expanded && meter.status != HostStatus::Live { p { class: "host-state", "{state}" } }
            if !phone && let Some(resources) = resources { p { class: "host-facts", "{resources}" } }
            div { class: "host-actions",
                if phone && let Some(sampled) = sampled { span { class: "host-facts", "Sampled {sampled.to_lowercase()}" } }
                if let Some(check) = meter.check { CheckNow { id: meter.id.clone(), check } }
                Button { class: "host-details-trigger", variant: ButtonVariant::Outline, r#type: "button", aria_expanded: expanded,
                    aria_haspopup: phone.then_some("dialog"),
                    aria_label: "Details for {meter.label}", onclick: move |_| open_host.set((!expanded).then(|| id.clone())),
                    "Details"
                }
            }
            if expanded {
                if phone {
                    Sheet { class: "fleet-host-sheet", "data-side": "bottom", open: true, is_modal: true,
                        on_open_change: move |open: bool| if !open { open_host.set(None); },
                        SheetHeader { SheetTitle { "{meter.label}" } SheetContentClose { aria_label: "Close host details" } }
                        div { class: "frame-host-details", DetailsBody { status: meter.status, details } }
                    }
                } else { div { class: "frame-host-details", DetailsBody { status: meter.status, details, check_on_card: true } } }
            }
        }
    }
}

/// The core owns freshness, check eligibility, and check feedback.
#[component]
pub(super) fn DetailsBody(
    status: HostStatus,
    details: Option<HostDetails>,
    #[props(default)] check_on_card: bool,
) -> Element {
    let Some(info) = details else {
        return rsx! { p { class: "host-state", "{state_label(status)}" } };
    };
    rsx! {
        p { class: "host-state", "{info.state}" }
        if info.sampled.is_some() || info.next_check.is_some() {
            dl {
                if let Some(age) = &info.sampled { dt { "Last update" } dd { "{age}" } }
                if let Some(next) = &info.next_check { dt { "Next check" } dd { "{next}" } }
            }
        }
        if let Some(warning) = &info.stale_warning { p { "{warning}" } }
        for (index, detail) in info.details.iter().enumerate() {
            p { key: "{index}", "{detail}" }
        }
        if !check_on_card && let Some(check) = info.check { CheckNow { id: info.id, check } }
    }
}

#[component]
fn CheckNow(id: String, check: HostCheck) -> Element {
    let screen = use_screen();
    rsx! {
        Button { class: "host-check", variant: ButtonVariant::Outline, r#type: "button",
            disabled: !check.enabled || check.state == CheckState::Requesting,
            onclick: move |_| screen.send(AppEvent::Home(HomeEvent::CheckHost { id: id.clone() })),
            if check.state == CheckState::Requesting { SledWords { "Requesting" } } else { "Check now" }
        }
        match check.state {
            CheckState::Requested => rsx! { p { class: "host-check-feedback", role: "status", "Check requested." } },
            CheckState::Failed(error) => {
                let view = error_view(&error);
                rsx! { p { class: "host-check-feedback", role: "alert",
                    "{view.title}" if let Some(description) = &view.description { ": {description}" }
                } }
            }
            CheckState::Idle | CheckState::Requesting => rsx! {},
        }
    }
}
