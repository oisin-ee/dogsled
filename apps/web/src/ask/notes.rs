use dioxus::{html::HasFileData, prelude::*};
use dioxus_icons::lucide::{Pencil, Trash};
use dogsled_core::app::ask::{Editor, Intent, Note};

use super::media::{Images, use_image_files};
use crate::{
    components::{
        button::{Button, ButtonVariant},
        dialog::{Dialog, DialogDescription, DialogTitle},
        input::Input,
        label::Label,
        textarea::Textarea,
    },
    home::Alert,
};

#[component]
pub(super) fn Notes(notes: Vec<Note>, editable: bool, send: Callback<Intent>) -> Element {
    rsx! {
        section { class: "ask-notes",
            h2 { "Your notes" span { "{notes.len()}" } }
            for note in notes {
                NoteCard { key: "{note.id}", note, editable, send }
            }
            p { class: "review-empty", "Select plan text to add a note." }
        }
    }
}

#[component]
pub(super) fn NoteCard(note: Note, editable: bool, send: Callback<Intent>) -> Element {
    rsx! {
        article { class: "review-note",
            blockquote { "{note.quote}" }
            p { class: "ask-note-copy", crate::menus::OwnerAvatar {} strong { "Your note" } "{note.comment}" }
            Images { paths: note.images }
            div { class: "review-note-actions",
                Button { class: "icon-button", variant: ButtonVariant::Ghost, aria_label: "Edit note", disabled: !editable,
                    onclick: { let id = note.id.clone(); move |_| send.call(Intent::EditNote { id: id.clone() }) }, Pencil { size: 16, "aria-hidden": "true" } }
                Button { class: "icon-button", variant: ButtonVariant::Ghost, aria_label: "Delete note", disabled: !editable,
                    onclick: move |_| send.call(Intent::DeleteNote { id: note.id.clone() }), Trash { size: 16, "aria-hidden": "true" } }
            }
        }
    }
}

#[component]
pub(super) fn NoteEditor(editor: Editor, editable: bool, send: Callback<Intent>) -> Element {
    let id = editor.instance;
    let note = editor.note;
    let (files, error) =
        use_image_files(move |files| send.call(Intent::UploadNoteImages { editor: id, files }));
    let mut chooser = use_signal(|| 0u64);
    rsx! {
        Dialog { class: "review-dialog", open: true, aria_label: "Annotate plan selection",
            on_open_change: move |open: bool| if !open && editable { send.call(Intent::CancelNote { editor: id }); },
            div { class: "review-dialog-content", role: "group",
                onpaste: move |event| { let data = event.files(); if editable && !data.is_empty() { event.prevent_default(); files.call(data); } },
                ondragover: move |event| event.prevent_default(),
                ondrop: move |event| { event.prevent_default(); if editable { files.call(event.data_transfer().files()); } },
                DialogTitle { "Line {note.start_line}" }
                DialogDescription { "{note.quote}" }
                Textarea { name: "comment", aria_label: "Note for the lead", placeholder: "Add a note for the lead", rows: "3", value: "{note.comment}", disabled: !editable,
                    onmounted: move |event: MountedEvent| async move { let _ = event.set_focus(true).await; },
                    oninput: move |event: FormEvent| send.call(Intent::NoteComment { editor: id, text: event.value() }),
                }
                Label { html_for: "ask-annotation-images", "Add images" }
                for round in [chooser()] {
                    Input { key: "{round}", id: "ask-annotation-images", r#type: "file", accept: "image/png,image/jpeg,image/webp", multiple: true, disabled: !editable,
                        onchange: move |event: FormEvent| { files.call(event.files()); chooser += 1; },
                    }
                }
                Images { paths: note.images.clone() }
                for (index, path) in note.images.iter().enumerate() {
                    if let Ok(index) = u32::try_from(index) {
                        Button { key: "{index}:{path}", variant: ButtonVariant::Outline, disabled: !editable,
                            onclick: move |_| send.call(Intent::RemoveNoteImage { editor: id, index }), "Remove image {index+1}" }
                    }
                }
                if let Some(message) = error() { Alert { "{message}" } }
                div { class: "ask-actions",
                    Button { variant: ButtonVariant::Ghost, disabled: !editable, onclick: move |_| send.call(Intent::CancelNote { editor: id }), "Cancel" }
                    Button { disabled: !editable, onclick: move |_| send.call(Intent::SaveNote { editor: id }), "Save note" }
                }
            }
        }
    }
}
