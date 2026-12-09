//! One CPU meter per host, and the open host's details with "Check now".
//! A wide window opens the details in a popover under the bar. A phone opens them
//! inside the Hosts sheet.
use dioxus::prelude::*;

use dogsled_core::app::{
    Event as AppEvent,
    home::{CheckState, Event as HomeEvent, HostDetails, HostMeter, HostStatus},
};

use super::{error_view, use_screen};
use crate::components::button::{Button, ButtonVariant};
use crate::components::progress::Progress;
use crate::sled::SledWords;

/// The meter's state, as its details say it.
pub fn state_label(status: HostStatus) -> &'static str {
    match status {
        HostStatus::Live => "Live",
        HostStatus::Delayed => "Updates delayed",
        HostStatus::Paused => "Live updates paused",
    }
}

/// The meter's text: the rounded busy cores over the cores, or `—` when unknown.
pub fn value(meter: &HostMeter) -> String {
    meter
        .reading
        .as_ref()
        .map_or_else(|| "—".to_owned(), |reading| reading.value.clone())
}

/// What the meter says to a screen reader.
pub fn accessible(meter: &HostMeter) -> String {
    let label = &meter.label;
    let state = state_label(meter.status);
    let value = value(meter);
    match (meter.status, &meter.reading) {
        (_, None) => format!("{label}, {state}, CPU unknown. Host details"),
        (HostStatus::Delayed | HostStatus::Paused, Some(_)) => {
            format!("{label}, {state}, last known CPU {value}. Host details")
        }
        (HostStatus::Live, Some(_)) => format!("{label}, CPU {value}. Host details"),
    }
}

/// The ID of a meter's popover.
fn popover_id(id: &str) -> String {
    let encoded: String = form_urlencoded::byte_serialize(id.as_bytes()).collect();
    format!("host-details-{encoded}")
}

/// The meters of the wide bar. Each opens its host's details in a popover.
#[component]
pub fn HostMeters() -> Element {
    let screen = use_screen();
    let hosts = screen.regions.hosts.read().clone();
    rsx! {
        div { class: "console-hosts", aria_label: "Host load",
            for meter in hosts {
                HostPopover { key: "{meter.id}", meter }
            }
        }
    }
}

#[component]
fn HostPopover(meter: HostMeter) -> Element {
    let screen = use_screen();
    let mut open_host = screen.open_host;
    let target = popover_id(&meter.id);
    let id = meter.id.clone();
    let details = screen
        .regions
        .details
        .read()
        .clone()
        .filter(|details| details.id == meter.id);
    let label = format!("{} host details", meter.label);
    rsx! {
        Meter { meter: meter.clone(), popover: Some(target.clone()) }
        section { id: target, class: "host-details", "popover": "auto", role: "dialog",
            aria_label: label,
            ontoggle: move |event: Event<ToggleData>| {
                let open = event
                    .data()
                    .downcast::<web_sys::Event>()
                    .and_then(|event| js_sys::Reflect::get(event.as_ref(), &"newState".into()).ok())
                    .and_then(|state| state.as_string())
                    .is_some_and(|state| state == "open");
                if open {
                    open_host.set(Some(id.clone()));
                } else if open_host.peek().as_deref() == Some(id.as_str()) {
                    open_host.set(None);
                }
            },
            DetailsBody { meter, details }
        }
    }
}

/// A host's meter: its label, the CPU fill and the reading. A delayed or paused host
/// draws the striped, last-known meter.
#[component]
pub fn Meter(
    meter: HostMeter,
    #[props(default)] popover: Option<String>,
    #[props(default)] expanded: Option<bool>,
    #[props(default)] onclick: Option<EventHandler<MouseEvent>>,
) -> Element {
    let accessible = accessible(&meter);
    let value = value(&meter);
    let load = meter
        .reading
        .as_ref()
        .map_or(0.0, |reading| reading.percent);
    let stale = meter.status != HostStatus::Live;
    rsx! {
        Button { class: "console-host", variant: ButtonVariant::Ghost, r#type: "button",
            "popovertarget": popover, aria_haspopup: "dialog", aria_expanded: expanded,
            aria_label: "{accessible}", title: "{accessible}", "data-stale": stale.to_string(),
            onclick: move |event| {
                if let Some(onclick) = &onclick {
                    onclick.call(event);
                }
            },
            span { class: "host-label", "{meter.label}" }
            Progress { value: Some(load), max: 100.0, aria_label: "{meter.label} CPU load" }
            span { class: "host-value", "{value}" }
        }
    }
}

/// The details of one host: its state, the age of its sample, the next check, the
/// reason and diagnostics, and "Check now" for a peer.
#[component]
pub fn DetailsBody(meter: HostMeter, details: Option<HostDetails>) -> Element {
    let screen = use_screen();
    let state = details.as_ref().map_or_else(
        || state_label(meter.status).to_owned(),
        |details| details.state.clone(),
    );
    let Some(info) = details else {
        return rsx! {
            header { strong { "{meter.label}" } span { "{state}" } }
        };
    };
    let id = info.id.clone();
    rsx! {
        header { strong { "{meter.label}" } span { "{state}" } }
        dl {
            if let Some(age) = &info.sampled { dt { "Last update" } dd { "{age}" } }
            if let Some(next) = &info.next_check { dt { "Next check" } dd { "{next}" } }
        }
        if let Some(warning) = &info.stale_warning { p { "{warning}" } }
        if !info.details.is_empty() {
            details { summary { "Details" }
                for (index, detail) in info.details.iter().enumerate() {
                    p { key: "{index}", "{detail}" }
                }
            }
        }
        if let Some(check) = info.check {
            Button { variant: ButtonVariant::Outline, r#type: "button",
                disabled: !check.enabled || check.state == CheckState::Requesting,
                onclick: move |_| screen.send(AppEvent::Home(HomeEvent::CheckHost { id: id.clone() })),
                if check.state == CheckState::Requesting { SledWords { "Requesting" } } else { "Check now" }
            }
            match check.state {
                CheckState::Requested => rsx! { p { role: "status", "Check requested." } },
                CheckState::Failed(error) => {
                    let view = error_view(&error);
                    let text = view.description.as_ref().map_or_else(
                        || view.title.clone(),
                        |description| format!("{}: {description}", view.title),
                    );
                    rsx! { p { role: "alert", "{text}" } }
                }
                CheckState::Idle | CheckState::Requesting => rsx! {},
            }
        }
    }
}

/// The meters inside the phone's Hosts sheet. A meter opens its host's details below it.
#[component]
pub fn SheetHosts() -> Element {
    let screen = use_screen();
    let mut open_host = screen.open_host;
    let hosts = screen.regions.hosts.read().clone();
    let details = screen.regions.details.read().clone();
    let open = open_host();
    rsx! {
        for meter in hosts {
            {
                let expanded = open.as_deref() == Some(meter.id.as_str());
                let id = meter.id.clone();
                let shown = details.clone().filter(|details| details.id == meter.id);
                let label = format!("{} host details", meter.label);
                rsx! {
                    div { key: "{meter.id}", class: "frame-host", "data-open": expanded,
                        Meter { meter: meter.clone(), expanded: Some(expanded),
                            onclick: move |_| open_host.set((!expanded).then(|| id.clone())),
                        }
                        if expanded {
                            section { class: "host-details frame-host-details", role: "group",
                                aria_label: label,
                                DetailsBody { meter, details: shown }
                            }
                        }
                    }
                }
            }
        }
    }
}
