//! The media of a question: the image, table, chart, diagram or HTML that it shows.
//! For a host image, the core sends the bearer in a header. This module makes an
//! object URL from the bytes and revokes it when the image leaves. No bearer goes
//! into a URL or the markup.
use std::{cell::RefCell, rc::Rc, sync::Arc};

use dioxus::prelude::*;

use dogsled_core::app::{
    Event,
    inbox::{
        AttachmentKey, AttachmentState, AttachmentView, Event as InboxEvent, ImageSource,
        MediaView, QuestionKey,
    },
};

use crate::components::{
    aspect_ratio::AspectRatio,
    item::{Item, ItemContent, ItemDescription, ItemTitle, ItemVariant},
    scroll_area::ScrollArea,
};
use crate::home::{Alert, Status, error_view, use_screen};
use crate::sled::Sledding;

#[derive(Clone, PartialEq)]
pub(crate) enum MediaSource {
    Question(QuestionKey, Vec<AttachmentView>),
    Ask,
}

#[component]
pub(crate) fn MediaBlock(media: MediaView, source_for_attachment: MediaSource) -> Element {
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
                ImageSource::HostAttachment { host, name } => {
                    let MediaSource::Question(question, attachments) = &source_for_attachment
                    else {
                        return rsx! { crate::ask::media::AskImage { name, alt } {caption(text)} };
                    };
                    let key = AttachmentKey {
                        question: QuestionKey {
                            host,
                            id: question.id.clone(),
                        },
                        name,
                    };
                    let state = attachments
                        .iter()
                        .find(|attachment| attachment.key == key)
                        .map(|attachment| attachment.state.clone());
                    let name = key.name.clone();
                    rsx! { HostImage { key: "{name}", attachment: key, state, alt } }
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

/// An image that its host serves: asked for once, then drawn from an object URL.
#[component]
fn HostImage(attachment: AttachmentKey, state: Option<AttachmentState>, alt: String) -> Element {
    let screen = use_screen();
    // After the first render: a send during render would write signals mid-render.
    let asked = attachment.clone();
    use_effect(move || {
        screen.send(Event::Inbox(InboxEvent::ShowAttachment {
            attachment: asked.clone(),
        }));
    });
    rsx! { AttachmentImage { state, alt } }
}

/// Create and revoke one authenticated attachment's browser URL while it is displayed.
#[component]
pub(crate) fn AttachmentImage(state: Option<AttachmentState>, alt: String) -> Element {
    let ready = match &state {
        Some(AttachmentState::Ready {
            content_type,
            bytes,
        }) => Some((content_type.clone(), bytes.0.clone())),
        _ => None,
    };
    let url = use_object_url(ready);
    match (state, url) {
        (Some(AttachmentState::Ready { .. }), Some(url)) => rsx! {
            a { class: "question-image-link", href: "{url}", target: "_blank", rel: "noopener noreferrer",
                title: "Open full-size image in a new tab",
                img { class: "question-image", src: "{url}", alt: "{alt}" }
            }
        },
        (Some(AttachmentState::Failed(error)), _) => {
            let title = error_view(&error).title.clone();
            rsx! { Alert { "{title}" } }
        }
        _ => rsx! { Sledding { "Loading image" } },
    }
}

/// The object URL of the current bytes. A change of bytes and the image's removal
/// revoke the URL before.
fn use_object_url(ready: Option<(String, Arc<Vec<u8>>)>) -> Option<String> {
    let slot = use_hook(|| Rc::new(RefCell::new(None::<(usize, String)>)));
    let dropped = slot.clone();
    use_drop(move || {
        if let Some((_, url)) = dropped.borrow_mut().take() {
            object_url::revoke(&url);
        }
    });
    let identity = ready.as_ref().map(|(_, bytes)| Arc::as_ptr(bytes).addr());
    let mut current = slot.borrow_mut();
    if current.as_ref().map(|(shown, _)| *shown) != identity {
        if let Some((_, url)) = current.take() {
            object_url::revoke(&url);
        }
        if let Some((content_type, bytes)) = &ready {
            *current =
                object_url::create(content_type, bytes).map(|url| (Arc::as_ptr(bytes).addr(), url));
        }
    }
    current.as_ref().map(|(_, url)| url.clone())
}

#[cfg(target_arch = "wasm32")]
mod object_url {
    /// A `blob:` URL of the bytes, typed as the core checked them.
    pub fn create(content_type: &str, bytes: &[u8]) -> Option<String> {
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let options = web_sys::BlobPropertyBag::new();
        options.set_type(content_type);
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options).ok()?;
        web_sys::Url::create_object_url_with_blob(&blob).ok()
    }

    pub fn revoke(url: &str) {
        let _ = web_sys::Url::revoke_object_url(url);
    }
}

/// Outside a browser there is no object URL: the image stays loading.
#[cfg(not(target_arch = "wasm32"))]
mod object_url {
    pub fn create(_content_type: &str, _bytes: &[u8]) -> Option<String> {
        None
    }

    pub fn revoke(_url: &str) {}
}
