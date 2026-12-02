//! The form that answers an agent's question, beside the conversation.
//!
//! The agent view supplies the pending question. This form posts its answers
//! to `POST /api/questions/{id}/answer`.

use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

use std::time::Duration;

use dioxus::prelude::*;
use dioxus_primitives::checkbox::CheckboxState;
use dioxus_sdk_time::use_interval;
use dogsled_contract::questions::{
    AnswerBody, Media, MediaPosition, Pending, Question, QuestionKind, Rejection, ResponseItem,
};
use gloo_net::http::Request;
use serde_json::Value;

use crate::app::clock_ms;
use crate::components::{
    aspect_ratio::AspectRatio,
    badge::{Badge, BadgeVariant},
    button::{Button, ButtonVariant},
    card::{Card, CardContent, CardDescription, CardHeader, CardTitle},
    checkbox::Checkbox,
    item::{
        Item, ItemActions, ItemContent, ItemDescription, ItemFooter, ItemGroup, ItemSize,
        ItemTitle, ItemVariant,
    },
    label::Label,
    radio_group::{RadioGroup, RadioItem},
    scroll_area::ScrollArea,
    textarea::Textarea,
};
use crate::notice::{Alert, Status};

/// The values the owner has chosen or typed, by question id.
type Values = Signal<BTreeMap<String, Value>>;

#[component]
pub fn QuestionForm(
    question: Pending,
    can_submit: Option<Memo<bool>>,
    on_done: EventHandler<String>,
) -> Element {
    let mut now = use_signal(clock_ms);
    use_interval(Duration::from_secs(2), move |()| now.set(clock_ms()));
    let elapsed_ms = now().saturating_sub(question.created_ms);
    question_form(question, elapsed_ms, can_submit, on_done)
}

/// The form of one question. Each question owns its answers and its sending state, so a
/// different question mounts a fresh form.
#[cfg(test)]
pub(crate) fn keyed_form(
    question: Pending,
    elapsed_ms: u64,
    on_done: EventHandler<String>,
) -> Element {
    question_form(question, elapsed_ms, None, on_done)
}

fn question_form(
    question: Pending,
    elapsed_ms: u64,
    can_submit: Option<Memo<bool>>,
    on_done: EventHandler<String>,
) -> Element {
    crate::keyed(rsx! {
        AskForm { key: "{question.host}:{question.session}:{question.id}", elapsed_ms, pending: question, can_submit, on_done }
    })
}

/// What the portal did with an answer.
enum Sent {
    /// The answers are saved.
    Saved,
    /// The question is already answered or withdrawn, so it leaves the list.
    Closed,
}

/// Send the answers of one question.
async fn send_answer(host: &str, id: &str, responses: Vec<ResponseItem>) -> Result<Sent, String> {
    send_resolution(host, id, "answer", &AnswerBody { responses }).await
}

/// Reject the form separately from its draft answers.
async fn send_rejection(host: &str, id: &str, reason: String) -> Result<Sent, String> {
    send_resolution(host, id, "reject", &Rejection { reason }).await
}

async fn send_resolution(
    host: &str,
    id: &str,
    action: &str,
    body: &impl serde::Serialize,
) -> Result<Sent, String> {
    let response = Request::post(&crate::api::host_url(
        host,
        &format!("questions/{}/{action}", crate::api::encode(id)),
    ))
    .json(body)
    .map_err(|error| error.to_string())?
    .send()
    .await;
    if response
        .as_ref()
        .is_ok_and(|response| matches!(response.status(), 409 | 410))
    {
        return Ok(Sent::Closed);
    }
    crate::api::write_response(
        response,
        "Response not confirmed. Check the question before submitting again.",
    )
    .await
    .map(|_| Sent::Saved)
}

/// The title of a form, or its first question when it has none.
fn form_title(item: &Pending) -> String {
    item.questions
        .title
        .clone()
        .or_else(|| {
            item.questions
                .questions
                .first()
                .map(|question| question.question.clone())
        })
        .unwrap_or_else(|| "Question".to_owned())
}

/// A short age: seconds, minutes, hours, or days.
fn age(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m", seconds / 60),
        3600..=86399 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    }
}

#[component]
pub(crate) fn AskForm(
    pending: Pending,
    #[props(default)] elapsed_ms: u64,
    can_submit: Option<Memo<bool>>,
    on_done: EventHandler<String>,
) -> Element {
    use_context_provider(|| crate::api::InteractionHost(pending.host.clone()));
    let host = pending.host.clone();
    let reject_host = host.clone();
    let values: Values = use_signal(|| initial_values(&pending.questions.questions));
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut rejection_reason = use_signal(String::new);
    let reject_id = pending.id.clone();
    let id = pending.id.clone();
    let questions = pending.questions.questions.clone();
    let heading = form_title(&pending);
    let age = age(elapsed_ms);
    let stale = move || can_submit.is_some_and(|can_submit| !can_submit());
    let description = pending.questions.description.clone();
    let total = pending
        .questions
        .questions
        .iter()
        .filter(|q| takes_an_answer(&q.kind))
        .count();

    rsx! {
        form { class: "question-form",
            onsubmit: move |event: FormEvent| {
                // The page answers the form itself, so the browser must not
                // send it.
                event.prevent_default();
                if busy() || stale() { return; }
                busy.set(true);
                error.set(None);
                let id = id.clone();
                let host = host.clone();
                let responses = collect_responses(&questions, &values.read());
                spawn(async move {
                    match send_answer(&host, &id, responses).await {
                        Ok(Sent::Saved | Sent::Closed) => on_done.call(id),
                        Err(message) => {
                            error.set(Some(message));
                            busy.set(false);
                        }
                    }
                });
            },
            div { class: "question-body console-scroll",
            div { class: "question-measure",
                header { class: "question-heading",
                    h2 { "{heading}" }
                    p { class: "question-age", "{age}" }
                    if let Some(description) = description { p { "{description}" } }
                }
                for (index, question) in pending.questions.questions.iter().cloned().enumerate() {
                    QuestionField {
                        key: "{question.id}",
                        form: pending.id.clone(),
                        number: index + 1,
                        question,
                        values,
                    }
                }
                Card { "data-part": "question-rejection", aria_label: "Reject interview",
                    CardContent {
                        Item {
                            ItemContent {
                                Label { html_for: "rejection-reason", "Reason for rejecting (optional)" }
                                Textarea {
                                    id: "rejection-reason", name: "rejection-reason", rows: "2", value: "{rejection_reason}", disabled: busy(),
                                    oninput: move |event: FormEvent| rejection_reason.set(event.value()),
                                }
                            }
                            ItemActions {
                                Button {
                                    variant: ButtonVariant::Outline,
                                    r#type: "button", disabled: busy() || stale(),
                                    onclick: move |_| {
                                        if busy() || stale() { return; }
                                        busy.set(true);
                                        error.set(None);
                                        let id = reject_id.clone();
                                        let host = reject_host.clone();
                                        let reason = rejection_reason();
                                        spawn(async move {
                                            match send_rejection(&host, &id, reason).await {
                                                Ok(Sent::Saved | Sent::Closed) => on_done.call(id),
                                                Err(message) => { error.set(Some(message)); busy.set(false); }
                                            }
                                        });
                                    },
                                    "Reject questions"
                                }
                            }
                        }
                    }
                }
            }
            }
            footer { class: "question-decision",
                if let Some(message) = error() { Alert { "{message}" } }
                if stale() { p { "Last known question. Answers are disabled until it is confirmed." } }
                div { class: "question-decision-controls",
                    p { "{answered_count(&questions, &values.read())} of {total} answered" }
                    Button { class: "send-button", r#type: "submit", disabled: busy() || stale(), "Send answers" }
                }
            }
        }
    }
}

/// The questions of a form that hold an answer, so the footer can count them.
fn answered_count(questions: &[Question], values: &BTreeMap<String, Value>) -> usize {
    questions
        .iter()
        .filter(|question| {
            takes_an_answer(&question.kind) && !chosen(values, &question.id).is_empty()
        })
        .count()
}

/// Whether a question takes an answer. An info question is a panel of
/// content, and an image question is not answered in the portal.
fn takes_an_answer(kind: &QuestionKind) -> bool {
    matches!(
        kind,
        QuestionKind::Single | QuestionKind::Multi | QuestionKind::Text
    )
}

/// The recommended labels of a question: a string or a list of strings.
fn recommended_labels(question: &Question) -> Vec<String> {
    match &question.recommended {
        Some(Value::String(label)) => vec![label.clone()],
        Some(Value::Array(labels)) => labels
            .iter()
            .filter_map(|label| label.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

/// The values a form starts with: the recommended options, unless the
/// recommendation is slight.
fn initial_values(questions: &[Question]) -> BTreeMap<String, Value> {
    let mut values = BTreeMap::new();
    for question in questions {
        let slight = question.conviction.as_ref().and_then(Value::as_str) == Some("slight");
        let labels = recommended_labels(question);
        if slight || labels.is_empty() {
            continue;
        }
        match question.kind {
            QuestionKind::Single => {
                values.insert(question.id.clone(), Value::String(labels[0].clone()));
            }
            QuestionKind::Multi => {
                values.insert(
                    question.id.clone(),
                    Value::Array(labels.into_iter().map(Value::String).collect()),
                );
            }
            _ => {}
        }
    }
    values
}

/// The answers to send: one per question that takes a value.
fn collect_responses(
    questions: &[Question],
    values: &BTreeMap<String, Value>,
) -> Vec<ResponseItem> {
    questions
        .iter()
        .filter_map(|question| {
            let value = match question.kind {
                QuestionKind::Single | QuestionKind::Text => values
                    .get(&question.id)
                    .cloned()
                    .unwrap_or_else(|| Value::String(String::new())),
                QuestionKind::Multi => values
                    .get(&question.id)
                    .cloned()
                    .unwrap_or_else(|| Value::Array(Vec::new())),
                QuestionKind::Image | QuestionKind::Info | QuestionKind::Other(_) => return None,
            };
            Some(ResponseItem {
                id: question.id.clone(),
                value,
                attachments: None,
            })
        })
        .collect()
}

/// The label of an option: the string, or the `label` of the object.
fn option_label(option: &Value) -> String {
    match option {
        Value::String(label) => label.clone(),
        other => other
            .get("label")
            .and_then(Value::as_str)
            .map_or_else(|| other.to_string(), str::to_owned),
    }
}

/// The text of a content block: the string, or the `source` of the object.
fn content_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        other => other
            .get("source")
            .and_then(Value::as_str)
            .map_or_else(|| other.to_string(), str::to_owned),
    }
}

/// Question and option content share the same safe Markdown renderer as plans.
#[component]
fn ContentBlock(content: Value) -> Element {
    let source = content_text(&content);
    let markdown = matches!(
        content.get("lang").and_then(Value::as_str),
        Some("md" | "markdown")
    ) && content.get("showSource").and_then(Value::as_bool) != Some(true);
    rsx! {
        if markdown {
            div { class: "question-markdown", dangerous_inner_html: crate::review_view::render_markdown(&source) }
        } else { pre { class: "question-code", "{source}" } }
    }
}

/// Every choice question offers a writable alternative, even when its author did not.
fn choice_options(question: &Question) -> Vec<Value> {
    let mut options = question.options.clone().unwrap_or_default();
    if !options.iter().any(|option| option_label(option) == "Other") {
        options.push(Value::String("Other".to_owned()));
    }
    options
}

/// An answer can be a label alone or a choice with the owner's note.
fn answer_label(value: &Value) -> Option<&str> {
    value
        .as_str()
        .or_else(|| value.get("option").and_then(Value::as_str))
}

fn selected_values(values: &BTreeMap<String, Value>, id: &str) -> Vec<Value> {
    match values.get(id) {
        Some(Value::Array(answers)) => answers.clone(),
        Some(answer) => vec![answer.clone()],
        None => Vec::new(),
    }
}

/// The chosen labels of a question, independent of any attached notes.
fn chosen(values: &BTreeMap<String, Value>, id: &str) -> Vec<String> {
    selected_values(values, id)
        .iter()
        .filter_map(|value| {
            answer_label(value)
                .filter(|label| !label.trim().is_empty())
                .map(str::to_owned)
        })
        .collect()
}

fn set_note(values: &mut BTreeMap<String, Value>, id: &str, label: &str, note: String) {
    let Some(value) = values.get_mut(id) else {
        return;
    };
    let answers = match value {
        Value::Array(answers) => answers.as_mut_slice(),
        answer => std::slice::from_mut(answer),
    };
    if let Some(answer) = answers
        .iter_mut()
        .find(|answer| answer_label(answer) == Some(label))
    {
        *answer = if note.trim().is_empty() {
            Value::String(label.to_owned())
        } else {
            serde_json::json!({ "option": label, "note": note })
        };
    }
}

/// Choose an option: replace the choice of a single question, flip it in a
/// multi one.
fn choose(values: &mut BTreeMap<String, Value>, id: &str, label: &str, multi: bool) {
    if multi {
        let mut answers = selected_values(values, id);
        match answers
            .iter()
            .position(|answer| answer_label(answer) == Some(label))
        {
            Some(position) => {
                answers.remove(position);
            }
            None => answers.push(Value::String(label.to_owned())),
        }
        values.insert(id.to_owned(), Value::Array(answers));
    } else if !chosen(values, id).iter().any(|selected| selected == label) {
        values.insert(id.to_owned(), Value::String(label.to_owned()));
    }
}

#[component]
fn QuestionField(form: String, number: usize, question: Question, values: Values) -> Element {
    let weight = match question.weight.as_ref().and_then(Value::as_str) {
        Some("critical") => "critical",
        Some("minor") => "minor",
        _ => "normal",
    };
    let recommended = recommended_labels(&question);
    let options = choice_options(&question);
    let content = question.content.clone();
    let id = question.id.clone();
    let text = values
        .read()
        .get(&id)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let multi = question.kind == QuestionKind::Multi;
    let group = format!("{form}-{id}");
    // The id of the heading, which names the group for the screen reader.
    let label = format!("{group}-label");
    // An info question is a panel of content, not a field with an answer.
    let panel = question.kind == QuestionKind::Info;
    let media = question.media.clone();
    // The media sits above, below or beside the answer.
    let position = media
        .as_ref()
        .map_or(MediaPosition::Above, |media| media.position());

    let answers = rsx! {
        match question.kind {
            QuestionKind::Single | QuestionKind::Multi => rsx! {
                if multi {
                    ItemGroup {
                        for (index, option) in options.into_iter().enumerate() {
                            ChoiceOption {
                                key: "{option_label(&option)}",
                                group: group.clone(),
                                id: id.clone(),
                                index,
                                recommended: recommended.contains(&option_label(&option)),
                                option,
                                multi,
                                values,
                            }
                        }
                    }
                } else {
                    RadioGroup {
                        name: group.clone(),
                        value: chosen(&values.read(), &id).into_iter().next(),
                        on_value_change: {
                            let id = id.clone();
                            move |label: String| choose(&mut values.write(), &id, &label, false)
                        },
                        for (index, option) in options.into_iter().enumerate() {
                            ChoiceOption {
                                key: "{option_label(&option)}",
                                group: group.clone(),
                                id: id.clone(),
                                index,
                                recommended: recommended.contains(&option_label(&option)),
                                option,
                                multi,
                                values,
                            }
                        }
                    }
                }
            },
            QuestionKind::Text => rsx! {
                Textarea {
                    name: "{group}",
                    aria_labelledby: label.clone(),
                    rows: "3",
                    value: "{text}",
                    oninput: move |event: FormEvent| {
                        values.write().insert(id.clone(), Value::String(event.value()));
                    },
                }
            },
            QuestionKind::Image => rsx! {
                Status { "Image answers: not supported in the portal yet" }
            },
            QuestionKind::Info => rsx! {},
            QuestionKind::Other(kind) => rsx! {
                Status { "Question type {kind}: not supported in the portal yet" }
            },
        }
    };

    rsx! {
        Card { "data-part": "question-block",
            role: if panel { None } else { Some("group") },
            aria_labelledby: if panel { None } else { Some(label.clone()) },
            CardHeader {
                CardTitle { id: "{label}",
                    Badge { variant: BadgeVariant::Outline, "{number}" }
                    if !panel && weight != "normal" {
                        Badge { variant: if weight == "critical" { BadgeVariant::Destructive } else { BadgeVariant::Secondary }, "{weight}" }
                    }
                    "{question.question}"
                }
                if let Some(context) = question.context.clone() {
                    CardDescription { "{context}" }
                }
            }
            CardContent {
                if let Some(content) = content { ContentBlock { content } }
                if !panel {
                    if position == MediaPosition::Above {
                        if let Some(media) = media.clone() {
                            MediaView { media }
                        }
                    }
                    {answers}
                    if position != MediaPosition::Above {
                        if let Some(media) = media.clone() {
                            MediaView { media }
                        }
                    }
                } else if let Some(media) = media.clone() {
                    MediaView { media }
                }
            }
        }
    }
}

/// The media of a question: the image, table, chart, diagram or HTML the
/// question shows.
#[component]
fn MediaView(media: Media) -> Element {
    let host = try_use_context::<crate::api::InteractionHost>()
        .map_or_else(|| "local".to_owned(), |host| host.0);
    rsx! {
        match &media {
            Media::Image { src, alt, caption, .. } => {
                let attachment = src.starts_with("/api/attachments/");
                // Inline data is safe in an img, not as a navigation target.
                let open_original = attachment || src.starts_with("https://") || src.starts_with("http://");
                let src = if attachment { crate::api::attachment_url(&host, src) } else { src.clone() };
                let image = rsx! { img { class: "question-image", src: "{src}", alt: alt.clone().unwrap_or_default() } };
                rsx! {
                    Item { variant: ItemVariant::Outline,
                        ItemContent {
                            if open_original {
                                a { class: "question-image-link", href: "{src}", target: "_blank", rel: "noopener noreferrer",
                                    title: "Open full-size image in a new tab", {image}
                                }
                            } else { {image} }
                            if let Some(caption) = caption {
                                ItemDescription { "{caption}" }
                            }
                        }
                    }
                }
            },
            Media::Table { table, caption, .. } => rsx! {
                Item { variant: ItemVariant::Outline,
                    ItemContent {
                        ScrollArea {
                            table {
                                if !table.headers.is_empty() {
                                    thead {
                                        tr {
                                            for header in table.headers.iter() {
                                                th { scope: "col", "{header}" }
                                            }
                                        }
                                    }
                                }
                                tbody {
                                    for (index, row) in table.rows.iter().enumerate() {
                                        tr {
                                            for cell in row.iter() {
                                                td {
                                                    if table.highlights.contains(&index) { mark { "{cell}" } } else { "{cell}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(caption) = caption {
                            ItemDescription { "{caption}" }
                        }
                    }
                }
            },
            Media::Chart { chart, caption, .. } => rsx! {
                Item { variant: ItemVariant::Outline,
                    ItemContent {
                        ItemTitle { "Chart" }
                        ScrollArea { pre { "{chart_source(chart)}" } }
                        if let Some(caption) = caption {
                            ItemDescription { "{caption}" }
                        }
                    }
                }
            },
            Media::Mermaid { source, caption, .. } => rsx! {
                Item { variant: ItemVariant::Outline,
                    ItemContent {
                        ItemTitle { "Diagram" }
                        ScrollArea { pre { "{source}" } }
                        if let Some(caption) = caption {
                            ItemDescription { "{caption}" }
                        }
                    }
                }
            },
            Media::Html { html, caption, .. } => rsx! {
                Item { variant: ItemVariant::Outline,
                    ItemContent {
                        AspectRatio { ratio: 16.0 / 9.0, iframe { srcdoc: "{html}", "sandbox": "", title: "HTML content" } }
                        if let Some(caption) = caption {
                            ItemDescription { "{caption}" }
                        }
                    }
                }
            },
            Media::Unknown(_) => rsx! {
                Status { "Media type {media.kind_name()}: not supported in the portal yet" }
            },
        }
    }
}

/// The source of a chart, as the text the portal shows.
fn chart_source(chart: &dogsled_contract::questions::ChartMedia) -> String {
    let data = serde_json::to_string_pretty(&chart.data).unwrap_or_else(|_| chart.data.to_string());
    match &chart.options {
        Some(options) => {
            let options =
                serde_json::to_string_pretty(options).unwrap_or_else(|_| options.to_string());
            format!("{data}\n{options}")
        }
        None => data,
    }
}

#[component]
fn ChoiceOption(
    group: String,
    id: String,
    index: usize,
    option: Value,
    recommended: bool,
    multi: bool,
    mut values: Values,
) -> Element {
    let label = option_label(&option);
    let content = option.get("content").cloned();
    let checked = chosen(&values.read(), &id).contains(&label);
    let pick = label.clone();
    let choice_id = id.clone();
    let note_label = label.clone();
    let note = selected_values(&values.read(), &id)
        .iter()
        .find(|answer| answer_label(answer) == Some(label.as_str()))
        .and_then(|answer| answer.get("note"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let other = label == "Other";
    let control = format!("{group}-{label}-control");
    let note_id = format!("{group}-{label}-note");

    rsx! {
        Item { class: "question-option", size: ItemSize::Sm,
            div { class: "question-option-row",
                if multi {
                    Checkbox { id: "{control}", name: "{group}", value: "{label}",
                        checked: Some(if checked { CheckboxState::Checked } else { CheckboxState::Unchecked }),
                        on_checked_change: move |_| choose(&mut values.write(), &choice_id, &pick, true),
                    }
                    Label { html_for: "{control}", "{label}" }
                } else {
                    RadioItem { id: "{control}", value: label.clone(), index,
                        span { "{label}" }
                    }
                }
                if recommended { Badge { "data-part": "recommended-badge", "Recommended" } }
            }
            if let Some(content) = content {
                div { class: "question-option-content", ContentBlock { content } }
            }
            if checked {
                ItemFooter {
                    Label { html_for: "{note_id}", if other { "Your answer" } else { "More context (optional)" } }
                    Textarea {
                        id: "{note_id}",
                        name: "{group}-{label}-note",
                        rows: "2",
                        required: other,
                        value: "{note}",
                        oninput: move |event: FormEvent| set_note(&mut values.write(), &id, &note_label, event.value()),
                    }
                }
            }
        }
    }
}
