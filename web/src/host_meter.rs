//! Host connection state lives on the existing CPU meter; only its disclosure has controls.

use dioxus::prelude::*;
use dogsled_contract::HostView;
use gloo_net::http::Request;

use crate::components::button::{Button, ButtonVariant};
use crate::components::progress::Progress;

#[component]
pub(crate) fn HostMeter(
    host: HostView,
    paused: bool,
    now: u64,
    diagnostics: Vec<String>,
) -> Element {
    let mut checking = use_signal(|| false);
    let mut result = use_signal(|| None::<Result<(), String>>);
    let delayed = paused || !host.reachable;
    let busy = host.busy.filter(|n| n.is_finite() && host.cores != 0);
    let value = busy.map_or_else(|| "—".to_owned(), |n| format!("{n:.0}/{}", host.cores));
    let load = busy.map_or(0.0, |n| {
        (100.0 * n / f64::from(host.cores)).clamp(0.0, 100.0)
    });
    let label = &host.label;
    let state = if paused {
        "Live updates paused"
    } else if delayed {
        "Updates delayed"
    } else {
        "Live"
    };
    let accessible = match (delayed, busy) {
        (_, None) => format!("{label}, {state}, CPU unknown. Host details"),
        (true, Some(_)) => format!("{label}, {state}, last known CPU {value}. Host details"),
        _ => format!("{label}, CPU {value}. Host details"),
    };
    let id = host.host_id.as_deref().unwrap_or(label);
    let url = crate::api::host_url(id, "retry");
    let target = format!("host-details-{}", crate::api::encode(id));
    let sampled = host.sampled_ms.map(|ms| elapsed(now.saturating_sub(ms)));
    let retry = host
        .retry_ms
        .filter(|_| !paused && !host.reachable)
        .map(|ms| {
            let seconds = ms.saturating_sub(now).div_ceil(1000);
            if seconds == 0 {
                "Due now".to_owned()
            } else {
                format!("In {seconds}s")
            }
        });
    rsx! {
        Button { class: "console-host", variant: ButtonVariant::Ghost, r#type: "button",
            "popovertarget": target.clone(), aria_haspopup: "dialog", aria_label: accessible.clone(), title: accessible,
            "data-stale": delayed.to_string(),
            span { class: "host-label", "{label}" }
            Progress { value: Some(load), max: 100.0, aria_label: "{label} CPU load" }
            span { class: "host-value", "{value}" }
        }
        section { id: target, class: "host-details", "popover": "auto", role: "dialog", aria_label: "{label} host details",
            header { strong { "{label}" } span { "{state}" } }
            dl {
                if let Some(age) = sampled { dt { "Last update" } dd { "{age}" } }
                if let Some(next) = retry { dt { "Next check" } dd { "{next}" } }
            }
            if delayed { p { "Readings are last known. Some work may be out of date." } }
            if !diagnostics.is_empty() || host.reason.is_some() {
                details { summary { "Details" }
                    if let Some(reason) = host.reason.as_deref() { p { "{reason}" } }
                    for detail in diagnostics { p { "{detail}" } }
                }
            }
            if id != "local" { Button { variant: ButtonVariant::Outline, r#type: "button", disabled: checking() || paused,
                onclick: move |_| {
                    let url = url.clone();
                    async move {
                        if checking() { return; }
                        checking.set(true);
                        result.set(None);
                        let answer = check(&url).await;
                        result.set(Some(answer));
                        checking.set(false);
                    }
                }, if checking() { "Requesting…" } else { "Check now" }
            } }
            match result() {
                Some(Ok(())) => rsx! { p { role: "status", "Check requested." } },
                Some(Err(message)) => rsx! { p { role: "alert", "Could not check {label}: {message}" } },
                None => rsx! {},
            }
        }
    }
}

fn elapsed(ms: u64) -> String {
    match ms / 1000 {
        0 => "Just now".to_owned(),
        s @ 1..60 => format!("{s}s ago"),
        s @ 60..3600 => format!("{}m ago", s / 60),
        s => format!("{}h ago", s / 3600),
    }
}

async fn check(url: &str) -> Result<(), String> {
    let response = Request::post(url).send().await.map_err(|e| e.to_string())?;
    if response.ok() {
        return Ok(());
    }
    let status = response.status();
    let body = response.json::<serde_json::Value>().await.ok();
    Err(body
        .as_ref()
        .and_then(|b| b["error"].as_str())
        .map_or_else(|| format!("HTTP {status}"), str::to_owned))
}
