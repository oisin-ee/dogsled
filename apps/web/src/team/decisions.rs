use crate::{
    components::{
        accordion::{Accordion, AccordionContent, AccordionItem, AccordionTrigger},
        button::{Button, ButtonVariant},
        scroll_area::ScrollArea,
    },
    home::{Alert, RequestAlert, Status, error_view, use_screen},
    routes::Route,
    sled::Sledding,
};
use dioxus::prelude::*;
use dioxus_primitives::scroll_area::ScrollDirection;
use dogsled_core::app::{
    Event,
    team::{self, DecisionRow, Decisions},
};

#[component]
pub(super) fn DecisionsPanel(view: Decisions) -> Element {
    let screen = use_screen();
    rsx! { ScrollArea { class: "console-scroll decisions-list", direction: ScrollDirection::Vertical, aria_label: "Recorded decisions",
        if let Some(error) = &view.error {
            RequestAlert { view: error_view(error).clone() }
            if let Some(read_instance) = view.retry {
                Button { variant: ButtonVariant::Outline, r#type: "button", onclick: move |_| screen.send(Event::Team(team::Event::RetryDecisions { read_instance })), "Try again" }
            }
        } else if !view.gaps.is_empty() {
            Alert { div { class: "decision-gaps", if let Some(text) = &view.notice { p { "{text}" } }
                for gap in &view.gaps { p { "{gap}" } }
            } }
        } else if view.rows.is_empty() {
            if let Some(text) = &view.notice {
                if view.loading { Sledding { "data-part": "column-empty", "{text}" } }
                else { Status { "data-part": "column-empty", "{text}" } }
            }
        }
        if !view.rows.is_empty() {
            Accordion { "data-part": "decision-rows", allow_multiple_open: true, horizontal: false,
                for (index, record) in view.rows.iter().enumerate() {
                    Record { key: "{record.key.host:?}:{record.key.id:?}", index, record: record.clone() }
                }
            }
            p { class: "decision-meta decisions-order", "Newest first · Read only" }
        }
    } }
}

/// The browser supplies the local clock and timezone. No made-up time on other hosts.
fn local_time(ms: u64) -> Option<(String, String, String)> {
    #[cfg(target_arch = "wasm32")]
    {
        let date = js_sys::Date::new(&js_sys::wasm_bindgen::JsValue::from_f64(ms as f64));
        if !date.get_time().is_finite() {
            return None;
        }
        Some((
            format!("{:02}:{:02}", date.get_hours(), date.get_minutes()),
            date.to_string().into(),
            date.to_iso_string().into(),
        ))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = ms;
        None
    }
}

#[component]
fn Record(index: usize, record: DecisionRow) -> Element {
    let time = local_time(record.created_ms);
    let short = time.as_ref().map_or("—", |t| t.0.as_str());
    let full = time.as_ref().map(|t| t.1.as_str());
    rsx! { AccordionItem { index,
        AccordionTrigger { "data-part": "decision-trigger", span { class: "decision-summary",
            strong { "{record.title}" }
            span { class: "decision-meta",
                time { datetime: time.as_ref().map(|t| t.2.as_str()), title: full, aria_label: full, "{short}" }
                " · {record.author} · {record.source}"
            }
        } }
        AccordionContent { div { class: "decision-body",
            dl { for (label, field) in [("Question", record.question), ("Decision", record.decision), ("Why", record.why), ("Other options", record.alternatives)] {
                if let Some(text) = field { div { dt { "{label}" } dd { "{text}" } } }
            } }
            if let Some(plan) = record.plan {
                a { href: Route::Ask { host: plan.host, id: plan.id, pane: String::new() }.to_string(), target: "_blank", rel: "noopener noreferrer", "Open plan" }
            }
        } }
    } }
}
