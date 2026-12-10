//! One question of an ask: its context, content, media and answer controls. Each control
//! sends the owner's intent to the core; the values come back in the view.
use dioxus::prelude::*;
use dioxus_icons::lucide::Sparkles;
use dioxus_primitives::checkbox::CheckboxState;

use dogsled_core::app::ask::{
    ContentView, FieldInput, FieldView, MediaPlacement, OptionView, Weight,
};

use super::media::MediaBlock;
use crate::components::{
    badge::{Badge, BadgeVariant},
    card::{Card, CardContent, CardDescription, CardHeader, CardTitle},
    checkbox::Checkbox,
    item::{Item, ItemFooter, ItemGroup, ItemSize},
    label::Label,
    radio_group::{RadioGroup, RadioItem},
    textarea::Textarea,
};
use crate::home::Status;

/// The visible weight of an answer field, when it is not normal.
fn weight(weight: Weight) -> Option<(&'static str, BadgeVariant)> {
    match weight {
        Weight::Normal => None,
        Weight::Critical => Some(("critical", BadgeVariant::Destructive)),
        Weight::Minor => Some(("minor", BadgeVariant::Secondary)),
    }
}

pub(super) enum FieldEdit {
    Choose(String),
    Text(String),
    Note { label: String, note: String },
}

#[component]
pub(super) fn QuestionField(
    form: String,
    field: FieldView,
    total: u32,
    #[props(default)] disabled: bool,
    #[props(default)] image_answer: Option<Element>,
    on_edit: Callback<FieldEdit>,
) -> Element {
    let group = format!("{form}-{}", field.id);
    // The heading names the group for the screen reader.
    let label = format!("{group}-label");
    let panel = matches!(field.input, FieldInput::Info);
    let media = field.media.clone().map(|media| {
        rsx! { MediaBlock { media } }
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
                p { class: "ask-question-number", aria_label: "Open question {field.number} of {total}", span { aria_hidden: "true", "{field.number}" } }
                CardTitle { id: "{label}",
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
fn ContentBlock(content: ContentView) -> Element {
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
                // The approved mark: a sparkle and the word, in the primary colour.
                if option.recommended {
                    span { "data-part": "recommended-badge",
                        Sparkles { size: 12, "aria-hidden": "true" }
                        "Recommended"
                    }
                }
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
