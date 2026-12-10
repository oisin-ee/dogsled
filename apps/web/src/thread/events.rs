//! Render a projected transcript record. Join all slices of one body before parsing Markdown.
use super::{act, activity::ending};
use crate::{
    components::avatar::{Avatar, AvatarFallback, AvatarImage},
    home::{EndGlyph, Screen},
    markdown,
};
use dioxus::prelude::*;
use dioxus_icons::lucide::{
    Activity, ArrowUpRight, CircleX, ClipboardList, CornerDownRight, Dog, Inbox, TriangleAlert,
};
use dogsled_core::app::thread::{HistoryRow, Intent, Record, Tool};

pub(super) fn assembled(screen: Screen, generation: u64, mut r: Record) -> Option<Record> {
    while let Some(anchor) = r.continuation.take() {
        act(screen, generation, Intent::Page(anchor.clone()));
        let detail = screen.thread.detail.peek();
        let page = detail.as_ref().filter(|d| d.anchor == anchor)?;
        let part = page.page.rows.iter().find_map(|row| match row {
            HistoryRow::Message(p) if p.id == r.id => Some(p),
            _ => None,
        })?;
        r.author.push_str(&part.author);
        r.source.push_str(&part.source);
        r.text.push_str(&part.text);
        if let Some((tool, extra)) = r.tool.as_mut().zip(part.tool.as_ref()) {
            if let Some(s) = &extra.operation {
                tool.operation.get_or_insert_with(String::new).push_str(s);
            }
            for field in &extra.fields {
                if field.continued {
                    tool.fields.last_mut()?.value.push_str(&field.value);
                } else {
                    tool.fields.push(field.clone());
                }
            }
        }
        r.read_edge.clone_from(&part.read_edge);
        r.continuation.clone_from(&part.continuation);
    }
    Some(r)
}

#[component]
pub(super) fn Message(record: Record) -> Element {
    let r = &record;
    let label = r.delivery.as_deref();
    let tone = match label {
        Some("Worker blocked" | "Worker question") => "attention",
        Some("Not delivered") => "error",
        Some("Incoming message" | "Task received" | "Worker reply" | "Dogsled delivery") => {
            "incoming"
        }
        _ => "notice",
    };
    let assistant = r.role == "assistant" && r.tool.is_none() && label.is_none();
    let owner = r.role == "user" && r.tool.is_none() && label.is_none();
    let class = if assistant {
        "conversation-event conversation-assistant"
    } else if r.tool.is_some() {
        "conversation-event conversation-tool"
    } else if label.is_some() {
        "conversation-event ds-delivery"
    } else if owner {
        "conversation-event conversation-owner"
    } else if r.role == "thinking" {
        "conversation-event conversation-thought"
    } else {
        "conversation-event"
    };
    rsx! {
        article {
            class,
            "data-error": r.tool.as_ref().map(|t| t.outcome == "Call failed"),
            "data-tone": label.map(|_| tone),
            "data-record-id": "{r.id}",
            aria_label: "{r.author}",
            if assistant {
                Avatar { class: "conversation-avatar", aria_hidden: "true",
                    AvatarImage { src: asset!("/assets/brand/momo-avatar-builder.webp").to_string(), alt: "" }
                    AvatarFallback { Dog { size: 16, "aria-hidden": "true" } }
                }
            } else if !owner {
                // The approved owner bubble shows no time.
                RecordTime { ms: r.time_ms, meaning: r.time_meaning.clone() }
            }
            div { class: "conversation-body",
                if let Some(tool) = &r.tool {
                    ToolPanel { tool: tool.clone() }
                } else {
                    if let Some(label) = label {
                        div { class: "ds-event-kind",
                            match tone {
                                "attention" => rsx! {
                                    TriangleAlert { size: 16 }
                                },
                                "error" => rsx! {
                                    CircleX { size: 16 }
                                },
                                "incoming" if label == "Task received" => rsx! {
                                    ClipboardList { size: 16 }
                                },
                                "incoming" => rsx! {
                                    Inbox { size: 16 }
                                },
                                _ => rsx! {
                                    Activity { size: 16 }
                                },
                            }
                            "{label}"
                        }
                    }
                    // The approved owner bubble has no byline. An agent's byline is its name and
                    // time; the header names the model.
                    if !owner { div { class: "conversation-meta",
                        strong { "{r.author}" }
                        if assistant { RecordTime { ms: r.time_ms, meaning: r.time_meaning.clone() } }
                        else {
                            span { "{r.source}" }
                            if let Some(kind) = r.ending.as_deref().and_then(ending) {
                                EndGlyph { kind }
                            }
                        }
                    } }
                    Body { text: r.text.clone() }
                }
                if let Some(edge) = &r.read_edge {
                    dogsled-read-edge {
                        key: "{edge.storage_key()}",
                        "data-host": "{edge.host}",
                        "data-pane": "{edge.pane}",
                        "data-session": "{edge.session}",
                        "data-id": "{edge.id}",
                        "aria-hidden": "true",
                    }
                }
            }
            if owner { div { class: "conversation-owner-avatar", crate::menus::OwnerAvatar {} } }
        }
    }
}
#[component]
pub(super) fn Body(text: String) -> Element {
    let html = use_memo(use_reactive(&text, |s| markdown::render(&s)));
    rsx! {
        div { class: "markdown-body", dangerous_inner_html: html() }
    }
}
/// This boundary deliberately has no native test calendar or synthetic dates.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn platform_time(_ms: u64) -> Option<(String, String, String)> {
    None
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn platform_time(ms: u64) -> Option<(String, String, String)> {
    use js_sys::{Date, Intl::DateTimeFormat, wasm_bindgen::JsValue};
    thread_local! {
        // Building an Intl formatter costs far more than formatting with one, and every
        // record shows a time, so the page builds the pair once.
        static FORMATS: Option<[DateTimeFormat; 2]> = time_formats();
    }
    let date = Date::new(&JsValue::from_f64(ms as f64));
    if !date.get_time().is_finite() {
        return None;
    }
    FORMATS.with(|formats| {
        let [short, full] = formats.as_ref()?;
        let text = |format: &DateTimeFormat| {
            format
                .format()
                .call1(&JsValue::UNDEFINED, &date)
                .ok()?
                .as_string()
        };
        Some((text(short)?, text(full)?, date.to_iso_string().into()))
    })
}

#[cfg(target_arch = "wasm32")]
fn time_formats() -> Option<[js_sys::Intl::DateTimeFormat; 2]> {
    use js_sys::{Array, Intl::DateTimeFormat, Object, Reflect, wasm_bindgen::JsValue};
    let format = |settings: &[(&str, JsValue)]| {
        let options = Object::new();
        for (key, value) in settings {
            Reflect::set(&options, &JsValue::from_str(key), value).ok()?;
        }
        Some(DateTimeFormat::new(&Array::new(), &options))
    };
    Some([
        format(&[
            ("hour", "2-digit".into()),
            ("minute", "2-digit".into()),
            ("hour12", false.into()),
        ])?,
        format(&[("dateStyle", "full".into()), ("timeStyle", "long".into())])?,
    ])
}

fn action(method: &str) -> &str {
    match method {
        "run" => "Run job",
        "spawn" => "Spawn worker",
        "read" => "Read output",
        "send" => "Send message",
        "inbox" => "Read inbox",
        "status" => "Inspect fleet",
        "stop" => "Stop job",
        "close" => "Close session",
        "place" => "Reserve host",
        "cancel" => "Cancel request",
        "lead" => "Start lead",
        "accept" => "Accept work",
        "claim" => "Claim work",
        "drop" => "Drop branch",
        "end_turn" => "End turn",
        "decide" => "Record decision",
        other => other,
    }
}

#[component]
fn ToolPanel(tool: Tool) -> Element {
    let get = |key| {
        tool.fields
            .iter()
            .find(|f| f.label == key)
            .map(|f| f.value.as_str())
    };
    let error = tool.outcome == "Call failed";
    let call = get("Recorded call");
    let output = get("Output");
    let Some(op) = &tool.operation else {
        return rsx! {
            div { class: "conversation-tool-panel", "data-error": error,
                if let Some(call) = call {
                    pre { class: "conversation-call", "{call}" }
                }
                p { class: "conversation-tool-outcome",
                    if error {
                        "Error recorded"
                    } else {
                        "{tool.outcome}"
                    }
                }
                if tool.earlier_lines > 0 {
                    p { class: "conversation-earlier", "{tool.earlier_lines} earlier lines" }
                }
                if let Some(output) = output {
                    pre { class: "conversation-output", "{output}" }
                }
            }
        };
    };
    rsx! {
        div { class: "ds-call-panel", "data-error": error,
            div { class: "ds-event-kind",
                ArrowUpRight { size: 16 }
                "Dogsled call"
            }
            div { class: "ds-event-title",
                "{action(op)}"
                if let Some(v) = get("Target") {
                    code { "{v}" }
                }
            }
            if let Some(v) = get("Decision") {
                p { class: "ds-result-note", "{v}" }
            }
            if get("Argument").is_some() {
                div { class: "ds-command", aria_label: "Command arguments",
                    for f in tool.fields.iter().filter(|f| f.label == "Argument") {
                        code { "{f.value}" }
                    }
                }
            }
            dl { class: "ds-call-fields",
                for name in ["Host", "Directory", "Timeout", "Idle timeout", "Branch", "Profile"] {
                    if let Some(v) = get(name) {
                        div {
                            dt { "{name}" }
                            dd { "{v}" }
                        }
                    }
                }
            }
            if let Some(call) = call {
                details { class: "ds-event-detail",
                    summary { "Recorded call" }
                    pre { "{call}" }
                }
            }
            div { class: "ds-receipt",
                CornerDownRight { size: 15 }
                strong { "{tool.outcome}" }
                if let Some(id) = get("Ticket").or_else(|| get("ID")) {
                    code { "{id}" }
                }
            }
            if let Some(n) = get("Inbox") {
                p { class: "ds-result-note", "{n}" }
            }
            if let Some(n) = get("Fleet items") {
                p { class: "ds-result-note", "{n} fleet items" }
            }
            if let Some(v) = get("Worker reply") {
                blockquote { class: "ds-result-note",
                    strong { "Worker reply" }
                    p { "{v}" }
                }
            }
            if let Some(v) = get("Job output") {
                details { class: "ds-event-detail ds-result", open: true,
                    summary { "Job output" }
                    pre { "{v}" }
                }
            }
            if let Some(v) = output {
                details { class: "ds-event-detail ds-result", open: error,
                    summary {
                        if get("Job output").or(get("Worker reply")).is_some() {
                            "Recorded result"
                        } else {
                            "Output"
                        }
                    }
                    if tool.earlier_lines > 0 {
                        small { "{tool.earlier_lines} earlier lines" }
                    }
                    pre { "{v}" }
                }
            }
        }
    }
}
#[component]
pub(super) fn RecordTime(ms: Option<u64>, meaning: Option<String>) -> Element {
    let Some(ms) = ms else {
        return rsx! {
            span { class: "conversation-time", aria_label: "Time unavailable", "—" }
        };
    };
    let (short, label, datetime) = match platform_time(ms) {
        Some((short, full, iso)) => {
            let label = match meaning {
                Some(m) => format!("{m}: {full}"),
                None => full,
            };
            (short, label, Some(iso))
        }
        None => {
            let unavailable = "date and time formatting unavailable";
            let label = match meaning {
                Some(m) => format!("{m}; {unavailable}"),
                None => unavailable.into(),
            };
            ("—".into(), label, None)
        }
    };
    rsx! {
        time {
            class: "conversation-time",
            datetime,
            "data-timestamp-ms": "{ms}",
            title: label.clone(),
            aria_label: label,
            "{short}"
        }
    }
}
