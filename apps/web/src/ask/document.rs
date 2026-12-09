//! The ask's document: its prose, its questions, the margin and the revision diff.
//! Browser selections supply only the line range of a note, never a URL or a revision.
use dioxus::prelude::*;
use dogsled_core::app::ask::{AskBlock, AskData, Change, Diff, FieldView, Intent, Note, Tab};
use web_sys::wasm_bindgen::{JsCast, closure::Closure};

use super::{
    Retry,
    form::{FieldEdit, QuestionField},
    media::AnswerImages,
    notes::Notes,
};
use crate::{
    components::button::{Button, ButtonVariant},
    home::{Alert, Status, error_view},
    sled::SledRun,
};

/// The lines of the selected passage.
#[derive(Clone, PartialEq)]
struct Passage {
    start_line: u32,
    end_line: u32,
}

fn block(node: web_sys::Node, selector: &str) -> Option<web_sys::Element> {
    node.dyn_ref::<web_sys::Element>()
        .cloned()
        .or_else(|| node.parent_element())?
        .closest(selector)
        .ok()?
}

/// The one non-empty selection inside the blocks that `selector` names.
fn selection(selector: &str) -> Option<Passage> {
    let selected = web_sys::window()?.get_selection().ok()??;
    if selected.is_collapsed() || selected.range_count() != 1 {
        return None;
    }
    let range = selected.get_range_at(0).ok()?;
    let first = block(range.start_container().ok()?, selector)?;
    let last = block(range.end_container().ok()?, selector)?;
    if String::from(selected.to_string()).trim().is_empty() {
        return None;
    }
    Some(Passage {
        start_line: first.get_attribute("data-start-line")?.parse().ok()?,
        end_line: last.get_attribute("data-end-line")?.parse().ok()?,
    })
}

#[derive(Clone, Copy)]
pub(super) struct QuestionJump(pub Signal<Option<u32>>);

#[component]
pub(super) fn Document(
    data: AskData,
    editable: bool,
    draft_note: Option<Note>,
    send: Callback<Intent>,
) -> Element {
    let mut jump = use_context::<QuestionJump>().0;
    use_effect(move || {
        let Some(number) = jump() else { return };
        let id = format!("ask-question-{number}");
        if let Some(element) = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.get_element_by_id(&id))
        {
            element.scroll_into_view();
            if let Some(element) = element.dyn_ref::<web_sys::HtmlElement>() {
                let _ = element.focus();
            }
            jump.set(None);
        }
    });
    let notes = data
        .notes
        .iter()
        .chain(draft_note.iter())
        .collect::<Vec<_>>();
    rsx! {
        div { class: "ask-measure",
            if data.path.is_none() {
                header { class: "ask-intro", h2 { "{data.title}" }
                    if let Some(description) = &data.description { p { "{description}" } }
                }
            }
            for block in data.blocks {
                match block {
                    AskBlock::Prose { start_line, text, .. } => rsx! {
                        Prose { key: "{start_line}", start_line, text, notes: notes.iter().copied().cloned().collect(), editable, send }
                    },
                    AskBlock::Question { field, image_answer, .. } => rsx! {
                        Question { key: "{field.id}", field: *field, image_answer, total: data.total, editable, send }
                    },
                }
            }
        }
    }
}

#[component]
fn Prose(
    start_line: u64,
    text: String,
    notes: Vec<Note>,
    editable: bool,
    send: Callback<Intent>,
) -> Element {
    let id = format!("ask-prose-{start_line}");
    let html = use_memo(use_reactive!(|text, notes, start_line| {
        let offset = usize::try_from(start_line.saturating_sub(1)).unwrap_or_default();
        crate::markdown::render_plan_from(&text, &notes.iter().collect::<Vec<_>>(), offset)
    }));
    let selector = format!("#{id} [data-start-line]");
    let mut passage = use_signal(|| None);
    let listener_selector = selector.clone();
    let listener = use_hook(move || {
        let doc = web_sys::window()?.document()?;
        let change =
            Closure::<dyn FnMut()>::new(move || passage.set(selection(&listener_selector)));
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
    let open = use_callback(move |()| {
        if editable && let Some(p) = selection(&selector) {
            send.call(Intent::BeginNote {
                start_line: p.start_line,
                end_line: p.end_line,
            });
        }
    });
    rsx! {
        div { class: "review-prose markdown-body ask-prose", id, tabindex: "0",
            onpointerup: move |event| { if event.pointer_type() != "touch" { open.call(()); } },
            onkeyup: move |event| { if !event.modifiers().contains(Modifiers::SHIFT) { open.call(()); } },
            dangerous_inner_html: html(),
        }
        if editable && passage().is_some() {
            Button { class: "review-selection-action", variant: ButtonVariant::Outline,
                onmousedown: move |event: MouseEvent| event.prevent_default(),
                onclick: move |_| open.call(()), "Add note to selection" }
        }
    }
}

#[component]
fn Question(
    field: FieldView,
    image_answer: Option<Vec<String>>,
    total: u32,
    editable: bool,
    send: Callback<Intent>,
) -> Element {
    let id = field.id.clone();
    let number = field.number;
    let images =
        image_answer.map(|paths| rsx! { AnswerImages { field: id.clone(), paths, editable } });
    rsx! {
        div { id: "ask-question-{number}", class: "ask-question", tabindex: "-1",
            QuestionField { form: "ask".to_owned(), field, total, disabled: !editable, image_answer: images,
                on_edit: move |edit| {
                    let field = id.clone();
                    let intent = match edit {
                        FieldEdit::Choose(label) => Intent::Choose { field, label },
                        FieldEdit::Text(text) => Intent::EditText { field, text },
                        FieldEdit::Note { label, note } => Intent::EditOptionNote { field, label, note },
                    };
                    send.call(intent);
                },
            }
        }
    }
}

#[component]
pub(super) fn Margin(data: AskData, editable: bool, send: Callback<Intent>) -> Element {
    let mut jump = use_context::<QuestionJump>().0;
    rsx! {
        div { class: "ask-margin-content",
            if data.total > 0 {
                section { class: "ask-index",
                    h2 { "Open questions" span { "{data.answered} of {data.total}" } }
                    ul {
                        for block in &data.blocks {
                            if let AskBlock::Question { field, answered, .. } = block {
                                li { key: "{field.id}",
                                    button { r#type: "button", class: "ask-question-link", "data-answered": *answered,
                                        onclick: { let number = field.number; move |_| { jump.set(Some(number)); send.call(Intent::Tab(Tab::Plan)); } },
                                        span { aria_hidden: "true", if *answered { "✓" } else { "○" } }
                                        span { "{field.number} · {field.question}" small { if *answered { "Answered" } else { "Not answered" } } }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if !data.settled.is_empty() {
                section { class: "ask-settled",
                    h2 { "Settled in revision {data.revision.saturating_sub(1)}" }
                    ul {
                        for entry in data.settled {
                            li { key: "{entry.id}", "{entry.question}"
                                if let Some(answer) = entry.answer { small { "{answer}" } }
                            }
                        }
                    }
                }
            }
            if data.path.is_some() { Notes { notes: data.notes, editable, send } }
        }
    }
}

#[component]
pub(super) fn Changes(diff: Diff, send: Callback<Intent>) -> Element {
    match diff {
        Diff::Waiting => rsx! { Status { "Waiting to load changes." } },
        Diff::Loading => rsx! { SledRun { "Loading changes" } },
        Diff::Failed(error) => rsx! { Alert { "{error_view(&error).title}" } Retry { send } },
        Diff::Ready { from, to, lines } => rsx! {
            div { class: "ask-measure ask-changes",
                h2 { "Changes from revision {from} to revision {to}" }
                ol { aria_label: "Revision changes",
                    for (index, line) in lines.into_iter().enumerate() {
                        li { key: "{index}", "data-change": match line.change { Change::Added => "added", Change::Removed => "removed", Change::Same => "same" },
                            span { match line.change { Change::Added => "+", Change::Removed => "−", Change::Same => " " } }
                            code { "{line.text}" }
                        }
                    }
                }
            }
        },
    }
}
