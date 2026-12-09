//! The form that answers an agent's question, in Chat's place.
//! One form, not a wizard: every field in the order that the agent gave, the rejection
//! card, and the answer bar. Each control sends the owner's intent to the core; the
//! values, the count and whether the form may answer come back in the view.
use dioxus::prelude::*;
use dioxus_primitives::checkbox::CheckboxState;

use dogsled_core::{
    app::{
        Event,
        inbox::{
            AttachmentView, ContentView, Event as InboxEvent, FieldInput, FieldView, FormView,
            MediaPlacement, OptionView, QuestionStatus, Weight,
        },
    },
    region::Submission,
};

use super::media::MediaBlock;
use crate::components::{
    badge::{Badge, BadgeVariant},
    button::{Button, ButtonVariant},
    card::{Card, CardContent, CardDescription, CardHeader, CardTitle},
    checkbox::Checkbox,
    item::{Item, ItemActions, ItemContent, ItemFooter, ItemGroup, ItemSize},
    label::Label,
    radio_group::{RadioGroup, RadioItem},
    textarea::Textarea,
};
use crate::home::{Alert, Status, error_view, use_screen};

/// The visible text of a failed write: the core's title and description.
pub(crate) fn failure_text(state: &Submission) -> Option<String> {
    let Submission::Failed(error) = state else {
        return None;
    };
    let view = error_view(error);
    Some(view.description.as_ref().map_or_else(
        || view.title.clone(),
        |description| format!("{} {description}", view.title),
    ))
}

#[component]
pub fn QuestionForm(
    form: FormView,
    attachments: Vec<AttachmentView>,
    status: QuestionStatus,
    generation: u64,
) -> Element {
    let screen = use_screen();
    let question = form.question.clone();
    let busy = form.write == Submission::Pending;
    let dismissing = form
        .dismiss
        .as_ref()
        .is_some_and(|control| control.state == Submission::Pending);
    let blocked = busy || dismissing || !form.writable;
    let submit_key = question.clone();
    let reject_key = question.clone();
    let reason_key = question.clone();
    let error = failure_text(&form.write);
    let form_id = format!("{}-{}", question.host, question.id);
    rsx! {
        form { class: "question-form", "data-question": "{question.id}",
            onsubmit: move |event: FormEvent| {
                // The page answers the form itself, so the browser must not send it.
                event.prevent_default();
                if blocked { return; }
                screen.send(Event::Inbox(InboxEvent::Submit { question: submit_key.clone(), generation }));
            },
            div { class: "question-body console-scroll",
                div { class: "question-measure",
                    header { class: "question-heading",
                        h2 { "{form.title}" }
                        if let Some(age) = form.age.clone() { p { class: "question-age", "{age}" } }
                        if let Some(description) = form.description.clone() { p { "{description}" } }
                    }
                    for field in form.fields.iter().cloned() {
                        QuestionField { key: "{field.id}", form: form_id.clone(), field: field.clone(),
                            media_source: super::media::MediaSource::Question(question.clone(), attachments.clone()),
                            on_edit: { let question = question.clone(); move |edit| {
                                let field = field.id.clone();
                                let event = match edit {
                                    FieldEdit::Choose(label) => InboxEvent::Choose { question: question.clone(), field, label },
                                    FieldEdit::Text(text) => InboxEvent::EditText { question: question.clone(), field, text },
                                    FieldEdit::Note { label, note } => InboxEvent::EditNote { question: question.clone(), field, label, note },
                                };
                                screen.send(Event::Inbox(event));
                            } },
                        }
                    }
                    Card { "data-part": "question-rejection", aria_label: "Reject interview",
                        CardContent {
                            Item {
                                ItemContent {
                                    Label { html_for: "rejection-reason", "Reason for rejecting (optional)" }
                                    Textarea {
                                        id: "rejection-reason", name: "rejection-reason", rows: "2", value: "{form.reason}", disabled: busy,
                                        oninput: move |event: FormEvent| {
                                            screen.send(Event::Inbox(InboxEvent::EditReason { question: reason_key.clone(), reason: event.value() }));
                                        },
                                    }
                                }
                                ItemActions {
                                    if let Some(control) = form.dismiss.clone() { super::DismissButton { control } }
                                    Button { variant: ButtonVariant::Outline, r#type: "button", disabled: blocked,
                                        onclick: move |_| {
                                            if blocked { return; }
                                            screen.send(Event::Inbox(InboxEvent::Reject { question: reject_key.clone(), generation }));
                                        },
                                        "Reject questions"
                                    }
                                }
                            }
                        }
                    }
                }
            }
            footer { class: "question-decision", "data-frame-footer": "true",
                if let Some(message) = error { Alert { "{message}" } }
                if let Some(message) = form.dismiss.as_ref().and_then(|control| failure_text(&control.state)) {
                    Alert { "{message}" }
                }
                match status {
                    QuestionStatus::Failed(error) => rsx! { super::ReadFailure { error, generation } },
                    QuestionStatus::Delayed(note) => rsx! { Status { "{note}" } },
                    _ => rsx! {},
                }
                if let Some(stale) = form.stale.clone() { p { "{stale}" } }
                div { class: "question-decision-controls",
                    p { "{form.answered} of {form.total} answered" }
                    Button { class: "send-button", r#type: "submit", disabled: blocked, "Send answers" }
                }
            }
        }
    }
}

/// The visible weight of an answer field, when it is not normal.
fn weight(weight: Weight) -> Option<(&'static str, BadgeVariant)> {
    match weight {
        Weight::Normal => None,
        Weight::Critical => Some(("critical", BadgeVariant::Destructive)),
        Weight::Minor => Some(("minor", BadgeVariant::Secondary)),
    }
}

pub(crate) enum FieldEdit {
    Choose(String),
    Text(String),
    Note { label: String, note: String },
}

#[component]
pub(crate) fn QuestionField(
    form: String,
    field: FieldView,
    media_source: super::media::MediaSource,
    #[props(default)] ask_total: Option<u32>,
    #[props(default)] disabled: bool,
    #[props(default)] image_answer: Option<Element>,
    on_edit: Callback<FieldEdit>,
) -> Element {
    let group = format!("{form}-{}", field.id);
    // The heading names the group for the screen reader.
    let label = format!("{group}-label");
    let panel = matches!(field.input, FieldInput::Info);
    let media = field.media.clone().map(|media| {
        rsx! { MediaBlock { media, source_for_attachment: media_source.clone() } }
    });
    let above = field.media_placement == MediaPlacement::Above;
    let answers = match field.input.clone() {
        FieldInput::Single(options) => {
            let chosen = options
                .iter()
                .find(|option| option.selected)
                .map(|option| option.label.clone());
            rsx! {
                RadioGroup { name: group.clone(), value: chosen,
                    on_value_change: move |label: String| {
                        on_edit.call(FieldEdit::Choose(label));
                    },
                    for (index, option) in options.into_iter().enumerate() {
                        ChoiceOption { key: "{option.label}", group: group.clone(), on_edit, index, option, multi: false }
                    }
                }
            }
        }
        FieldInput::Multi(options) => rsx! {
            ItemGroup {
                for (index, option) in options.into_iter().enumerate() {
                    ChoiceOption { key: "{option.label}", group: group.clone(), on_edit, index, option, multi: true }
                }
            }
        },
        FieldInput::Text(text) => {
            rsx! {
                Textarea { name: "{group}", aria_labelledby: label.clone(), rows: "3", value: "{text}",
                    oninput: move |event: FormEvent| {
                        on_edit.call(FieldEdit::Text(event.value()));
                    },
                }
            }
        }
        FieldInput::Info => rsx! {},
        FieldInput::Unsupported(text) => rsx! { Status { "{text}" } },
    };
    rsx! {
        Card { "data-part": "question-block",
            role: if panel { None } else { Some("group") },
            aria_labelledby: if panel { None } else { Some(label.clone()) },
            CardHeader {
                if let Some(total) = ask_total {
                    p { class: "ask-question-number", span { aria_hidden: "true", "?" }, "Open question {field.number} of {total}" }
                }
                CardTitle { id: "{label}",
                    if ask_total.is_none() { Badge { variant: BadgeVariant::Outline, "{field.number}" } }
                    if let Some((text, variant)) = weight(field.weight) {
                        Badge { variant, "{text}" }
                    }
                    "{field.question}"
                }
                if let Some(context) = field.context.clone() {
                    CardDescription { "{context}" }
                }
            }
            CardContent {
                if let Some(content) = field.content.clone() { ContentBlock { content } }
                if above { {media.clone()} }
                fieldset { disabled, class: "question-inputs", {answers} {image_answer} }
                if !above { {media} }
            }
        }
    }
}

/// Question and option content: safe Markdown, or the source as the agent wrote it.
#[component]
pub fn ContentBlock(content: ContentView) -> Element {
    rsx! {
        if content.markdown {
            div { class: "question-markdown", dangerous_inner_html: crate::markdown::render(&content.source) }
        } else {
            pre { class: "question-code", "{content.source}" }
        }
    }
}

#[component]
fn ChoiceOption(
    group: String,
    on_edit: Callback<FieldEdit>,
    index: usize,
    option: OptionView,
    multi: bool,
) -> Element {
    let label = option.label.clone();
    let control = format!("{group}-{label}-control");
    let note_id = format!("{group}-{label}-note");
    let edit_note = {
        let label = label.clone();
        move |event: FormEvent| {
            on_edit.call(FieldEdit::Note {
                label: label.clone(),
                note: event.value(),
            });
        }
    };
    let toggle = {
        let label = label.clone();
        move |_: CheckboxState| {
            on_edit.call(FieldEdit::Choose(label.clone()));
        }
    };
    rsx! {
        Item { class: "question-option", size: ItemSize::Sm,
            div { class: "question-option-row",
                if multi {
                    Checkbox { id: "{control}", name: "{group}", value: "{label}",
                        checked: Some(if option.selected { CheckboxState::Checked } else { CheckboxState::Unchecked }),
                        on_checked_change: toggle,
                    }
                    Label { html_for: "{control}", "{label}" }
                } else {
                    RadioItem { id: "{control}", value: label.clone(), index,
                        span { "{label}" }
                    }
                }
                if option.recommended { Badge { "data-part": "recommended-badge", "Recommended" } }
            }
            if let Some(content) = option.content.clone() {
                div { class: "question-option-content", ContentBlock { content } }
            }
            if let Some(note) = option.note.clone() {
                ItemFooter {
                    Label { html_for: "{note_id}", "{note.label}" }
                    Textarea {
                        id: "{note_id}",
                        name: "{group}-{label}-note",
                        rows: "2",
                        required: note.required,
                        aria_invalid: note.missing,
                        value: "{note.text}",
                        oninput: edit_note,
                    }
                }
            }
        }
    }
}
