//! The images and media of an ask. Local files become bounded byte payloads; only the
//! core contacts the ask's host.
use dioxus::{html::FileData, prelude::*};
use dogsled_core::app::ask::{IMAGE_LIMIT, IMAGE_REFUSED, ImageSource, Intent, MediaView};

use crate::{
    attachment::AttachmentImage,
    components::{
        aspect_ratio::AspectRatio,
        button::{Button, ButtonVariant},
        input::Input,
        item::{Item, ItemContent, ItemDescription, ItemTitle, ItemVariant},
        label::Label,
        scroll_area::ScrollArea,
    },
    home::{Alert, Status, use_screen},
};

#[derive(Clone, Copy)]
pub(super) struct AskMedia(pub Callback<Intent>);

#[component]
fn AskImage(name: String, alt: String) -> Element {
    let send = use_context::<AskMedia>().0;
    let screen = use_screen();
    let state = screen.inbox.ask.read().as_ref().and_then(|view| {
        view.images
            .iter()
            .find(|image| image.name == name)
            .map(|image| image.state.clone())
    });
    let missing = state.is_none();
    use_effect(use_reactive!(|missing, name| {
        if missing {
            send.call(Intent::ShowImage { name });
        }
    }));
    rsx! { AttachmentImage { state, alt } }
}

#[component]
pub(super) fn Images(paths: Vec<String>) -> Element {
    rsx! {
        for (index, path) in paths.iter().enumerate() {
            if let Some(name) = path.rsplit('/').next().filter(|name| !name.is_empty()) {
                AskImage { key: "{index}:{name}", name: name.to_owned(), alt: format!("Attachment {}", index + 1) }
            }
        }
    }
}

#[component]
pub(super) fn AnswerImages(field: String, paths: Vec<String>, editable: bool) -> Element {
    let send = use_context::<AskMedia>().0;
    let upload_field = field.clone();
    let (files, error) = use_image_files(move |files| {
        send.call(Intent::UploadAnswerImages {
            field: upload_field.clone(),
            files,
        })
    });
    let mut chooser = use_signal(|| 0u64);
    let input_id = format!("ask-file-{field}");
    rsx! {
        Label { html_for: "{input_id}", "Add images" }
        for round in [chooser()] {
            Input { key: "{round}", id: "{input_id}", disabled: !editable, r#type: "file", accept: "image/png,image/jpeg,image/webp", multiple: true,
                onchange: move |event: FormEvent| { files.call(event.files()); chooser += 1; },
            }
        }
        Images { paths: paths.clone() }
        for (index, path) in paths.iter().enumerate() {
            if let Ok(index) = u32::try_from(index) {
                Button { key: "{index}:{path}", variant: ButtonVariant::Outline, disabled: !editable,
                    onclick: { let field = field.clone(); move |_| { send.call(Intent::RemoveAnswerImage { field: field.clone(), index }); send.call(Intent::SaveAnswers); } },
                    "Remove image {index+1}"
                }
            }
        }
        if let Some(message) = error() { Alert { "{message}" } }
    }
}

/// Snapshot the upload action before reading browser files.
pub(super) fn use_image_files(
    send: impl Fn(Vec<Vec<u8>>) + Clone + 'static,
) -> (Callback<Vec<FileData>>, Signal<Option<String>>) {
    let mut error = use_signal(|| None);
    let upload = use_callback(move |files: Vec<FileData>| {
        if files.is_empty() {
            return;
        }
        error.set(None);
        let send = send.clone();
        spawn(async move {
            let mut batch = Vec::new();
            for file in files {
                if usize::try_from(file.size()).map_or(true, |size| size > IMAGE_LIMIT) {
                    error.set(Some(IMAGE_REFUSED.to_owned()));
                    break;
                }
                match file.read_bytes().await {
                    Ok(bytes) => batch.push(bytes.to_vec()),
                    Err(_) => {
                        error.set(Some("Could not read the selected image.".into()));
                        break;
                    }
                }
            }
            if !batch.is_empty() {
                send(batch);
            }
        });
    });
    (upload, error)
}

/// The media of a question: the image, table, chart, diagram or HTML that it shows.
#[component]
pub(super) fn MediaBlock(media: MediaView) -> Element {
    let caption = |caption: Option<String>| {
        rsx! { if let Some(caption) = caption { ItemDescription { "{caption}" } } }
    };
    match media {
        MediaView::Image {
            source,
            alt,
            caption: text,
        } => {
            let alt = alt.unwrap_or_default();
            let image = match source {
                // The ask's host serves the image; the core reads it.
                ImageSource::HostAttachment { name, .. } => {
                    return rsx! { AskImage { name, alt } {caption(text)} };
                }
                // A remote image carries no credential.
                ImageSource::Remote(src) => rsx! {
                    a { class: "question-image-link", href: "{src}", target: "_blank", rel: "noopener noreferrer",
                        title: "Open full-size image in a new tab",
                        img { class: "question-image", src: "{src}", alt: "{alt}" }
                    }
                },
                // Inline data is safe in an img, not as a navigation target.
                ImageSource::Inline(src) => rsx! {
                    img { class: "question-image", src: "{src}", alt: "{alt}" }
                },
            };
            rsx! {
                Item { variant: ItemVariant::Outline,
                    ItemContent { {image} {caption(text)} }
                }
            }
        }
        MediaView::Table {
            headers,
            rows,
            highlights,
            caption: text,
        } => rsx! {
            Item { variant: ItemVariant::Outline,
                ItemContent {
                    ScrollArea {
                        table {
                            if !headers.is_empty() {
                                thead { tr { for header in headers.iter() { th { scope: "col", "{header}" } } } }
                            }
                            tbody {
                                for (index, row) in rows.iter().enumerate() {
                                    tr {
                                        for cell in row.iter() {
                                            td {
                                                if u32::try_from(index).is_ok_and(|index| highlights.contains(&index)) {
                                                    mark { "{cell}" }
                                                } else { "{cell}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    {caption(text)}
                }
            }
        },
        MediaView::Chart {
            source,
            caption: text,
        } => rsx! {
            Item { variant: ItemVariant::Outline,
                ItemContent {
                    ItemTitle { "Chart" }
                    ScrollArea { pre { "{source}" } }
                    {caption(text)}
                }
            }
        },
        MediaView::Mermaid {
            source,
            caption: text,
        } => rsx! {
            Item { variant: ItemVariant::Outline,
                ItemContent {
                    ItemTitle { "Diagram" }
                    ScrollArea { pre { "{source}" } }
                    {caption(text)}
                }
            }
        },
        // An empty sandbox: no script, no form, no same-origin access.
        MediaView::Html {
            html,
            caption: text,
        } => rsx! {
            Item { variant: ItemVariant::Outline,
                ItemContent {
                    AspectRatio { ratio: 16.0 / 9.0, iframe { srcdoc: "{html}", "sandbox": "", title: "HTML content" } }
                    {caption(text)}
                }
            }
        },
        MediaView::Unsupported(text) => rsx! { Status { "{text}" } },
    }
}
