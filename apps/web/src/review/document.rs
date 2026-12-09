//! Browser selections supply text and the two enclosing Markdown blocks, never a URL or revision.
use super::RetryRead;
use crate::sled::SledRun;
use crate::{
    components::button::{Button, ButtonVariant},
    home::{Alert, Status, error_view},
};
use dioxus::prelude::*;
use dogsled_core::app::review::{Change, Diff, Intent, Note};
use web_sys::wasm_bindgen::{JsCast, closure::Closure};

#[derive(Clone, PartialEq)]
pub(crate) struct Passage {
    quote: String,
    pub start_line: u32,
    pub end_line: u32,
}
impl Passage {
    fn begin(self) -> Intent {
        Intent::Begin {
            quote: self.quote,
            start_line: self.start_line,
            end_line: self.end_line,
        }
    }
}
fn block(node: web_sys::Node, selector: &str) -> Option<web_sys::Element> {
    node.dyn_ref::<web_sys::Element>()
        .cloned()
        .or_else(|| node.parent_element())?
        .closest(selector)
        .ok()?
}
pub(crate) fn selection(selector: &str) -> Option<Passage> {
    let selected = web_sys::window()?.get_selection().ok()??;
    if selected.is_collapsed() || selected.range_count() != 1 {
        return None;
    }
    let range = selected.get_range_at(0).ok()?;
    let first = block(range.start_container().ok()?, selector)?;
    let last = block(range.end_container().ok()?, selector)?;
    let quote = String::from(selected.to_string());
    if quote.trim().is_empty() {
        return None;
    }
    Some(Passage {
        quote,
        start_line: first.get_attribute("data-start-line")?.parse().ok()?,
        end_line: last.get_attribute("data-end-line")?.parse().ok()?,
    })
}

#[component]
pub(super) fn Plan(
    source: String,
    notes: Vec<Note>,
    editing: Option<Note>,
    annotate: bool,
    send: Callback<Intent>,
) -> Element {
    let html = use_memo(use_reactive!(|source, notes, editing| {
        crate::markdown::render_plan(
            &source,
            &notes.iter().chain(editing.iter()).collect::<Vec<_>>(),
        )
    }));
    // Native phone handles can move after touchend. Do not steal focus while the
    // owner adjusts them: offer the currently selected passage as a separate action.
    let mut passage = use_signal(|| None::<Passage>);
    let listener = use_hook(move || {
        let doc = web_sys::window()?.document()?;
        let change = Closure::<dyn FnMut()>::new(move || {
            passage.set(selection("#review-plan [data-start-line]"))
        });
        doc.add_event_listener_with_callback("selectionchange", change.as_ref().unchecked_ref())
            .ok()?;
        Some(std::rc::Rc::new((doc, change)))
    });
    use_drop(move || {
        if let Some(listener) = listener {
            let _ = listener.0.remove_event_listener_with_callback(
                "selectionchange",
                listener.1.as_ref().unchecked_ref(),
            );
        }
    });
    let open = move || {
        if annotate && let Some(p) = selection("#review-plan [data-start-line]") {
            send.call(p.begin());
        }
    };
    rsx! {
        div { class: "review-prose markdown-body", id: "review-plan", tabindex: "0", aria_label: "Plan text",
            onpointerup: move |e| { if e.pointer_type() != "touch" { open(); } },
            onkeyup: move |e| { if !e.modifiers().contains(Modifiers::SHIFT) { open(); } }, dangerous_inner_html: html() }
        if annotate && let Some(p) = passage() {
            Button { class: "review-selection-action", variant: ButtonVariant::Outline,
                onmousedown: move |e: MouseEvent| e.prevent_default(), onclick: move |_| send.call(p.clone().begin()), "Add note to selection" }
        }
    }
}

#[component]
pub(super) fn Changes(diff: Diff, host: String, retry: bool, send: Callback<Intent>) -> Element {
    match diff {
        Diff::Waiting => rsx! { Status { "Waiting for {host} to load these changes." } },
        Diff::Loading => rsx! { SledRun { "Loading changes" } },
        Diff::Failed(error) => {
            rsx! { Alert { "{error_view(&error).title}" } if retry { RetryRead { send } } }
        }
        Diff::Ready { lines, .. } => {
            let text = lines
                .into_iter()
                .map(|line| {
                    format!(
                        "{} {} {} {}",
                        match line.change {
                            Change::Added => "+",
                            Change::Removed => "−",
                            Change::Same => " ",
                        },
                        line.old.map_or_else(String::new, |n| n.to_string()),
                        line.new.map_or_else(String::new, |n| n.to_string()),
                        line.text
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            rsx! { pre { class: "review-diff", tabindex: "0", aria_label: "Revision changes", "{text}" } }
        }
    }
}
