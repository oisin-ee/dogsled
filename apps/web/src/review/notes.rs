//! Saved passage notes and the controlled editor for one selected passage.
use super::{
    FeedbackNotice,
    media::{Images, use_files},
};
use crate::sled::Sledding;
use crate::{
    components::{
        button::{Button, ButtonVariant},
        dialog::{Dialog, DialogDescription, DialogTitle},
        input::Input,
        item::{Item, ItemActions, ItemContent, ItemDescription, ItemVariant},
        label::Label,
        textarea::Textarea,
    },
    home::{Alert, Status},
};
use dioxus::{html::HasFileData, prelude::*};
use dioxus_icons::lucide::{Pencil, Trash, X};
use dogsled_core::app::review::{Actions, Control, Editor, Feedback, Intent, Note};

#[component]
pub(super) fn Margin(notes: Vec<Note>, annotate: bool, send: Callback<Intent>) -> Element {
    rsx! {
        h2 { "Your notes" span { "{notes.len()}" } }
        if notes.is_empty() { p { class: "review-empty", "Select text in the plan to add a note." } }
        for note in notes {
            article { class: "review-note", key: "{note.id}",
                blockquote { "{note.quote}" } p { "{note.comment}" }
                Images { paths: note.images, send }
                div { class: "review-note-actions",
                    Button { class: "icon-button", variant: ButtonVariant::Ghost, aria_label: "Edit note", disabled: !annotate,
                        onclick: { let id = note.id.clone(); move |_| send.call(Intent::Edit { id: id.clone() }) }, Pencil { size: 16, "aria-hidden": "true" } }
                    Button { class: "icon-button", variant: ButtonVariant::Ghost, aria_label: "Delete note", disabled: !annotate,
                        onclick: move |_| send.call(Intent::Delete { id: note.id.clone() }), Trash { size: 16, "aria-hidden": "true" } }
                }
            }
        }
    }
}

#[component]
pub(super) fn NoteDialog(
    editor: Editor,
    control: Control,
    actions: Vec<Actions>,
    upload_remaining: Option<u32>,
    feedback: Option<Feedback>,
    send: Callback<Intent>,
) -> Element {
    let id = editor.instance;
    let note = editor.note;
    let (files, file_error) = use_files(control, id);
    let mut chooser = use_signal(|| 0u64);
    let cancel = actions.contains(&Actions::Cancel);
    let upload = actions.contains(&Actions::Upload);
    let quote = actions.contains(&Actions::Quote);
    let save = actions.contains(&Actions::Save);
    rsx! {
        Dialog { class: "review-dialog", open: true, aria_label: "Annotate plan selection", on_open_change: move |open: bool| { if !open && cancel { send.call(Intent::Cancel {editor: id}); } },
            div { class: "review-dialog-content", role: "group",
                onpaste: move |e| { let data = e.files(); if upload && !data.is_empty() { e.prevent_default(); files.call(data); } },
                ondragover: move |e| e.prevent_default(), ondrop: move |e| {e.prevent_default(); if upload { files.call(e.data_transfer().files()); }},
                Item { ItemContent { DialogTitle { "Line {note.start_line}" } } ItemActions {
                    Button { class: "icon-button", variant: ButtonVariant::Ghost, aria_label: "Close note", disabled: !cancel, onclick: move |_| send.call(Intent::Cancel {editor: id}), X { size: 16, "aria-hidden": "true" } }
                } }
                Item { variant: ItemVariant::Muted, ItemContent { ItemDescription { "{note.quote}" } } }
                Textarea { id: "annotation-comment", name: "comment", aria_label: "Note for the lead", placeholder: "Add a note for the lead", rows: "3", value: "{note.comment}", disabled: !save && upload_remaining.is_none(),
                    onmounted: move |e: MountedEvent| async move { let _ = e.set_focus(true).await; },
                    oninput: move |e: FormEvent| send.call(Intent::Comment {editor: id, text: e.value()}) }
                Label { html_for: "annotation-images", "Add images (PNG, JPEG, WebP; up to 10 MiB each)" }
                for round in [chooser()] { Input { key: "{round}", id: "annotation-images", name: "images", r#type: "file", accept: "image/png,image/jpeg,image/webp", multiple: true, disabled: !upload, onchange: move |e: FormEvent| { files.call(e.files()); chooser += 1; } } }
                DialogDescription { "Paste, drop or add images." }
                Images { paths: note.images.clone(), send }
                for (i, path) in note.images.iter().enumerate() {
                    if let Ok(index) = u32::try_from(i) { Button { key: "{i}:{path}", variant: ButtonVariant::Outline, disabled: !upload, onclick: move |_| send.call(Intent::RemoveImage { editor: id, index }), "Remove image {i+1}" } }
                }
                if let Some(text) = file_error() { Alert { "{text}" } }
                if let Some(n) = upload_remaining { Sledding { "Uploading images · {n} remaining" } }
                FeedbackNotice { feedback, retry: actions.contains(&Actions::Retry), send }
                Item { ItemActions {
                    Button { variant: ButtonVariant::Outline, disabled: !quote, title: if quote { "Append quote to the message draft" } else { "Open the agent conversation to quote a passage" }, onclick: move |_| send.call(Intent::Quote {editor: id}), "Quote in message" }
                    Button { disabled: !save, onclick: move |_| send.call(Intent::Save {editor: id}), "Save note" }
                } }
            }
        }
    }
}
